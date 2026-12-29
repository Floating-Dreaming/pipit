//! Windows clipboard image capture codec: DIB parsing, PNG encode/decode, and
//! staging through the shared `pipit-platform-api::clipboard_image` pipeline.
//!
//! Bounds, fingerprint, thumbnail, and temp-file staging live in
//! `pipit-platform-api::clipboard_image`; constants are re-exported here so
//! the capture path reads them from one module.

use std::{fs, io::Cursor, path::Path};

use image::{ExtendedColorType, ImageEncoder, ImageFormat};
use pipit_protocol::view::{ClipboardImageInfo, ClipboardSkipReason};

pub use pipit_platform_api::clipboard_image::{
    MAX_IMAGE_DECODE_BYTES, MAX_IMAGE_ENTRIES, MAX_IMAGE_FILE_BYTES, MAX_IMAGE_PIXELS,
    MAX_IMAGE_SIDE, MAX_IMAGE_TOTAL_BYTES, THUMBNAIL_MAX_EDGE,
};

use pipit_platform_api::clipboard_image as pipeline;

/// Source encoding of the bytes read from the OS clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardImageKind {
    Png,
    Dib,
}

/// Decodes clipboard image bytes and stages them as `<sequence>.png`.
///
/// Returns `Err(reason)` when the image exceeds a limit or uses an encoding
/// this capture path does not support; failure to write the staged file is
/// reported as `Unsupported` because nothing was recorded.
pub fn stage_captured_image(
    sequence: u64,
    kind: ClipboardImageKind,
    bytes: &[u8],
) -> Result<ClipboardImageInfo, ClipboardSkipReason> {
    match kind {
        ClipboardImageKind::Png => {
            if bytes.len() > MAX_IMAGE_FILE_BYTES {
                return Err(ClipboardSkipReason::TooLarge);
            }
            let (width, height) = png_dimensions(bytes).ok_or(ClipboardSkipReason::Unsupported)?;
            pipeline::check_dimensions(width, height)?;
            let rgba = decode_png_rgba(bytes)?;
            pipeline::stage_image(sequence, bytes, width, height, &rgba)
        }
        ClipboardImageKind::Dib => {
            let (width, height, rgba) = decode_dib_rgba(bytes)?;
            let png = encode_png(&rgba, width, height)?;
            pipeline::stage_image(sequence, &png, width, height, &rgba)
        }
    }
}

/// Decodes a staged PNG file back to RGBA for paste-back. Runs off the UI
/// thread; enforces the same bounds as capture before allocating.
pub fn load_png_rgba(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let metadata = fs::metadata(path).map_err(|error| format!("无法读取图片文件：{error}"))?;
    if metadata.len() > MAX_IMAGE_FILE_BYTES as u64 {
        return Err("图片文件超过大小上限".to_owned());
    }
    let bytes = fs::read(path).map_err(|error| format!("无法读取图片文件：{error}"))?;
    let (width, height) = png_dimensions(&bytes).ok_or_else(|| "图片文件格式无效".to_owned())?;
    pipeline::check_dimensions(width, height).map_err(|_| "图片尺寸超过上限".to_owned())?;
    let rgba = decode_png_rgba(&bytes).map_err(|_| "图片解码失败".to_owned())?;
    Ok((width, height, rgba))
}

/// Reads the PNG IHDR width and height without decoding pixels. Returns
/// `None` for non-PNG or truncated input.
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

/// Decodes PNG bytes to RGBA after checking IHDR dimensions and bounding the
/// decoder allocation through `image::Limits`.
pub fn decode_png_rgba(bytes: &[u8]) -> Result<Vec<u8>, ClipboardSkipReason> {
    let (width, height) = png_dimensions(bytes).ok_or(ClipboardSkipReason::Unsupported)?;
    pipeline::check_dimensions(width, height)?;
    let mut reader = image::ImageReader::new(Cursor::new(bytes));
    reader.set_format(ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    let pixels = u64::from(width) * u64::from(height);
    limits.max_alloc = Some(pixels * 4 + 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|_| ClipboardSkipReason::Unsupported)?;
    let rgba = image.into_rgba8();
    if rgba.len() > MAX_IMAGE_DECODE_BYTES {
        return Err(ClipboardSkipReason::TooLarge);
    }
    Ok(rgba.into_raw())
}

fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, ClipboardSkipReason> {
    let mut output = Vec::new();
    image::codecs::png::PngEncoder::new(&mut output)
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|_| ClipboardSkipReason::Unsupported)?;
    Ok(output)
}

