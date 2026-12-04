//! Image attachments: decode, downscale to <= 2048 px, JPEG q0.8, plus a <= 160 px thumbnail.

use std::io::Cursor;

use base64::Engine as _;
use bytes::Bytes;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageReader, Limits};
use uuid::Uuid;

use crate::{Attachment, AttachmentThumb, ProctalError, Result};

pub const MAX_IMAGES: usize = 50;
pub const MAX_INPUT_BYTES: usize = 25 * 1024 * 1024;
pub const MAX_SIDE: u32 = 2048;
pub const THUMB_SIDE: u32 = 160;

fn bad(msg: &str) -> ProctalError {
    ProctalError::Unsupported(format!("{msg}. Use a PNG or JPEG image"))
}

fn encode_jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>> {
    let rgb = DynamicImage::ImageRgb8(img.to_rgb8());
    let mut buf = Vec::new();
    JpegEncoder::new_with_quality(&mut buf, quality)
        .encode_image(&rgb)
        .map_err(|_| bad("The image couldn't be encoded"))?;
    Ok(buf)
}

/// CPU-heavy: run from `spawn_blocking`.
pub fn process_image(bytes: &[u8]) -> Result<(Attachment, AttachmentThumb)> {
    if bytes.is_empty() || bytes.len() > MAX_INPUT_BYTES {
        return Err(bad("That image is empty or larger than 25 MB"));
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| bad("The image couldn't be read"))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    reader.limits(limits);
    let img = reader.decode().map_err(|_| bad("The image couldn't be read"))?;

    let main = if img.width().max(img.height()) > MAX_SIDE {
        img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let jpeg = encode_jpeg(&main, 80)?;
    let thumb = if main.width().max(main.height()) > THUMB_SIDE {
        main.resize(THUMB_SIDE, THUMB_SIDE, image::imageops::FilterType::Triangle)
    } else {
        main.clone()
    };
    let thumb_jpeg = encode_jpeg(&thumb, 70)?;
    let id = Uuid::new_v4();
    let data_url = format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(thumb_jpeg)
    );
    Ok((
        Attachment { id, jpeg: Bytes::from(jpeg), width: main.width(), height: main.height() },
        AttachmentThumb { id, data_url, width: thumb.width(), height: thumb.height() },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 255) as u8, (y % 255) as u8, 90])));
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn large_images_are_capped_and_get_a_small_thumbnail() {
        let (a, t) = process_image(&png(3000, 1500)).unwrap();
        assert_eq!((a.width, a.height), (2048, 1024));
        assert_eq!(a.id, t.id);
        assert!(t.width <= 160 && t.height <= 160 && t.width == 160);
        assert!(t.data_url.starts_with("data:image/jpeg;base64,"));
        assert_eq!(&a.jpeg[..2], &[0xFF, 0xD8]);
    }

    #[test]
    fn small_images_are_not_upscaled() {
        let (a, t) = process_image(&png(40, 30)).unwrap();
        assert_eq!((a.width, a.height, t.width, t.height), (40, 30, 40, 30));
    }

    #[test]
    fn garbage_is_rejected() {
        assert!(process_image(b"not an image").is_err());
        assert!(process_image(b"").is_err());
    }
}
