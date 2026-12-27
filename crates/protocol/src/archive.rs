//! Bounded, pure-Rust ZIP archive readers for `.pipitpkg` bundles and update
//! bundle archives.
//!
//! Uses `miniz_oxide` (already present in the workspace lockfile) for Deflate
//! Method 8 decompression and verifies IEEE CRC-32 checksums on every extracted
//! entry. Rejects path traversal, duplicate names, unsupported methods, and
//! oversized payloads. The generic [`read_zip_entries`] reader streams entries
//! through a callback one at a time instead of collecting the archive.

use std::collections::HashSet;

use crate::native::{MAX_NATIVE_TARGETS, NativeExecutable, NativeTarget};

pub const ZIP_MAGIC: &[u8; 4] = b"PK\x03\x04";
pub const MAX_ARCHIVE_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_ARCHIVE_ENTRIES: usize = 64;
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
pub const MAX_ASSET_BYTES: usize = 128 * 1024;
pub const MAX_WASM_BYTES: usize = 1024 * 1024;
pub const MAX_NATIVE_BYTES: usize = 6 * 1024 * 1024;
pub const MAX_TOTAL_UNCOMPRESSED: usize = 8 * 1024 * 1024;
pub const WASM_MAGIC: &[u8; 4] = b"\0asm";
pub const NATIVE_ENTRY_NAME: &str = "plugin.exe";
pub const NATIVE_ENTRY_PREFIX: &str = "native/";

const LOCAL_FILE_HEADER_SIG: u32 = 0x0403_4b50;
const CENTRAL_DIR_HEADER_SIG: u32 = 0x0201_4b50;
const EOCD_SIG: u32 = 0x0605_4b50;
const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;
const FLAG_ENCRYPTED: u16 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractedArchive {
    pub manifest_text: String,
    pub icon_png: Option<Vec<u8>>,
    pub wasm_bytes: Option<Vec<u8>>,
    pub has_wasm_module: bool,
    pub native_executables: Vec<NativeExecutable>,
    pub has_native_executable: bool,
}

pub fn is_zip_archive(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && &bytes[..4] == ZIP_MAGIC
}

