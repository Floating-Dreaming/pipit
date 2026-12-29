//! Shared clipboard-image pipeline: bounds, pixel fingerprint, thumbnail
//! downsampling, and temp-file-then-rename staging.
//!
//! Pure Rust without an image codec: the platform crates own the OS clipboard
//! reads and the PNG/DIB codecs. Both platforms stage files under
//! `AppPaths::clipboard_images_dir()`.

use std::{
    fs,
    path::{Path, PathBuf},
};

use pipit_protocol::view::{ClipboardImageInfo, ClipboardSkipReason, IconImage};

/// Maximum number of image entries kept in the clipboard history.
pub const MAX_IMAGE_ENTRIES: usize = 8;
/// Maximum size of one staged PNG file.
pub const MAX_IMAGE_FILE_BYTES: usize = 8 * 1024 * 1024;
/// Maximum total size of the staged image files.
pub const MAX_IMAGE_TOTAL_BYTES: usize = 32 * 1024 * 1024;
/// Maximum width or height of an accepted image.
pub const MAX_IMAGE_SIDE: u32 = 8192;
/// Maximum pixel count of an accepted image.
pub const MAX_IMAGE_PIXELS: u64 = 12_000_000;
/// Maximum decoded RGBA byte count of an accepted image.
pub const MAX_IMAGE_DECODE_BYTES: usize = 48 * 1024 * 1024;
/// Maximum edge length of the in-memory thumbnail.
pub const THUMBNAIL_MAX_EDGE: u32 = 96;

/// Staged image directory for the current process.
pub fn images_dir() -> Option<PathBuf> {
    crate::paths::current().map(|paths| paths.clipboard_images_dir())
}

/// Removes every staged clipboard image. Best effort: failures are ignored
/// and leftovers are retried on the next cleanup.
pub fn clear_staged_images() {
    let Some(dir) = images_dir() else {
        return;
    };
    let _ = fs::remove_dir_all(dir);
}

/// Deletes one staged image file, ignoring failures. Paths outside the image
/// directory are never touched.
pub fn remove_staged_file(path: &Path) {
    let Some(dir) = images_dir() else {
        return;
    };
    if path.parent().is_some_and(|parent| parent == dir) {
        let _ = fs::remove_file(path);
    }
}

