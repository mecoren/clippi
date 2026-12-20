//! 控件层：页面只通过这里的原语拼装控件，不写控件级样式；颜色 / 圆角 / 间距只取 `theme` 令牌。

pub mod icons;

use rune::{Color, El, Icon, TextStyle, Tx, el, icon, text};

use crate::theme::{Palette, Typography, mix, radius};

/// 标题栏圆钮边长（与 gpui 壳 `Ctrl::Input` 同档）。
pub const TITLEBAR_BTN: f32 = 28.0;
/// 搜索框高度。
pub const SEARCH_HEIGHT: f32 = 30.0;
/// 筛选胶囊高度（gpui 壳 `Ctrl::Chip` 22，按新字阶上调）。
pub const FILTER_CHIP_HEIGHT: f32 = 24.0;
/// 底栏高度。
pub const BOTTOM_BAR_HEIGHT: f32 = 28.0;

/// 带色图标。
pub fn glyph(ic: &'static Icon, size: f32, color: Color) -> El {
    icon(ic, size).color(color)
}

/// 常用文本：`text(content).font(style).color(color)`。
pub fn label(content: impl Into<String>, style: TextStyle, color: Color) -> El {
    text(content.into()).font(style).color(color)
}

/// 标题栏玻璃圆钮：28×28 圆形、悬浮玻璃底 + 1px 亮边；`active` 时图标用 `active_color`、底走淡强调底。
///
/// 图标钮必须有可访问名称（`label` / `help`）。
pub fn glass_round_button<S: 'static>(
    p: &Palette,
    key: impl Into<String>,
    ic: &'static Icon,
    name: impl Into<String>,
    active: bool,
    active_color: Color,
    on_press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let name: String = name.into();
    el().key(key.into())
        .role("button")
        .label(name.clone())
        .help(name)
        .focusable(true)
        .size(TITLEBAR_BTN, TITLEBAR_BTN)
        .radius(radius::PILL)
        .center()
        .fill(if active { p.accent_soft() } else { p.glass })
        .border(
            1.0,
            if active {
                mix(p.glass_rim, active_color, 0.35)
            } else {
                p.glass_rim
            },
        )
        .hover_fill(p.glass_hover)
        .press_fill(p.glass_press)
        .on_press(on_press)
        .child(glyph(ic, 15.0, if active { active_color } else { p.ink }))
}

/// 筛选胶囊：24 高、胶囊圆角；激活 = 强调色 15% 淡底 + 强调色文字与图标，未激活 = `titanium` 文字。
///
/// `label` 为 `None` 时只画图标（窄宽度退化形态，`tooltip` 仍给出完整名称）。
#[allow(clippy::too_many_arguments)] // 原语：key / 图标 / 文案 / 激活 / 提示 / 动作。
pub fn filter_chip<S: 'static>(
    p: &Palette,
    t: &Typography,
    key: impl Into<String>,
    ic: &'static Icon,
    caption: Option<&str>,
    active: bool,
    tooltip: &str,
    on_press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let fg = if active { p.accent } else { p.titanium };
    let mut chip = el()
        .key(key.into())
        .role("button")
        .label(tooltip.to_owned())
        .help(tooltip.to_owned())
        .checked(active)
        .focusable(true)
        .h(FILTER_CHIP_HEIGHT)
        .px(8.0)
        .gap(4.0)
        .center_y()
        .radius(radius::PILL)
        .fill(if active { p.accent_soft() } else { p.glass })
        .border(
            1.0,
            if active {
                mix(p.glass_rim, p.accent, 0.25)
            } else {
                p.glass_rim
            },
        )
        .hover_fill(if active {
            p.accent_soft()
        } else {
            p.glass_hover
        })
        .press_fill(p.glass_press)
        .on_press(on_press)
        .child(glyph(ic, 13.0, fg));
    if let Some(caption) = caption {
        chip = chip.child(label(caption, t.caption, fg));
    }
    chip
}

/// 小图标钮（面板标题栏 / 卡片工具条）：20×20、圆角 SM、悬浮弱底、可访问名称必填。
pub fn glyph_button<S: 'static>(
    p: &Palette,
    key: impl Into<String>,
    ic: &'static Icon,
    name: impl Into<String>,
    on_press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let name: String = name.into();
    el().key(key.into())
        .role("button")
        .label(name.clone())
        .help(name)
        .focusable(true)
        .size(20.0, 20.0)
        .radius(radius::SM)
        .center()
        .hover_fill(p.on_card(p.hover))
        .press_fill(p.press)
        .on_press(on_press)
        .child(glyph(ic, 13.0, p.titanium))
}

/// 卡片面上的弱胶囊（标签、计数等）：18 高、胶囊圆角、`tag_bg` 底 + `titanium` 字。
pub fn meta_pill(p: &Palette, t: &Typography, content: impl Into<String>, fg: Color) -> El {
    el().h(18.0)
        .px(6.0)
        .center()
        .radius(radius::PILL)
        .fill(p.tag_bg)
        .child(label(content, t.caption, fg))
}

/// 卡片面（内容层 · Level 1）：`air` 上叠近透明白卡 + 1px hairline 描边。
pub fn card_surface(p: &Palette) -> El {
    el().fill(p.card()).border(1.0, p.hairline)
}
