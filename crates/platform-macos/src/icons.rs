//! File icon extraction through AppKit.

use std::{
    io::Cursor,
    path::{Path, PathBuf},
};

const CACHE_SCHEMA_DIRECTORY: &str = "v2";
const TARGET_ICON_SIDE: u32 = 48;
const MAX_EXTRACTED_SIDE: u32 = 512;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconRaster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Returns the icon-cache namespace under `~/Library/Caches/Pipit/icons`.
pub fn icon_cache_dir() -> Option<PathBuf> {
    pipit_platform_api::paths::current().map(|paths| paths.icon_cache_dir(CACHE_SCHEMA_DIRECTORY))
}

fn validate_raster(width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("icon raster dimensions must be non-zero".to_owned());
    }
    if width > MAX_EXTRACTED_SIDE || height > MAX_EXTRACTED_SIDE {
        return Err(format!(
            "icon raster dimensions exceed the {MAX_EXTRACTED_SIDE}px safety limit"
        ));
    }
    let expected = usize::try_from(width)
        .ok()
        .and_then(|width| {
            usize::try_from(height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| "icon raster byte length overflows usize".to_owned())?;
    if rgba.len() != expected {
        return Err(format!(
            "icon RGBA length is {} bytes; expected {expected} bytes for {width}x{height}",
            rgba.len()
        ));
    }
    Ok(())
}

fn resize_square(source_side: u32, source: &[u8], target_side: u32) -> Result<IconRaster, String> {
    let source_image = image::RgbaImage::from_raw(source_side, source_side, source.to_vec())
        .ok_or_else(|| "failed to build icon image buffer for resize".to_owned())?;
    let resized = image::imageops::resize(
        &source_image,
        target_side,
        target_side,
        image::imageops::FilterType::Lanczos3,
    );
    let result = IconRaster {
        width: resized.width(),
        height: resized.height(),
        rgba: resized.into_raw(),
    };
    validate_raster(result.width, result.height, &result.rgba)?;
    Ok(result)
}

fn normalize_raster(raster: IconRaster) -> Result<IconRaster, String> {
    validate_raster(raster.width, raster.height, &raster.rgba)?;
    if raster.width == raster.height {
        if raster.width <= TARGET_ICON_SIDE {
            return Ok(raster);
        }
        return resize_square(raster.width, &raster.rgba, TARGET_ICON_SIDE);
    }

    let side = raster.width.min(raster.height);
    let x_offset = (raster.width - side) / 2;
    let y_offset = (raster.height - side) / 2;
    let source_stride = usize::try_from(raster.width)
        .ok()
        .and_then(|width| width.checked_mul(4))
        .ok_or_else(|| "source icon stride overflows usize".to_owned())?;
    let side_usize = usize::try_from(side).map_err(|_| "icon side overflows usize".to_owned())?;
    let mut centered = Vec::with_capacity(side_usize * side_usize * 4);
    for row in 0..side_usize {
        let source_row = (y_offset as usize + row) * source_stride;
        let start = source_row + x_offset as usize * 4;
        centered.extend_from_slice(&raster.rgba[start..start + side_usize * 4]);
    }
    if side <= TARGET_ICON_SIDE {
        return Ok(IconRaster {
            width: side,
            height: side,
            rgba: centered,
        });
    }
    resize_square(side, &centered, TARGET_ICON_SIDE)
}

/// Decodes a bounded plugin PNG asset and normalizes it to 48x48 RGBA.
pub fn decode_and_normalize_png(bytes: &[u8]) -> Result<IconRaster, String> {
    const MAX_PLUGIN_ICON_BYTES: usize = 128 * 1024;
    if bytes.len() > MAX_PLUGIN_ICON_BYTES {
        return Err(format!(
            "plugin icon PNG exceeds the {MAX_PLUGIN_ICON_BYTES}-byte limit"
        ));
    }
    if !bytes.starts_with(PNG_SIGNATURE) {
        return Err("plugin icon is not a valid PNG".to_owned());
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes));
    reader.set_format(image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_EXTRACTED_SIDE);
    limits.max_image_height = Some(MAX_EXTRACTED_SIDE);
    limits.max_alloc = Some(4 * 1024 * 1024);
    reader.limits(limits);

    let decoded = reader
        .decode()
        .map_err(|error| format!("failed to decode plugin icon PNG: {error}"))?;
    let raster = decoded.to_rgba8();
    normalize_raster(IconRaster {
        width: raster.width(),
        height: raster.height(),
        rgba: raster.into_raw(),
    })
}

pub fn extract_icon_raster(path: &Path) -> Result<IconRaster, String> {
    crate::macos::extract_icon_raster(path)
}

pub fn load_or_extract_icon(path: &Path, _key: u64) -> Result<IconRaster, String> {
    extract_icon_raster(path)
}
