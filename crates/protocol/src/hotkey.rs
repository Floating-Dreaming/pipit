//! Platform-independent specification for configurable global hotkeys.

/// Key supported by Pipit's configurable global hotkey.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// Platform-independent specification for a global hotkey chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeySpec {
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub win: bool,
    pub key: HotkeyKey,
}

impl Default for HotkeySpec {
    fn default() -> Self {
        Self::default_alt_space()
    }
}

impl HotkeySpec {
    pub const fn default_alt_space() -> Self {
        Self {
            alt: true,
            ctrl: false,
            shift: false,
            win: false,
            key: HotkeyKey::Space,
        }
    }

    pub const fn fallback_ctrl_alt_space() -> Self {
        Self {
            alt: true,
            ctrl: true,
            shift: false,
            win: false,
            key: HotkeyKey::Space,
        }
    }

    pub fn is_valid(&self) -> bool {
        self.alt || self.ctrl || self.shift || self.win
    }

    pub fn label(&self) -> String {
        let mut parts = Vec::with_capacity(5);
        if self.ctrl {
            parts.push("Ctrl".to_owned());
        }
        if self.alt {
            parts.push("Alt".to_owned());
        }
        if self.shift {
            parts.push("Shift".to_owned());
        }
        if self.win {
            parts.push("Win".to_owned());
        }
        parts.push(self.key.label());
        parts.join("+")
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut alt = false;
        let mut ctrl = false;
        let mut shift = false;
        let mut win = false;
        let mut key = None;

        for raw in text.split('+') {
            let token = raw.trim();
            if token.is_empty() {
                continue;
            }
            match token.to_ascii_uppercase().as_str() {
                "CTRL" | "CONTROL" => ctrl = true,
                "ALT" => alt = true,
                "SHIFT" => shift = true,
                "WIN" | "SUPER" | "META" => win = true,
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
        let spec = Self {
            alt,
            ctrl,
            shift,
            win,
            key,
        };
        if !spec.is_valid() {
            return Err("快捷键至少需要一个修饰键（Ctrl、Alt、Shift 或 Win）".to_owned());
        }
        Ok(spec)
    }
}

#[cfg(test)]
mod tests {
    use super::{HotkeyKey, HotkeySpec};

    #[test]
    fn hotkey_spec_defaults_and_labels() {
        assert_eq!(HotkeySpec::default_alt_space().label(), "Alt+Space");
        assert_eq!(
            HotkeySpec::fallback_ctrl_alt_space().label(),
            "Ctrl+Alt+Space"
        );
    }

    #[test]
    fn hotkey_spec_parsing_validates_modifiers_and_keys() {
        let parsed = HotkeySpec::parse("alt + q").unwrap();
        assert!(parsed.alt && !parsed.ctrl && parsed.key == HotkeyKey::Letter('Q'));
        assert_eq!(parsed.label(), "Alt+Q");
        assert!(HotkeySpec::parse("Space").is_err());
        assert!(HotkeySpec::parse("Ctrl+Alt").is_err());
        assert!(HotkeySpec::parse("Ctrl+A+B").is_err());
        assert!(HotkeySpec::parse("Ctrl+F13").is_err());
        assert_eq!(HotkeySpec::parse("Ctrl+`").unwrap().label(), "Ctrl+`");
    }
}