pub fn read_package_archive(bytes: &[u8]) -> Result<ExtractedArchive, String> {
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return Err(format!(
            "插件归档包体积超过上限 ({} > {} 字节)",
            bytes.len(),
            MAX_ARCHIVE_BYTES
        ));
    }
    if !is_zip_archive(bytes) {
        return Err("不是有效的 ZIP 插件归档包".to_owned());
    }

    let eocd_offset = find_eocd(bytes).ok_or_else(|| "ZIP 归档缺少结束记录 (EOCD)".to_owned())?;
    let entry_count = usize::from(read_u16(bytes, eocd_offset + 10)?);
    let cd_size = read_u32(bytes, eocd_offset + 12)? as usize;
    let cd_offset = read_u32(bytes, eocd_offset + 16)? as usize;

    if entry_count == 0 {
        return Err("ZIP 插件归档为空".to_owned());
    }
    if entry_count > MAX_ARCHIVE_ENTRIES {
        return Err(format!(
            "ZIP 插件归档条目过多 ({entry_count} > {MAX_ARCHIVE_ENTRIES})"
        ));
    }
    let cd_end = cd_offset
        .checked_add(cd_size)
        .filter(|&end| end <= eocd_offset)
        .ok_or_else(|| "ZIP 中央目录边界非法".to_owned())?;

    let mut seen = HashSet::with_capacity(entry_count);
    let mut cursor = cd_offset;
    let mut total_uncompressed = 0usize;
    let mut manifest_text: Option<String> = None;
    let mut icon_png: Option<Vec<u8>> = None;
    let mut wasm_bytes: Option<Vec<u8>> = None;
    let mut has_wasm_module = false;
    let mut native_executables = Vec::new();
    let mut native_targets = HashSet::new();

    for _ in 0..entry_count {
        if cursor.checked_add(46).is_none_or(|end| end > cd_end) {
            return Err("ZIP 中央目录记录截断".to_owned());
        }
        if read_u32(bytes, cursor)? != CENTRAL_DIR_HEADER_SIG {
            return Err("ZIP 中央目录签名无效".to_owned());
        }
        let flags = read_u16(bytes, cursor + 8)?;
        let method = read_u16(bytes, cursor + 10)?;
        let expected_crc = read_u32(bytes, cursor + 16)?;
        let compressed_size = read_u32(bytes, cursor + 20)? as usize;
        let uncompressed_size = read_u32(bytes, cursor + 24)? as usize;
        let name_len = usize::from(read_u16(bytes, cursor + 28)?);
        let extra_len = usize::from(read_u16(bytes, cursor + 30)?);
        let comment_len = usize::from(read_u16(bytes, cursor + 32)?);
        let local_offset = read_u32(bytes, cursor + 42)? as usize;

        let name_start = cursor + 46;
        let name_end = name_start
            .checked_add(name_len)
            .filter(|&end| end <= cd_end)
            .ok_or_else(|| "ZIP 条目名称越界".to_owned())?;
        let name = std::str::from_utf8(&bytes[name_start..name_end])
            .map_err(|_| "ZIP 条目名称必须是 UTF-8".to_owned())?;
        cursor = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .filter(|&end| end <= cd_end)
            .ok_or_else(|| "ZIP 中央目录扩展字段越界".to_owned())?;

        validate_entry_name(name)?;
        if flags & FLAG_ENCRYPTED != 0 {
            return Err(format!("不支持加密的 ZIP 条目: {name}"));
        }
        let canonical = name.to_ascii_lowercase();
        if !seen.insert(canonical.clone()) {
            return Err(format!("ZIP 归档包含重复条目: {name}"));
        }

        // Skip directory placeholders after validating their name.
        if name.ends_with('/') {
            continue;
        }

        total_uncompressed = total_uncompressed
            .checked_add(uncompressed_size)
            .filter(|&total| total <= MAX_TOTAL_UNCOMPRESSED)
            .ok_or_else(|| format!("ZIP 解压总大小超过上限 ({MAX_TOTAL_UNCOMPRESSED} 字节)"))?;

        let is_manifest = matches!(
            canonical.as_str(),
            "manifest.pipit" | "manifest.txt" | "manifest.ini"
        );
        let is_icon = matches!(canonical.as_str(), "assets/icon.png" | "icon.png");
        let is_wasm = canonical == "plugin.wasm";
        let native_target = if canonical == NATIVE_ENTRY_NAME {
            Some(NativeTarget::WindowsX86_64Legacy)
        } else if canonical.starts_with(NATIVE_ENTRY_PREFIX) {
            Some(
                NativeTarget::parse_archive_entry(&canonical).ok_or_else(|| {
                    format!(
                        "ZIP native entry `{name}` must use native/<target-triple>/plugin[.exe]"
                    )
                })?,
            )
        } else {
            None
        };
        let is_native = native_target.is_some();

        if !is_manifest && !is_icon && !is_wasm && !is_native {
            continue;
        }

        let entry_limit = if is_manifest {
            MAX_MANIFEST_BYTES
        } else if is_wasm {
            MAX_WASM_BYTES
        } else if is_native {
            MAX_NATIVE_BYTES
        } else {
            MAX_ASSET_BYTES
        };
        if uncompressed_size > entry_limit {
            return Err(format!(
                "ZIP 条目 `{name}` 大小超过上限 ({uncompressed_size} > {entry_limit} 字节)"
            ));
        }

        let data = extract_local_entry(
            bytes,
            local_offset,
            method,
            compressed_size,
            entry_limit,
            expected_crc,
            name,
        )?;
        if is_manifest {
            if manifest_text.is_some() {
                return Err("ZIP 插件归档只能包含一个清单文件".to_owned());
            }
            let text = String::from_utf8(data)
                .map_err(|_| format!("ZIP 清单文件 `{name}` 必须为 UTF-8 文本"))?;
            manifest_text = Some(text);
        } else if is_icon && icon_png.is_none() {
            icon_png = Some(data);
        } else if is_wasm {
            if data.len() < 8 || &data[..4] != WASM_MAGIC {
                return Err(
                    "ZIP 条目 `plugin.wasm` 不是有效的 WebAssembly 二进制（缺少 \\0asm 头）"
                        .to_owned(),
                );
            }
            has_wasm_module = true;
            wasm_bytes = Some(data);
        } else if let Some(target) = native_target {
            target.validate_executable(&data)?;
            if !native_targets.insert(target) {
                return Err(format!(
                    "ZIP archive contains duplicate native target `{target}`"
                ));
            }
            if native_executables.len() >= MAX_NATIVE_TARGETS {
                return Err(format!(
                    "ZIP archive contains more than {MAX_NATIVE_TARGETS} native targets"
                ));
            }
            native_executables.push(NativeExecutable {
                target,
                bytes: data,
            });
        }
    }

    let manifest_text = manifest_text.ok_or_else(|| {
        "ZIP 插件归档缺少根目录清单（manifest.pipit / manifest.txt / manifest.ini）".to_owned()
    })?;

    let has_native_executable = !native_executables.is_empty();
    Ok(ExtractedArchive {
        manifest_text,
        icon_png,
        wasm_bytes,
        has_wasm_module,
        native_executables,
        has_native_executable,
    })
}