/// Checks the pixel geometry against every capture limit before allocating.
pub fn check_dimensions(width: u32, height: u32) -> Result<(), ClipboardSkipReason> {
    if width == 0 || height == 0 {
        return Err(ClipboardSkipReason::Unsupported);
    }
    if width > MAX_IMAGE_SIDE || height > MAX_IMAGE_SIDE {
        return Err(ClipboardSkipReason::TooLarge);
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_IMAGE_PIXELS {
        return Err(ClipboardSkipReason::TooLarge);
    }
    if pixels.saturating_mul(4) > MAX_IMAGE_DECODE_BYTES as u64 {
        return Err(ClipboardSkipReason::TooLarge);
    }
    Ok(())
}

/// 64-bit FNV-1a hash of the dimensions and RGBA pixels. Used only to treat a
/// repeated copy of the same image as one history entry.
pub fn image_fingerprint(width: u32, height: u32, rgba: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut mix = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    mix(&width.to_le_bytes());
    mix(&height.to_le_bytes());
    mix(rgba);
    hash
}

/// Downscales an RGBA image to a nearest-neighbour thumbnail whose longest
/// edge is at most [THUMBNAIL_MAX_EDGE]. Images already within the bound are
/// copied unchanged.
pub fn make_thumbnail(width: u32, height: u32, rgba: &[u8]) -> Option<IconImage> {
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if rgba.len() < expected || width == 0 || height == 0 {
        return None;
    }
    let longest = width.max(height);
    let factor = longest.div_ceil(THUMBNAIL_MAX_EDGE).max(1);
    let thumb_width = width.div_ceil(factor).max(1);
    let thumb_height = height.div_ceil(factor).max(1);
    if thumb_width > THUMBNAIL_MAX_EDGE || thumb_height > THUMBNAIL_MAX_EDGE {
        return None;
    }
    let mut out = vec![0_u8; (thumb_width as usize) * (thumb_height as usize) * 4];
    for y in 0..thumb_height {
        let source_y = ((y * factor).min(height - 1)) as usize;
        for x in 0..thumb_width {
            let source_x = ((x * factor).min(width - 1)) as usize;
            let source = (source_y * (width as usize) + source_x) * 4;
            let target = (y as usize * thumb_width as usize + x as usize) * 4;
            out[target..target + 4].copy_from_slice(&rgba[source..source + 4]);
        }
    }
    Some(IconImage {
        width: thumb_width,
        height: thumb_height,
        rgba: out.into(),
    })
}

/// Validates and stages one already-encoded PNG: bounds the encoded size,
/// writes the file via temp + rename, and returns the history metadata.
pub fn stage_image(
    sequence: u64,
    png: &[u8],
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<ClipboardImageInfo, ClipboardSkipReason> {
    check_dimensions(width, height)?;
    if png.len() > MAX_IMAGE_FILE_BYTES {
        return Err(ClipboardSkipReason::TooLarge);
    }
    let dir = images_dir().ok_or(ClipboardSkipReason::Unsupported)?;
    let file =
        write_staged_png(&dir, sequence, png).map_err(|_| ClipboardSkipReason::Unsupported)?;
    Ok(ClipboardImageInfo {
        file,
        width,
        height,
        bytes: png.len() as u64,
        fingerprint: image_fingerprint(width, height, rgba),
        thumbnail: make_thumbnail(width, height, rgba),
    })
}

/// Writes `<sequence>.png` in `dir` through a sibling `.tmp` file and rename.
pub fn write_staged_png(dir: &Path, sequence: u64, png: &[u8]) -> Result<PathBuf, String> {
    fs::create_dir_all(dir)
        .map_err(|error| format!("unable to create {}: {error}", dir.display()))?;
    let destination = dir.join(format!("{sequence}.png"));
    let temp = dir.join(format!("{sequence}.png.tmp"));
    fs::write(&temp, png)
        .map_err(|error| format!("unable to write {}: {error}", temp.display()))?;
    if fs::rename(&temp, &destination).is_err() {
        let _ = fs::remove_file(&destination);
        fs::rename(&temp, &destination)
            .map_err(|error| format!("unable to replace {}: {error}", destination.display()))?;
    }
    Ok(destination)
}

/// Removes staged files last modified before `cutoff`, used on a background
/// thread at startup to clear leftovers from a previous run without racing
/// fresh captures.
pub fn clear_stale_files(cutoff: std::time::SystemTime) {
    let Some(dir) = images_dir() else {
        return;
    };
    clear_stale_files_in(&dir, cutoff);
}

/// Directory-scoped form of [clear_stale_files].
pub fn clear_stale_files_in(dir: &Path, cutoff: std::time::SystemTime) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let modified = metadata
            .modified()
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        if modified >= cutoff {
            continue;
        }
        let path = entry.path();
        if metadata.is_dir() {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_cover_4k_and_reject_5k() {
        assert!(check_dimensions(3840, 2160).is_ok());
        assert_eq!(
            check_dimensions(5120, 2880),
            Err(ClipboardSkipReason::TooLarge)
        );
        assert_eq!(
            check_dimensions(8193, 10),
            Err(ClipboardSkipReason::TooLarge)
        );
        assert_eq!(
            check_dimensions(0, 10),
            Err(ClipboardSkipReason::Unsupported)
        );
        assert_eq!(MAX_IMAGE_DECODE_BYTES, 48 * 1024 * 1024);
        assert_eq!(MAX_IMAGE_FILE_BYTES, 8 * 1024 * 1024);
        assert_eq!(MAX_IMAGE_TOTAL_BYTES, 32 * 1024 * 1024);
        assert_eq!(MAX_IMAGE_SIDE, 8192);
        assert_eq!(MAX_IMAGE_PIXELS, 12_000_000);
        assert_eq!(THUMBNAIL_MAX_EDGE, 96);
        assert_eq!(MAX_IMAGE_ENTRIES, 8);
        assert!(MAX_IMAGE_PIXELS * 4 <= MAX_IMAGE_DECODE_BYTES as u64);
    }

    #[test]
    fn fingerprint_is_stable_and_sensitive_to_pixels() {
        let rgba = vec![1u8, 2, 3, 255];
        assert_eq!(
            image_fingerprint(1, 1, &rgba),
            image_fingerprint(1, 1, &rgba)
        );
        let mut other = rgba.clone();
        other[0] = 9;
        assert_ne!(
            image_fingerprint(1, 1, &rgba),
            image_fingerprint(1, 1, &other)
        );
        assert_ne!(
            image_fingerprint(2, 1, &rgba),
            image_fingerprint(1, 1, &rgba)
        );
    }

    #[test]
    fn thumbnail_is_bounded_and_preserves_small_images() {
        let rgba = vec![9u8; 4 * 4 * 4];
        let thumb = make_thumbnail(4, 4, &rgba).unwrap();
        assert_eq!((thumb.width, thumb.height), (4, 4));
        assert_eq!(thumb.rgba.len(), rgba.len());

        let wide = make_thumbnail(960, 96, &vec![0u8; 960 * 96 * 4]).unwrap();
        assert_eq!((wide.width, wide.height), (96, 10));
        assert_eq!(
            wide.rgba.len(),
            96 * 10 * 4,
            "96x96 RGBA is 36,864 B per thumbnail"
        );

        let square = make_thumbnail(1920, 1920, &vec![0u8; 1920 * 1920 * 4]).unwrap();
        assert_eq!((square.width, square.height), (96, 96));
        assert_eq!(square.rgba.len(), 36_864);
        assert!(make_thumbnail(2, 2, &[0u8; 4]).is_none());
        assert!(make_thumbnail(0, 2, &[]).is_none());
    }

    #[test]
    fn staged_png_is_written_through_temp_and_rename() {
        let dir =
            std::env::temp_dir().join(format!("pipit-clipboard-image-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = write_staged_png(&dir, 7, b"png-bytes").unwrap();
        assert_eq!(path, dir.join("7.png"));
        assert_eq!(fs::read(&path).unwrap(), b"png-bytes");
        assert!(!dir.join("7.png.tmp").exists());
        // Overwriting an existing file still succeeds through the temp rename.
        let path = write_staged_png(&dir, 7, b"new-bytes").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new-bytes");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn oversized_stage_input_is_rejected_before_writing() {
        let png = vec![0u8; MAX_IMAGE_FILE_BYTES + 1];
        assert_eq!(
            stage_image(1, &png, 4, 4, &[0u8; 64]).err(),
            Some(ClipboardSkipReason::TooLarge)
        );
    }

    #[test]
    fn stale_cleanup_removes_only_files_older_than_the_cutoff() {
        let dir =
            std::env::temp_dir().join(format!("pipit-clipboard-stale-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let stale = write_staged_png(&dir, 1, b"old").unwrap();
        let fresh_cutoff = std::time::SystemTime::now();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let fresh = write_staged_png(&dir, 2, b"new").unwrap();
        clear_stale_files_in(&dir, fresh_cutoff);
        assert!(!stale.exists(), "files older than the cutoff are removed");
        assert!(fresh.exists(), "files written after the cutoff are kept");
        clear_staged_files_in_test(&dir);
    }

    fn clear_staged_files_in_test(dir: &Path) {
        let _ = fs::remove_dir_all(dir);
    }
}
