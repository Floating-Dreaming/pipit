use pipit_ui::UiThemePalette;

use crate::plugin_packages::{InstalledPlugin, PluginThemeSpec, ThemeBase};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorMode {
    Dark,
    Light,
    System,
}

impl ColorMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::System => "system",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Self::Dark),
            "light" => Some(Self::Light),
            "system" | "auto" => Some(Self::System),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BuiltinThemeDescriptor {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub base: ThemeBase,
    pub accent: u32,
    pub preview_bg: u32,
}

const BUILTIN_THEMES: [BuiltinThemeDescriptor; 4] = [
    BuiltinThemeDescriptor {
        id: "builtin.default",
        name: "Pipit 默认",
        description: "克制的深空灰 / 净白系统默认配色",
        base: ThemeBase::Dark,
        accent: 0xFF4C8DFF,
        preview_bg: 0xFF1B1B1F,
    },
    BuiltinThemeDescriptor {
        id: "builtin.liquid-ice",
        name: "液态冰蓝",
        description: "iOS 26 风格冷透玻璃质感，高光青蓝强调色",
        base: ThemeBase::Dark,
        accent: 0xFF4FC3F7,
        preview_bg: 0xFF13202E,
    },
    BuiltinThemeDescriptor {
        id: "builtin.midnight-iris",
        name: "午夜紫晶",
        description: "深邃靛紫底色配柔亮薰衣草紫强调色",
        base: ThemeBase::Dark,
        accent: 0xFFA08CFF,
        preview_bg: 0xFF1A1629,
    },
    BuiltinThemeDescriptor {
        id: "builtin.warm-paper",
        name: "暖纸米白",
        description: "低眩光浅色纸感界面，适合日间阅读",
        base: ThemeBase::Light,
        accent: 0xFFD97706,
        preview_bg: 0xFFF7F4EE,
    },
];

pub fn builtin_themes() -> &'static [BuiltinThemeDescriptor] {
    &BUILTIN_THEMES
}

pub fn parse_hex_argb(hex: &str) -> Option<u32> {
    let raw = hex.strip_prefix('#')?;
    if raw.len() == 6 {
        let rgb = u32::from_str_radix(raw, 16).ok()?;
        Some(0xFF00_0000 | rgb)
    } else if raw.len() == 8 {
        let rgba = u32::from_str_radix(raw, 16).ok()?;
        let r = (rgba >> 24) & 0xFF;
        let g = (rgba >> 16) & 0xFF;
        let b = (rgba >> 8) & 0xFF;
        let a = rgba & 0xFF;
        Some((a << 24) | (r << 16) | (g << 8) | b)
    } else {
        None
    }
}

fn with_alpha(argb: u32, alpha: u8) -> u32 {
    (argb & 0x00FF_FFFF) | (u32::from(alpha) << 24)
}

