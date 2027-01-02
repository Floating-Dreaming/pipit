//! Platform-injected system settings plugins and their settings page catalogs.
//!
//! Windows and macOS each get their own built-in plugin: a plugin descriptor
//! plus the catalog of settings pages for that operating system. `active()`
//! is the single place that decides which plugin is injected; the launcher,
//! search ranking and settings UI stay platform-neutral.
//!
//! This module is owned exclusively by the first-party `system-tools` plugin
//! (the host kernel no longer includes it via `#[path]`) and must stay
//! dependency-free (standard library only).

/// One searchable operating-system settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemSetting {
    pub id: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub keywords: &'static [&'static str],
    pub uri: &'static str,
    pub priority: u8,
}

impl SystemSetting {
    pub const fn new(
        id: &'static str,
        title: &'static str,
        subtitle: &'static str,
        keywords: &'static [&'static str],
        uri: &'static str,
        priority: u8,
    ) -> Self {
        Self {
            id,
            title,
            subtitle,
            keywords,
            uri,
            priority,
        }
    }
}

/// Descriptor and catalog of the plugin injected on one operating system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemSettingsPluginSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub runtime_label: &'static str,
    pub keywords_label: &'static str,
    pub default_enabled: bool,
    pub platform_label: &'static str,
    pub settings: &'static [SystemSetting],
}

pub const WINDOWS_PLUGIN_ID: &str = "builtin.system_settings.windows";
pub const MACOS_PLUGIN_ID: &str = "builtin.system_settings.macos";

pub mod windows;

pub mod macos;

#[cfg(target_os = "windows")]
pub fn active() -> Option<&'static SystemSettingsPluginSpec> {
    Some(&windows::PLUGIN)
}

#[cfg(target_os = "macos")]
pub fn active() -> Option<&'static SystemSettingsPluginSpec> {
    Some(&macos::PLUGIN)
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn active() -> Option<&'static SystemSettingsPluginSpec> {
    None
}

/// True when a URI belongs to an operating-system settings scheme.
///
/// Both known schemes are accepted so the launcher can route settings opens
/// through one branch without knowing which platform produced the URI.
pub fn is_settings_uri(uri: &str) -> bool {
    starts_with_ignore_ascii_case(uri, "ms-settings:")
        || starts_with_ignore_ascii_case(uri, "x-apple.systempreferences:")
}

fn starts_with_ignore_ascii_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

#[cfg(test)]
mod tests {
    #[cfg(any(windows, target_os = "macos"))]
    use super::active;
    use super::{MACOS_PLUGIN_ID, WINDOWS_PLUGIN_ID, is_settings_uri};

    fn assert_catalog_is_sound(
        platform: &str,
        plugin: &super::SystemSettingsPluginSpec,
        scheme: &str,
    ) {
        assert!(
            !plugin.settings.is_empty(),
            "{platform} catalog must not be empty"
        );
        assert!(plugin.id.starts_with("builtin.system_settings."));
        assert!(!plugin.name.is_empty());
        assert!(!plugin.description.is_empty());
        assert!(!plugin.keywords_label.is_empty());
        assert!(!plugin.platform_label.is_empty());

        let mut ids = std::collections::HashSet::new();
        let mut uris = std::collections::HashSet::new();
        for setting in plugin.settings {
            assert!(!setting.id.is_empty(), "{platform}: empty setting id");
            assert!(!setting.title.is_empty(), "{platform}: empty title");
            assert!(
                !setting.subtitle.is_empty(),
                "{platform}: empty subtitle for {}",
                setting.id
            );
            assert!(
                !setting.keywords.is_empty(),
                "{platform}: no keywords for {}",
                setting.id
            );
            assert!(
                setting
                    .keywords
                    .iter()
                    .all(|keyword| !keyword.trim().is_empty()),
                "{platform}: blank keyword for {}",
                setting.id
            );
            assert!(
                setting.keywords.iter().all(|keyword| keyword.len() <= 48),
                "{platform}: overlong keyword for {}",
                setting.id
            );
            assert!(
                setting.uri.starts_with(scheme),
                "{platform}: {} must use the {scheme} scheme, got {}",
                setting.id,
                setting.uri
            );
            assert!(
                setting.uri.len() <= 256,
                "{platform}: oversized uri for {}",
                setting.id
            );
            assert!(
                (1..=100).contains(&setting.priority),
                "{platform}: priority for {} must stay in 1..=100",
                setting.id
            );
            assert!(
                ids.insert(setting.id),
                "{platform}: duplicate id {}",
                setting.id
            );
            assert!(
                uris.insert(setting.uri),
                "{platform}: duplicate uri {}",
                setting.uri
            );
        }
    }

    #[test]
    fn windows_catalog_is_sound_and_keeps_expected_entries() {
        assert_catalog_is_sound("windows", &super::windows::PLUGIN, "ms-settings:");
        assert_eq!(super::windows::PLUGIN.id, WINDOWS_PLUGIN_ID);
        for title in [
            "打开 Windows 设置",
            "显示设置",
            "声音设置",
            "蓝牙和设备",
            "网络和 Internet",
        ] {
            assert!(
                super::windows::PLUGIN
                    .settings
                    .iter()
                    .any(|setting| setting.title == title),
                "windows catalog must keep the {title} entry"
            );
        }
    }

    #[test]
    fn macos_catalog_is_sound_and_uses_system_settings_scheme() {
        assert_catalog_is_sound("macos", &super::macos::PLUGIN, "x-apple.systempreferences:");
        assert_eq!(super::macos::PLUGIN.id, MACOS_PLUGIN_ID);
        for title in ["显示器", "声音", "网络", "隐私与安全性", "键盘"] {
            assert!(
                super::macos::PLUGIN
                    .settings
                    .iter()
                    .any(|setting| setting.title == title),
                "macos catalog must include the {title} entry"
            );
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn active_plugin_matches_the_target_operating_system() {
        let plugin = active().expect("Windows and macOS inject a settings plugin");
        if cfg!(target_os = "windows") {
            assert_eq!(plugin.id, WINDOWS_PLUGIN_ID);
        } else if cfg!(target_os = "macos") {
            assert_eq!(plugin.id, MACOS_PLUGIN_ID);
        }
    }

    #[test]
    fn settings_uri_detection_covers_both_schemes() {
        assert!(is_settings_uri("ms-settings:"));
        assert!(is_settings_uri("ms-settings:display"));
        assert!(is_settings_uri("MS-SETTINGS:privacy"));
        assert!(is_settings_uri(
            "x-apple.systempreferences:com.apple.Displays-Settings.extension"
        ));
        assert!(is_settings_uri("X-Apple.SystemPreferences:com.apple.Sound"));
        assert!(!is_settings_uri(""));
        assert!(!is_settings_uri("https://example.com"));
        assert!(!is_settings_uri("ms-settings"));
        assert!(!is_settings_uri("file:///ms-settings:display"));
    }
}
