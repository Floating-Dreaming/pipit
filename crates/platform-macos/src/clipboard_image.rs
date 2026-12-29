//! macOS clipboard image capture helpers: PNG header parsing, FFI image-kind
//! decoding, PNG decode/load, and staging through the shared
//! `pipit_platform_api::clipboard_image` pipeline.
//!
//! The PNG header parser and the Swift `ImageSink` kind mapping compile on
//! every target so their rules can be unit tested directly. The `image`-backed
//! PNG codec and staging path are macOS-only; bounds, fingerprint, thumbnail,
//! and temp-file staging come from `pipit_platform_api::clipboard_image`.

/// FFI image kind: the Swift sink converted the pasteboard image to PNG.
pub const IMAGE_SINK_PNG: i32 = 0;
/// FFI image kind: raw clipboard bytes exceeded the capture byte bound.
pub const IMAGE_SINK_TOO_LARGE: i32 = 1;
/// FFI image kind: the image could not be read or converted.
pub const IMAGE_SINK_UNSUPPORTED: i32 = 2;

/// Image kind reported by the Swift `ImageSink` callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapturedImageKind {
    Png,
    TooLarge,
    Unsupported,
}

/// Maps the FFI `kind` flag to a capture outcome. Unknown values are treated
/// as unsupported so a mismatched Swift side cannot cause a panic.
pub fn decode_image_kind(kind: i32) -> CapturedImageKind {
    match kind {
        IMAGE_SINK_PNG => CapturedImageKind::Png,
        IMAGE_SINK_TOO_LARGE => CapturedImageKind::TooLarge,
        _ => CapturedImageKind::Unsupported,
    }
}

/// Pure mapping from a Swift `ImageSink` callback to the next worker step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageKindAction {
    /// PNG bytes are present and must be bounded and staged.
    StagePng,
    /// Report `TooLarge` without copying or decoding bytes.
    SkipTooLarge,
    /// Report `Unsupported` without copying or decoding bytes.
    SkipUnsupported,
}

/// Maps the FFI `kind` flag to the worker action. Unknown values are treated
/// as `SkipUnsupported` so a mismatched Swift side cannot cause a panic.
pub fn image_kind_action(kind: i32) -> ImageKindAction {
    match decode_image_kind(kind) {
        CapturedImageKind::Png => ImageKindAction::StagePng,
        CapturedImageKind::TooLarge => ImageKindAction::SkipTooLarge,
        CapturedImageKind::Unsupported => ImageKindAction::SkipUnsupported,
    }
}

/// Maximum raw image bytes accepted from the Swift `ImageSink` callback
/// (48 MiB), matching `pipit_platform_api::clipboard_image::MAX_IMAGE_DECODE_BYTES`.
pub const MAX_SWIFT_IMAGE_BYTES: usize = 48 * 1024 * 1024;
/// Maximum encoded PNG size accepted for staging (8 MiB), matching
/// `pipit_platform_api::clipboard_image::MAX_IMAGE_FILE_BYTES`.
pub const MAX_ENCODED_PNG_BYTES: usize = 8 * 1024 * 1024;
/// Maximum accepted image width or height, matching `MAX_IMAGE_SIDE`.
pub const MAX_IMAGE_EDGE: u32 = 8192;
/// Maximum accepted pixel count, matching `MAX_IMAGE_PIXELS`.
pub const MAX_IMAGE_PIXEL_COUNT: u64 = 12_000_000;