fn dark_base(glass: bool) -> UiThemePalette {
    let bg_alpha = if glass { 0xD2 } else { 0xFA };
    let bg_bottom_alpha = if glass { 0xDE } else { 0xFA };
    UiThemePalette {
        is_light: false,
        liquid_glass: glass,
        panel_bg: with_alpha(0x18191E, bg_alpha),
        panel_bg_bottom: with_alpha(0x121318, bg_bottom_alpha),
        sidebar_bg: if glass { 0xB814151A } else { 0xF515161A },
        header_bg: if glass { 0x801C1E26 } else { 0xFF18181C },
        footer_bg: if glass { 0x9014151B } else { 0xFF17171B },
        card_bg: if glass { 0x16FFFFFF } else { 0x08FFFFFF },
        card_hover: if glass { 0x22FFFFFF } else { 0x10FFFFFF },
        card_border: if glass { 0x28FFFFFF } else { 0x14FFFFFF },
        input_bg: if glass { 0x88101218 } else { 0xFF131317 },
        input_border: if glass { 0x30FFFFFF } else { 0x1FFFFFFF },
        row_selected: if glass { 0x26FFFFFF } else { 0x18FFFFFF },
        row_hover: if glass { 0x14FFFFFF } else { 0x0CFFFFFF },
        pill_bg: if glass { 0x18FFFFFF } else { 0x0FFFFFFF },
        pill_active_bg: 0x384C8DFF,
        pill_active_border: 0xFF6AA2FF,
        popup_bg: if glass { 0xE622252E } else { 0xF7232329 },
        panel_border: if glass { 0x3CFFFFFF } else { 0x1CFFFFFF },
        divider: if glass { 0x20FFFFFF } else { 0x10FFFFFF },
        glass_rim_top: 0x58FFFFFF,
        glass_rim_bottom: 0x18FFFFFF,
        glass_sheen: 0x18FFFFFF,
        shadow_color: if glass { 0x90000000 } else { 0xA8000000 },
        text_primary: 0xFFF2F3F7,
        text_secondary: 0xFFB0B4C2,
        text_muted: 0xFF7B8090,
        accent: 0xFF4C8DFF,
        accent_hover: 0xFF5F9BFF,
        accent_text: 0xFF96C0FF,
        accent_soft: 0x244C8DFF,
        danger_bg: 0x28FF5C52,
        danger_hover: 0x42FF5C52,
        danger_border: 0x60FF6B5E,
        danger_text: 0xFFFFB2AB,
        success_text: 0xFF6FDCB0,
        warning_text: 0xFFF6C470,
        scrollbar_thumb: if glass { 0x48FFFFFF } else { 0x36FFFFFF },
        scrollbar_thumb_hover: if glass { 0x7AFFFFFF } else { 0x64FFFFFF },
        panel_radius: if glass { 20.0 } else { 13.0 },
        row_radius: if glass { 11.0 } else { 8.0 },
    }
}

fn light_base(glass: bool) -> UiThemePalette {
    let bg_alpha = if glass { 0xDC } else { 0xFA };
    let bg_bottom_alpha = if glass { 0xE6 } else { 0xFA };
    UiThemePalette {
        is_light: true,
        liquid_glass: glass,
        panel_bg: with_alpha(0xF8FAFC, bg_alpha),
        panel_bg_bottom: with_alpha(0xEDF1F7, bg_bottom_alpha),
        sidebar_bg: if glass { 0xB8F1F4F9 } else { 0xF5EFF2F7 },
        header_bg: if glass { 0x99FFFFFF } else { 0xFFF5F7FA },
        footer_bg: if glass { 0xAAEEF1F6 } else { 0xFFF0F2F6 },
        card_bg: if glass { 0xB8FFFFFF } else { 0xFFFFFFFF },
        card_hover: if glass { 0xDCFFFFFF } else { 0xFFF3F6FA },
        card_border: if glass { 0x220F172A } else { 0x180F172A },
        input_bg: if glass { 0xCCFFFFFF } else { 0xFFFFFFFF },
        input_border: if glass { 0x280F172A } else { 0x220F172A },
        row_selected: if glass { 0x1F0F172A } else { 0x140F172A },
        row_hover: if glass { 0x0E0F172A } else { 0x090F172A },
        pill_bg: if glass { 0x99FFFFFF } else { 0x100F172A },
        pill_active_bg: 0x242563EB,
        pill_active_border: 0xFF3B82F6,
        popup_bg: if glass { 0xEEF8FAFC } else { 0xFFF9FAFC },
        panel_border: if glass { 0xB0FFFFFF } else { 0x200F172A },
        divider: 0x140F172A,
        glass_rim_top: 0xD8FFFFFF,
        glass_rim_bottom: 0x2A0F172A,
        glass_sheen: 0x52FFFFFF,
        shadow_color: if glass { 0x440F172A } else { 0x380F172A },
        text_primary: 0xFF141821,
        text_secondary: 0xFF475569,
        text_muted: 0xFF64748B,
        accent: 0xFF2563EB,
        accent_hover: 0xFF3B82F6,
        accent_text: 0xFF1D4ED8,
        accent_soft: 0x1A2563EB,
        danger_bg: 0x1ADC2626,
        danger_hover: 0x2EDC2626,
        danger_border: 0x44DC2626,
        danger_text: 0xFFB91C1C,
        success_text: 0xFF047857,
        warning_text: 0xFFB45309,
        scrollbar_thumb: 0x300F172A,
        scrollbar_thumb_hover: 0x5A0F172A,
        panel_radius: if glass { 20.0 } else { 13.0 },
        row_radius: if glass { 11.0 } else { 8.0 },
    }
}

