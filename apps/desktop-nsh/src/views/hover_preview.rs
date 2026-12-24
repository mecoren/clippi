//! 悬停预览浮窗与连接线：主窗口内浮动紧凑预览，延迟后出现，可放大到独立预览窗口。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::types::{ClipboardItem, DisplayKind, FileData};
use nsh_core::prelude::*;

use crate::store::{self, Route};
use crate::theme::{Palette, radius, space};
use crate::ui;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoverGeometry {
    pub panel_x: f32,
    pub panel_y: f32,
    pub panel_w: f32,
    pub panel_h: f32,
    pub source_x: f32,
    pub source_y: f32,
    pub target_x: f32,
    pub target_y: f32,
    pub control1_x: f32,
    pub control1_y: f32,
    pub control2_x: f32,
    pub control2_y: f32,
}

/// 悬停预览面板贴在窗口右侧，连接线从卡片指针处弯向面板左缘。
pub fn hover_geometry(
    anchor_x: f32,
    anchor_y: f32,
    win_w: f32,
    win_h: f32,
    scale: f32,
) -> HoverGeometry {
    let panel_w = 300.0 * scale;
    let panel_h = 190.0 * scale;
    let margin = 12.0 * scale;
    let panel_x = (win_w - panel_w - margin).max(margin);
    let max_y = (win_h - panel_h - margin).max(52.0 * scale);
    let panel_y = (anchor_y - panel_h / 2.0).clamp(52.0 * scale, max_y);
    let min_y = panel_y + 16.0 * scale;
    let max_src_y = panel_y + panel_h - 16.0 * scale;
    let source_x = (anchor_x + 56.0 * scale)
        .min(panel_x - 8.0 * scale)
        .max(8.0 * scale);
    let source_y = anchor_y.clamp(min_y, max_src_y.max(min_y));
    let target_x = panel_x;
    let target_y = (panel_y + 30.0 * scale).clamp(min_y, max_src_y.max(min_y));
    let mid_x = source_x + (target_x - source_x) * 0.5;
    HoverGeometry {
        panel_x,
        panel_y,
        panel_w,
        panel_h,
        source_x,
        source_y,
        target_x,
        target_y,
        control1_x: mid_x,
        control1_y: source_y,
        control2_x: mid_x,
        control2_y: target_y,
    }
}

pub fn overlay(p: Palette, s: f32) -> AnyElement {
    let (route, id, blocked) = store::read(|rt| {
        (
            rt.route,
            rt.hover_preview_id,
            rt.preview_id.is_some()
                || rt.preview_window_id.is_some()
                || rt.confirm.is_some()
                || rt.tag_picker.is_some()
                || rt.note_edit.is_some()
                || rt.hotkey_record.is_some()
                || rt.tag_panel_open
                || rt.type_config_open,
        )
    });
    if route != Route::Main || blocked {
        return view().into_element();
    }
    let Some(id) = id else {
        return view().into_element();
    };
    let Some(item) = store::item_by_id(id) else {
        return view().into_element();
    };
    let (anchor_x, anchor_y) =
        store::read(|rt| (rt.hover_preview_anchor_x, rt.hover_preview_anchor_y));
    let (win_w, win_h) = main_window_size();
    let g = hover_geometry(anchor_x, anchor_y, win_w, win_h, s);
    let p_line = p;
    let line = canvas(move || {
        let control1: Point<nsh_core::element::CanvasArg> =
            point(g.control1_x.into(), g.control1_y.into());
        let control2: Point<nsh_core::element::CanvasArg> =
            point(g.control2_x.into(), g.control2_y.into());
        let target: Point<nsh_core::element::CanvasArg> =
            point(g.target_x.into(), g.target_y.into());
        Painter::new()
            .stroke_style(p_line.accent)
            .line_width(2.0)
            .begin_path()
            .move_to(g.source_x, g.source_y)
            .bezier_curve_to(control1, control2, target)
            .stroke()
            .fill_style(p_line.accent)
            .begin_path()
            .arc(g.source_x, g.source_y, 4.0, 0.0, std::f32::consts::TAU)
            .fill()
            .begin_path()
            .arc(g.target_x, g.target_y, 4.0, 0.0, std::f32::consts::TAU)
            .fill()
            .finish()
    });
    let badge = item_badge(&item);
    let time = item.updated_at.format("%m-%d %H:%M").to_string();
    let preview = compact_preview(&item);
    view()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .w(relative(1.0))
        .h(relative(1.0))
        .pointer_events(nsh_core::PointerEvents::None)
        .child(
            view()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .w(relative(1.0))
                .h(relative(1.0))
                .child(line),
        )
        .child(
            view()
                .absolute()
                .left(px(g.panel_x))
                .top(px(g.panel_y))
                .w(px(g.panel_w))
                .h(px(g.panel_h))
                .flex()
                .flex_col()
                .gap(px(8.0 * s))
                .p(px(space::MD * s))
                .rounded(px(radius::LG * s))
                .bg(p.flyout)
                .border_1()
                .border_color(p.accent)
                .pointer_events(nsh_core::PointerEvents::Auto)
                .test_id("hover-preview-panel")
                .on_mouse_enter(move |_: &MouseEvent| store::hover_preview_hold(true))
                .on_mouse_leave(move |_: &MouseEvent| store::hover_preview_hold(false))
                .child(
                    view()
                        .flex_none()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0 * s))
                        .child(
                            text(badge)
                                .text_size(px(10.0 * s))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.accent)
                                .px(px(5.0 * s))
                                .py(px(1.0 * s))
                                .rounded(px(radius::SM * s))
                                .bg(p.accent_soft),
                        )
                        .child(
                            text(I18nKey::PreviewTitle.text())
                                .text_size(px(12.0 * s))
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.ink),
                        )
                        .child(text(time).text_size(px(10.0 * s)).text_color(p.ink_3))
                        .child(view().flex_1())
                        .child(ui::chip_with_id(
                            p,
                            s,
                            "hover-preview-expand",
                            I18nKey::PreviewExpand.text().to_owned(),
                            false,
                            move || store::hover_preview_expand(id),
                        )),
                )
                .child(
                    text(preview)
                        .flex_1()
                        .min_h(px(0.0))
                        .text_size(px(11.5 * s))
                        .text_color(p.ink_2)
                        .number_of_lines(6),
                ),
        )
        .into_element()
}