/// Decodes a DIB (`CF_DIB` / `CF_DIBV5`) to RGBA.
///
/// Supported: 24bpp and 32bpp `BI_RGB`, bottom-up and top-down (negative
/// height), 4-byte row alignment for 24bpp, and 32bpp `BI_BITFIELDS` with the
/// standard BGRA masks. Other depths and compressions are rejected as
/// unsupported. All size arithmetic is checked and bounded before allocation.
pub fn decode_dib_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), ClipboardSkipReason> {
    const HEADER_MIN: usize = 40;
    const BI_RGB: u32 = 0;
    const BI_BITFIELDS: u32 = 3;
    const STANDARD_BGRA_MASKS: [u32; 4] = [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000];
    if bytes.len() < HEADER_MIN {
        return Err(ClipboardSkipReason::Unsupported);
    }
    let header_size = u32::from_le_bytes(bytes[0..4].try_into().unwrap_or([0; 4])) as usize;
    if header_size < HEADER_MIN || header_size > bytes.len() {
        return Err(ClipboardSkipReason::Unsupported);
    }
    let width = i32::from_le_bytes(bytes[4..8].try_into().unwrap_or([0; 4]));
    let height = i32::from_le_bytes(bytes[8..12].try_into().unwrap_or([0; 4]));
    let planes = u16::from_le_bytes(bytes[12..14].try_into().unwrap_or([0; 2]));
    let bit_count = u16::from_le_bytes(bytes[14..16].try_into().unwrap_or([0; 2]));
    let compression = u32::from_le_bytes(bytes[16..20].try_into().unwrap_or([0; 4]));
    if planes != 1 {
        return Err(ClipboardSkipReason::Unsupported);
    }
    let pixel_offset = match (compression, bit_count) {
        (BI_RGB, 24 | 32) => header_size,
        (BI_BITFIELDS, 32) => {
            // The masks sit inside a V4/V5 header at offset 40, or directly
            // follow a 40-byte BITMAPINFOHEADER (`CF_DIB` BI_BITFIELDS).
            let masks_start = 40;
            if bytes.len() < masks_start + 16 {
                return Err(ClipboardSkipReason::Unsupported);
            }
            let masks: [u32; 4] = [
                u32::from_le_bytes(
                    bytes[masks_start..masks_start + 4]
                        .try_into()
                        .unwrap_or([0; 4]),
                ),
                u32::from_le_bytes(
                    bytes[masks_start + 4..masks_start + 8]
                        .try_into()
                        .unwrap_or([0; 4]),
                ),
                u32::from_le_bytes(
                    bytes[masks_start + 8..masks_start + 12]
                        .try_into()
                        .unwrap_or([0; 4]),
                ),
                u32::from_le_bytes(
                    bytes[masks_start + 12..masks_start + 16]
                        .try_into()
                        .unwrap_or([0; 4]),
                ),
            ];
            if masks != STANDARD_BGRA_MASKS {
                return Err(ClipboardSkipReason::Unsupported);
            }
            if header_size == HEADER_MIN {
                masks_start + 16
            } else if header_size >= masks_start + 16 {
                header_size
            } else {
                return Err(ClipboardSkipReason::Unsupported);
            }
        }
        _ => return Err(ClipboardSkipReason::Unsupported),
    };
    if width <= 0 || height == 0 {
        return Err(ClipboardSkipReason::Unsupported);
    }
    let width = width as u32;
    let top_down = height < 0;
    let height_abs = height.unsigned_abs();
    pipeline::check_dimensions(width, height_abs)?;

    let row_bits = u64::from(width)
        .checked_mul(u64::from(bit_count))
        .ok_or(ClipboardSkipReason::TooLarge)?;
    let stride = row_bits
        .checked_add(31)
        .ok_or(ClipboardSkipReason::TooLarge)?
        / 32
        * 4;
    let pixel_bytes = stride
        .checked_mul(u64::from(height_abs))
        .ok_or(ClipboardSkipReason::TooLarge)?;
    if pixel_bytes > MAX_IMAGE_DECODE_BYTES as u64 {
        return Err(ClipboardSkipReason::TooLarge);
    }
    let pixel_bytes = pixel_bytes as usize;
    let end = pixel_offset
        .checked_add(pixel_bytes)
        .ok_or(ClipboardSkipReason::TooLarge)?;
    let pixels = bytes
        .get(pixel_offset..end)
        .ok_or(ClipboardSkipReason::Unsupported)?;

    let width_usize = width as usize;
    let height_usize = height_abs as usize;
    let mut rgba = vec![0_u8; width_usize.saturating_mul(height_usize).saturating_mul(4)];
    let depth = (bit_count / 8) as usize;
    let row_bytes = width_usize.saturating_mul(depth);
    let stride = stride as usize;
    let any_alpha = bit_count == 32
        && pixels.chunks_exact(stride).any(|row| {
            row[..row_bytes]
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] != 0)
        });

    for y in 0..height_usize {
        let source_y = if top_down { y } else { height_usize - 1 - y };
        let source = &pixels[source_y * stride..source_y * stride + row_bytes];
        let target = &mut rgba[y * width_usize * 4..(y + 1) * width_usize * 4];
        for (x, pixel) in source.chunks_exact(depth).enumerate() {
            let out = &mut target[x * 4..x * 4 + 4];
            out[0] = pixel[2];
            out[1] = pixel[1];
            out[2] = pixel[0];
            out[3] = if bit_count == 32 && any_alpha {
                pixel[3]
            } else {
                255
            };
        }
    }
    Ok((width, height_abs, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_png(width: u32, height: u32, pixel: [u8; 4]) -> Vec<u8> {
        let rgba = pixel.repeat((width * height) as usize);
        encode_png(&rgba, width, height).expect("encode png")
    }

    #[test]
    fn png_dimensions_reads_ihdr_and_rejects_truncated_input() {
        let png = solid_png(3, 2, [1, 2, 3, 255]);
        assert_eq!(png_dimensions(&png), Some((3, 2)));
        assert_eq!(png_dimensions(&png[..23]), None);
        assert_eq!(png_dimensions(b"not a png at all, definitely"), None);
    }

    #[test]
    fn png_decode_is_bounded_before_allocating() {
        let png = solid_png(20, 20, [0, 0, 0, 255]);
        let rgba = decode_png_rgba(&png).unwrap();
        assert_eq!(rgba.len(), 20 * 20 * 4);

        let mut oversized_header = png.clone();
        oversized_header[16..20].copy_from_slice(&20_000u32.to_be_bytes());
        assert_eq!(
            decode_png_rgba(&oversized_header),
            Err(ClipboardSkipReason::TooLarge)
        );
        let mut huge = solid_png(4, 4, [0, 0, 0, 255]);
        huge[16..20].copy_from_slice(&5120u32.to_be_bytes());
        huge[20..24].copy_from_slice(&2880u32.to_be_bytes());
        assert_eq!(decode_png_rgba(&huge), Err(ClipboardSkipReason::TooLarge));
    }

    #[test]
    fn oversized_png_bytes_are_rejected_before_decode() {
        let mut bytes = vec![0_u8; MAX_IMAGE_FILE_BYTES + 1];
        bytes[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
        assert_eq!(
            stage_captured_image(1, ClipboardImageKind::Png, &bytes),
            Err(ClipboardSkipReason::TooLarge)
        );
    }

    fn dib(width: i32, height: i32, bit_count: u16, pixels: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&bit_count.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
        out.extend_from_slice(&[0u8; 16]);
        out.extend_from_slice(pixels);
        out
    }

    fn dib_bitfields(masks: [u32; 4], pixels: &[u8]) -> Vec<u8> {
        // Top-down (negative height) so the first stored row is the top row.
        let mut bytes = dib(2, -1, 32, &[]);
        bytes[16..20].copy_from_slice(&3u32.to_le_bytes());
        for mask in masks {
            bytes.extend_from_slice(&mask.to_le_bytes());
        }
        bytes.extend_from_slice(pixels);
        bytes
    }

    #[test]
    fn dib_24bpp_bottom_up_uses_4_byte_row_alignment() {
        // 3 pixels wide -> 9 bytes per row padded to 12; bottom row first.
        let top = [[10u8, 20, 30], [40, 50, 60], [70, 80, 90]];
        let bottom = [[1u8, 2, 3], [4, 5, 6], [7, 8, 9]];
        let mut pixels = Vec::new();
        for row in [bottom, top] {
            for bgr in row {
                pixels.extend_from_slice(&bgr);
            }
            pixels.extend_from_slice(&[0, 0, 0]);
        }
        let bytes = dib(3, 2, 24, &pixels);
        let (width, height, rgba) = decode_dib_rgba(&bytes).unwrap();
        assert_eq!((width, height), (3, 2));
        // Bottom-up DIB: the first stored row is the bottom row, so the top
        // row of the decoded RGBA comes from the second stored row.
        assert_eq!(&rgba[0..4], &[30, 20, 10, 255]);
        assert_eq!(&rgba[12..16], &[3, 2, 1, 255]);
        assert_eq!(&rgba[20..24], &[9, 8, 7, 255]);
    }

    #[test]
    fn dib_top_down_negative_height_and_32bpp_alpha() {
        let mut pixels = Vec::new();
        for pixel in [[1u8, 2, 3, 255], [4, 5, 6, 128]] {
            pixels.extend_from_slice(&pixel);
        }
        let bytes = dib(2, -1, 32, &pixels);
        let (_, _, rgba) = decode_dib_rgba(&bytes).unwrap();
        assert_eq!(&rgba[0..4], &[3, 2, 1, 255]);
        assert_eq!(&rgba[4..8], &[6, 5, 4, 128]);

        // All-zero alpha in BI_RGB 32bpp means opaque.
        let pixels = vec![0u8; 16];
        let bytes = dib(2, 2, 32, &pixels);
        let (_, _, rgba) = decode_dib_rgba(&bytes).unwrap();
        assert!(rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn dib_32bpp_bitfields_accepts_standard_bgra_masks_only() {
        let mut pixels = vec![0u8; 16];
        pixels[0..4].copy_from_slice(&[3, 2, 1, 4]);
        let bytes = dib_bitfields(
            [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000],
            &pixels,
        );
        let (width, height, rgba) = decode_dib_rgba(&bytes).unwrap();
        assert_eq!((width, height), (2, 1));
        assert_eq!(&rgba[0..4], &[1, 2, 3, 4]);

        let unusual = dib_bitfields(
            [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0x0f00_0000],
            &pixels,
        );
        assert_eq!(
            decode_dib_rgba(&unusual),
            Err(ClipboardSkipReason::Unsupported)
        );

        // Truncated pixel data after the masks.
        let truncated = dib_bitfields(
            [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000],
            &pixels[..4],
        );
        assert_eq!(
            decode_dib_rgba(&truncated),
            Err(ClipboardSkipReason::Unsupported)
        );
    }

    #[test]
    fn dib_rejects_unsupported_depth_compression_and_truncation() {
        let pixel = vec![0u8; 16];
        let mut bytes = dib(2, 2, 24, &pixel);
        bytes[16..20].copy_from_slice(&1u32.to_le_bytes()); // RLE8
        assert_eq!(
            decode_dib_rgba(&bytes),
            Err(ClipboardSkipReason::Unsupported)
        );
        let mut bytes = dib(2, 2, 24, &pixel);
        bytes[14..16].copy_from_slice(&16u16.to_le_bytes());
        assert_eq!(
            decode_dib_rgba(&bytes),
            Err(ClipboardSkipReason::Unsupported)
        );
        let mut bytes = dib(2, 2, 24, &pixel);
        bytes[14..16].copy_from_slice(&8u16.to_le_bytes());
        assert_eq!(
            decode_dib_rgba(&bytes),
            Err(ClipboardSkipReason::Unsupported)
        );
        let bytes = dib(2, 2, 24, &pixel);
        assert_eq!(
            decode_dib_rgba(&bytes[..40 + 4]),
            Err(ClipboardSkipReason::Unsupported)
        );
    }

    #[test]
    fn dib_oversized_geometry_is_rejected_before_allocation() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(&9000i32.to_le_bytes());
        bytes.extend_from_slice(&2i32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&32u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 20]);
        assert_eq!(decode_dib_rgba(&bytes), Err(ClipboardSkipReason::TooLarge));
    }
}
