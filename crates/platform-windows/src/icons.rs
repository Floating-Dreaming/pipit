//! Real Windows file icon extraction with a small, bounded PNG cache.

use std::{
    env, fs,
    io::{self, Cursor, Read, Write},
    path::{Component, Path, PathBuf},
    process,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

const CACHE_MAX_FILES: usize = 320;
const CACHE_MAX_BYTES: usize = 64 * 1024;
const TARGET_ICON_SIDE: u32 = 48;
const MAX_EXTRACTED_SIDE: u32 = 512;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const PNG_IEND_CHUNK: &[u8; 12] = b"\x00\x00\x00\x00IEND\xaeB`\x82";
static CACHE_WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconRaster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Returns `%LOCALAPPDATA%\Pipit\icons` when the base directory is usable.
pub fn icon_cache_dir() -> Option<PathBuf> {
    let local_app_data = env::var_os("LOCALAPPDATA")?;
    if local_app_data.is_empty() {
        return None;
    }
    let base = PathBuf::from(local_app_data);
    if !base.is_absolute() {
        return None;
    }
    Some(base.join("Pipit").join("icons"))
}

fn cache_file_name(key: u64) -> String {
    format!("{key:016x}-48.png")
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

/// Decodes one bounded PNG buffer into a fully opaque-or-transparent RGBA icon.
fn decode_png_raster(bytes: &[u8]) -> Result<IconRaster, String> {
    if bytes.len() > CACHE_MAX_BYTES {
        return Err(format!(
            "cached PNG exceeds the {CACHE_MAX_BYTES}-byte limit"
        ));
    }
    if !is_complete_png(bytes) {
        return Err("cached file is not a complete PNG".to_owned());
    }

    let mut reader = image::ImageReader::new(Cursor::new(bytes));
    reader.set_format(image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_EXTRACTED_SIDE);
    limits.max_image_height = Some(MAX_EXTRACTED_SIDE);
    limits.max_alloc = Some(2 * 1024 * 1024);
    reader.limits(limits);

    let image = reader
        .decode()
        .map_err(|error| format!("failed to decode cached icon PNG: {error}"))?;
    let raster = image.to_rgba8();
    let result = IconRaster {
        width: raster.width(),
        height: raster.height(),
        rgba: raster.into_raw(),
    };
    validate_raster(result.width, result.height, &result.rgba)?;
    Ok(result)
}

fn encode_png_raster(raster: &IconRaster) -> Result<Vec<u8>, String> {
    validate_raster(raster.width, raster.height, &raster.rgba)?;
    let image = image::RgbaImage::from_raw(raster.width, raster.height, raster.rgba.clone())
        .ok_or_else(|| "failed to construct RGBA image buffer".to_owned())?;
    let mut output = Cursor::new(Vec::new());
    image
        .write_to(&mut output, image::ImageFormat::Png)
        .map_err(|error| format!("failed to encode icon PNG: {error}"))?;
    let bytes = output.into_inner();
    if bytes.len() > CACHE_MAX_BYTES {
        return Err(format!(
            "encoded PNG exceeds the {CACHE_MAX_BYTES}-byte cache limit"
        ));
    }
    Ok(bytes)
}

/// Normalizes a square icon and caps its memory footprint at 48x48 RGBA
/// using smooth Lanczos3 resampling so scaled icons remain sharp at high DPI.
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

/// Decodes a bounded plugin PNG asset (up to 128 KiB) and normalizes it to 48×48 RGBA.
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

fn is_complete_png(bytes: &[u8]) -> bool {
    bytes.len() <= CACHE_MAX_BYTES
        && bytes.starts_with(PNG_SIGNATURE)
        && bytes.ends_with(PNG_IEND_CHUNK)
}

fn validate_icon_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("icon source path must be absolute".to_owned());
    }
    if path.as_os_str().is_empty() {
        return Err("icon source path is empty".to_owned());
    }
    if path.to_string_lossy().contains('\0') {
        return Err("icon source path contains a NUL character".to_owned());
    }
    if !path.exists() {
        return Err("icon source path does not exist".to_owned());
    }
    Ok(())
}

