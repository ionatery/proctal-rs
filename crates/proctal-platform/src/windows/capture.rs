use async_trait::async_trait;
use bytes::Bytes;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ExtendedColorType, ImageEncoder};
use proctal_core::contracts::{Attachment, ProctalError, Result, ScreenCapture};
use uuid::Uuid;
use xcap::Monitor;

pub struct WinCapture;

const MAX_SIDE: u32 = 2048;

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[link(name = "user32")]
extern "system" {
    fn GetCursorPos(p: *mut Point) -> i32;
}

fn cursor() -> Option<(i32, i32)> {
    let mut p = Point { x: 0, y: 0 };
    // SAFETY: `p` is a valid, writable POINT-layout struct for the call's duration.
    let ok = unsafe { GetCursorPos(&mut p) };
    (ok != 0).then_some((p.x, p.y))
}

fn grab() -> Result<Attachment> {
    let err = |m: String| ProctalError::Capture(m);
    let monitor = cursor()
        .and_then(|(x, y)| Monitor::from_point(x, y).ok())
        .or_else(|| Monitor::all().ok().and_then(|v| v.into_iter().next()))
        .ok_or_else(|| err("no display found".into()))?;
    let rgba = monitor.capture_image().map_err(|e| err(e.to_string()))?;
    let mut img = DynamicImage::ImageRgba8(rgba);
    if img.width().max(img.height()) > MAX_SIDE {
        img = img.resize(MAX_SIDE, MAX_SIDE, FilterType::Lanczos3);
    }
    let rgb = img.to_rgb8();
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 80)
        .write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            ExtendedColorType::Rgb8,
        )
        .map_err(|e| err(e.to_string()))?;
    Ok(Attachment {
        id: Uuid::new_v4(),
        jpeg: Bytes::from(out),
        width: rgb.width(),
        height: rgb.height(),
    })
}

#[async_trait]
impl ScreenCapture for WinCapture {
    async fn capture_display_under_pointer(&self) -> Result<Attachment> {
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::Builder::new()
            .name("proctal-screen-capture".into())
            .spawn(move || {
                let _ = tx.send(grab());
            })
            .map_err(|e| ProctalError::Capture(e.to_string()))?;
        rx.await
            .map_err(|_| ProctalError::Capture("worker stopped".into()))?
    }
}