fn apply_spec_overrides(p: &mut UiThemePalette, spec: &PluginThemeSpec, glass: bool) {
    if let Some(hex) = &spec.accent
        && let Some(c) = parse_hex_argb(hex)
    {
        p.accent = c;
        p.accent_hover = c;
        p.accent_text = c;
        p.pill_active_border = c;
        p.pill_active_bg = with_alpha(c, if p.is_light { 0x26 } else { 0x3C });
        p.accent_soft = with_alpha(c, 0x24);
    }
    if let Some(hex) = &spec.panel_bg
        && let Some(c) = parse_hex_argb(hex)
    {
        p.panel_bg = if glass && ((c >> 24) == 0xFF) {
            with_alpha(c, if p.is_light { 0xDC } else { 0xD2 })
        } else {
            c
        };
    }
    if let Some(hex) = &spec.panel_bg_bottom
        && let Some(c) = parse_hex_argb(hex)
    {
        p.panel_bg_bottom = if glass && ((c >> 24) == 0xFF) {
            with_alpha(c, if p.is_light { 0xE6 } else { 0xDE })
        } else {
            c
        };
    }
    if let Some(hex) = &spec.sidebar_bg
        && let Some(c) = parse_hex_argb(hex)
    {
        p.sidebar_bg = c;
    }
    if let Some(hex) = &spec.card_bg
        && let Some(c) = parse_hex_argb(hex)
    {
        p.card_bg = c;
    }
    if let Some(hex) = &spec.text_primary
        && let Some(c) = parse_hex_argb(hex)
    {
        p.text_primary = c;
    }
    if let Some(hex) = &spec.text_secondary
        && let Some(c) = parse_hex_argb(hex)
    {
        p.text_secondary = c;
    }
    if let Some(hex) = &spec.border_color
        && let Some(c) = parse_hex_argb(hex)
    {
        p.panel_border = c;
    }
    if let Some(hex) = &spec.glass_tint
        && let Some(c) = parse_hex_argb(hex)
    {
        p.glass_sheen = c;
    }
    if let Some(radius) = spec.panel_radius {
        p.panel_radius = f32::from(radius.clamp(10, 24));
    }
}