/// Resource limits applied to [`read_zip_entries`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZipEntryLimits {
    pub max_archive_bytes: usize,
    pub max_entries: usize,
    pub max_entry_bytes: usize,
    pub max_total_uncompressed: usize,
    pub max_name_bytes: usize,
}

/// Streams every file entry of a generic ZIP archive through `on_entry`.
///
/// Entry names are normalized (`\` becomes `/`), then must share exactly one
/// top-level folder component (for example `Pipit-v0.12.0-windows-x64/`),
/// which is stripped before the callback. Directory placeholders are ignored.
/// `on_entry` receives each normalized relative path and its CRC-verified
/// bytes one entry at a time, so callers can filter and persist only the
/// entries they need without collecting the whole archive in memory.
///
/// Rejects path traversal, absolute or drive-qualified names, empty
/// components, NUL bytes, duplicate names (case-insensitive), encrypted
/// entries, unsupported methods, ZIP64 archives, bad CRCs, and archives that
/// exceed `limits`.
pub fn read_zip_entries(
    bytes: &[u8],
    limits: ZipEntryLimits,
    mut on_entry: impl FnMut(&str, &[u8]) -> Result<(), String>,
) -> Result<(), String> {
    if bytes.len() > limits.max_archive_bytes {
        return Err(format!(
            "ZIP 归档体积超过上限 ({} > {} 字节)",
            bytes.len(),
            limits.max_archive_bytes
        ));
    }
    if !is_zip_archive(bytes) {
        return Err("不是有效的 ZIP 归档".to_owned());
    }

    let eocd_offset = find_eocd(bytes).ok_or_else(|| "ZIP 归档缺少结束记录 (EOCD)".to_owned())?;
    let disk_number = read_u16(bytes, eocd_offset + 4)?;
    let cd_disk = read_u16(bytes, eocd_offset + 6)?;
    let disk_entry_count = read_u16(bytes, eocd_offset + 8)?;
    let entry_count_raw = read_u16(bytes, eocd_offset + 10)?;
    let cd_size_raw = read_u32(bytes, eocd_offset + 12)?;
    let cd_offset_raw = read_u32(bytes, eocd_offset + 16)?;
    if disk_number != 0 || cd_disk != 0 || disk_entry_count != entry_count_raw {
        return Err("不支持分卷 ZIP 归档".to_owned());
    }
    if entry_count_raw == u16::MAX || cd_size_raw == u32::MAX || cd_offset_raw == u32::MAX {
        return Err("不支持 ZIP64 归档".to_owned());
    }
    let entry_count = usize::from(entry_count_raw);
    if entry_count == 0 {
        return Err("ZIP 归档为空".to_owned());
    }
    if entry_count > limits.max_entries {
        return Err(format!(
            "ZIP 归档条目过多 ({entry_count} > {})",
            limits.max_entries
        ));
    }
    let cd_offset = cd_offset_raw as usize;
    let cd_size = cd_size_raw as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .filter(|&end| end <= eocd_offset)
        .ok_or_else(|| "ZIP 中央目录边界非法".to_owned())?;

    let mut seen = HashSet::with_capacity(entry_count);
    let mut cursor = cd_offset;
    let mut total_uncompressed = 0usize;
    let mut top_folder: Option<String> = None;

    for _ in 0..entry_count {
        if cursor.checked_add(46).is_none_or(|end| end > cd_end) {
            return Err("ZIP 中央目录记录截断".to_owned());
        }
        if read_u32(bytes, cursor)? != CENTRAL_DIR_HEADER_SIG {
            return Err("ZIP 中央目录签名无效".to_owned());
        }
        let flags = read_u16(bytes, cursor + 8)?;
        let method = read_u16(bytes, cursor + 10)?;
        let expected_crc = read_u32(bytes, cursor + 16)?;
        let compressed_size_raw = read_u32(bytes, cursor + 20)?;
        let uncompressed_size_raw = read_u32(bytes, cursor + 24)?;
        let name_len = usize::from(read_u16(bytes, cursor + 28)?);
        let extra_len = usize::from(read_u16(bytes, cursor + 30)?);
        let comment_len = usize::from(read_u16(bytes, cursor + 32)?);
        let local_offset_raw = read_u32(bytes, cursor + 42)?;

        let name_start = cursor + 46;
        let name_end = name_start
            .checked_add(name_len)
            .filter(|&end| end <= cd_end)
            .ok_or_else(|| "ZIP 条目名称越界".to_owned())?;
        let raw_name = std::str::from_utf8(&bytes[name_start..name_end])
            .map_err(|_| "ZIP 条目名称必须是 UTF-8".to_owned())?;
        cursor = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .filter(|&end| end <= cd_end)
            .ok_or_else(|| "ZIP 中央目录扩展字段越界".to_owned())?;

        if compressed_size_raw == u32::MAX
            || uncompressed_size_raw == u32::MAX
            || local_offset_raw == u32::MAX
        {
            return Err(format!("不支持 ZIP64 归档: `{raw_name}`"));
        }
        if flags & FLAG_ENCRYPTED != 0 {
            return Err(format!("不支持加密的 ZIP 条目: `{raw_name}`"));
        }
        if method != METHOD_STORED && method != METHOD_DEFLATE {
            return Err(format!(
                "ZIP 条目 `{raw_name}` 使用了不支持的压缩方式 ({method})"
            ));
        }

        let normalized = normalize_zip_entry_name(raw_name, limits.max_name_bytes)?;
        if let Some(directory) = normalized.strip_suffix('/') {
            validate_normalized_components(directory, raw_name)?;
            continue;
        }
        validate_normalized_components(&normalized, raw_name)?;
        let (folder, relative) = normalized
            .split_once('/')
            .ok_or_else(|| format!("ZIP 条目缺少顶层目录: `{raw_name}`"))?;
        match &top_folder {
            Some(expected) if expected != folder => {
                return Err(format!("ZIP 条目顶层目录不一致: `{raw_name}`"));
            }
            Some(_) => {}
            None => top_folder = Some(folder.to_owned()),
        }
        if !seen.insert(relative.to_ascii_lowercase()) {
            return Err(format!("ZIP 归档包含重复条目: `{raw_name}`"));
        }

        let uncompressed_size = uncompressed_size_raw as usize;
        if uncompressed_size > limits.max_entry_bytes {
            return Err(format!(
                "ZIP 条目 `{raw_name}` 大小超过上限 ({uncompressed_size} > {} 字节)",
                limits.max_entry_bytes
            ));
        }
        let remaining_budget = limits.max_total_uncompressed - total_uncompressed;
        total_uncompressed = total_uncompressed
            .checked_add(uncompressed_size)
            .filter(|&total| total <= limits.max_total_uncompressed)
            .ok_or_else(|| {
                format!(
                    "ZIP 解压总大小超过上限 ({} 字节)",
                    limits.max_total_uncompressed
                )
            })?;
        let entry_limit = limits.max_entry_bytes.min(remaining_budget);
        let data = extract_local_entry(
            bytes,
            local_offset_raw as usize,
            method,
            compressed_size_raw as usize,
            entry_limit,
            expected_crc,
            raw_name,
        )?;
        if data.len() != uncompressed_size {
            return Err(format!(
                "ZIP 条目 `{raw_name}` 大小与声明不符 (声明 {uncompressed_size} 字节，实际 {} 字节)",
                data.len()
            ));
        }
        on_entry(relative, &data)?;
    }
    Ok(())
}

