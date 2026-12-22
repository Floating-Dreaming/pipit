//! File icon extraction via Windows Shell or macOS NSWorkspace.

use std::{
    env,
    io::Cursor,
    path::{Path, PathBuf},
};
#[cfg(any(windows, test))]
use std::{
    fs,
    io::{self, Read, Write},
    path::Component,
    process,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

#[cfg(any(windows, test))]
const CACHE_MAX_FILES: usize = 320;
#[cfg(any(windows, test))]
const CACHE_MAX_BYTES: usize = 64 * 1024;
#[cfg(any(windows, test))]
const CACHE_DIRECTORY_ENTRY_SCAN_LIMIT: usize = CACHE_MAX_FILES * 4;
const CACHE_SCHEMA_DIRECTORY: &str = "v2";
const TARGET_ICON_SIDE: u32 = 48;
const MAX_EXTRACTED_SIDE: u32 = 512;
const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
#[cfg(any(windows, test))]
const PNG_IEND_CHUNK: &[u8; 12] = b"\x00\x00\x00\x00IEND\xaeB`\x82";
#[cfg(any(windows, test))]
static CACHE_WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconRaster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Returns the current icon-cache namespace under `%LOCALAPPDATA%\Pipit\icons`.
///
/// Keeping each raster/schema generation in its own directory means legacy
/// files cannot consume the current generation's entry budget.
pub fn icon_cache_dir() -> Option<PathBuf> {
    let local_app_data = env::var_os("LOCALAPPDATA")?;
    if local_app_data.is_empty() {
        return None;
    }
    let base = PathBuf::from(local_app_data);
    if !base.is_absolute() {
        return None;
    }
    Some(
        base.join("Pipit")
            .join("icons")
            .join(CACHE_SCHEMA_DIRECTORY),
    )
}

#[cfg(any(windows, test))]
fn cache_file_name(key: u64) -> String {
    format!("{key:016x}-48.png")
}

#[cfg(any(windows, test))]
fn cache_key_from_file_name(name: &str) -> Option<u64> {
    let (key, suffix) = name.split_once('-')?;
    if key.len() != 16
        || suffix != "48.png"
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    u64::from_str_radix(key, 16).ok()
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
#[cfg(any(windows, test))]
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

#[cfg(any(windows, test))]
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

#[cfg(any(windows, test))]
fn is_complete_png(bytes: &[u8]) -> bool {
    bytes.len() <= CACHE_MAX_BYTES
        && bytes.starts_with(PNG_SIGNATURE)
        && bytes.ends_with(PNG_IEND_CHUNK)
}

#[cfg(any(windows, test))]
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

#[cfg(target_os = "macos")]
pub use crate::macos::extract_icon_raster;
#[cfg(not(any(windows, target_os = "macos")))]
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
    if let Ok(raster) = migrate_legacy_cached_icon(&cache_dir, key) {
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

#[cfg(any(windows, test))]
fn read_cached_icon(cache_dir: &Path, key: u64) -> Result<IconRaster, String> {
    read_named_cached_icon(cache_dir, &cache_file_name(key))
}

#[cfg(any(windows, test))]
fn read_named_cached_icon(cache_dir: &Path, file_name: &str) -> Result<IconRaster, String> {
    let _dir = open_existing_cache_dir(cache_dir)?;
    let metadata = fs::symlink_metadata(cache_dir.join(file_name))
        .map_err(|_| "cached icon is unavailable".to_owned())?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err("cached icon is not a regular file".to_owned());
    }
    if metadata.len() > CACHE_MAX_BYTES as u64 {
        return Err("cached icon exceeds size limit".to_owned());
    }

    let file = open_cache_file_no_follow(cache_dir, file_name)?;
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

#[cfg(any(windows, test))]
fn migrate_legacy_cached_icon(cache_dir: &Path, key: u64) -> Result<IconRaster, String> {
    let legacy_dir = cache_dir
        .parent()
        .ok_or_else(|| "current icon cache has no legacy parent directory".to_owned())?;
    let candidates = [
        format!("{key:016x}.png"),
        format!("{key:016x}-64.png"),
        cache_file_name(key),
    ];
    for candidate in candidates {
        let Ok(legacy) = read_named_cached_icon(legacy_dir, &candidate) else {
            continue;
        };
        let raster = normalize_raster(legacy)?;
        let _ = write_cached_icon(cache_dir, key, &raster);
        return Ok(raster);
    }
    Err("no legacy cached icon is available".to_owned())
}

#[cfg(any(windows, test))]
fn write_cached_icon(cache_dir: &Path, key: u64, raster: &IconRaster) -> Result<(), String> {
    let _write_guard = CACHE_WRITE_LOCK
        .lock()
        .map_err(|_| "icon cache write lock is poisoned".to_owned())?;
    let bytes = encode_png_raster(raster)?;
    let _dir = open_or_create_cache_dir(cache_dir)?;

    let target = cache_dir.join(cache_file_name(key));
    match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.file_type().is_file() && !metadata.file_type().is_symlink() => {}
        Ok(_) => return Err("refusing to replace a non-regular cache entry".to_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if cache_file_count(cache_dir)? >= CACHE_MAX_FILES {
                evict_oldest_cache_entry(cache_dir)?;
            }
        }
        Err(_) => return Err("failed to inspect icon cache entry".to_owned()),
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

#[cfg(any(windows, test))]
fn cache_file_count(directory: &Path) -> Result<usize, String> {
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("failed to enumerate icon cache: {error}"))?;
    let mut count = 0usize;
    for entry in entries.take(CACHE_DIRECTORY_ENTRY_SCAN_LIMIT) {
        let entry = entry.map_err(|error| format!("failed to inspect icon cache: {error}"))?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("failed to inspect icon cache entry: {error}"))?;
        if file_type.is_file()
            && !file_type.is_symlink()
            && cache_key_from_file_name(&entry.file_name().to_string_lossy()).is_some()
        {
            count += 1;
            if count >= CACHE_MAX_FILES {
                return Ok(count);
            }
        }
    }
    Ok(count)
}

#[cfg(any(windows, test))]
fn evict_oldest_cache_entry(directory: &Path) -> Result<(), String> {
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("failed to enumerate icon cache for eviction: {error}"))?;
    let mut oldest: Option<(std::time::SystemTime, u64, PathBuf)> = None;
    for entry in entries.take(CACHE_DIRECTORY_ENTRY_SCAN_LIMIT) {
        let entry =
            entry.map_err(|error| format!("failed to inspect icon cache for eviction: {error}"))?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("failed to inspect icon cache entry for eviction: {error}"))?;
        let Some(key) = cache_key_from_file_name(&entry.file_name().to_string_lossy()) else {
            continue;
        };
        if !file_type.is_file() || file_type.is_symlink() {
            continue;
        }
        let metadata = entry.metadata().map_err(|error| {
            format!("failed to inspect icon cache entry metadata for eviction: {error}")
        })?;
        let modified = metadata.modified().unwrap_or(std::time::UNIX_EPOCH);
        let candidate = (modified, key, entry.path());
        if oldest
            .as_ref()
            .is_none_or(|current| (candidate.0, candidate.1) < (current.0, current.1))
        {
            oldest = Some(candidate);
        }
    }

    let Some((_, _, path)) = oldest else {
        return Err("icon cache is full but has no removable entries".to_owned());
    };
    fs::remove_file(path).map_err(|error| format!("failed to evict icon cache entry: {error}"))
}

