//! Platform-native physical hotkey specifications.

/// Operating system whose physical modifier names a chord carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotkeyPlatform {
    Windows,
    MacOs,
}

impl HotkeyPlatform {
    pub const fn current() -> Option<Self> {
        if cfg!(windows) {
            Some(Self::Windows)
        } else if cfg!(target_os = "macos") {
            Some(Self::MacOs)
        } else {
            None
        }
    }

    pub const fn storage_key(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::MacOs => "macos",
        }
    }
}

/// Key supported by Pipit's configurable global hotkey.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotkeyKey {
    Space,
    Backquote,
    Letter(char),
    Digit(char),
    F(u8),
}

impl HotkeyKey {
    pub fn label(self) -> String {
        match self {
            Self::Space => "Space".to_owned(),
            Self::Backquote => "`".to_owned(),
            Self::Letter(ch) => ch.to_ascii_uppercase().to_string(),
            Self::Digit(ch) => ch.to_string(),
            Self::F(num) => format!("F{num}"),
        }
    }

    pub fn parse(token: &str) -> Result<Self, String> {
        let trimmed = token.trim();
        let upper = trimmed.to_ascii_uppercase();
        match upper.as_str() {
            "SPACE" => Ok(Self::Space),
            "`" | "BACKQUOTE" | "GRAVE" | "TILDE" => Ok(Self::Backquote),
            _ if upper.len() == 1 => {
                let ch = upper.chars().next().unwrap_or_default();
                if ch.is_ascii_uppercase() {
                    Ok(Self::Letter(ch))
                } else if ch.is_ascii_digit() {
                    Ok(Self::Digit(ch))
                } else {
                    Err(format!("不支持的按键：{trimmed}"))
                }
            }
            _ => {
                if let Some(rest) = upper.strip_prefix('F')
                    && let Ok(num) = rest.parse::<u8>()
                    && (1..=12).contains(&num)
                {
                    return Ok(Self::F(num));
                }
                Err(format!("不支持的按键：{trimmed}"))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WindowsModifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

impl WindowsModifiers {
    pub const fn any(self) -> bool {
        self.ctrl || self.alt || self.shift || self.win
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MacOsModifiers {
    pub control: bool,
    pub option: bool,
    pub shift: bool,
    pub command: bool,
}

impl MacOsModifiers {
    pub const fn any(self) -> bool {
        self.control || self.option || self.shift || self.command
    }
}

/// Platform-tagged physical modifier bits. Variants are not interchangeable:
/// Windows Win/Alt never stand for macOS Command/Option.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotkeyModifiers {
    Windows(WindowsModifiers),
    MacOs(MacOsModifiers),
}

impl HotkeyModifiers {
    pub const fn platform(self) -> HotkeyPlatform {
        match self {
            Self::Windows(_) => HotkeyPlatform::Windows,
            Self::MacOs(_) => HotkeyPlatform::MacOs,
        }
    }

    pub const fn any(self) -> bool {
        match self {
            Self::Windows(modifiers) => modifiers.any(),
            Self::MacOs(modifiers) => modifiers.any(),
        }
    }
}

impl From<WindowsModifiers> for HotkeyModifiers {
    fn from(modifiers: WindowsModifiers) -> Self {
        Self::Windows(modifiers)
    }
}

impl From<MacOsModifiers> for HotkeyModifiers {
    fn from(modifiers: MacOsModifiers) -> Self {
        Self::MacOs(modifiers)
    }
}

/// Platform-native physical hotkey chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HotkeySpec {
    pub modifiers: HotkeyModifiers,
    pub key: HotkeyKey,
}

impl HotkeySpec {
    pub const fn windows(ctrl: bool, alt: bool, shift: bool, win: bool, key: HotkeyKey) -> Self {
        Self {
            modifiers: HotkeyModifiers::Windows(WindowsModifiers {
                ctrl,
                alt,
                shift,
                win,
            }),
            key,
        }
    }

    pub const fn macos(
        control: bool,
        option: bool,
        shift: bool,
        command: bool,
        key: HotkeyKey,
    ) -> Self {
        Self {
            modifiers: HotkeyModifiers::MacOs(MacOsModifiers {
                control,
                option,
                shift,
                command,
            }),
            key,
        }
    }

    pub const fn default_windows() -> Self {
        Self::windows(false, true, false, false, HotkeyKey::Space)
    }

    pub const fn default_macos() -> Self {
        Self::macos(false, true, false, false, HotkeyKey::Space)
    }

    pub const fn default_for(platform: HotkeyPlatform) -> Self {
        match platform {
            HotkeyPlatform::Windows => Self::default_windows(),
            HotkeyPlatform::MacOs => Self::default_macos(),
        }
    }

    /// Historical name kept for unsupported host stubs; Windows Alt+Space.
    pub const fn default_alt_space() -> Self {
        Self::default_windows()
    }

    pub const fn platform(&self) -> HotkeyPlatform {
        self.modifiers.platform()
    }

    pub const fn is_valid(&self) -> bool {
        self.modifiers.any()
    }

    /// Native platform spelling used for persistence, display and comparison.
    pub fn canonical(&self) -> String {
        let mut parts = Vec::with_capacity(5);
        match self.modifiers {
            HotkeyModifiers::Windows(modifiers) => {
                if modifiers.ctrl {
                    parts.push("Ctrl".to_owned());
                }
                if modifiers.alt {
                    parts.push("Alt".to_owned());
                }
                if modifiers.shift {
                    parts.push("Shift".to_owned());
                }
                if modifiers.win {
                    parts.push("Win".to_owned());
                }
            }
            HotkeyModifiers::MacOs(modifiers) => {
                if modifiers.control {
                    parts.push("Control".to_owned());
                }
                if modifiers.option {
                    parts.push("Option".to_owned());
                }
                if modifiers.shift {
                    parts.push("Shift".to_owned());
                }
                if modifiers.command {
                    parts.push("Command".to_owned());
                }
            }
        }
        parts.push(self.key.label());
        parts.join("+")
    }

    /// Parses a platform-specific spelling. Only native modifier names for the
    /// given platform are accepted; legacy unlabelled values use `parse_legacy`.
    pub fn parse(platform: HotkeyPlatform, text: &str) -> Result<Self, String> {
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut win = false;
        let mut control = false;
        let mut option = false;
        let mut command = false;
        let mut key = None;

        for raw in text.split('+') {
            let token = raw.trim();
            if token.is_empty() {
                continue;
            }
            match (platform, token.to_ascii_uppercase().as_str()) {
                (HotkeyPlatform::Windows, "CTRL") => ctrl = true,
                (HotkeyPlatform::Windows, "ALT") => alt = true,
                (HotkeyPlatform::Windows, "SHIFT") => shift = true,
                (HotkeyPlatform::Windows, "WIN") => win = true,
                (HotkeyPlatform::MacOs, "CONTROL") => control = true,
                (HotkeyPlatform::MacOs, "OPTION") => option = true,
                (HotkeyPlatform::MacOs, "SHIFT") => shift = true,
                (HotkeyPlatform::MacOs, "COMMAND") => command = true,
                (_, token) if is_modifier_token(token) => {
                    return Err(format!("当前平台不支持修饰键：{}", token.trim()));
                }
                _ => {
                    if key.is_some() {
                        return Err(format!("快捷键只能包含一个主键：{text}"));
                    }
                    key = Some(HotkeyKey::parse(token)?);
                }
            }
        }

        let Some(key) = key else {
            return Err("请选择一个主键，例如 Space、Q、K 或 F8".to_owned());
        };
        let spec = match platform {
            HotkeyPlatform::Windows => Self::windows(ctrl, alt, shift, win, key),
            HotkeyPlatform::MacOs => Self::macos(control, option, shift, command, key),
        };
        if !spec.is_valid() {
            return Err("快捷键至少需要一个修饰键".to_owned());
        }
        Ok(spec)
    }

    /// Converts an unlabelled legacy value exactly once on its current
    /// platform: macOS old Alt becomes Option and old Meta becomes Command.
    pub fn parse_legacy(platform: HotkeyPlatform, text: &str) -> Result<Self, String> {
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut meta = false;
        let mut key = None;

        for raw in text.split('+') {
            let token = raw.trim();
            if token.is_empty() {
                continue;
            }
            match token.to_ascii_uppercase().as_str() {
                "CTRL" | "CONTROL" => ctrl = true,
                "ALT" | "OPTION" | "OPT" => alt = true,
                "SHIFT" => shift = true,
                "WIN" | "WINDOWS" | "SUPER" | "META" | "CMD" | "COMMAND" => meta = true,
                _ => {
                    if key.is_some() {
                        return Err(format!("快捷键只能包含一个主键：{text}"));
                    }
                    key = Some(HotkeyKey::parse(token)?);
                }
            }
        }

        let Some(key) = key else {
            return Err("请选择一个主键，例如 Space、Q、K 或 F8".to_owned());
        };
        let spec = match platform {
            HotkeyPlatform::Windows => Self::windows(ctrl, alt, shift, meta, key),
            HotkeyPlatform::MacOs => Self::macos(ctrl, alt, shift, meta, key),
        };
        if !spec.is_valid() {
            return Err("快捷键至少需要一个修饰键".to_owned());
        }
        Ok(spec)
    }
}

fn is_modifier_token(token: &str) -> bool {
    matches!(
        token,
        "CTRL"
            | "CONTROL"
            | "ALT"
            | "OPTION"
            | "OPT"
            | "SHIFT"
            | "WIN"
            | "WINDOWS"
            | "SUPER"
            | "META"
            | "CMD"
            | "COMMAND"
    )
}

/// Short-lived local capture result shared by platform adapters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyCaptureEvent {
    Captured(HotkeySpec),
    Cancelled,
}

#[cfg(test)]
mod tests {
    use super::{
        HotkeyCaptureEvent, HotkeyKey, HotkeyModifiers, HotkeyPlatform, HotkeySpec, MacOsModifiers,
        WindowsModifiers,
    };

    #[test]
    fn windows_four_physical_modifiers_are_independent() {
        let ctrl = HotkeySpec::windows(true, false, false, false, HotkeyKey::Space);
        let alt = HotkeySpec::windows(false, true, false, false, HotkeyKey::Space);
        let shift = HotkeySpec::windows(false, false, true, false, HotkeyKey::Space);
        let win = HotkeySpec::windows(false, false, false, true, HotkeyKey::Space);
        assert_eq!(ctrl.canonical(), "Ctrl+Space");
        assert_eq!(alt.canonical(), "Alt+Space");
        assert_eq!(shift.canonical(), "Shift+Space");
        assert_eq!(win.canonical(), "Win+Space");
        assert_eq!(
            HotkeySpec::windows(true, true, true, true, HotkeyKey::Letter('K')).canonical(),
            "Ctrl+Alt+Shift+Win+K"
        );
        assert_eq!(
            ctrl.modifiers,
            HotkeyModifiers::Windows(WindowsModifiers {
                ctrl: true,
                ..WindowsModifiers::default()
            })
        );
        assert_ne!(ctrl, alt);
        assert_ne!(alt, shift);
        assert_ne!(ctrl, win);
        assert_eq!(ctrl.platform(), HotkeyPlatform::Windows);
        assert!(!HotkeySpec::windows(false, false, false, false, HotkeyKey::Space).is_valid());
    }

    #[test]
    fn macos_four_physical_modifiers_are_independent() {
        let control = HotkeySpec::macos(true, false, false, false, HotkeyKey::Space);
        let option = HotkeySpec::macos(false, true, false, false, HotkeyKey::Space);
        let shift = HotkeySpec::macos(false, false, true, false, HotkeyKey::Space);
        let command = HotkeySpec::macos(false, false, false, true, HotkeyKey::Space);
        assert_eq!(control.canonical(), "Control+Space");
        assert_eq!(option.canonical(), "Option+Space");
        assert_eq!(shift.canonical(), "Shift+Space");
        assert_eq!(command.canonical(), "Command+Space");
        assert_eq!(
            HotkeySpec::macos(true, true, true, true, HotkeyKey::Letter('K')).canonical(),
            "Control+Option+Shift+Command+K"
        );
        assert_eq!(
            command.modifiers,
            HotkeyModifiers::MacOs(MacOsModifiers {
                command: true,
                ..MacOsModifiers::default()
            })
        );
        assert_ne!(control, option);
        assert_ne!(option, command);
        assert_eq!(command.platform(), HotkeyPlatform::MacOs);
        assert!(!HotkeySpec::macos(false, false, false, false, HotkeyKey::Space).is_valid());
    }

    #[test]
    fn platform_parsing_round_trips_native_tokens_and_rejects_foreign_aliases() {
        let windows =
            HotkeySpec::parse(HotkeyPlatform::Windows, "ctrl + shift + win + F8").unwrap();
        assert_eq!(windows.canonical(), "Ctrl+Shift+Win+F8");
        assert_eq!(
            HotkeySpec::parse(HotkeyPlatform::Windows, &windows.canonical()).unwrap(),
            windows
        );
        let macos = HotkeySpec::parse(HotkeyPlatform::MacOs, "option+control+shift+cmd+q")
            .expect_err("new format requires native names");
        assert!(macos.contains("修饰键") || macos.contains("按键"));
        let macos =
            HotkeySpec::parse(HotkeyPlatform::MacOs, "control+option+shift+command+q").unwrap();
        assert_eq!(macos.canonical(), "Control+Option+Shift+Command+Q");
        assert_eq!(
            HotkeySpec::parse(HotkeyPlatform::MacOs, &macos.canonical()).unwrap(),
            macos
        );

        for (platform, rejected) in [
            (HotkeyPlatform::Windows, "Control+Space"),
            (HotkeyPlatform::Windows, "Option+Space"),
            (HotkeyPlatform::Windows, "Command+Space"),
            (HotkeyPlatform::Windows, "Meta+Space"),
            (HotkeyPlatform::MacOs, "Ctrl+Space"),
            (HotkeyPlatform::MacOs, "Alt+Space"),
            (HotkeyPlatform::MacOs, "Win+Space"),
            (HotkeyPlatform::MacOs, "Meta+Space"),
        ] {
            assert!(
                HotkeySpec::parse(platform, rejected).is_err(),
                "{platform:?} must reject {rejected}"
            );
        }
        assert_ne!(
            HotkeySpec::windows(false, true, false, false, HotkeyKey::Space),
            HotkeySpec::macos(false, true, false, false, HotkeyKey::Space)
        );
        assert_ne!(
            HotkeySpec::windows(false, false, false, true, HotkeyKey::Space),
            HotkeySpec::macos(false, false, false, true, HotkeyKey::Space)
        );
    }

    #[test]
    fn legacy_unlabelled_values_convert_only_on_their_current_platform() {
        let mac_alt = HotkeySpec::parse_legacy(HotkeyPlatform::MacOs, "Alt+Space").unwrap();
        assert_eq!(mac_alt.canonical(), "Option+Space");
        let mac_meta = HotkeySpec::parse_legacy(HotkeyPlatform::MacOs, "Meta+Space").unwrap();
        assert_eq!(mac_meta.canonical(), "Command+Space");
        let mac_command = HotkeySpec::parse_legacy(HotkeyPlatform::MacOs, "Command+Space").unwrap();
        assert_eq!(mac_command, mac_meta);
        let mac_ctrl_alt =
            HotkeySpec::parse_legacy(HotkeyPlatform::MacOs, "Control+Alt+Space").unwrap();
        assert_eq!(mac_ctrl_alt.canonical(), "Control+Option+Space");

        let win_alt = HotkeySpec::parse_legacy(HotkeyPlatform::Windows, "Alt+Space").unwrap();
        assert_eq!(win_alt.canonical(), "Alt+Space");
        let win_win = HotkeySpec::parse_legacy(HotkeyPlatform::Windows, "Meta+Space").unwrap();
        assert_eq!(win_win.canonical(), "Win+Space");
        let win_ctrl_alt =
            HotkeySpec::parse_legacy(HotkeyPlatform::Windows, "Ctrl+Alt+Space").unwrap();
        assert_eq!(win_ctrl_alt.canonical(), "Ctrl+Alt+Space");

        assert_ne!(
            HotkeySpec::parse_legacy(HotkeyPlatform::MacOs, "Alt+Space").unwrap(),
            HotkeySpec::parse_legacy(HotkeyPlatform::Windows, "Alt+Space").unwrap()
        );
        assert_ne!(
            HotkeySpec::parse_legacy(HotkeyPlatform::MacOs, "Command+Space").unwrap(),
            HotkeySpec::parse_legacy(HotkeyPlatform::Windows, "Command+Space").unwrap()
        );
        assert!(HotkeySpec::parse_legacy(HotkeyPlatform::MacOs, "Space").is_err());
        assert!(HotkeySpec::parse_legacy(HotkeyPlatform::Windows, "Ctrl+A+B").is_err());
    }

    #[test]
    fn supported_keys_round_trip_in_escaped_and_native_tokens() {
        for (platform, text, expected) in [
            (HotkeyPlatform::Windows, "Ctrl+`", "Ctrl+`"),
            (HotkeyPlatform::Windows, "Ctrl+Space", "Ctrl+Space"),
            (HotkeyPlatform::Windows, "Ctrl+F12", "Ctrl+F12"),
            (HotkeyPlatform::MacOs, "Command+`", "Command+`"),
            (HotkeyPlatform::MacOs, "Command+Space", "Command+Space"),
            (HotkeyPlatform::MacOs, "Command+F12", "Command+F12"),
        ] {
            let spec = HotkeySpec::parse(platform, text).unwrap();
            assert_eq!(spec.canonical(), expected);
            assert_eq!(HotkeySpec::parse(platform, expected).unwrap(), spec);
        }
        assert!(HotkeySpec::parse(HotkeyPlatform::Windows, "Ctrl+F13").is_err());
        assert!(HotkeySpec::parse(HotkeyPlatform::MacOs, "Command+Space").is_ok());
        assert_eq!(
            HotkeySpec::default_for(HotkeyPlatform::Windows).canonical(),
            "Alt+Space"
        );
        assert_eq!(
            HotkeySpec::default_for(HotkeyPlatform::MacOs).canonical(),
            "Option+Space"
        );
        assert_eq!(
            HotkeyCaptureEvent::Captured(HotkeySpec::default_windows()),
            HotkeyCaptureEvent::Captured(HotkeySpec::default_alt_space())
        );
        assert_ne!(
            HotkeyCaptureEvent::Cancelled,
            HotkeyCaptureEvent::Captured(HotkeySpec::default_windows())
        );
    }
}