fn normalize_zip_entry_name(raw: &str, max_bytes: usize) -> Result<String, String> {
    if raw.is_empty() || raw.len() > max_bytes || raw.contains('\0') {
        return Err(format!("ZIP 条目路径非法: `{raw}`"));
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains(':') {
        return Err(format!("ZIP 条目路径非法: `{raw}`"));
    }
    Ok(normalized)
}

fn validate_normalized_components(normalized: &str, raw: &str) -> Result<(), String> {
    if normalized
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(format!("ZIP 条目路径非法: `{raw}`"));
    }
    Ok(())
}

/// Builds a minimal Stored (Method 0) ZIP archive for tests and packaging.
pub fn create_stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    create_zip_entries(entries, METHOD_STORED)
}

/// Builds a minimal Deflate (Method 8) ZIP archive for tests.
pub fn create_deflated_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    create_zip_entries(entries, METHOD_DEFLATE)
}

fn create_zip_entries(entries: &[(&str, &[u8])], method: u16) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32_ieee(data);
        let payload = if method == METHOD_DEFLATE {
            miniz_oxide::deflate::compress_to_vec(data, 6)
        } else {
            data.to_vec()
        };
        let size = data.len() as u32;
        let compressed_size = payload.len() as u32;
        let local_offset = out.len() as u32;

        // Local file header (30 bytes)
        out.extend_from_slice(&LOCAL_FILE_HEADER_SIG.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&compressed_size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&payload);

        // Central directory header (46 bytes)
        central.extend_from_slice(&CENTRAL_DIR_HEADER_SIG.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes()); // flags
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // mod time
        central.extend_from_slice(&0u16.to_le_bytes()); // mod date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&compressed_size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk number
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attr
        central.extend_from_slice(&0u32.to_le_bytes()); // external attr
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&central);

    // End of central directory (22 bytes)
    out.extend_from_slice(&EOCD_SIG.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk number
    out.extend_from_slice(&0u16.to_le_bytes()); // cd start disk
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len

    out
}

