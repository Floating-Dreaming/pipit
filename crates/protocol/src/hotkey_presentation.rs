//! Platform-independent hotkey presentation, presets, and error classification.
//!
//! Pure value/presentation helpers shared by the kernel and platform adapters;
//! no OS handles or platform crate dependencies live here.

use crate::hotkey::{HotkeyModifiers, HotkeyPlatform as HotkeySpecPlatform, HotkeySpec};

/// Operating system whose modifier names and preset chords should be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyPlatform {
    Windows,
    MacOs,
    Linux,
}

impl HotkeyPlatform {
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Canonical modifier tokens before platform-specific display names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyModifier {
    Ctrl,
    Alt,
    Shift,
    Meta,
}

impl HotkeyModifier {
    pub const fn label(self, platform: HotkeyPlatform) -> &'static str {
        match (platform, self) {
            (HotkeyPlatform::MacOs, Self::Ctrl) => "Control",
            (HotkeyPlatform::MacOs, Self::Alt) => "Option",
            (HotkeyPlatform::MacOs, Self::Meta) => "Command",
            (HotkeyPlatform::Windows, Self::Ctrl) | (HotkeyPlatform::Linux, Self::Ctrl) => "Ctrl",
            (HotkeyPlatform::Windows, Self::Alt) | (HotkeyPlatform::Linux, Self::Alt) => "Alt",
            (HotkeyPlatform::Windows, Self::Meta) => "Win",
            (HotkeyPlatform::Linux, Self::Meta) => "Super",
            (_, Self::Shift) => "Shift",
        }
    }
}

/// Formats a chord with native Windows modifier names.
pub fn format_windows_hotkey(ctrl: bool, alt: bool, shift: bool, win: bool, key: &str) -> String {
    let mut parts = Vec::with_capacity(5);
    if ctrl {
        parts.push("Ctrl");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    if win {
        parts.push("Win");
    }
    parts.push(key);
    parts.join("+")
}

/// Formats a chord with native macOS modifier names.
pub fn format_macos_hotkey(
    control: bool,
    option: bool,
    shift: bool,
    command: bool,
    key: &str,
) -> String {
    let mut parts = Vec::with_capacity(5);
    if control {
        parts.push("Control");
    }
    if option {
        parts.push("Option");
    }
    if shift {
        parts.push("Shift");
    }
    if command {
        parts.push("Command");
    }
    parts.push(key);
    parts.join("+")
}

/// Formats a hotkey with the platform's labels. Positions are platform-native:
/// Windows uses ctrl/alt/shift/win and macOS uses control/option/shift/command.
pub fn format_hotkey(
    platform: HotkeyPlatform,
    ctrl: bool,
    alt: bool,
    shift: bool,
    meta: bool,
    key: &str,
) -> String {
    match platform {
        HotkeyPlatform::MacOs => format_macos_hotkey(ctrl, alt, shift, meta, key),
        HotkeyPlatform::Windows | HotkeyPlatform::Linux => {
            format_windows_hotkey(ctrl, alt, shift, meta, key)
        }
    }
}

/// Returns the platform modifier display names in canonical order.
pub fn modifier_labels(platform: HotkeyPlatform) -> [&'static str; 4] {
    [
        HotkeyModifier::Ctrl.label(platform),
        HotkeyModifier::Alt.label(platform),
        HotkeyModifier::Shift.label(platform),
        HotkeyModifier::Meta.label(platform),
    ]
}

/// A preset chord carrying its canonical neutral token and display label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeyPresetDef {
    pub canonical: &'static str,
    pub label: &'static str,
}

pub const WINDOWS_PRESETS: [HotkeyPresetDef; 4] = [
    HotkeyPresetDef {
        canonical: "Alt+Space",
        label: "Alt+Space",
    },
    HotkeyPresetDef {
        canonical: "Ctrl+Space",
        label: "Ctrl+Space",
    },
    HotkeyPresetDef {
        canonical: "Ctrl+Alt+Space",
        label: "Ctrl+Alt+Space",
    },
    HotkeyPresetDef {
        canonical: "Alt+Q",
        label: "Alt+Q",
    },
];

pub const MACOS_PRESETS: [HotkeyPresetDef; 4] = [
    HotkeyPresetDef {
        canonical: "Option+Space",
        label: "Option+Space",
    },
    HotkeyPresetDef {
        canonical: "Control+Option+Space",
        label: "Control+Option+Space",
    },
    HotkeyPresetDef {
        canonical: "Option+Q",
        label: "Option+Q",
    },
    HotkeyPresetDef {
        canonical: "Control+Option+Q",
        label: "Control+Option+Q",
    },
];