#[cfg(windows)]
pub fn extract_icon_raster(path: &Path) -> Result<IconRaster, String> {
    validate_icon_path(path)?;
    let image = windows_icons::get_icon_by_path_with_size(path, windows_icons::IconSize::Large)
        .or_else(|_| {
            windows_icons::get_icon_by_path_with_size(path, windows_icons::IconSize::Medium)
        })
        .map_err(|error| format!("failed to extract Windows icon: {error}"))?;
    let raster = IconRaster {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    };
    validate_raster(raster.width, raster.height, &raster.rgba)?;
    normalize_raster(raster)
}

#[cfg(not(windows))]
pub fn extract_icon_raster(_path: &Path) -> Result<IconRaster, String> {
    Err("icon extraction is only available on Windows".to_owned())
}

#[cfg(windows)]
pub fn load_or_extract_icon(path: &Path, key: u64) -> Result<IconRaster, String> {
    let Some(cache_dir) = icon_cache_dir() else {
        return extract_icon_raster(path);
    };

    if let Ok(raster) = read_cached_icon(&cache_dir, key) {
        return Ok(raster);
    }

    let raster = extract_icon_raster(path)?;
    let _ = write_cached_icon(&cache_dir, key, &raster);
    Ok(raster)
}

#[cfg(not(windows))]
pub fn load_or_extract_icon(path: &Path, _key: u64) -> Result<IconRaster, String> {
    extract_icon_raster(path)
}

fn read_cached_icon(cache_dir: &Path, key: u64) -> Result<IconRaster, String> {
    let _dir = open_existing_cache_dir(cache_dir)?;
    let metadata = fs::symlink_metadata(cache_dir.join(cache_file_name(key)))
        .map_err(|_| "cached icon is unavailable".to_owned())?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err("cached icon is not a regular file".to_owned());
    }
    if metadata.len() > CACHE_MAX_BYTES as u64 {
        return Err("cached icon exceeds size limit".to_owned());
    }

    let file = open_cache_file_no_follow(cache_dir, key)?;
    let file_metadata = file
        .metadata()
        .map_err(|error| format!("failed to inspect cached icon: {error}"))?;
    if !file_metadata.is_file() || file_metadata.len() > CACHE_MAX_BYTES as u64 {
        return Err("cached icon metadata is invalid".to_owned());
    }
    let mut bytes = Vec::with_capacity(CACHE_MAX_BYTES);
    file.take((CACHE_MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("failed to read cached icon: {error}"))?;
    decode_png_raster(&bytes)
}

fn write_cached_icon(cache_dir: &Path, key: u64, raster: &IconRaster) -> Result<(), String> {
    let _write_guard = CACHE_WRITE_LOCK
        .lock()
        .map_err(|_| "icon cache write lock is poisoned".to_owned())?;
    let bytes = encode_png_raster(raster)?;
    let _dir = open_or_create_cache_dir(cache_dir)?;
    if cache_file_count(cache_dir)? >= CACHE_MAX_FILES {
        return Err("icon cache file limit reached".to_owned());
    }

    let target = cache_dir.join(cache_file_name(key));
    if let Ok(metadata) = fs::symlink_metadata(&target)
        && (!metadata.file_type().is_file() || metadata.file_type().is_symlink())
    {
        return Err("refusing to replace a non-regular cache entry".to_owned());
    }

    static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let temp_path = cache_dir.join(format!(
        ".{}.{}.{sequence:016x}.tmp",
        process::id(),
        cache_file_name(key)
    ));
    let write_result = (|| -> io::Result<()> {
        let mut temp = open_new_temp_file(&temp_path)?;
        temp.write_all(&bytes)?;
        temp.sync_all()?;
        drop(temp);
        fs::rename(&temp_path, &target)?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    write_result.map_err(|error| format!("failed to replace icon cache entry: {error}"))
}

fn cache_file_count(directory: &Path) -> Result<usize, String> {
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("failed to enumerate icon cache: {error}"))?;
    let mut count = 0usize;
    for entry in entries.take(CACHE_MAX_FILES + 1) {
        let entry = entry.map_err(|error| format!("failed to inspect icon cache: {error}"))?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("failed to inspect icon cache entry: {error}"))?;
        if file_type.is_file() && !file_type.is_symlink() {
            count += 1;
            if count >= CACHE_MAX_FILES {
                return Ok(count);
            }
        }
    }
    Ok(count)
}