fn find_eocd(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 22 {
        return None;
    }
    let max_back = (22 + u16::MAX as usize).min(bytes.len());
    let start = bytes.len() - max_back;
    (start..=bytes.len() - 22)
        .rev()
        .find(|&pos| read_u32(bytes, pos).ok() == Some(EOCD_SIG))
}

fn extract_local_entry(
    bytes: &[u8],
    offset: usize,
    method: u16,
    compressed_size: usize,
    limit: usize,
    expected_crc: u32,
    name: &str,
) -> Result<Vec<u8>, String> {
    if offset.checked_add(30).is_none_or(|end| end > bytes.len()) {
        return Err(format!("ZIP 本地文件头越界: {name}"));
    }
    if read_u32(bytes, offset)? != LOCAL_FILE_HEADER_SIG {
        return Err(format!("ZIP 本地文件头签名无效: {name}"));
    }
    let name_len = usize::from(read_u16(bytes, offset + 26)?);
    let extra_len = usize::from(read_u16(bytes, offset + 28)?);
    let data_start = offset
        .checked_add(30)
        .and_then(|v| v.checked_add(name_len))
        .and_then(|v| v.checked_add(extra_len))
        .ok_or_else(|| format!("ZIP 条目数据偏移溢出: {name}"))?;
    let data_end = data_start
        .checked_add(compressed_size)
        .filter(|&end| end <= bytes.len())
        .ok_or_else(|| format!("ZIP 条目数据越界: {name}"))?;
    let raw = &bytes[data_start..data_end];

    let data = match method {
        METHOD_STORED => {
            if raw.len() > limit {
                return Err(format!("ZIP 条目 `{name}` 大小超过上限"));
            }
            raw.to_vec()
        }
        METHOD_DEFLATE => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, limit)
            .map_err(|_| format!("ZIP 条目 `{name}` Deflate 解压失败或超过大小上限"))?,
        other => {
            return Err(format!(
                "ZIP 条目 `{name}` 使用了不支持的压缩方式 ({other})"
            ));
        }
    };

    let actual_crc = crc32_ieee(&data);
    if actual_crc != expected_crc {
        return Err(format!(
            "ZIP 条目 `{name}` CRC-32 校验失败 (期望 {expected_crc:#010x}，实际 {actual_crc:#010x})"
        ));
    }
    Ok(data)
}

