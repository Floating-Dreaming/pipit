//! Versioned target identity for native plugin workers.

use std::fmt;

pub const MAX_NATIVE_TARGETS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeExecutable {
    pub target: NativeTarget,
    pub bytes: Vec<u8>,
}

/// A supported host target for a native plugin executable.
///
/// Archive paths use the canonical Rust target triple. The legacy variant
/// represents the pre-target layout that stored a single Windows `plugin.exe`
/// at the archive root.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativeTarget {
    WindowsX86_64Gnu,
    WindowsX86_64Msvc,
    WindowsX86_64Legacy,
    MacosAarch64,
    MacosX86_64,
    LinuxX86_64Gnu,
    LinuxX86_64Musl,
    LinuxAarch64Gnu,
    LinuxAarch64Musl,
}

impl NativeTarget {
    pub const ALL: [Self; 9] = [
        Self::WindowsX86_64Gnu,
        Self::WindowsX86_64Msvc,
        Self::WindowsX86_64Legacy,
        Self::MacosAarch64,
        Self::MacosX86_64,
        Self::LinuxX86_64Gnu,
        Self::LinuxX86_64Musl,
        Self::LinuxAarch64Gnu,
        Self::LinuxAarch64Musl,
    ];

    /// Returns the target of the currently compiled launcher, when it is one of
    /// the native-worker targets supported by this protocol version.
    pub fn current() -> Option<Self> {
        if cfg!(all(
            target_os = "windows",
            target_arch = "x86_64",
            target_env = "gnu"
        )) {
            Some(Self::WindowsX86_64Gnu)
        } else if cfg!(all(
            target_os = "windows",
            target_arch = "x86_64",
            target_env = "msvc"
        )) {
            Some(Self::WindowsX86_64Msvc)
        } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            Some(Self::MacosAarch64)
        } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
            Some(Self::MacosX86_64)
        } else if cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        )) {
            Some(Self::LinuxX86_64Gnu)
        } else if cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "musl"
        )) {
            Some(Self::LinuxX86_64Musl)
        } else if cfg!(all(
            target_os = "linux",
            target_arch = "aarch64",
            target_env = "gnu"
        )) {
            Some(Self::LinuxAarch64Gnu)
        } else if cfg!(all(
            target_os = "linux",
            target_arch = "aarch64",
            target_env = "musl"
        )) {
            Some(Self::LinuxAarch64Musl)
        } else {
            None
        }
    }

    pub const fn token(self) -> &'static str {
        match self {
            Self::WindowsX86_64Gnu => "x86_64-pc-windows-gnu",
            Self::WindowsX86_64Msvc => "x86_64-pc-windows-msvc",
            Self::WindowsX86_64Legacy => "windows-x86_64-legacy",
            Self::MacosAarch64 => "aarch64-apple-darwin",
            Self::MacosX86_64 => "x86_64-apple-darwin",
            Self::LinuxX86_64Gnu => "x86_64-unknown-linux-gnu",
            Self::LinuxX86_64Musl => "x86_64-unknown-linux-musl",
            Self::LinuxAarch64Gnu => "aarch64-unknown-linux-gnu",
            Self::LinuxAarch64Musl => "aarch64-unknown-linux-musl",
        }
    }

    pub const fn executable_name(self) -> &'static str {
        if self.is_windows() {
            "plugin.exe"
        } else {
            "plugin"
        }
    }

    pub const fn is_windows(self) -> bool {
        matches!(
            self,
            Self::WindowsX86_64Gnu | Self::WindowsX86_64Msvc | Self::WindowsX86_64Legacy
        )
    }

    pub fn archive_entry_name(self) -> String {
        if self == Self::WindowsX86_64Legacy {
            "plugin.exe".to_owned()
        } else {
            format!("native/{}/{}", self.token(), self.executable_name())
        }
    }

    pub fn parse_token(token: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|target| *target != Self::WindowsX86_64Legacy && target.token() == token)
    }

    /// Parses a target-specific native entry. The legacy root entry is handled
    /// separately so callers can recognize old Windows packages explicitly.
    pub fn parse_archive_entry(name: &str) -> Option<Self> {
        let mut parts = name.split('/');
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some("native"), Some(token), Some(file), None) => {
                let target = Self::parse_token(token)?;
                (file == target.executable_name()).then_some(target)
            }
            _ => None,
        }
    }

    /// Legacy root packages are Windows x86-64 executables and remain usable
    /// by both GNU and MSVC builds of Pipit on Windows.
    pub fn matches_host(self, host: Self) -> bool {
        self == host
            || self == Self::WindowsX86_64Legacy
                && matches!(host, Self::WindowsX86_64Gnu | Self::WindowsX86_64Msvc)
    }

    pub fn validate_executable(self, bytes: &[u8]) -> Result<(), String> {
        let valid = if self.is_windows() {
            bytes.starts_with(b"MZ")
        } else if matches!(self, Self::MacosAarch64 | Self::MacosX86_64) {
            has_macho_magic(bytes)
        } else {
            bytes.starts_with(b"\x7fELF")
        };
        if valid {
            Ok(())
        } else {
            Err(format!(
                "native entry `{}` is not a valid {} executable",
                self.archive_entry_name(),
                self.token()
            ))
        }
    }
}

