//! 无业务控件原语：按钮、胶囊、图标钮、分割线、卡片容器与文本辅助。

use nsh_core::prelude::*;

use crate::theme::{Palette, radius, space};

pub fn text_primary(p: &Palette, scale: f32, size: f32, value: impl Into<String>) -> Text {
    text(value.into())
        .text_size(px(size * scale))
        .text_color(p.ink)
}

pub fn caption(p: &Palette, scale: f32, value: impl Into<String>) -> Text {
    text(value.into())
        .text_size(px(11.0 * scale))
        .text_color(p.ink_3)
}

pub fn hairline(p: &Palette) -> impl IntoElement {
    view().w_full().h(px(1.0)).bg(p.stroke)
}

pub fn icon_button(
    p: Palette,
    scale: f32,
    glyph: &'static str,
    label: &'static str,
    active: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let fg = if active { p.accent } else { p.ink_2 };
    let bg = if active { p.accent_soft } else { p.hover };
    view()
        .w(px(28.0 * scale))
        .h(px(28.0 * scale))
        .flex_none()
        .items_center()
        .justify_center()
        .rounded(px(radius::SM * scale))
        .bg(bg)
        .hover(move |style| style.bg(p.selected))
        .active(|style| style.opacity(0.6))
        .test_id(label)
        .on_press(on_press)
        .child(text(glyph).text_size(px(14.0 * scale)).text_color(fg))
}

pub fn chip(
    p: Palette,
    scale: f32,
    label: String,
    active: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let fg = if active { p.accent } else { p.ink_2 };
    let bg = if active { p.accent_soft } else { p.hover };
    view()
        .flex_none()
        .items_center()
        .justify_center()
        .px(px(space::SM * scale))
        .h(px(26.0 * scale))
        .rounded(px(radius::PILL))
        .bg(bg)
        .hover(move |style| style.bg(p.selected))
        .active(|style| style.opacity(0.65))
        .on_press(on_press)
        .child(text(label).text_size(px(11.5 * scale)).text_color(fg))
}

pub fn chip_with_id(
    p: Palette,
    scale: f32,
    id: &str,
    label: String,
    active: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let fg = if active { p.accent } else { p.ink_2 };
    let bg = if active { p.accent_soft } else { p.hover };
    view()
        .flex_none()
        .items_center()
        .justify_center()
        .px(px(space::SM * scale))
        .h(px(26.0 * scale))
        .rounded(px(radius::PILL))
        .bg(bg)
        .hover(move |style| style.bg(p.selected))
        .active(|style| style.opacity(0.65))
        .test_id(id)
        .on_press(on_press)
        .child(text(label).text_size(px(11.5 * scale)).text_color(fg))
}

pub fn action_button(
    p: Palette,
    scale: f32,
    label: impl Into<String>,
    primary: bool,
    danger: bool,
    enabled: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let label = label.into();
    let (bg, fg) = if primary {
        (p.accent, p.on_accent)
    } else if danger {
        (p.danger, p.on_accent)
    } else {
        (p.hover, p.ink)
    };
    view()
        .flex_none()
        .items_center()
        .justify_center()
        .px(px(space::MD * scale))
        .h(px(30.0 * scale))
        .rounded(px(radius::SM * scale))
        .bg(bg)
        .opacity(if enabled { 1.0 } else { 0.45 })
        .hover(move |style| style.opacity(0.85))
        .active(|style| style.opacity(0.65))
        .when(enabled, |el| el.on_press(on_press))
        .child(
            text(label)
                .text_size(px(12.0 * scale))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg),
        )
}

/// 轻量自绘开关（无业务原语；设置页与筛选共用）。
pub fn toggle_chip(
    p: Palette,
    scale: f32,
    label: String,
    on: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    toggle_chip_inner(p, scale, None, label, on, on_press)
}

pub fn toggle_chip_with_id(
    p: Palette,
    scale: f32,
    id: &str,
    label: String,
    on: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    toggle_chip_inner(p, scale, Some(id), label, on, on_press)
}

fn toggle_chip_inner(
    p: Palette,
    scale: f32,
    id: Option<&str>,
    label: String,
    on: bool,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let bg = if on { p.accent } else { p.stroke };
    let fg = if on { p.on_accent } else { p.ink_2 };
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0 * scale))
        .when_some(id, |el, id| el.test_id(id))
        .on_press(on_press)
        .child(
            view()
                .w(px(34.0 * scale))
                .h(px(20.0 * scale))
                .rounded(px(radius::PILL))
                .bg(bg)
                .p(px(2.0 * scale))
                .flex_row()
                .items_center()
                .when(on, |el| el.justify_end())
                .when(!on, |el| el.justify_start())
                .child(
                    view()
                        .w(px(16.0 * scale))
                        .h(px(16.0 * scale))
                        .rounded(px(radius::PILL))
                        .bg(p.flyout),
                ),
        )
        .child(text(label).text_size(px(12.0 * scale)).text_color(fg))
}

pub fn section_card(
    p: Palette,
    scale: f32,
    title: &'static str,
    child: impl IntoElement,
) -> impl IntoElement {
    view()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(space::SM * scale))
        .child(
            text(title)
                .text_size(px(11.0 * scale))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink_3),
        )
        .child(
            view()
                .w_full()
                .flex()
                .flex_col()
                .rounded(px(radius::LG * scale))
                .bg(p.layer)
                .border_1()
                .border_color(p.stroke)
                .overflow_hidden()
                .child(child),
        )
}