#[cfg(any(windows, test))]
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

#[cfg(any(windows, test))]
fn open_existing_cache_dir(path: &Path) -> Result<fs::File, String> {
    directory_is_safe(path, true)?;
    open_directory_handle(path)
}

#[cfg(any(windows, test))]
fn open_or_create_cache_dir(path: &Path) -> Result<fs::File, String> {
    ensure_cache_directory(path)?;
    directory_is_safe(path, true)?;
    open_directory_handle(path)
}

#[cfg(any(windows, test))]
fn ensure_cache_directory(path: &Path) -> Result<(), String> {
    let mut missing = Vec::new();
    let mut cursor = path;
    loop {
        match fs::symlink_metadata(cursor) {
            Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {
                break;
            }
            Ok(_) => return Err("icon cache ancestor is not a real directory".to_owned()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                directory_is_safe(cursor, false)?;
                missing.push(cursor.to_path_buf());
                cursor = cursor
                    .parent()
                    .ok_or_else(|| "icon cache path has no existing ancestor".to_owned())?;
            }
            Err(_) => return Err("icon cache ancestor is unavailable".to_owned()),
        }
    }

    for directory in missing.iter().rev() {
        match fs::create_dir(directory) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                directory_is_safe(directory, true)?;
            }
            Err(error) => {
                return Err(format!("failed to create icon cache directory: {error}"));
            }
        }
    }
    Ok(())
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

#[cfg(all(not(windows), test))]
fn open_directory_handle(path: &Path) -> Result<fs::File, String> {
    fs::File::open(path).map_err(|error| format!("failed to open icon cache directory: {error}"))
}

#[cfg(windows)]
fn open_cache_file_no_follow(directory: &Path, file_name: &str) -> Result<fs::File, String> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        FILE_SHARE_WRITE,
    };

    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(directory.join(file_name))
        .map_err(|error| format!("failed to open cached icon: {error}"))?;
    let metadata = handle
        .metadata()
        .map_err(|error| format!("failed to inspect cached icon: {error}"))?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("cached icon is a reparse point or not a regular file".to_owned());
    }
    Ok(handle)
}