fn directory_is_safe(path: &Path, require_exists: bool) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("icon cache path must be absolute".to_owned());
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err("icon cache path contains an unsupported component".to_owned());
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {
            Ok(())
        }
        Ok(_) => Err("icon cache path is not a real directory".to_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound && !require_exists => Ok(()),
        Err(_) => Err("icon cache directory is unavailable".to_owned()),
    }
}

fn open_existing_cache_dir(path: &Path) -> Result<fs::File, String> {
    directory_is_safe(path, true)?;
    open_directory_handle(path)
}

fn open_or_create_cache_dir(path: &Path) -> Result<fs::File, String> {
    directory_is_safe(path, false)?;
    if !path.exists() {
        let parent = path
            .parent()
            .ok_or_else(|| "icon cache path has no parent".to_owned())?;
        if !parent.exists() {
            directory_is_safe(parent, false)?;
            fs::create_dir(parent)
                .map_err(|error| format!("failed to create icon cache parent: {error}"))?;
        }
        directory_is_safe(parent, true)?;
        fs::create_dir(path).map_err(|error| format!("failed to create icon cache: {error}"))?;
    }
    directory_is_safe(path, true)?;
    open_directory_handle(path)
}

#[cfg(windows)]
fn open_directory_handle(path: &Path) -> Result<fs::File, String> {
    use std::os::windows::{ffi::OsStrExt, fs::MetadataExt, fs::OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    if path.as_os_str().encode_wide().any(|unit| unit == 0) {
        return Err("icon cache path contains a NUL character".to_owned());
    }

    let handle = fs::OpenOptions::new()
        .read(true)
        // Without FILE_SHARE_DELETE, this handle pins the directory name while
        // it is in use, preventing a rename-and-swap around the open.
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|error| format!("failed to open icon cache directory: {error}"))?;
    let metadata = handle
        .metadata()
        .map_err(|error| format!("failed to inspect icon cache directory: {error}"))?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("icon cache path is a reparse point or not a directory".to_owned());
    }
    Ok(handle)
}

#[cfg(not(windows))]
fn open_directory_handle(path: &Path) -> Result<fs::File, String> {
    fs::File::open(path).map_err(|error| format!("failed to open icon cache directory: {error}"))
}

#[cfg(windows)]
fn open_cache_file_no_follow(directory: &Path, key: u64) -> Result<fs::File, String> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        FILE_SHARE_WRITE,
    };

    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(directory.join(cache_file_name(key)))
        .map_err(|error| format!("failed to open cached icon: {error}"))?;
    let metadata = handle
        .metadata()
        .map_err(|error| format!("failed to inspect cached icon: {error}"))?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("cached icon is a reparse point or not a regular file".to_owned());
    }
    Ok(handle)
}

#[cfg(not(windows))]
fn open_cache_file_no_follow(directory: &Path, key: u64) -> Result<fs::File, String> {
    fs::File::open(directory.join(cache_file_name(key)))
        .map_err(|error| format!("failed to open cached icon: {error}"))
}

#[cfg(windows)]
fn open_new_temp_file(path: &Path) -> io::Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