pub fn resolve_theme(
    color_mode: ColorMode,
    liquid_glass: bool,
    active_theme_id: &str,
    installed_plugins: &[InstalledPlugin],
    system_light: bool,
) -> UiThemePalette {
    let want_light = match color_mode {
        ColorMode::Dark => false,
        ColorMode::Light => true,
        ColorMode::System => system_light,
    };

    // Check installed theme plugin first.
    if let Some(plugin) = installed_plugins
        .iter()
        .find(|p| p.enabled && p.package.id == active_theme_id && p.package.theme.is_some())
    {
        let spec = plugin.package.theme.as_ref().expect("checked");
        let use_glass = liquid_glass && spec.liquid_glass.unwrap_or(true);
        let mut p = if spec.base == ThemeBase::Light {
            light_base(use_glass)
        } else {
            dark_base(use_glass)
        };
        apply_spec_overrides(&mut p, spec, use_glass);
        return p;
    }

    let mut p = if want_light {
        light_base(liquid_glass)
    } else {
        dark_base(liquid_glass)
    };

    match active_theme_id {
        "builtin.liquid-ice" => {
            p.accent = if want_light { 0xFF0284C7 } else { 0xFF4FC3F7 };
            p.accent_hover = if want_light { 0xFF0EA5E9 } else { 0xFF72D2FB };
            p.accent_text = if want_light { 0xFF0369A1 } else { 0xFF8BE0FF };
            p.pill_active_border = p.accent;
            p.pill_active_bg = with_alpha(p.accent, 0x30);
            p.accent_soft = with_alpha(p.accent, 0x22);
            if !want_light {
                p.panel_bg = with_alpha(0x111E2B, if liquid_glass { 0xCE } else { 0xFA });
                p.panel_bg_bottom = with_alpha(0x0B1520, if liquid_glass { 0xDC } else { 0xFA });
                p.sidebar_bg = if liquid_glass { 0xB40E1824 } else { 0xF50E1824 };
                p.glass_sheen = 0x227BD8FF;
            } else {
                p.panel_bg = with_alpha(0xEFF8FF, if liquid_glass { 0xDC } else { 0xFA });
                p.panel_bg_bottom = with_alpha(0xE1F1FC, if liquid_glass { 0xE6 } else { 0xFA });
                p.glass_sheen = 0x58BAE6FD;
            }
        }
        "builtin.midnight-iris" => {
            p.accent = if want_light { 0xFF7C3AED } else { 0xFFA08CFF };
            p.accent_hover = if want_light { 0xFF8B5CF6 } else { 0xFFB5A4FF };
            p.accent_text = if want_light { 0xFF6D28D9 } else { 0xFFC5B8FF };
            p.pill_active_border = p.accent;
            p.pill_active_bg = with_alpha(p.accent, 0x32);
            p.accent_soft = with_alpha(p.accent, 0x24);
            if !want_light {
                p.panel_bg = with_alpha(0x191527, if liquid_glass { 0xD0 } else { 0xFA });
                p.panel_bg_bottom = with_alpha(0x120F1E, if liquid_glass { 0xDE } else { 0xFA });
                p.sidebar_bg = if liquid_glass { 0xB6141122 } else { 0xF5141122 };
                p.glass_sheen = 0x20C4B5FD;
            }
        }
        "builtin.warm-paper" => {
            let mut paper = light_base(liquid_glass);
            paper.panel_bg = with_alpha(0xFAF7F2, if liquid_glass { 0xE0 } else { 0xFC });
            paper.panel_bg_bottom = with_alpha(0xF1ECE3, if liquid_glass { 0xE8 } else { 0xFC });
            paper.sidebar_bg = if liquid_glass { 0xC4F1ECE3 } else { 0xF8EEE8DD };
            paper.accent = 0xFFD97706;
            paper.accent_hover = 0xFFF59E0B;
            paper.accent_text = 0xFFB45309;
            paper.pill_active_border = 0xFFD97706;
            paper.pill_active_bg = 0x26D97706;
            paper.accent_soft = 0x1CD97706;
            p = paper;
        }
        _ => {}
    }

    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_packages::parse_package;

    #[test]
    fn parses_hex_rgb_and_rgba() {
        assert_eq!(parse_hex_argb("#4C8DFF"), Some(0xFF4C8DFF));
        assert_eq!(parse_hex_argb("#11223380"), Some(0x80112233));
        assert_eq!(parse_hex_argb("nope"), None);
    }

    #[test]
    fn resolves_dark_light_system_and_glass() {
        let dark = resolve_theme(ColorMode::Dark, false, "builtin.default", &[], true);
        assert!(!dark.is_light);
        assert!(!dark.liquid_glass);
        assert_eq!(dark.panel_radius, 13.0);

        let sys_light = resolve_theme(ColorMode::System, true, "builtin.default", &[], true);
        assert!(sys_light.is_light);
        assert!(sys_light.liquid_glass);
        assert_eq!(sys_light.panel_radius, 20.0);
    }

    #[test]
    fn installed_theme_plugin_overrides_palette() {
        let pkg = parse_package(
            "PIPIT-PLUGIN-V2\n[plugin]\nid = com.test.rose\nname = Rose\nversion = 1.0.0\nkind = theme\n[theme]\nbase = light\naccent = #E11D48\npanel_radius = 22\n",
        )
        .unwrap();
        let installed = vec![InstalledPlugin {
            package: pkg,
            enabled: true,
        }];
        let p = resolve_theme(ColorMode::Dark, true, "com.test.rose", &installed, false);
        assert!(p.is_light);
        assert_eq!(p.accent, 0xFFE11D48);
        assert_eq!(p.panel_radius, 22.0);
    }
}