#[cfg(all(not(windows), test))]
fn open_cache_file_no_follow(directory: &Path, file_name: &str) -> Result<fs::File, String> {
    fs::File::open(directory.join(file_name))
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

#[cfg(all(not(windows), test))]
fn open_new_temp_file(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(name: &str) -> Self {
            static SEQUENCE: AtomicU64 = AtomicU64::new(0);
            let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!(
                "pipit-icon-cache-{name}-{}-{sequence}",
                process::id()
            ));
            fs::create_dir_all(&path).expect("create test cache directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn cache_names_are_fixed_width_lowercase_png_names() {
        assert_eq!(cache_file_name(0), "0000000000000000-48.png");
        assert_eq!(cache_file_name(0xabcd), "000000000000abcd-48.png");
        assert_eq!(cache_file_name(u64::MAX), "ffffffffffffffff-48.png");
        assert_eq!(
            cache_key_from_file_name(&cache_file_name(0xabcd)),
            Some(0xabcd)
        );
        assert_eq!(cache_key_from_file_name("000000000000abcd.png"), None);
        assert_eq!(cache_key_from_file_name("000000000000abcd-64.png"), None);
    }

    #[test]
    fn legacy_root_files_do_not_consume_the_current_cache_budget() {
        let root = TestDirectory::new("legacy-root");
        for index in 0..CACHE_MAX_FILES {
            let name = if index % 2 == 0 {
                format!("{index:016x}.png")
            } else {
                format!("{index:016x}-64.png")
            };
            fs::write(root.path().join(name), b"legacy").expect("write legacy cache entry");
        }
        let current = root.path().join(CACHE_SCHEMA_DIRECTORY);
        let raster = IconRaster {
            width: 1,
            height: 1,
            rgba: vec![10, 20, 30, 255],
        };

        write_cached_icon(&current, 777, &raster).expect("write current-schema cache entry");

        assert!(current.join(cache_file_name(777)).is_file());
        assert_eq!(cache_file_count(&current).expect("count current cache"), 1);
    }

    #[test]
    fn legacy_cached_icons_are_normalized_and_migrated_to_the_current_schema() {
        let root = TestDirectory::new("legacy-migration");
        let key = 0x1234;
        let legacy = IconRaster {
            width: 64,
            height: 64,
            rgba: vec![0x44; 64 * 64 * 4],
        };
        let legacy_png = encode_png_raster(&legacy).expect("encode legacy icon");
        fs::write(root.path().join(format!("{key:016x}.png")), legacy_png)
            .expect("write legacy icon");
        let current = root.path().join(CACHE_SCHEMA_DIRECTORY);

        let migrated =
            migrate_legacy_cached_icon(&current, key).expect("migrate legacy icon cache entry");

        assert_eq!((migrated.width, migrated.height), (48, 48));
        assert_eq!(migrated.rgba.len(), 48 * 48 * 4);
        assert_eq!(
            read_cached_icon(&current, key).expect("read migrated icon"),
            migrated
        );
    }

    #[test]
    fn nested_cache_directories_are_created_for_a_fresh_profile() {
        let root = TestDirectory::new("fresh-profile");
        let current = root
            .path()
            .join("Pipit")
            .join("icons")
            .join(CACHE_SCHEMA_DIRECTORY);
        let raster = IconRaster {
            width: 1,
            height: 1,
            rgba: vec![7, 8, 9, 255],
        };

        write_cached_icon(&current, 42, &raster).expect("create nested icon cache directories");

        assert!(current.join(cache_file_name(42)).is_file());
    }

    #[test]
    fn full_current_cache_evicts_an_old_entry_before_writing() {
        let root = TestDirectory::new("eviction");
        let current = root.path().join(CACHE_SCHEMA_DIRECTORY);
        fs::create_dir_all(&current).expect("create current cache directory");
        for key in 0..CACHE_MAX_FILES {
            fs::write(current.join(cache_file_name(key as u64)), b"old").expect("fill cache entry");
        }
        let raster = IconRaster {
            width: 1,
            height: 1,
            rgba: vec![1, 2, 3, 255],
        };

        write_cached_icon(&current, 9_999, &raster).expect("write after eviction");

        assert!(current.join(cache_file_name(9_999)).is_file());
        assert_eq!(
            cache_file_count(&current).expect("count cache after eviction"),
            CACHE_MAX_FILES
        );
    }

    #[test]
    fn unrelated_files_inside_the_schema_directory_do_not_block_writes() {
        let root = TestDirectory::new("foreign-files");
        let current = root.path().join(CACHE_SCHEMA_DIRECTORY);
        fs::create_dir_all(&current).expect("create current cache directory");
        for index in 0..400 {
            fs::write(current.join(format!("unrelated-{index}.tmp")), b"temp")
                .expect("write foreign file");
        }
        let raster = IconRaster {
            width: 1,
            height: 1,
            rgba: vec![4, 5, 6, 255],
        };

        write_cached_icon(&current, 555, &raster).expect("write despite foreign files");

        assert!(current.join(cache_file_name(555)).is_file());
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