#[cfg(not(windows))]
fn open_new_temp_file(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_names_are_fixed_width_lowercase_png_names() {
        assert_eq!(cache_file_name(0), "0000000000000000-48.png");
        assert_eq!(cache_file_name(0xabcd), "000000000000abcd-48.png");
        assert_eq!(cache_file_name(u64::MAX), "ffffffffffffffff-48.png");
    }

    #[test]
    fn raster_validation_rejects_zero_overflow_and_wrong_lengths() {
        assert!(validate_raster(0, 1, &[]).is_err());
        assert!(validate_raster(1, 0, &[]).is_err());
        assert!(validate_raster(u32::MAX, u32::MAX, &[]).is_err());
        assert!(validate_raster(2, 2, &[0; 15]).is_err());
        assert!(validate_raster(2, 2, &[0; 16]).is_ok());
    }

    #[test]
    fn png_round_trip_preserves_dimensions_and_rgba() {
        let raster = IconRaster {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 255, 0, 128],
        };
        let png = encode_png_raster(&raster).expect("encode small PNG");
        assert!(png.starts_with(PNG_SIGNATURE));
        assert!(png.ends_with(PNG_IEND_CHUNK));
        assert_eq!(decode_png_raster(&png).expect("decode PNG"), raster);
    }

    #[test]
    fn png_validation_rejects_bad_signatures_trailing_data_and_size_limits() {
        let raster = IconRaster {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 4],
        };
        let png = encode_png_raster(&raster).expect("encode one-pixel PNG");

        let mut bad_signature = png.clone();
        bad_signature[0] = 0;
        assert!(decode_png_raster(&bad_signature).is_err());

        let mut trailing = png.clone();
        trailing.extend_from_slice(b"trailing");
        assert!(decode_png_raster(&trailing).is_err());

        assert!(decode_png_raster(&vec![0; CACHE_MAX_BYTES + 1]).is_err());
    }

    #[test]
    fn large_square_icons_are_reduced_to_48_pixels() {
        let source = IconRaster {
            width: 96,
            height: 96,
            rgba: vec![0x5a; 96 * 96 * 4],
        };
        let normalized = normalize_raster(source).expect("normalize square icon");
        assert_eq!(normalized.width, 48);
        assert_eq!(normalized.height, 48);
        assert_eq!(normalized.rgba.len(), 48 * 48 * 4);
        assert!(normalized.rgba.iter().all(|byte| *byte == 0x5a));
    }

    #[test]
    fn non_square_icons_are_center_cropped_and_small_icons_are_kept() {
        let source = IconRaster {
            width: 4,
            height: 2,
            rgba: (0..32).collect(),
        };
        let normalized = normalize_raster(source).expect("normalize non-square icon");
        assert_eq!((normalized.width, normalized.height), (2, 2));
        let expected = (0..32)
            .filter(|byte| {
                let pixel = byte / 4;
                let row = pixel / 4;
                let column = pixel % 4;
                (1..3).contains(&column) && row < 2
            })
            .collect::<Vec<u8>>();
        assert_eq!(normalized.rgba, expected);

        let tiny = IconRaster {
            width: 16,
            height: 16,
            rgba: vec![7; 16 * 16 * 4],
        };
        assert_eq!(
            normalize_raster(tiny.clone()).expect("keep tiny icon"),
            tiny
        );
    }

    #[test]
    fn path_validation_rejects_relative_empty_missing_and_nul_paths() {
        assert!(validate_icon_path(Path::new("relative.exe")).is_err());
        assert!(validate_icon_path(Path::new("")).is_err());
        assert!(validate_icon_path(Path::new(r"Z:\pipit-no-such-file.exe")).is_err());
        assert!(validate_icon_path(Path::new("C:\\bad\0path.exe")).is_err());
    }

    #[test]
    fn decodes_and_normalizes_plugin_png_bytes() {
        let source = IconRaster {
            width: 64,
            height: 64,
            rgba: vec![0x33; 64 * 64 * 4],
        };
        let encoded = encode_png_raster(&source).expect("encode test png");
        let normalized = decode_and_normalize_png(&encoded).expect("decode and normalize");
        assert_eq!((normalized.width, normalized.height), (48, 48));
        assert!(decode_and_normalize_png(b"not-a-png").is_err());
    }
}
