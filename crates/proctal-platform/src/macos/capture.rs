//! One-shot screenshot of the display under the pointer via ScreenCaptureKit
//! (`SCScreenshotManager`, macOS 14+). Permission is preflighted first so we never return a
//! desktop-only image.

use async_trait::async_trait;
use bytes::Bytes;
use cidre::{cv, ns, sc};
use proctal_core::contracts::{Attachment, Permission, ProctalError, Result, ScreenCapture};
use uuid::Uuid;

use super::ffi;

pub struct MacCapture;

const MAX_SIDE: usize = 2048;
const JPEG_QUALITY: u8 = 80;

fn err(m: impl std::fmt::Display) -> ProctalError {
    ProctalError::Capture(m.to_string())
}

async fn grab() -> Result<Attachment> {
    let content = sc::ShareableContent::current()
        .await
        .map_err(|e| err(format!("{e:?}")))?;
    let displays = content.displays();
    let pointer = ffi::pointer_location();

    let mut chosen: Option<&sc::Display> = None;
    for d in displays.iter() {
        if chosen.is_none() {
            chosen = Some(d); // fallback: first display
        }
        if let Some((px, py)) = pointer {
            let f = d.frame();
            if px >= f.origin.x
                && px < f.origin.x + f.size.width
                && py >= f.origin.y
                && py < f.origin.y + f.size.height
            {
                chosen = Some(d);
                break;
            }
        }
    }
    let display = chosen.ok_or_else(|| err("no display found"))?;

    // Output size: up to 2x points (Retina), then fit within MAX_SIDE. ScreenCaptureKit scales.
    let frame = display.frame();
    let (w_pt, h_pt) = (frame.size.width.max(1.0), frame.size.height.max(1.0));
    let scale = (2.0f64).min(MAX_SIDE as f64 / w_pt.max(h_pt));
    let width = ((w_pt * scale).round() as usize).clamp(1, MAX_SIDE);
    let height = ((h_pt * scale).round() as usize).clamp(1, MAX_SIDE);

    // Leave Proctal's own windows (the overlay, the main window) out of the screenshot: the
    // model should see what is underneath them. Matching by pid also covers the overlay when
    // `screen_share_privacy` is off, and macOS versions that ignore `sharingType`.
    let own_pid = std::process::id() as i32;
    let apps = content.apps();
    let own: Vec<&sc::RunningApp> = apps.iter().filter(|a| a.process_id() == own_pid).collect();
    let filter = sc::ContentFilter::with_display_excluding_apps_excepting_windows(
        display,
        &ns::Array::from_slice(&own),
        &ns::Array::new(),
    );
    let mut cfg = sc::StreamCfg::new();
    cfg.set_width(width);
    cfg.set_height(height);
    cfg.set_pixel_format(cv::PixelFormat::_32_BGRA);
    cfg.set_shows_cursor(false);

    let image = sc::ScreenshotManager::capture_image(&filter, &cfg)
        .await
        .map_err(|e| err(format!("{e:?}")))?;
    let (w, h) = (image.width(), image.height());
    let raw = ffi::copy_image_pixels(&image).ok_or_else(|| err("could not read image pixels"))?;
    if w == 0 || h == 0 || w > usize::from(u16::MAX) || h > usize::from(u16::MAX) {
        return Err(err("unexpected image size"));
    }
    if raw.bytes_per_row < w * 4 || raw.data.len() < raw.bytes_per_row * (h - 1) + w * 4 {
        return Err(err("unexpected pixel layout"));
    }

    // BGRA (premultiplied, opaque for a desktop capture) -> packed RGB.
    // VERIFY: pixel order is B,G,R,A as requested with kCVPixelFormatType_32BGRA.
    let mut rgb = Vec::with_capacity(w * h * 3);
    for row in raw.data.chunks(raw.bytes_per_row).take(h) {
        for px in row[..w * 4].chunks_exact(4) {
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        }
    }
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, JPEG_QUALITY)
        .encode(&rgb, w as u16, h as u16, jpeg_encoder::ColorType::Rgb)
        .map_err(err)?;
    Ok(Attachment {
        id: Uuid::new_v4(),
        jpeg: Bytes::from(out),
        width: w as u32,
        height: h as u32,
    })
}

#[async_trait]
impl ScreenCapture for MacCapture {
    async fn capture_display_under_pointer(&self) -> Result<Attachment> {
        if !ffi::screen_access_granted() {
            return Err(ProctalError::PermissionDenied(Permission::ScreenRecording));
        }
        // Own thread: ScreenCaptureKit objects are not `Send`, so the whole capture (including
        // its futures) stays on one thread and only the result crosses back.
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::Builder::new()
            .name("proctal-screen-capture".into())
            .spawn(move || {
                let _ = tx.send(futures::executor::block_on(grab()));
            })
            .map_err(err)?;
        rx.await.map_err(|_| err("worker stopped"))?
    }
}