/// Pure mirror of the shared dimension bounds (`MAX_IMAGE_SIDE`,
/// `MAX_IMAGE_PIXELS`, `MAX_IMAGE_DECODE_BYTES`). The macOS codec calls this
/// and its macOS tests assert it matches the shared pipeline.
pub fn check_dimensions(width: u32, height: u32) -> Result<(), CapturedImageKind> {
    if width == 0 || height == 0 {
        return Err(CapturedImageKind::Unsupported);
    }
    if width > MAX_IMAGE_EDGE || height > MAX_IMAGE_EDGE {
        return Err(CapturedImageKind::TooLarge);
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_IMAGE_PIXEL_COUNT {
        return Err(CapturedImageKind::TooLarge);
    }
    if pixels.saturating_mul(4) > MAX_SWIFT_IMAGE_BYTES as u64 {
        return Err(CapturedImageKind::TooLarge);
    }
    Ok(())
}

/// Validates encoded PNG bytes before any codec or disk work: encoded size
/// bound, IHDR dimensions, and dimension limits.
pub fn check_png_capture(bytes: &[u8]) -> Result<(u32, u32), CapturedImageKind> {
    if bytes.len() > MAX_ENCODED_PNG_BYTES {
        return Err(CapturedImageKind::TooLarge);
    }
    let (width, height) = png_dimensions(bytes).ok_or(CapturedImageKind::Unsupported)?;
    check_dimensions(width, height)?;
    Ok((width, height))
}

/// Reads the PNG IHDR width and height without decoding pixels. Returns
/// `None` for non-PNG, truncated, or zero-sized input.
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

#[cfg(target_os = "macos")]
mod codec {
    use super::{CapturedImageKind, check_png_capture, png_dimensions};
    use std::{fs, io::Cursor, path::Path};

    use image::ImageFormat;
    use pipit_platform_api::clipboard_image as pipeline;
    use pipit_protocol::view::{ClipboardImageInfo, ClipboardSkipReason};

    pub use pipit_platform_api::clipboard_image::{
        MAX_IMAGE_DECODE_BYTES, MAX_IMAGE_ENTRIES, MAX_IMAGE_FILE_BYTES, MAX_IMAGE_PIXELS,
        MAX_IMAGE_SIDE, MAX_IMAGE_TOTAL_BYTES, THUMBNAIL_MAX_EDGE,
    };

    fn skip_reason(kind: CapturedImageKind) -> ClipboardSkipReason {
        match kind {
            CapturedImageKind::TooLarge => ClipboardSkipReason::TooLarge,
            CapturedImageKind::Png | CapturedImageKind::Unsupported => {
                ClipboardSkipReason::Unsupported
            }
        }
    }

    /// Decodes clipboard PNG bytes and stages them as `<sequence>.png`.
    ///
    /// `bytes` are the PNG produced by the Swift sink: a raw pasteboard PNG or
    /// a pasteboard TIFF that ImageIO converted to PNG off the main thread.
    pub fn stage_captured_image(
        sequence: u64,
        bytes: &[u8],
    ) -> Result<ClipboardImageInfo, ClipboardSkipReason> {
        let (width, height) = check_png_capture(bytes).map_err(skip_reason)?;
        let rgba = decode_png_rgba(bytes)?;
        pipeline::stage_image(sequence, bytes, width, height, &rgba)
    }

    /// Decodes a staged PNG file back to RGBA for paste-back. Runs off the UI
    /// thread; enforces the same bounds as capture before allocating.
    pub fn load_png_rgba(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
        let metadata = fs::metadata(path).map_err(|error| format!("无法读取图片文件：{error}"))?;
        if metadata.len() > MAX_IMAGE_FILE_BYTES as u64 {
            return Err("图片文件超过大小上限".to_owned());
        }
        let bytes = fs::read(path).map_err(|error| format!("无法读取图片文件：{error}"))?;
        let (width, height) =
            png_dimensions(&bytes).ok_or_else(|| "图片文件格式无效".to_owned())?;
        pipeline::check_dimensions(width, height).map_err(|_| "图片尺寸超过上限".to_owned())?;
        let rgba = decode_png_rgba(&bytes).map_err(|_| "图片解码失败".to_owned())?;
        Ok((width, height, rgba))
    }

    /// Decodes PNG bytes to RGBA after checking IHDR dimensions and bounding
    /// the decoder allocation through `image::Limits`.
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

    #[cfg(test)]
    fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, ClipboardSkipReason> {
        use image::{ExtendedColorType, ImageEncoder};

        let mut output = Vec::new();
        image::codecs::png::PngEncoder::new(&mut output)
            .write_image(rgba, width, height, ExtendedColorType::Rgba8)
            .map_err(|_| ClipboardSkipReason::Unsupported)?;
        Ok(output)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn solid_png(width: u32, height: u32, pixel: [u8; 4]) -> Vec<u8> {
            let rgba = pixel.repeat((width * height) as usize);
            encode_png(&rgba, width, height).expect("encode png")
        }

        #[test]
        fn pure_bounds_match_the_shared_pipeline() {
            use super::super::{
                MAX_ENCODED_PNG_BYTES, MAX_IMAGE_EDGE, MAX_IMAGE_PIXEL_COUNT,
                MAX_SWIFT_IMAGE_BYTES, check_dimensions as check_pure_dimensions,
            };

            assert_eq!(MAX_SWIFT_IMAGE_BYTES, MAX_IMAGE_DECODE_BYTES);
            assert_eq!(MAX_ENCODED_PNG_BYTES, MAX_IMAGE_FILE_BYTES);
            assert_eq!(MAX_IMAGE_EDGE, MAX_IMAGE_SIDE);
            assert_eq!(MAX_IMAGE_PIXEL_COUNT, MAX_IMAGE_PIXELS);
            for (width, height) in [
                (0, 10),
                (10, 0),
                (1, 1),
                (3840, 2160),
                (8192, 1),
                (8193, 10),
                (5120, 2880),
                (4001, 3000),
                (10000, 10000),
            ] {
                assert_eq!(
                    check_pure_dimensions(width, height).map_err(skip_reason),
                    pipeline::check_dimensions(width, height),
                    "{width}x{height}"
                );
            }
        }

        #[test]
        fn png_decode_is_bounded_before_allocating() {
            let png = solid_png(20, 20, [0, 0, 0, 255]);
            assert_eq!(decode_png_rgba(&png).unwrap().len(), 20 * 20 * 4);

            let mut oversized_header = png.clone();
            oversized_header[16..20].copy_from_slice(&20_000u32.to_be_bytes());
            assert_eq!(
                decode_png_rgba(&oversized_header),
                Err(ClipboardSkipReason::TooLarge)
            );

            let mut over_pixel_budget = solid_png(4, 4, [0, 0, 0, 255]);
            over_pixel_budget[16..20].copy_from_slice(&5120u32.to_be_bytes());
            over_pixel_budget[20..24].copy_from_slice(&2880u32.to_be_bytes());
            assert_eq!(
                decode_png_rgba(&over_pixel_budget),
                Err(ClipboardSkipReason::TooLarge)
            );
        }

        #[test]
        fn stage_captured_image_enforces_file_pixel_and_side_limits() {
            let mut oversized_file = vec![0_u8; MAX_IMAGE_FILE_BYTES + 1];
            oversized_file[..8].copy_from_slice(b"\x89PNG\r\n\x1a\n");
            assert_eq!(
                stage_captured_image(1, &oversized_file),
                Err(ClipboardSkipReason::TooLarge)
            );

            let mut over_side = solid_png(4, 4, [0, 0, 0, 255]);
            over_side[16..20].copy_from_slice(&9000u32.to_be_bytes());
            assert_eq!(
                stage_captured_image(1, &over_side),
                Err(ClipboardSkipReason::TooLarge)
            );

            // 4001 x 3000 = 12_003_000 px exceeds MAX_IMAGE_PIXELS = 12_000_000.
            let mut over_pixels = solid_png(4, 4, [0, 0, 0, 255]);
            over_pixels[16..20].copy_from_slice(&4001u32.to_be_bytes());
            over_pixels[20..24].copy_from_slice(&3000u32.to_be_bytes());
            assert_eq!(
                stage_captured_image(1, &over_pixels),
                Err(ClipboardSkipReason::TooLarge)
            );

            assert_eq!(
                stage_captured_image(1, b"not a png"),
                Err(ClipboardSkipReason::Unsupported)
            );
            assert_eq!(
                stage_captured_image(1, &solid_png(4, 4, [0, 0, 255, 255])[..23]),
                Err(ClipboardSkipReason::Unsupported)
            );
        }

        #[test]
        fn load_png_rgba_roundtrips_a_staged_file_and_rejects_bad_files() {
            let dir = std::env::temp_dir().join(format!(
                "pipit-macos-clipboard-image-test-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let path = dir.join("7.png");
            let png = solid_png(2, 2, [10, 20, 30, 255]);
            fs::write(&path, &png).unwrap();
            let (width, height, rgba) = load_png_rgba(&path).unwrap();
            assert_eq!((width, height), (2, 2));
            assert_eq!(rgba.len(), 16);
            assert_eq!(&rgba[0..4], &[10, 20, 30, 255]);

            assert!(load_png_rgba(&dir.join("missing.png")).is_err());

            fs::write(&path, b"not a png").unwrap();
            assert!(load_png_rgba(&path).is_err());

            let mut over_pixels = png.clone();
            over_pixels[16..20].copy_from_slice(&5120u32.to_be_bytes());
            over_pixels[20..24].copy_from_slice(&2880u32.to_be_bytes());
            fs::write(&path, &over_pixels).unwrap();
            assert!(load_png_rgba(&path).is_err());

            let _ = fs::remove_dir_all(&dir);
        }
    }
}

#[cfg(target_os = "macos")]
pub use codec::{
    MAX_IMAGE_DECODE_BYTES, MAX_IMAGE_ENTRIES, MAX_IMAGE_FILE_BYTES, MAX_IMAGE_PIXELS,
    MAX_IMAGE_SIDE, MAX_IMAGE_TOTAL_BYTES, THUMBNAIL_MAX_EDGE, decode_png_rgba, load_png_rgba,
    stage_captured_image,
};

#[cfg(test)]
mod tests {
    use super::*;

    // A complete, valid 1x1 RGBA PNG (signature, IHDR, IDAT, IEND).
    const MINIMAL_PNG: [u8; 70] = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 16, 80, 48, 248, 15,
        0, 2, 4, 1, 96, 141, 188, 187, 113, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    // PNG signature plus an IHDR chunk carrying only the dimensions.
    fn png_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes
    }

    #[test]
    fn png_dimensions_reads_ihdr_and_rejects_truncated_or_zero_input() {
        assert_eq!(png_dimensions(&MINIMAL_PNG), Some((1, 1)));
        let png = png_header(3, 2);
        assert_eq!(png_dimensions(&png), Some((3, 2)));
        assert_eq!(png_dimensions(&png[..23]), None);
        assert_eq!(png_dimensions(b"not a png at all, definitely"), None);
        assert_eq!(png_dimensions(&png_header(0, 2)), None);
        assert_eq!(png_dimensions(&png_header(3, 0)), None);
    }

    #[test]
    fn check_png_capture_enforces_encoded_size_and_dimension_bounds() {
        assert_eq!(check_png_capture(&MINIMAL_PNG), Ok((1, 1)));
        assert_eq!(
            check_png_capture(b"not a png"),
            Err(CapturedImageKind::Unsupported)
        );
        assert_eq!(
            check_png_capture(&MINIMAL_PNG[..23]),
            Err(CapturedImageKind::Unsupported)
        );

        let mut at_limit = vec![0_u8; MAX_ENCODED_PNG_BYTES];
        at_limit[..MINIMAL_PNG.len()].copy_from_slice(&MINIMAL_PNG);
        assert_eq!(
            check_png_capture(&at_limit),
            Ok((1, 1)),
            "encoded bytes exactly at the 8 MiB bound are accepted before decode"
        );
        let mut oversized = at_limit;
        oversized.push(0);
        assert_eq!(
            check_png_capture(&oversized),
            Err(CapturedImageKind::TooLarge),
            "encoded PNG bytes above 8 MiB are rejected before decode"
        );

        assert_eq!(
            check_png_capture(&png_header(10_000, 10_000)),
            Err(CapturedImageKind::TooLarge)
        );
        assert_eq!(check_dimensions(0, 10), Err(CapturedImageKind::Unsupported));
        assert_eq!(check_dimensions(10, 0), Err(CapturedImageKind::Unsupported));
        assert_eq!(check_dimensions(8193, 10), Err(CapturedImageKind::TooLarge));
        // 4001 x 3000 = 12_003_000 px exceeds MAX_IMAGE_PIXELS.
        assert_eq!(
            check_dimensions(4001, 3000),
            Err(CapturedImageKind::TooLarge)
        );
        assert!(check_dimensions(3840, 2160).is_ok());
    }

    #[test]
    fn bounds_constants_match_the_shared_pipeline_values() {
        assert_eq!(IMAGE_SINK_PNG, 0);
        assert_eq!(IMAGE_SINK_TOO_LARGE, 1);
        assert_eq!(IMAGE_SINK_UNSUPPORTED, 2);
        assert_eq!(MAX_SWIFT_IMAGE_BYTES, 48 * 1024 * 1024);
        assert_eq!(MAX_ENCODED_PNG_BYTES, 8 * 1024 * 1024);
        assert_eq!(MAX_IMAGE_EDGE, 8192);
        assert_eq!(MAX_IMAGE_PIXEL_COUNT, 12_000_000);
    }

    #[test]
    fn decode_image_kind_maps_ffi_flags_and_treats_unknown_as_unsupported() {
        assert_eq!(decode_image_kind(IMAGE_SINK_PNG), CapturedImageKind::Png);
        assert_eq!(
            decode_image_kind(IMAGE_SINK_TOO_LARGE),
            CapturedImageKind::TooLarge
        );
        assert_eq!(
            decode_image_kind(IMAGE_SINK_UNSUPPORTED),
            CapturedImageKind::Unsupported
        );
        assert_eq!(decode_image_kind(3), CapturedImageKind::Unsupported);
        assert_eq!(decode_image_kind(-1), CapturedImageKind::Unsupported);
    }

    #[test]
    fn image_kind_action_maps_swift_kinds_to_worker_steps() {
        assert_eq!(image_kind_action(0), ImageKindAction::StagePng);
        assert_eq!(image_kind_action(1), ImageKindAction::SkipTooLarge);
        assert_eq!(image_kind_action(2), ImageKindAction::SkipUnsupported);
        assert_eq!(image_kind_action(3), ImageKindAction::SkipUnsupported);
        assert_eq!(image_kind_action(-1), ImageKindAction::SkipUnsupported);
    }
}