fn validate_entry_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 160
        || name.starts_with('/')
        || name.contains('\\')
        || name.contains('\0')
        || name.as_bytes().get(1) == Some(&b':')
    {
        return Err(format!("ZIP 条目路径非法: `{name}`"));
    }
    if name.split('/').any(|seg| seg == "..") {
        return Err(format!("ZIP 条目包含非法目录穿越: `{name}`"));
    }
    Ok(())
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, String> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| "ZIP 文件意外截断".to_owned())?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, String> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| "ZIP 文件意外截断".to_owned())?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// Computes the standard IEEE 802.3 CRC-32 checksum without extra dependencies.
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_stored_archive_with_icon_and_wasm_marker() {
        let manifest = b"PIPIT-PLUGIN-V3\n[plugin]\nid = com.test.zip\n";
        let icon = b"\x89PNG\r\n\x1a\nfake";
        let zip = create_stored_zip(&[
            ("manifest.pipit", manifest),
            ("assets/icon.png", icon),
            ("plugin.wasm", b"\0asm\x01\0\0\0"),
        ]);
        assert!(is_zip_archive(&zip));
        let extracted = read_package_archive(&zip).expect("valid zip archive");
        assert_eq!(extracted.manifest_text.as_bytes(), manifest);
        assert_eq!(extracted.icon_png.as_deref(), Some(&icon[..]));
        assert!(extracted.has_wasm_module);
        assert_eq!(
            extracted.wasm_bytes.as_deref(),
            Some(&b"\0asm\x01\0\0\0"[..])
        );
    }

    #[test]
    fn rejects_invalid_wasm_magic_header() {
        let zip = create_stored_zip(&[
            (
                "manifest.pipit",
                b"PIPIT-PLUGIN-V3\n[plugin]\nid = com.test.badwasm\n",
            ),
            ("plugin.wasm", b"not-wasm-at-all"),
        ]);
        let err = read_package_archive(&zip).expect_err("must reject invalid wasm header");
        assert!(err.contains("plugin.wasm"));
    }

    #[test]
    fn reads_target_specific_native_entries() {
        let zip = create_stored_zip(&[
            (
                "manifest.pipit",
                b"PIPIT-PLUGIN-V3\n[plugin]\nid = com.test.native\n",
            ),
            (
                "native/aarch64-apple-darwin/plugin",
                b"\xcf\xfa\xed\xfe\0\0\0\0",
            ),
            ("native/x86_64-unknown-linux-gnu/plugin", b"\x7fELF\0\0\0\0"),
        ]);
        let extracted = read_package_archive(&zip).expect("valid native archive");
        assert!(extracted.has_native_executable);
        assert_eq!(extracted.native_executables.len(), 2);
        assert!(
            extracted
                .native_executables
                .iter()
                .any(|native| { native.target == NativeTarget::MacosAarch64 })
        );
        assert!(
            extracted
                .native_executables
                .iter()
                .any(|native| { native.target == NativeTarget::LinuxX86_64Gnu })
        );
    }

    #[test]
    fn keeps_legacy_plugin_exe_compatible_but_rejects_wrong_magic() {
        let legacy = create_stored_zip(&[
            (
                "manifest.pipit",
                b"PIPIT-PLUGIN-V3\n[plugin]\nid = com.test.legacy\n",
            ),
            ("plugin.exe", b"MZ\0\0"),
        ]);
        let extracted = read_package_archive(&legacy).expect("legacy archive");
        assert_eq!(
            extracted.native_executables[0].target,
            NativeTarget::WindowsX86_64Legacy
        );

        let wrong = create_stored_zip(&[
            (
                "manifest.pipit",
                b"PIPIT-PLUGIN-V3\n[plugin]\nid = com.test.wrong\n",
            ),
            ("native/aarch64-apple-darwin/plugin", b"MZ\0\0"),
        ]);
        assert!(read_package_archive(&wrong).is_err());
    }

    #[test]
    fn reads_deflated_archive_entry() {
        let manifest = b"PIPIT-PLUGIN-V3\n[plugin]\nid = com.test.deflate\n";
        let deflated = miniz_oxide::deflate::compress_to_vec(manifest, 6);
        let crc = crc32_ieee(manifest);
        let mut zip = Vec::new();
        let name = b"manifest.pipit";
        zip.extend_from_slice(&LOCAL_FILE_HEADER_SIG.to_le_bytes());
        zip.extend_from_slice(&20u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&METHOD_DEFLATE.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&crc.to_le_bytes());
        zip.extend_from_slice(&(deflated.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(name);
        zip.extend_from_slice(&deflated);

        let cd_offset = zip.len() as u32;
        let mut cd = Vec::new();
        cd.extend_from_slice(&CENTRAL_DIR_HEADER_SIG.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&METHOD_DEFLATE.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&(deflated.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(manifest.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(name);
        let cd_size = cd.len() as u32;
        zip.extend_from_slice(&cd);

        zip.extend_from_slice(&EOCD_SIG.to_le_bytes());
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&1u16.to_le_bytes());
        zip.extend_from_slice(&cd_size.to_le_bytes());
        zip.extend_from_slice(&cd_offset.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());

        let extracted = read_package_archive(&zip).expect("valid deflated zip");
        assert_eq!(extracted.manifest_text.as_bytes(), manifest);
    }

    #[test]
    fn rejects_path_traversal_and_bad_crc() {
        let traversal = create_stored_zip(&[("../manifest.pipit", b"bad")]);
        assert!(read_package_archive(&traversal).is_err());

        let mut bad_crc = create_stored_zip(&[("manifest.pipit", b"hello")]);
        // Flip a byte inside the stored payload (after 30-byte header + 14-byte name).
        bad_crc[44] ^= 0xFF;
        assert!(read_package_archive(&bad_crc).is_err());
    }

    fn bundle_limits() -> ZipEntryLimits {
        ZipEntryLimits {
            max_archive_bytes: 1024 * 1024,
            max_entries: 8,
            max_entry_bytes: 64 * 1024,
            max_total_uncompressed: 128 * 1024,
            max_name_bytes: 256,
        }
    }

    fn build_zip(entries: &[(&str, &[u8], u16, u16)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for &(name, data, method, flags) in entries {
            let name_bytes = name.as_bytes();
            let payload = if method == METHOD_DEFLATE {
                miniz_oxide::deflate::compress_to_vec(data, 6)
            } else {
                data.to_vec()
            };
            let crc = crc32_ieee(data);
            let offset = out.len() as u32;
            out.extend_from_slice(&LOCAL_FILE_HEADER_SIG.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(&payload);

            central.extend_from_slice(&CENTRAL_DIR_HEADER_SIG.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&flags.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name_bytes);
        }
        let cd_offset = out.len() as u32;
        let cd_size = central.len() as u32;
        let count = entries.len() as u16;
        out.extend_from_slice(&central);
        out.extend_from_slice(&EOCD_SIG.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn collect_zip(zip: &[u8], limits: ZipEntryLimits) -> Result<Vec<(String, Vec<u8>)>, String> {
        let mut entries = Vec::new();
        read_zip_entries(zip, limits, |name, data| {
            entries.push((name.to_owned(), data.to_vec()));
            Ok(())
        })?;
        Ok(entries)
    }

    #[test]
    fn generic_reader_streams_stored_and_deflated_entries_with_prefix_strip() {
        let exe = b"MZ pipit exe payload";
        let package = b"plugin package bytes";
        let readme = b"readme";
        let zip = build_zip(&[
            ("Pipit-v0.12.0-windows-x64/", b"", METHOD_STORED, 0),
            ("Pipit-v0.12.0-windows-x64/pipit.exe", exe, METHOD_STORED, 0),
            (
                "Pipit-v0.12.0-windows-x64\\plugin-packages\\com.pipit.translate.pipitpkg",
                package,
                METHOD_DEFLATE,
                0,
            ),
            (
                "Pipit-v0.12.0-windows-x64/plugin-packages/",
                b"",
                METHOD_STORED,
                0,
            ),
            (
                "Pipit-v0.12.0-windows-x64/README.md",
                readme,
                METHOD_DEFLATE,
                0,
            ),
        ]);
        let entries = collect_zip(&zip, bundle_limits()).expect("valid bundle zip");
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0], ("pipit.exe".to_owned(), exe.to_vec()));
        assert_eq!(
            entries[1],
            (
                "plugin-packages/com.pipit.translate.pipitpkg".to_owned(),
                package.to_vec()
            )
        );
        assert_eq!(entries[2], ("README.md".to_owned(), readme.to_vec()));
    }

    #[test]
    fn deflated_zip_helper_round_trips_through_generic_reader() {
        let payload = b"deflated bundle payload repeated repeated repeated";
        let zip = create_deflated_zip(&[("Top/pipit.exe", payload)]);
        let entries = collect_zip(&zip, bundle_limits()).expect("deflated zip accepted");
        assert_eq!(entries, vec![("pipit.exe".to_owned(), payload.to_vec())]);
    }

    #[test]
    fn generic_reader_rejects_unsafe_and_inconsistent_entry_names() {
        let prefix = "Pipit-v0.12.0-windows-x64";
        let cases = vec![
            (format!("{prefix}/../evil"), "路径非法"),
            ("../evil".to_owned(), "路径非法"),
            ("/absolute/file".to_owned(), "路径非法"),
            ("C:/drive/file".to_owned(), "路径非法"),
            ("C:\\drive\\file".to_owned(), "路径非法"),
            (format!("{prefix}/C:/evil"), "路径非法"),
            (format!("{prefix}/a/b:c"), "路径非法"),
            (format!("{prefix}/a//b"), "路径非法"),
            (format!("{prefix}/./a"), "路径非法"),
            ("README.md".to_owned(), "缺少顶层目录"),
            (String::new(), "路径非法"),
            (format!("{prefix}/a\0b"), "路径非法"),
        ];
        for (name, expected) in cases {
            let zip = build_zip(&[(name.as_str(), b"x", METHOD_STORED, 0)]);
            let err = collect_zip(&zip, bundle_limits()).expect_err("unsafe name must be rejected");
            assert!(err.contains(expected), "unexpected error: {err}");
        }

        let first = format!("{prefix}/a.txt");
        let second = format!("{prefix}-other/b.txt");
        let inconsistent = build_zip(&[
            (first.as_str(), b"a", METHOD_STORED, 0),
            (second.as_str(), b"b", METHOD_STORED, 0),
        ]);
        let err = collect_zip(&inconsistent, bundle_limits()).expect_err("mixed top folders");
        assert!(err.contains("顶层目录不一致"), "unexpected error: {err}");

        let upper = format!("{prefix}/plugin/File.txt");
        let lower = format!("{prefix}/plugin/file.txt");
        let duplicate_case = build_zip(&[
            (upper.as_str(), b"a", METHOD_STORED, 0),
            (lower.as_str(), b"b", METHOD_STORED, 0),
        ]);
        let err = collect_zip(&duplicate_case, bundle_limits()).expect_err("duplicate case");
        assert!(err.contains("重复条目"), "unexpected error: {err}");
    }

    #[test]
    fn generic_reader_enforces_limits_integrity_and_callback_errors() {
        let name = "Pipit-v0.12.0-windows-x64/a";
        let other = "Pipit-v0.12.0-windows-x64/b";

        let mut limits = bundle_limits();
        limits.max_entries = 1;
        let two = build_zip(&[
            (name, b"a", METHOD_STORED, 0),
            (other, b"b", METHOD_STORED, 0),
        ]);
        let err = collect_zip(&two, limits).expect_err("entry count limit");
        assert!(err.contains("条目过多"), "unexpected error: {err}");

        let mut limits = bundle_limits();
        limits.max_entry_bytes = 4;
        let big = build_zip(&[(name, b"12345", METHOD_STORED, 0)]);
        let err = collect_zip(&big, limits).expect_err("per-entry limit");
        assert!(err.contains("大小超过上限"), "unexpected error: {err}");

        let mut limits = bundle_limits();
        limits.max_total_uncompressed = 8;
        let total = build_zip(&[
            (name, b"12345", METHOD_STORED, 0),
            (other, b"67890", METHOD_STORED, 0),
        ]);
        let err = collect_zip(&total, limits).expect_err("total uncompressed limit");
        assert!(
            err.contains("解压总大小超过上限"),
            "unexpected error: {err}"
        );

        let mut limits = bundle_limits();
        limits.max_archive_bytes = 10;
        let tiny = build_zip(&[(name, b"a", METHOD_STORED, 0)]);
        let err = collect_zip(&tiny, limits).expect_err("archive size limit");
        assert!(err.contains("体积超过上限"), "unexpected error: {err}");

        let stored = build_zip(&[(name, b"hello", METHOD_STORED, 0)]);
        let mut bad_crc = stored.clone();
        let payload_pos = bad_crc
            .windows(5)
            .position(|window| window == b"hello")
            .expect("stored payload present");
        bad_crc[payload_pos] ^= 0xFF;
        let err = collect_zip(&bad_crc, bundle_limits()).expect_err("bad crc");
        assert!(err.contains("CRC-32"), "unexpected error: {err}");

        let encrypted = build_zip(&[(name, b"hello", METHOD_STORED, FLAG_ENCRYPTED)]);
        let err = collect_zip(&encrypted, bundle_limits()).expect_err("encrypted");
        assert!(err.contains("加密"), "unexpected error: {err}");

        let unsupported = build_zip(&[(name, b"hello", 99, 0)]);
        let err = collect_zip(&unsupported, bundle_limits()).expect_err("unsupported method");
        assert!(err.contains("不支持的压缩方式"), "unexpected error: {err}");

        let err = read_zip_entries(&stored, bundle_limits(), |_, _| Err("stop here".to_owned()))
            .expect_err("callback error propagates");
        assert_eq!(err, "stop here");

        assert!(collect_zip(b"not a zip", bundle_limits()).is_err());
        let mut truncated = stored.clone();
        truncated.truncate(truncated.len() - 10);
        assert!(collect_zip(&truncated, bundle_limits()).is_err());
    }

    #[test]
    fn generic_reader_rejects_zip64_end_records() {
        let zip = build_zip(&[("Top/a", &b"a"[..], METHOD_STORED, 0)]);
        let eocd = find_eocd(&zip).expect("eocd present");

        let mut zip64_count = zip.clone();
        zip64_count[eocd + 10..eocd + 12].copy_from_slice(&u16::MAX.to_le_bytes());
        zip64_count[eocd + 8..eocd + 10].copy_from_slice(&u16::MAX.to_le_bytes());
        let err = collect_zip(&zip64_count, bundle_limits()).expect_err("zip64 count");
        assert!(err.contains("ZIP64"), "unexpected error: {err}");

        let mut zip64_offset = zip.clone();
        zip64_offset[eocd + 16..eocd + 20].copy_from_slice(&u32::MAX.to_le_bytes());
        let err = collect_zip(&zip64_offset, bundle_limits()).expect_err("zip64 offset");
        assert!(err.contains("ZIP64"), "unexpected error: {err}");
    }
}