pub fn presets(platform: HotkeyPlatform) -> &'static [HotkeyPresetDef] {
    match platform {
        HotkeyPlatform::MacOs => &MACOS_PRESETS,
        HotkeyPlatform::Windows | HotkeyPlatform::Linux => &WINDOWS_PRESETS,
    }
}

/// Typed global-hotkey registration failure shared by platform adapters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyRegistrationError {
    Conflict,
    Invalid,
    Backend(String),
}

impl HotkeyRegistrationError {
    const MAX_BACKEND_CHARS: usize = 240;

    pub fn backend(detail: impl AsRef<str>) -> Self {
        let detail = detail.as_ref().trim();
        let bounded: String = detail.chars().take(Self::MAX_BACKEND_CHARS).collect();
        if bounded.is_empty() {
            Self::Backend("unknown backend error".to_owned())
        } else {
            Self::Backend(bounded)
        }
    }

    pub fn user_message(&self, platform: HotkeyPlatform, shortcut_label: &str) -> String {
        match self {
            Self::Conflict => conflict_message(platform, shortcut_label),
            Self::Invalid => format!(
                "快捷键 {shortcut_label} 无效：至少需要一个修饰键，且主键必须在当前系统可用。"
            ),
            Self::Backend(detail) => format!("无法注册快捷键 {shortcut_label}：{detail}"),
        }
    }
}

pub const WINDOWS_HOTKEY_ALREADY_REGISTERED: u32 = 1409;
pub const MACOS_EVENT_HOTKEY_EXISTS: i32 = -9878;

pub fn classify_windows_error(code: u32) -> HotkeyRegistrationError {
    if code == WINDOWS_HOTKEY_ALREADY_REGISTERED {
        HotkeyRegistrationError::Conflict
    } else {
        HotkeyRegistrationError::backend(format!("Win32 error {code}"))
    }
}

pub fn classify_macos_error(status: i32) -> HotkeyRegistrationError {
    if status == MACOS_EVENT_HOTKEY_EXISTS {
        HotkeyRegistrationError::Conflict
    } else {
        HotkeyRegistrationError::backend(format!("RegisterEventHotKey: {status}"))
    }
}

pub fn conflict_message(platform: HotkeyPlatform, shortcut_label: &str) -> String {
    if platform == HotkeyPlatform::MacOs && shortcut_label == "Command+Space" {
        "Command+Space 已被系统或其他应用占用；macOS 默认通常使用 Spotlight 快捷键。Pipit 不会修改系统设置；请到「系统设置 → 键盘 → 键盘快捷键 → 聚焦」中手动关闭或更改该快捷键后重试，或改用 Option+Space / Control+Option+Space。".to_owned()
    } else {
        format!(
            "{shortcut_label} 已被系统或其他应用占用；请改用其他组合键，或先关闭占用该快捷键的应用/系统快捷键后重试。"
        )
    }
}

/// A preset chord carrying its parsed spec and display label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyPreset {
    pub spec: HotkeySpec,
    pub label: String,
}

/// Formats a parsed hotkey for display using the current host platform.
pub fn hotkey_label(spec: HotkeySpec) -> String {
    hotkey_label_for(HotkeyPlatform::current(), spec)
}

/// Formats a parsed hotkey with the native labels of the spec's platform.
pub fn hotkey_label_for(_platform: HotkeyPlatform, spec: HotkeySpec) -> String {
    match spec.modifiers {
        HotkeyModifiers::Windows(modifiers) => format_windows_hotkey(
            modifiers.ctrl,
            modifiers.alt,
            modifiers.shift,
            modifiers.win,
            &spec.key.label(),
        ),
        HotkeyModifiers::MacOs(modifiers) => format_macos_hotkey(
            modifiers.control,
            modifiers.option,
            modifiers.shift,
            modifiers.command,
            &spec.key.label(),
        ),
    }
}

/// Returns the host platform's preset chords with canonical specs and labels.
pub fn hotkey_presets() -> Vec<HotkeyPreset> {
    hotkey_presets_for(HotkeyPlatform::current())
}

/// Returns an explicit platform's preset chords with canonical specs and labels.
pub fn hotkey_presets_for(platform: HotkeyPlatform) -> Vec<HotkeyPreset> {
    let spec_platform = match platform {
        HotkeyPlatform::Windows => HotkeySpecPlatform::Windows,
        HotkeyPlatform::MacOs => HotkeySpecPlatform::MacOs,
        HotkeyPlatform::Linux => return Vec::new(),
    };
    presets(platform)
        .iter()
        .map(|preset| {
            let spec = HotkeySpec::parse(spec_platform, preset.canonical)
                .expect("static hotkey preset must parse");
            HotkeyPreset {
                label: hotkey_label_for(platform, spec),
                spec,
            }
        })
        .collect()
}

