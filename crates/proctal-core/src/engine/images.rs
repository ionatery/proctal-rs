//! Image attachments (PNG, JPEG, WebP): decode (EXIF orientation applied), flatten transparency
//! onto white, downscale to <= 2048 px keeping the aspect ratio, JPEG q80, plus a <= 160 px thumbnail.

use std::io::Cursor;

use base64::Engine as _;
use bytes::Bytes;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use uuid::Uuid;

use crate::{Attachment, AttachmentThumb, ProctalError, Result};

/// Used when images are sent with no question text.
pub const DEFAULT_IMAGE_PROMPT: &str = "Explain what this shows and answer any question in it.";
/// Images per question.
pub const MAX_IMAGES: usize = 6;
pub const MAX_INPUT_BYTES: usize = 25 * 1024 * 1024;
/// Decompression-bomb guard: a small file can declare billions of pixels.
pub const MAX_PIXELS: u64 = 40_000_000;
pub const MAX_SIDE: u32 = 2048;
pub const THUMB_SIDE: u32 = 160;

fn bad(msg: &str) -> ProctalError {
    ProctalError::Unsupported(format!("{msg}. Use a PNG, JPEG or WebP image"))
}

fn encode_jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>> {
    let rgb = DynamicImage::ImageRgb8(img.to_rgb8());
    let mut buf = Vec::new();
    JpegEncoder::new_with_quality(&mut buf, quality)
        .encode_image(&rgb)
        .map_err(|_| bad("The image couldn't be encoded"))?;
    Ok(buf)
}

/// Composites an image with an alpha channel onto white (JPEG has no alpha; plain RGB
/// conversion would turn transparent areas black or leave arbitrary colours).
fn flatten_on_white(img: DynamicImage) -> DynamicImage {
    if !img.color().has_alpha() {
        return img;
    }
    let mut rgba = img.into_rgba8();
    for px in rgba.pixels_mut() {
        let a = u32::from(px.0[3]);
        for c in &mut px.0[..3] {
            *c = ((u32::from(*c) * a + 255 * (255 - a) + 127) / 255) as u8;
        }
        px.0[3] = 255;
    }
    DynamicImage::ImageRgba8(rgba)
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
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader
        .into_decoder()
        .map_err(|_| bad("The image couldn't be read"))?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(bad("That image has too many pixels (over 40 megapixels)"));
    }
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img =
        DynamicImage::from_decoder(decoder).map_err(|_| bad("The image couldn't be read"))?;
    img.apply_orientation(orientation);
    let img = flatten_on_white(img);

    let main = if img.width().max(img.height()) > MAX_SIDE {
        img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let jpeg = encode_jpeg(&main, 80)?;
    let thumb = if main.width().max(main.height()) > THUMB_SIDE {
        main.resize(
            THUMB_SIDE,
            THUMB_SIDE,
            image::imageops::FilterType::Triangle,
        )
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
        Attachment {
            id,
            jpeg: Bytes::from(jpeg),
            width: main.width(),
            height: main.height(),
        },
        AttachmentThumb {
            id,
            data_url,
            width: thumb.width(),
            height: thumb.height(),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x % 255) as u8, (y % 255) as u8, 90])
        }));
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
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
    fn webp_images_are_decoded() {
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_fn(50, 30, |x, y| {
            image::Rgb([(x * 4) as u8, (y * 8) as u8, 200])
        }));
        let mut webp = Vec::new();
        img.write_to(&mut Cursor::new(&mut webp), image::ImageFormat::WebP)
            .unwrap();
        assert_eq!(&webp[..4], b"RIFF");
        let (a, t) = process_image(&webp).unwrap();
        assert_eq!((a.width, a.height, t.width, t.height), (50, 30, 50, 30));
        assert_eq!(&a.jpeg[..2], &[0xFF, 0xD8]);
    }

    #[test]
    fn transparent_png_is_flattened_onto_white() {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            32,
            32,
            image::Rgba([0, 0, 0, 0]),
        ));
        let mut png = Vec::new();
        img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (a, _) = process_image(&png).unwrap();
        let px = image::load_from_memory(&a.jpeg)
            .unwrap()
            .to_rgb8()
            .get_pixel(5, 5)
            .0;
        assert!(
            px.iter().all(|&c| c > 240),
            "transparent area should be white, got {px:?}"
        );
        // Half-transparent red lands between red and white.
        let half = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            8,
            8,
            image::Rgba([255, 0, 0, 128]),
        ));
        let mut png = Vec::new();
        half.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let (a, _) = process_image(&png).unwrap();
        let px = image::load_from_memory(&a.jpeg)
            .unwrap()
            .to_rgb8()
            .get_pixel(2, 2)
            .0;
        assert!(px[0] > 200 && px[1] > 90 && px[1] < 190, "{px:?}");
    }

    #[test]
    fn exif_orientation_is_applied() {
        // A 40x20 JPEG tagged "rotate 90 degrees" must come out 20x40.
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            40,
            20,
            image::Rgb([200, 50, 50]),
        ));
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 90)
            .encode_image(&img)
            .unwrap();
        // Splice an APP1/Exif segment (orientation 6) right after SOI.
        let exif: [u8; 36] = [
            0xFF, 0xE1, 0x00, 0x22, b'E', b'x', b'i', b'f', 0, 0, b'M', b'M', 0, 0x2A, 0, 0, 0, 8,
            0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0,
        ];
        let mut tagged = jpeg[..2].to_vec();
        tagged.extend_from_slice(&exif);
        tagged.extend_from_slice(&jpeg[2..]);
        let (a, _) = process_image(&tagged).unwrap();
        assert_eq!((a.width, a.height), (20, 40));
    }

    #[test]
    fn oversized_pixel_counts_are_rejected_before_decoding() {
        // 8000 x 6000 = 48 MP, but all one colour so the PNG is tiny.
        let img =
            DynamicImage::ImageLuma8(image::GrayImage::from_pixel(8000, 6000, image::Luma([7])));
        let mut png = Vec::new();
        img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert!(png.len() < MAX_INPUT_BYTES);
        assert!(process_image(&png).is_err());
    }

    #[test]
    fn garbage_is_rejected() {
        assert!(process_image(b"not an image").is_err());
        assert!(process_image(b"").is_err());
    }
}