fn main_window_size() -> (f32, f32) {
    let window = nsh_core::element::desktop::current_window();
    window
        .state()
        .map(|state| (state.bounds.size.width.0, state.bounds.size.height.0))
        .filter(|(w, h)| *w > 0.0 && *h > 0.0)
        .unwrap_or((480.0, 720.0))
}

fn item_badge(item: &ClipboardItem) -> &'static str {
    match item.display_kind() {
        DisplayKind::Html => I18nKey::CardTypeHtml.text(),
        DisplayKind::Markdown => I18nKey::CardTypeMd.text(),
        DisplayKind::Rtf => I18nKey::CardTypeRtf.text(),
        DisplayKind::Email => I18nKey::CardTypeEmail.text(),
        DisplayKind::Phone => I18nKey::CardTypePhone.text(),
        DisplayKind::Link => I18nKey::CardTypeUrl.text(),
        DisplayKind::Path => I18nKey::CardTypePath.text(),
        DisplayKind::Color => I18nKey::CardTypeColor.text(),
        DisplayKind::Secret => I18nKey::CardTypeSecret.text(),
        DisplayKind::Image => I18nKey::CardTypeImage.text(),
        DisplayKind::File => I18nKey::CardTypeFile.text(),
        DisplayKind::PlainText => I18nKey::CardTypeText.text(),
    }
}

fn compact_preview(item: &ClipboardItem) -> String {
    match item.display_kind() {
        DisplayKind::Image => {
            format!("{}×{}", item.image_width, item.image_height)
        }
        DisplayKind::File => {
            let data = FileData::from_json(&item.file_data);
            let names: Vec<String> = data
                .files
                .iter()
                .take(4)
                .map(|file| file.name.clone())
                .collect();
            if names.is_empty() {
                I18nKey::CardTypeFile.text().to_owned()
            } else {
                names.join(" · ")
            }
        }
        DisplayKind::Secret => format!("{}  ••••••••", I18nKey::CardTypeSecret.text()),
        _ => {
            let text = item.full_text.trim();
            if text.is_empty() {
                I18nKey::PreviewEmpty.text().to_owned()
            } else {
                text.chars().take(500).collect()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::hover_geometry;

    #[test]
    fn hover_geometry_docks_panel_right_and_anchors_connector() {
        let g = hover_geometry(200.0, 300.0, 800.0, 700.0, 1.0);
        assert_eq!((g.panel_x, g.panel_y), (488.0, 205.0));
        assert_eq!((g.panel_w, g.panel_h), (300.0, 190.0));
        assert_eq!(g.source_x, 256.0);
        assert_eq!(g.source_y, 300.0);
        assert_eq!((g.target_x, g.target_y), (488.0, 235.0));
        assert_eq!((g.control1_x, g.control2_x), (372.0, 372.0));
    }

    #[test]
    fn hover_geometry_clamps_top_and_narrow_window() {
        let top = hover_geometry(100.0, 0.0, 800.0, 700.0, 1.0);
        assert_eq!(top.panel_y, 52.0);
        assert_eq!(top.source_y, 68.0);
        let narrow = hover_geometry(300.0, 400.0, 324.0, 500.0, 1.0);
        assert_eq!(narrow.panel_x, 12.0);
        assert_eq!(narrow.panel_y, 298.0);
        assert_eq!(narrow.source_x, 8.0);
        assert_eq!(narrow.target_x, 12.0);
    }
}