/// Human-readable modifier names for parse feedback on the host platform.
pub fn hotkey_modifier_hint() -> String {
    modifier_labels(HotkeyPlatform::current()).join(" / ")
}

#[cfg(test)]
mod tests {
    use super::{
        HotkeyPlatform, HotkeyRegistrationError, classify_macos_error, classify_windows_error,
        conflict_message, format_hotkey, modifier_labels, presets,
    };

    #[test]
    fn windows_and_macos_format_hotkeys_with_platform_names() {
        assert_eq!(
            format_hotkey(HotkeyPlatform::Windows, true, true, true, true, "Space"),
            "Ctrl+Alt+Shift+Win+Space"
        );
        assert_eq!(
            format_hotkey(HotkeyPlatform::MacOs, true, true, true, true, "Space"),
            "Control+Option+Shift+Command+Space"
        );
        assert_eq!(
            format_hotkey(HotkeyPlatform::MacOs, false, false, false, true, "Space"),
            "Command+Space"
        );
        assert_eq!(
            modifier_labels(HotkeyPlatform::Windows),
            ["Ctrl", "Alt", "Shift", "Win"]
        );
        assert_eq!(
            modifier_labels(HotkeyPlatform::MacOs),
            ["Control", "Option", "Shift", "Command"]
        );
    }

    #[test]
    fn presets_match_platform_contracts() {
        let windows = presets(HotkeyPlatform::Windows);
        let windows_pairs: Vec<_> = windows
            .iter()
            .map(|preset| (preset.canonical, preset.label))
            .collect();
        assert_eq!(
            windows_pairs,
            [
                ("Alt+Space", "Alt+Space"),
                ("Ctrl+Space", "Ctrl+Space"),
                ("Ctrl+Alt+Space", "Ctrl+Alt+Space"),
                ("Alt+Q", "Alt+Q"),
            ]
        );

        let macos = presets(HotkeyPlatform::MacOs);
        let macos_pairs: Vec<_> = macos
            .iter()
            .map(|preset| (preset.canonical, preset.label))
            .collect();
        assert_eq!(
            macos_pairs,
            [
                ("Option+Space", "Option+Space"),
                ("Control+Option+Space", "Control+Option+Space"),
                ("Option+Q", "Option+Q"),
                ("Control+Option+Q", "Control+Option+Q"),
            ]
        );
        assert!(macos.iter().all(|preset| {
            preset.canonical != "Command+Space"
                && preset.canonical != "Control+Space"
                && !preset.label.contains("Win")
                && !preset.label.contains("Ctrl")
        }));
    }

    #[test]
    fn backend_conflict_codes_map_to_conflict() {
        assert_eq!(
            classify_windows_error(1409),
            HotkeyRegistrationError::Conflict
        );
        assert_eq!(
            classify_macos_error(-9878),
            HotkeyRegistrationError::Conflict
        );
        assert_eq!(
            classify_windows_error(5),
            HotkeyRegistrationError::Backend("Win32 error 5".to_owned())
        );
        assert_eq!(
            classify_macos_error(-50),
            HotkeyRegistrationError::Backend("RegisterEventHotKey: -50".to_owned())
        );
    }

    #[test]
    fn conflict_message_is_specific_for_macos_command_space_only() {
        let command_space = conflict_message(HotkeyPlatform::MacOs, "Command+Space");
        assert!(command_space.contains("Command+Space"));
        assert!(command_space.contains("Spotlight"));
        assert!(command_space.contains("不会修改系统设置"));
        assert!(command_space.contains("系统设置 → 键盘 → 键盘快捷键 → 聚焦"));
        assert!(command_space.contains("Option+Space / Control+Option+Space"));
        assert!(!command_space.contains("确定被"));

        let windows = conflict_message(HotkeyPlatform::Windows, "Alt+Space");
        assert!(windows.contains("Alt+Space"));
        assert!(windows.contains("系统或其他应用占用"));
        assert!(!windows.contains("Spotlight"));
    }

    #[test]
    fn backend_error_detail_is_trimmed_and_bounded() {
        let error = HotkeyRegistrationError::backend(format!("  {}  ", "x".repeat(400)));
        let HotkeyRegistrationError::Backend(detail) = error else {
            panic!("expected backend error");
        };
        assert_eq!(detail.len(), 240);
        assert!(detail.chars().all(|character| character == 'x'));
        assert_eq!(
            HotkeyRegistrationError::backend("   "),
            HotkeyRegistrationError::Backend("unknown backend error".to_owned())
        );
    }
}