impl fmt::Display for NativeTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.token())
    }
}

fn has_macho_magic(bytes: &[u8]) -> bool {
    const MAGICS: [[u8; 4]; 8] = [
        [0xFE, 0xED, 0xFA, 0xCE],
        [0xFE, 0xED, 0xFA, 0xCF],
        [0xCE, 0xFA, 0xED, 0xFE],
        [0xCF, 0xFA, 0xED, 0xFE],
        [0xCA, 0xFE, 0xBA, 0xBE],
        [0xBE, 0xBA, 0xFE, 0xCA],
        [0xCA, 0xFE, 0xBA, 0xBF],
        [0xBF, 0xBA, 0xFE, 0xCA],
    ];
    bytes.len() >= 4 && MAGICS.iter().any(|magic| bytes[..4] == magic[..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_canonical_native_entries() {
        assert_eq!(
            NativeTarget::parse_archive_entry("native/aarch64-apple-darwin/plugin"),
            Some(NativeTarget::MacosAarch64)
        );
        assert_eq!(
            NativeTarget::parse_archive_entry("native/x86_64-pc-windows-gnu/plugin.exe"),
            Some(NativeTarget::WindowsX86_64Gnu)
        );
        assert_eq!(
            NativeTarget::parse_archive_entry("native/aarch64-apple-darwin/plugin.exe"),
            None
        );
        assert_eq!(NativeTarget::parse_archive_entry("plugin.exe"), None);
    }

    #[test]
    fn legacy_windows_packages_match_both_windows_abis() {
        let legacy = NativeTarget::WindowsX86_64Legacy;
        assert!(legacy.matches_host(NativeTarget::WindowsX86_64Gnu));
        assert!(legacy.matches_host(NativeTarget::WindowsX86_64Msvc));
        assert!(!legacy.matches_host(NativeTarget::MacosAarch64));
    }

    #[test]
    fn executable_magic_is_checked_for_each_platform_family() {
        assert!(
            NativeTarget::MacosAarch64
                .validate_executable(b"\xcf\xfa\xed\xfe")
                .is_ok()
        );
        assert!(
            NativeTarget::LinuxX86_64Gnu
                .validate_executable(b"\x7fELF")
                .is_ok()
        );
        assert!(
            NativeTarget::WindowsX86_64Gnu
                .validate_executable(b"MZ")
                .is_ok()
        );
        assert!(
            NativeTarget::MacosAarch64
                .validate_executable(b"MZ")
                .is_err()
        );
    }
}
