//! 设计令牌：颜色、间距、圆角、字阶取自 gpui 壳 `design/` 的语义角色。

use clippi_core::core::settings::AppSettings;
use nsh_core::prelude::{Rgba, rgb, rgba};

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub air: Rgba,
    pub layer: Rgba,
    pub flyout: Rgba,
    pub stroke: Rgba,
    pub hover: Rgba,
    pub selected: Rgba,
    pub ink: Rgba,
    pub ink_2: Rgba,
    pub ink_3: Rgba,
    pub accent: Rgba,
    pub accent_soft: Rgba,
    pub on_accent: Rgba,
    pub danger: Rgba,
    pub fav: Rgba,
    pub pin: Rgba,
    pub ok: Rgba,
    pub warn: Rgba,
    pub tag_bg: Rgba,
    pub tag_ink: Rgba,
}

pub fn effective_theme(settings: &AppSettings) -> bool {
    match settings.theme.as_str() {
        "light" => false,
        "dark" => true,
        _ => clippi_core::core::settings::is_system_dark_mode(),
    }
}

pub fn effective_language(settings: &AppSettings) -> String {
    if settings.language.is_empty() {
        clippi_core::core::settings::detect_system_language()
    } else {
        settings.language.clone()
    }
}

fn accent(settings: &AppSettings, dark: bool) -> (u8, u8, u8) {
    if settings.theme_color == "system"
        && let Some(rgb) = clippi_core::platform::accent::read_system_accent()
    {
        return rgb;
    }
    if dark {
        (123, 162, 255)
    } else {
        (32, 127, 255)
    }
}

pub fn palette(settings: &AppSettings, dark: bool) -> Palette {
    let (r, g, b) = accent(settings, dark);
    let accent =
        nsh_core::prelude::rgba((r as u32) << 24 | (g as u32) << 16 | (b as u32) << 8 | 0xff);
    if dark {
        Palette {
            dark: true,
            air: rgb(0x1C1D21),
            layer: rgba(0xFFFFFF12),
            flyout: rgb(0x26272C),
            stroke: rgba(0xFFFFFF1F),
            hover: rgba(0xFFFFFF14),
            selected: rgba(0xFFFFFF24),
            ink: rgb(0xF1F2F6),
            ink_2: rgb(0xA9ADBB),
            ink_3: rgb(0x6F7384),
            accent,
            accent_soft: rgba(0xFFFFFF24),
            on_accent: if r > 190 && g > 190 && b > 190 {
                rgb(0x111114)
            } else {
                rgb(0xFFFFFF)
            },
            danger: rgb(0xFF6A5C),
            fav: rgb(0xD9A55D),
            pin: rgb(0xC3A6F0),
            ok: rgb(0x3FB950),
            warn: rgb(0xE0A84B),
            tag_bg: rgba(0xFFFFFF1A),
            tag_ink: rgb(0xD7DAE3),
        }
    } else {
        Palette {
            dark: false,
            air: rgb(0xF3F4F6),
            layer: rgba(0xFFFFFFEB),
            flyout: rgb(0xFFFFFF),
            stroke: rgba(0x1111141F),
            hover: rgba(0x1111140D),
            selected: rgba(0x11111414),
            ink: rgb(0x111114),
            ink_2: rgb(0x63636A),
            ink_3: rgb(0x9C9CA3),
            accent,
            accent_soft: rgba((r as u32) << 24 | (g as u32) << 16 | (b as u32) << 8 | 0x1F),
            on_accent: if r > 190 && g > 190 && b > 190 {
                rgb(0x111114)
            } else {
                rgb(0xFFFFFF)
            },
            danger: rgb(0xC42B1C),
            fav: rgb(0xB07A2E),
            pin: rgb(0x8764B8),
            ok: rgb(0x1A7F37),
            warn: rgb(0xB7791F),
            tag_bg: rgba(0x1111140F),
            tag_ink: rgb(0x4C4C55),
        }
    }
}

pub fn font_scale(settings: &AppSettings) -> f32 {
    settings
        .font_size_scale
        .map(|scale| scale.clamp(0.85, 1.5))
        .unwrap_or(1.0)
}

/// 常用圆角（与 gpui `Radius` 同档）。
pub mod radius {
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 10.0;
    pub const LG: f32 = 14.0;
    pub const PILL: f32 = 999.0;
}

/// 间距（4pt 网格）。
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
}
