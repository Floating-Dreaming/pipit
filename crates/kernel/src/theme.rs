use pipit_protocol::UiThemePalette;

use crate::plugin_packages::{InstalledPlugin, PluginThemeSpec, ThemeBase};

/// Minimum panel opacity in frosted/glass modes so underlying desktop text
/// never bleeds muddily through the software-rendered window (which has no
/// OS backdrop blur).
pub const MIN_READABLE_PANEL_ALPHA: u8 = 0xF6;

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
    pub icon_kind: &'static str,
    pub icon_text: &'static str,
}

const BUILTIN_THEMES: [BuiltinThemeDescriptor; 4] = [
    BuiltinThemeDescriptor {
        id: "builtin.default",
        name: "Pipit 默认",
        description: "曜石深灰 / 瓷白浅色，极细分隔与克制蓝色强调",
        base: ThemeBase::Dark,
        accent: 0xFF3B82F6,
        preview_bg: 0xFF181A20,
        icon_kind: "theme",
        icon_text: "默",
    },
    BuiltinThemeDescriptor {
        id: "builtin.liquid-ice",
        name: "冰川蓝 Glacier",
        description: "北欧深海藏青 / 极简冰雾白，清透天青强调",
        base: ThemeBase::Dark,
        accent: 0xFF38BDF8,
        preview_bg: 0xFF111927,
        icon_kind: "theme-ice",
        icon_text: "冰",
    },
    BuiltinThemeDescriptor {
        id: "builtin.midnight-iris",
        name: "午夜紫晶 Midnight Iris",
        description: "低饱和暮紫炭灰 / 浅雾薰衣草，沉静耐看",
        base: ThemeBase::Dark,
        accent: 0xFF8B5CF6,
        preview_bg: 0xFF171421,
        icon_kind: "theme-iris",
        icon_text: "紫",
    },
    BuiltinThemeDescriptor {
        id: "builtin.warm-paper",
        name: "暖纸米白 Warm Paper",
        description: "温润宣纸米白与暖棕琥珀强调，柔和无眩光",
        base: ThemeBase::Light,
        accent: 0xFFD97706,
        preview_bg: 0xFFFAF6F0,
        icon_kind: "theme-warm",
        icon_text: "暖",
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

fn enforce_min_alpha(argb: u32, min_alpha: u8) -> u32 {
    let current = ((argb >> 24) & 0xFF) as u8;
    with_alpha(argb, current.max(min_alpha))
}

fn blend_rgb(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let ar = ((a >> 16) & 0xFF) as f32;
    let ag = ((a >> 8) & 0xFF) as f32;
    let ab = (a & 0xFF) as f32;
    let br = ((b >> 16) & 0xFF) as f32;
    let bg = ((b >> 8) & 0xFF) as f32;
    let bb = (b & 0xFF) as f32;
    let r = (ar * inv + br * t).round() as u32;
    let g = (ag * inv + bg * t).round() as u32;
    let bl = (ab * inv + bb * t).round() as u32;
    0xFF00_0000 | (r << 16) | (g << 8) | bl
}

fn dark_base(glass: bool) -> UiThemePalette {
    let bg_alpha = if glass { 0xF8 } else { 0xFF };
    let bg_bottom_alpha = if glass { 0xFC } else { 0xFF };
    UiThemePalette {
        is_light: false,
        liquid_glass: glass,
        frosted: true,
        shadow: true,
        panel_bg: with_alpha(0x181A20, bg_alpha),
        panel_bg_bottom: with_alpha(0x14161B, bg_bottom_alpha),
        sidebar_bg: 0xFF13151A,
        header_bg: 0xFF181A20,
        footer_bg: 0xFF14161B,
        card_bg: 0xFF1E2129,
        card_hover: 0xFF252933,
        card_border: 0x10FFFFFF,
        input_bg: 0xFF20242D,
        input_border: 0x1AFFFFFF,
        row_selected: 0x263B82F6,
        row_hover: 0x0FFFFFFF,
        pill_bg: 0x12FFFFFF,
        pill_active_bg: 0x263B82F6,
        pill_active_border: 0x5C60A5FA,
        popup_bg: 0xFF1E2129,
        panel_border: if glass { 0x22FFFFFF } else { 0x18FFFFFF },
        divider: 0x0CFFFFFF,
        glass_rim_top: 0x2CFFFFFF,
        glass_rim_bottom: 0x0CFFFFFF,
        glass_sheen: 0x0EFFFFFF,
        shadow_color: 0xCC000000,
        text_primary: 0xFFF1F5F9,
        text_secondary: 0xFF9CA3AF,
        text_muted: 0xFF6B7280,
        accent: 0xFF3B82F6,
        accent_hover: 0xFF2563EB,
        accent_text: 0xFF7CB4FF,
        accent_soft: 0x203B82F6,
        danger_bg: 0x22EF4444,
        danger_hover: 0x36EF4444,
        danger_border: 0x44EF4444,
        danger_text: 0xFFFCA5A5,
        success_text: 0xFF4ADE80,
        warning_text: 0xFFFBBF24,
        scrollbar_thumb: 0x00FFFFFF,
        scrollbar_thumb_hover: 0x00FFFFFF,
        panel_radius: if glass { 16.0 } else { 12.0 },
        row_radius: 8.0,
    }
}

fn light_base(glass: bool) -> UiThemePalette {
    let bg_alpha = if glass { 0xFA } else { 0xFF };
    let bg_bottom_alpha = if glass { 0xFD } else { 0xFF };
    UiThemePalette {
        is_light: true,
        liquid_glass: glass,
        frosted: true,
        shadow: true,
        panel_bg: with_alpha(0xF8F9FB, bg_alpha),
        panel_bg_bottom: with_alpha(0xF3F5F8, bg_bottom_alpha),
        sidebar_bg: 0xFFF0F2F6,
        header_bg: 0xFFF8F9FB,
        footer_bg: 0xFFF2F4F8,
        card_bg: 0xFFFFFFFF,
        card_hover: 0xFFF4F6FA,
        card_border: 0x0E0F172A,
        input_bg: 0xFFFFFFFF,
        input_border: 0x180F172A,
        row_selected: 0x162563EB,
        row_hover: 0x0A0F172A,
        pill_bg: 0x0B0F172A,
        pill_active_bg: 0x1A2563EB,
        pill_active_border: 0x482563EB,
        popup_bg: 0xFFFFFFFF,
        panel_border: 0x180F172A,
        divider: 0x0B0F172A,
        glass_rim_top: 0xCCFFFFFF,
        glass_rim_bottom: 0x120F172A,
        glass_sheen: 0x2CFFFFFF,
        shadow_color: 0x520F172A,
        text_primary: 0xFF111827,
        text_secondary: 0xFF4B5563,
        text_muted: 0xFF6B7280,
        accent: 0xFF2563EB,
        accent_hover: 0xFF1D4ED8,
        accent_text: 0xFF1D4ED8,
        accent_soft: 0x142563EB,
        danger_bg: 0x14DC2626,
        danger_hover: 0x24DC2626,
        danger_border: 0x36DC2626,
        danger_text: 0xFFB91C1C,
        success_text: 0xFF047857,
        warning_text: 0xFFB45309,
        scrollbar_thumb: 0x000F172A,
        scrollbar_thumb_hover: 0x000F172A,
        panel_radius: if glass { 16.0 } else { 12.0 },
        row_radius: 8.0,
    }
}

fn derive_surfaces_from_panel(p: &mut UiThemePalette, base_bg: u32) {
    if p.is_light {
        p.sidebar_bg = blend_rgb(base_bg, 0x0F172A, 0.035);
        p.header_bg = blend_rgb(base_bg, 0xFFFFFF, 0.45);
        p.footer_bg = blend_rgb(base_bg, 0x0F172A, 0.03);
        p.card_bg = blend_rgb(base_bg, 0xFFFFFF, 0.88);
        p.card_hover = blend_rgb(base_bg, 0x0F172A, 0.025);
        p.input_bg = 0xFFFFFFFF;
        p.popup_bg = 0xFFFFFFFF;
        p.pill_bg = 0x0B0F172A;
        p.card_border = 0x0E0F172A;
        p.input_border = 0x180F172A;
        p.divider = 0x0B0F172A;
        p.panel_border = 0x180F172A;
    } else {
        p.sidebar_bg = blend_rgb(base_bg, 0x000000, 0.16);
        p.header_bg = base_bg | 0xFF00_0000;
        p.footer_bg = blend_rgb(base_bg, 0x000000, 0.14);
        p.card_bg = blend_rgb(base_bg, 0xFFFFFF, 0.048);
        p.card_hover = blend_rgb(base_bg, 0xFFFFFF, 0.088);
        p.input_bg = blend_rgb(base_bg, 0xFFFFFF, 0.065);
        p.popup_bg = blend_rgb(base_bg, 0xFFFFFF, 0.052);
        p.pill_bg = 0x12FFFFFF;
        p.card_border = 0x10FFFFFF;
        p.input_border = 0x1AFFFFFF;
        p.divider = 0x0CFFFFFF;
        p.panel_border = 0x1FFFFFFF;
    }
}

fn relative_luminance(argb: u32) -> f32 {
    let channel = |shift: u32| {
        let s = ((argb >> shift) & 0xFF) as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn contrast_ratio(fg: u32, bg: u32) -> f32 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (lighter + 0.05) / (darker + 0.05)
}

/// Ensures foreground text stays readable against `bg` by nudging toward
/// high-contrast ink when a custom theme supplies a low-contrast color.
fn ensure_readable_contrast(fg: u32, bg: u32, is_light: bool, min_ratio: f32) -> u32 {
    if contrast_ratio(fg, bg) >= min_ratio {
        return fg;
    }
    let anchor = if is_light { 0xFF0F_172A } else { 0xFFF8_FAFC };
    for step in 1..=8 {
        let candidate = blend_rgb(fg, anchor, (step as f32) / 8.0);
        if contrast_ratio(candidate, bg) >= min_ratio {
            return candidate;
        }
    }
    anchor
}

fn apply_spec_overrides(p: &mut UiThemePalette, spec: &PluginThemeSpec, glass: bool) {
    let min_alpha = if glass {
        MIN_READABLE_PANEL_ALPHA
    } else {
        0xFC
    };
    if let Some(hex) = &spec.accent
        && let Some(c) = parse_hex_argb(hex)
    {
        p.accent = c;
        p.accent_hover = if p.is_light {
            blend_rgb(c, 0x000000, 0.12)
        } else {
            blend_rgb(c, 0xFFFFFF, 0.14)
        };
        p.accent_text = if p.is_light {
            blend_rgb(c, 0x000000, 0.14)
        } else {
            blend_rgb(c, 0xFFFFFF, 0.24)
        };
        p.pill_active_border = with_alpha(c, if p.is_light { 0x48 } else { 0x5C });
        p.pill_active_bg = with_alpha(c, if p.is_light { 0x1A } else { 0x26 });
        p.accent_soft = with_alpha(c, if p.is_light { 0x14 } else { 0x20 });
        p.row_selected = with_alpha(c, if p.is_light { 0x16 } else { 0x26 });
    }
    if let Some(hex) = spec.surface.as_ref().or(spec.panel_bg.as_ref())
        && let Some(c) = parse_hex_argb(hex)
    {
        p.panel_bg = enforce_min_alpha(c, min_alpha);
        derive_surfaces_from_panel(p, c);
    }
    if let Some(hex) = &spec.panel_bg_bottom
        && let Some(c) = parse_hex_argb(hex)
    {
        p.panel_bg_bottom = enforce_min_alpha(c, min_alpha.saturating_add(4));
    }
    if let Some(hex) = &spec.sidebar_bg
        && let Some(c) = parse_hex_argb(hex)
    {
        p.sidebar_bg = enforce_min_alpha(c, 0xFC);
    }
    if let Some(hex) = &spec.card_bg
        && let Some(c) = parse_hex_argb(hex)
    {
        p.card_bg = if (c >> 24) < 0x80 && !p.is_light {
            blend_rgb(p.panel_bg, 0xFFFFFF, 0.05)
        } else if (c >> 24) < 0xF0 && p.is_light {
            with_alpha(c, 0xFC)
        } else {
            c
        };
    }
    if let Some(hex) = spec.text.as_ref().or(spec.text_primary.as_ref())
        && let Some(c) = parse_hex_argb(hex)
    {
        p.text_primary = c;
    }
    if let Some(hex) = &spec.text_secondary
        && let Some(c) = parse_hex_argb(hex)
    {
        p.text_secondary = c;
    }
    if let Some(hex) = &spec.danger
        && let Some(c) = parse_hex_argb(hex)
    {
        p.danger_text = c;
        p.danger_bg = with_alpha(c, if p.is_light { 0x16 } else { 0x22 });
        p.danger_hover = with_alpha(c, if p.is_light { 0x26 } else { 0x36 });
        p.danger_border = with_alpha(c, if p.is_light { 0x38 } else { 0x44 });
    }
    if let Some(hex) = &spec.success
        && let Some(c) = parse_hex_argb(hex)
    {
        p.success_text = c;
    }
    if let Some(hex) = &spec.warning
        && let Some(c) = parse_hex_argb(hex)
    {
        p.warning_text = c;
    }
    if let Some(hex) = &spec.border_color
        && let Some(c) = parse_hex_argb(hex)
    {
        // Keep plugin panel borders subtle instead of jarring solid frames.
        let alpha = ((c >> 24) as u8).min(if p.is_light { 0x28 } else { 0x30 });
        p.panel_border = with_alpha(c, alpha);
    }
    if let Some(hex) = &spec.glass_tint
        && let Some(c) = parse_hex_argb(hex)
    {
        p.glass_sheen = c;
    }
    if let Some(radius) = spec.panel_radius {
        p.panel_radius = f32::from(radius.clamp(10, 20));
    }
    if let Some(radius) = spec.row_radius {
        p.row_radius = f32::from(radius.clamp(4, 14));
    }
    // Contrast guard keeps custom themes legible regardless of user overrides.
    p.text_primary = ensure_readable_contrast(p.text_primary, p.panel_bg, p.is_light, 4.5);
    p.text_secondary = ensure_readable_contrast(p.text_secondary, p.panel_bg, p.is_light, 3.0);
}

/// Mode-independent part of a theme plugin (accent family, glass tint, radii)
/// used when the active 亮色/暗色 mode differs from the theme's declared base.
/// Surface and text overrides belong to the theme's own base and are skipped so
/// the requested light/dark base stays coherent.
fn apply_spec_mode_overrides(p: &mut UiThemePalette, spec: &PluginThemeSpec) {
    if let Some(hex) = &spec.accent
        && let Some(c) = parse_hex_argb(hex)
    {
        p.accent = c;
        p.accent_hover = if p.is_light {
            blend_rgb(c, 0x000000, 0.12)
        } else {
            blend_rgb(c, 0xFFFFFF, 0.14)
        };
        p.accent_text = if p.is_light {
            blend_rgb(c, 0x000000, 0.14)
        } else {
            blend_rgb(c, 0xFFFFFF, 0.24)
        };
        p.pill_active_border = with_alpha(c, if p.is_light { 0x48 } else { 0x5C });
        p.pill_active_bg = with_alpha(c, if p.is_light { 0x1A } else { 0x26 });
        p.accent_soft = with_alpha(c, if p.is_light { 0x14 } else { 0x20 });
        p.row_selected = with_alpha(c, if p.is_light { 0x16 } else { 0x26 });
    }
    if let Some(hex) = &spec.glass_tint
        && let Some(c) = parse_hex_argb(hex)
    {
        p.glass_sheen = c;
    }
    if let Some(radius) = spec.panel_radius {
        p.panel_radius = f32::from(radius.clamp(10, 20));
    }
    if let Some(radius) = spec.row_radius {
        p.row_radius = f32::from(radius.clamp(4, 14));
    }
}

pub fn resolve_theme(
    color_mode: ColorMode,
    liquid_glass: bool,
    frosted: bool,
    shadow: bool,
    active_theme_id: &str,
    installed_plugins: &[InstalledPlugin],
    system_light: bool,
) -> UiThemePalette {
    let want_light = match color_mode {
        ColorMode::Dark => false,
        ColorMode::Light => true,
        ColorMode::System => system_light,
    };

    // Check installed theme plugin first. The 明暗外观 (color mode) decides the
    // base palette for every theme; a plugin theme keeps its full palette when
    // its declared base matches the active mode and falls back to its accent,
    // tint and geometry on the requested base when they differ, so 亮色/暗色
    // works for every theme instead of being pinned to the plugin base.
    if let Some(plugin) = installed_plugins
        .iter()
        .find(|p| p.enabled && p.package.id == active_theme_id && p.package.theme.is_some())
    {
        let spec = plugin.package.theme.as_ref().expect("checked");
        let use_glass = liquid_glass && spec.liquid_glass.unwrap_or(true);
        let spec_light = spec.base == ThemeBase::Light;
        let mut p = if want_light {
            light_base(use_glass)
        } else {
            dark_base(use_glass)
        };
        if spec_light == want_light {
            apply_spec_overrides(&mut p, spec, use_glass);
        } else {
            apply_spec_mode_overrides(&mut p, spec);
        }
        finish_surface_options(&mut p, frosted, shadow);
        return p;
    }

    let mut p = if want_light {
        light_base(liquid_glass)
    } else {
        dark_base(liquid_glass)
    };

    match active_theme_id {
        "builtin.liquid-ice" => {
            if !want_light {
                p.panel_bg = with_alpha(0x111927, if liquid_glass { 0xF8 } else { 0xFF });
                p.panel_bg_bottom = with_alpha(0x0D1420, if liquid_glass { 0xFC } else { 0xFF });
                derive_surfaces_from_panel(&mut p, 0xFF111927);
                p.panel_border = 0x2638BDF8;
                p.glass_sheen = 0x1238BDF8;
                p.text_primary = 0xFFF0F9FF;
                p.text_secondary = 0xFF94A3B8;
                p.text_muted = 0xFF64748B;
                p.accent = 0xFF38BDF8;
                p.accent_hover = 0xFF0EA5E9;
                p.accent_text = 0xFF7DD3FC;
            } else {
                p.panel_bg = with_alpha(0xF4F8FC, if liquid_glass { 0xFA } else { 0xFF });
                p.panel_bg_bottom = with_alpha(0xEDF3FA, if liquid_glass { 0xFD } else { 0xFF });
                derive_surfaces_from_panel(&mut p, 0xFFF4F8FC);
                p.glass_sheen = 0x26BAE6FD;
                p.text_primary = 0xFF0F1F2E;
                p.text_secondary = 0xFF475569;
                p.text_muted = 0xFF64748B;
                p.accent = 0xFF0284C7;
                p.accent_hover = 0xFF0369A1;
                p.accent_text = 0xFF0369A1;
            }
            p.pill_active_border = with_alpha(p.accent, if want_light { 0x48 } else { 0x5C });
            p.pill_active_bg = with_alpha(p.accent, if want_light { 0x1A } else { 0x26 });
            p.accent_soft = with_alpha(p.accent, if want_light { 0x14 } else { 0x20 });
            p.row_selected = with_alpha(p.accent, if want_light { 0x16 } else { 0x26 });
        }
        "builtin.midnight-iris" => {
            if !want_light {
                p.panel_bg = with_alpha(0x171421, if liquid_glass { 0xF8 } else { 0xFF });
                p.panel_bg_bottom = with_alpha(0x120F1B, if liquid_glass { 0xFC } else { 0xFF });
                derive_surfaces_from_panel(&mut p, 0xFF171421);
                p.panel_border = 0x26A78BFA;
                p.glass_sheen = 0x12A78BFA;
                p.text_primary = 0xFFF5F3FF;
                p.text_secondary = 0xFFA8A0C4;
                p.text_muted = 0xFF7B7399;
                p.accent = 0xFF8B5CF6;
                p.accent_hover = 0xFF7C3AED;
                p.accent_text = 0xFFC4B5FD;
            } else {
                p.panel_bg = with_alpha(0xF8F6FC, if liquid_glass { 0xFA } else { 0xFF });
                p.panel_bg_bottom = with_alpha(0xF1EEF9, if liquid_glass { 0xFD } else { 0xFF });
                derive_surfaces_from_panel(&mut p, 0xFFF8F6FC);
                p.glass_sheen = 0x26DDD6FE;
                p.text_primary = 0xFF1E1B2E;
                p.text_secondary = 0xFF544B72;
                p.text_muted = 0xFF6F668E;
                p.accent = 0xFF7C3AED;
                p.accent_hover = 0xFF6D28D9;
                p.accent_text = 0xFF6D28D9;
            }
            p.pill_active_border = with_alpha(p.accent, if want_light { 0x48 } else { 0x5C });
            p.pill_active_bg = with_alpha(p.accent, if want_light { 0x1A } else { 0x26 });
            p.accent_soft = with_alpha(p.accent, if want_light { 0x14 } else { 0x20 });
            p.row_selected = with_alpha(p.accent, if want_light { 0x16 } else { 0x26 });
        }
        "builtin.warm-paper" => {
            if want_light {
                let mut paper = light_base(liquid_glass);
                paper.panel_bg = with_alpha(0xFAF6F0, if liquid_glass { 0xFA } else { 0xFF });
                paper.panel_bg_bottom =
                    with_alpha(0xF3EDE3, if liquid_glass { 0xFD } else { 0xFF });
                derive_surfaces_from_panel(&mut paper, 0xFFFAF6F0);
                paper.sidebar_bg = 0xFFF2ECE2;
                paper.card_bg = 0xFFFFFDFA;
                paper.card_hover = 0xFFF6F1E9;
                paper.card_border = 0x101C1917;
                paper.input_border = 0x1A1C1917;
                paper.divider = 0x0C1C1917;
                paper.panel_border = 0x181C1917;
                paper.glass_sheen = 0x22FEF3C7;
                paper.text_primary = 0xFF1C1917;
                paper.text_secondary = 0xFF57534E;
                paper.text_muted = 0xFF78716C;
                paper.accent = 0xFFD97706;
                paper.accent_hover = 0xFFB45309;
                paper.accent_text = 0xFFB45309;
                paper.pill_active_border = 0x4CD97706;
                paper.pill_active_bg = 0x1CD97706;
                paper.accent_soft = 0x14D97706;
                paper.row_selected = 0x18D97706;
                p = paper;
            } else {
                // 暗色暖纸：炭褐底 + 琥珀强调，与亮色版共享同一组语义 token。
                let mut night = dark_base(liquid_glass);
                night.panel_bg = with_alpha(0x1C1917, if liquid_glass { 0xF8 } else { 0xFF });
                night.panel_bg_bottom =
                    with_alpha(0x14110E, if liquid_glass { 0xFC } else { 0xFF });
                derive_surfaces_from_panel(&mut night, 0xFF1C1917);
                night.sidebar_bg = 0xFF171411;
                night.header_bg = 0xFF1C1917;
                night.footer_bg = 0xFF15120F;
                night.card_bg = 0xFF26221D;
                night.card_hover = 0xFF2E2923;
                night.card_border = 0x14F5EFE6;
                night.input_bg = 0xFF2A2520;
                night.input_border = 0x1FF5EFE6;
                night.popup_bg = 0xFF26221D;
                night.panel_border = if liquid_glass { 0x24F5EFE6 } else { 0x18F5EFE6 };
                night.divider = 0x0FF5EFE6;
                night.glass_sheen = 0x16F59E0B;
                night.text_primary = 0xFFF5EFE6;
                night.text_secondary = 0xFFC9BFB1;
                night.text_muted = 0xFF9A8F80;
                night.accent = 0xFFF59E0B;
                night.accent_hover = 0xFFFBBF24;
                night.accent_text = 0xFFFBBF24;
                night.pill_active_border = 0x66F59E0B;
                night.pill_active_bg = 0x26F59E0B;
                night.accent_soft = 0x24F59E0B;
                night.row_selected = 0x29F59E0B;
                p = night;
            }
        }
        _ => {}
    }

    finish_surface_options(&mut p, frosted, shadow);
    p
}

fn finish_surface_options(palette: &mut UiThemePalette, frosted: bool, shadow: bool) {
    palette.frosted = frosted;
    palette.shadow = shadow;
    if !frosted && !palette.liquid_glass {
        palette.panel_bg = with_alpha(palette.panel_bg, 0xFF);
        palette.panel_bg_bottom = with_alpha(palette.panel_bg_bottom, 0xFF);
        palette.popup_bg = with_alpha(palette.popup_bg, 0xFF);
    } else if !frosted {
        palette.panel_bg = enforce_min_alpha(palette.panel_bg, 0xFC);
        palette.panel_bg_bottom = enforce_min_alpha(palette.panel_bg_bottom, 0xFE);
        palette.popup_bg = with_alpha(palette.popup_bg, 0xFF);
    } else {
        palette.panel_bg = enforce_min_alpha(palette.panel_bg, MIN_READABLE_PANEL_ALPHA);
        palette.panel_bg_bottom = enforce_min_alpha(
            palette.panel_bg_bottom,
            MIN_READABLE_PANEL_ALPHA.saturating_add(4),
        );
    }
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
        let dark = resolve_theme(
            ColorMode::Dark,
            false,
            false,
            true,
            "builtin.default",
            &[],
            true,
        );
        assert!(!dark.is_light);
        assert!(!dark.liquid_glass);
        assert!(!dark.frosted);
        assert_eq!(dark.panel_radius, 12.0);
        assert_eq!(dark.accent, 0xFF3B82F6);
        assert_eq!(dark.panel_bg >> 24, 0xFF);

        let sys_light = resolve_theme(
            ColorMode::System,
            true,
            true,
            true,
            "builtin.default",
            &[],
            true,
        );
        assert!(sys_light.is_light);
        assert!(sys_light.liquid_glass);
        assert_eq!(sys_light.panel_radius, 16.0);
        assert!((sys_light.panel_bg >> 24) as u8 >= MIN_READABLE_PANEL_ALPHA);

        let flat = resolve_theme(
            ColorMode::Dark,
            false,
            false,
            false,
            "builtin.default",
            &[],
            false,
        );
        assert!(!flat.frosted);
        assert!(!flat.shadow);
        assert_eq!(flat.panel_bg >> 24, 0xFF);
    }

    #[test]
    fn installed_theme_plugin_overrides_palette_and_enforces_opacity_floor() {
        let pkg = parse_package(
            "PIPIT-PLUGIN-V2\n[plugin]\nid = com.test.rose\nname = Rose\nversion = 1.0.0\nkind = theme\n[theme]\nbase = light\naccent = #E11D48\npanel_bg = #FFF5F780\npanel_radius = 20\n",
        )
        .unwrap();
        let installed = vec![InstalledPlugin {
            package: pkg,
            enabled: true,
            bundled: false,
            bundled_policy: None,
        }];
        let p = resolve_theme(
            ColorMode::Light,
            true,
            true,
            true,
            "com.test.rose",
            &installed,
            false,
        );
        assert!(p.is_light);
        assert_eq!(p.accent, 0xFFE11D48);
        assert_eq!(p.panel_radius, 20.0);
        assert!((p.panel_bg >> 24) as u8 >= MIN_READABLE_PANEL_ALPHA);

        // 明暗外观 wins over the plugin's declared base: dark mode gets the
        // dark base palette while the theme accent / radius still apply.
        let dark = resolve_theme(
            ColorMode::Dark,
            true,
            true,
            true,
            "com.test.rose",
            &installed,
            false,
        );
        assert!(!dark.is_light);
        assert_eq!(dark.accent, 0xFFE11D48);
        assert_eq!(dark.panel_radius, 20.0);
        assert_ne!(dark.panel_bg, p.panel_bg);
        assert!(
            contrast_ratio(dark.text_primary, dark.panel_bg) >= 4.5,
            "dark fallback keeps readable text"
        );
    }

    #[test]
    fn warm_paper_and_builtin_themes_follow_dark_and_light_modes() {
        for id in [
            "builtin.default",
            "builtin.liquid-ice",
            "builtin.midnight-iris",
            "builtin.warm-paper",
        ] {
            let dark = resolve_theme(ColorMode::Dark, true, true, true, id, &[], false);
            let light = resolve_theme(ColorMode::Light, true, true, true, id, &[], true);
            assert!(!dark.is_light, "{id} dark mode must use the dark base");
            assert!(light.is_light, "{id} light mode must use the light base");
            assert_ne!(
                dark.panel_bg, light.panel_bg,
                "{id} must change palette between dark and light"
            );
            assert!(contrast_ratio(dark.text_primary, dark.panel_bg) >= 4.5);
            assert!(contrast_ratio(light.text_primary, light.panel_bg) >= 4.5);
        }
        let paper_dark = resolve_theme(
            ColorMode::Dark,
            true,
            true,
            true,
            "builtin.warm-paper",
            &[],
            false,
        );
        assert_eq!(paper_dark.accent, 0xFFF59E0B);
        let paper_light = resolve_theme(
            ColorMode::Light,
            true,
            true,
            true,
            "builtin.warm-paper",
            &[],
            true,
        );
        assert_eq!(paper_light.accent, 0xFFD97706);
    }

    #[test]
    fn semantic_theme_v3_slots_and_contrast_guard_work() {
        let pkg = parse_package(
            "PIPIT-PLUGIN-V3\n[plugin]\nid = com.test.semantic\nname = Semantic\nversion = 1.0.0\nkind = theme\n[theme]\nbase = dark\nsurface = #111318\ntext = #1A1D24\naccent = #22C55E\ndanger = #EF4444\nrow_radius = 10\n",
        )
        .unwrap();
        let installed = vec![InstalledPlugin {
            package: pkg,
            enabled: true,
            bundled: false,
            bundled_policy: None,
        }];
        let p = resolve_theme(
            ColorMode::Dark,
            false,
            false,
            false,
            "com.test.semantic",
            &installed,
            false,
        );
        assert_eq!(p.accent, 0xFF22C55E);
        assert_eq!(p.row_radius, 10.0);
        assert_eq!(p.danger_text, 0xFFEF4444);
        assert!(
            contrast_ratio(p.text_primary, p.panel_bg) >= 4.5,
            "contrast guard should lift unreadable low-contrast text"
        );
    }

    #[test]
    fn all_builtin_themes_meet_readability_opacity_floor() {
        for desc in builtin_themes() {
            for mode in [ColorMode::Dark, ColorMode::Light] {
                for glass in [false, true] {
                    let p = resolve_theme(mode, glass, true, true, desc.id, &[], false);
                    assert!(
                        (p.panel_bg >> 24) as u8 >= MIN_READABLE_PANEL_ALPHA,
                        "theme {} ({mode:?}, glass={glass}) too translucent",
                        desc.id
                    );
                }
            }
        }
    }
}
