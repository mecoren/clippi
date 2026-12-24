//! 预览浮层：文本 / Markdown（渲染/原文切换）/ HTML / RTF / 图片缩放平移 / 文件列表。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::types::{DisplayKind, FileData};
use nsh_core::prelude::*;

use crate::store;
use crate::theme::{Palette, radius, space};
use crate::ui;

struct PreviewParts {
    badge: &'static str,
    time: String,
    item_id: i64,
    content: AnyElement,
}

fn preview_parts(p: Palette, s: f32, id: i64) -> Option<PreviewParts> {
    let item = store::item_by_id(id)?;
    let kind = item.display_kind();
    let badge = match kind {
        DisplayKind::Html => "HTML",
        DisplayKind::Markdown => "MD",
        DisplayKind::Rtf => "RTF",
        DisplayKind::Email => "Email",
        DisplayKind::Phone => "Phone",
        DisplayKind::Link => "URL",
        DisplayKind::Path => "Path",
        DisplayKind::Color => "Color",
        DisplayKind::Secret => "Key",
        DisplayKind::Image => "Image",
        DisplayKind::File => "File",
        DisplayKind::PlainText => "Text",
    };
    let time = item.updated_at.format("%Y-%m-%d %H:%M").to_string();
    let item_id = item.id;
    let full_text = item.full_text.clone();
    let image_info = format!(
        "{}×{} · {}",
        item.image_width, item.image_height, item.image_path
    );
    let files = FileData::from_json(&item.file_data);
    let content = match kind {
        DisplayKind::Image => image_content(p, s, &item, image_info),
        DisplayKind::File => {
            let mut list = view().flex().flex_col().gap(px(6.0 * s));
            for file in files.files.iter().take(64) {
                list = list.child(
                    view()
                        .flex()
                        .flex_col()
                        .gap(px(2.0 * s))
                        .child(
                            text(file.name.clone())
                                .text_size(px(12.0 * s))
                                .text_color(p.ink)
                                .number_of_lines(1),
                        )
                        .child(
                            text(file.path.clone())
                                .text_size(px(10.5 * s))
                                .text_color(p.ink_3)
                                .number_of_lines(1),
                        ),
                );
            }
            view()
                .flex()
                .flex_col()
                .gap(px(space::SM * s))
                .child(list)
                .when(files.files.len() > 64, |el| {
                    el.child(
                        {
                            let total = files.files.len().to_string();
                            text(I18nKey::PreviewFilesTruncated.fmt(&["64", &total]))
                        }
                        .text_size(px(10.5 * s))
                        .text_color(p.ink_3),
                    )
                })
                .into_element()
        }
        DisplayKind::Markdown => markdown_content(p, s, &full_text),
        DisplayKind::Html => crate::views::edit::preview_body(p, s, "html", &full_text),
        DisplayKind::Rtf => {
            let plain = clippi_core::core::rtf_text::rtf_to_plain_text(&full_text);
            if plain.trim().is_empty() {
                view()
                    .items_center()
                    .justify_center()
                    .child(
                        text(I18nKey::PreviewEmpty.text())
                            .text_size(px(12.0 * s))
                            .text_color(p.ink_2),
                    )
                    .into_element()
            } else {
                view()
                    .w_full()
                    .child(text(plain).text_size(px(12.5 * s)).text_color(p.ink))
                    .into_element()
            }
        }
        _ => {
            if full_text.trim().is_empty() {
                view()
                    .items_center()
                    .justify_center()
                    .child(
                        text(if kind == DisplayKind::Secret {
                            format!("{}  ••••••••", I18nKey::CardTypeSecret.text())
                        } else {
                            I18nKey::PreviewEmpty.text().to_owned()
                        })
                        .text_size(px(12.0 * s))
                        .text_color(p.ink_2),
                    )
                    .into_element()
            } else {
                view()
                    .w_full()
                    .child(
                        text(full_text.clone())
                            .text_size(px(12.5 * s))
                            .text_color(p.ink),
                    )
                    .into_element()
            }
        }
    };
    Some(PreviewParts {
        badge,
        time,
        item_id,
        content,
    })
}

pub fn overlay(p: Palette, s: f32, id: i64) -> AnyElement {
    let Some(PreviewParts {
        badge,
        time,
        item_id,
        content,
    }) = preview_parts(p, s, id)
    else {
        return view().into_element();
    };
    view()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .w(relative(1.0))
        .h(relative(1.0))
        .items_center()
        .justify_center()
        .bg(rgba(0x00000066))
        .child(
            view()
                .w(relative(0.9))
                .max_w(px(520.0 * s))
                .h(relative(0.8))
                .max_h(px(560.0 * s))
                .flex()
                .flex_col()
                .rounded(px(radius::LG * s))
                .bg(p.flyout)
                .border_1()
                .border_color(p.stroke)
                .overflow_hidden()
                .test_id("preview-overlay")
                .child(
                    view()
                        .flex_none()
                        .flex_row()
                        .items_center()
                        .gap(px(space::SM * s))
                        .px(px(space::LG * s))
                        .py(px(space::MD * s))
                        .border_b_1()
                        .border_color(p.stroke)
                        .child(
                            text(badge)
                                .text_size(px(10.5 * s))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.accent)
                                .px(px(6.0 * s))
                                .py(px(2.0 * s))
                                .rounded(px(radius::SM * s))
                                .bg(p.accent_soft),
                        )
                        .child(
                            text(I18nKey::PreviewTitle.text())
                                .text_size(px(13.0 * s))
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.ink),
                        )
                        .child(text(time).text_size(px(10.5 * s)).text_color(p.ink_3))
                        .child(view().flex_1())
                        .child(ui::chip_with_id(
                            p,
                            s,
                            "preview-expand",
                            I18nKey::PreviewExpand.text().to_owned(),
                            false,
                            move || store::open_preview_window(item_id),
                        ))
                        .child(ui::action_button(
                            p,
                            s,
                            I18nKey::PreviewCopy.text(),
                            true,
                            false,
                            true,
                            move || store::copy_item(item_id),
                        ))
                        .child(ui::action_button(
                            p,
                            s,
                            I18nKey::CtxEdit.text(),
                            false,
                            false,
                            true,
                            move || store::open_edit(item_id),
                        ))
                        .child(ui::icon_button(
                            p,
                            s,
                            "✕",
                            I18nKey::CtxClose.text(),
                            false,
                            store::close_preview,
                        )),
                )
                .child(
                    scroll()
                        .flex_1()
                        .min_h(px(0.0))
                        .p(px(space::LG * s))
                        .child(content),
                ),
        )
        .into_element()
}

fn markdown_content(p: Palette, s: f32, source: &str) -> AnyElement {
    let show_source = store::read(|rt| rt.preview_markdown_source);
    let body: AnyElement = if show_source {
        view()
            .w_full()
            .child(
                text(source.to_owned())
                    .text_size(px(12.0 * s))
                    .text_color(p.ink),
            )
            .into_element()
    } else if source.trim().is_empty() {
        view()
            .items_center()
            .justify_center()
            .child(
                text(I18nKey::PreviewEmpty.text())
                    .text_size(px(12.0 * s))
                    .text_color(p.ink_2),
            )
            .into_element()
    } else {
        crate::views::edit::preview_body(p, s, "markdown", source)
    };
    view()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(space::SM * s))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0 * s))
                .child(ui::chip_with_id(
                    p,
                    s,
                    "preview-md-rendered",
                    I18nKey::PreviewRendered.text().to_owned(),
                    !show_source,
                    || store::preview_toggle_markdown_source(false),
                ))
                .child(ui::chip_with_id(
                    p,
                    s,
                    "preview-md-source",
                    I18nKey::PreviewOriginal.text().to_owned(),
                    show_source,
                    || store::preview_toggle_markdown_source(true),
                )),
        )
        .child(body)
        .into_element()
}

fn image_content(
    p: Palette,
    s: f32,
    item: &clippi_core::core::types::ClipboardItem,
    info: String,
) -> AnyElement {
    let (zoom, pan_x, pan_y) =
        store::read(|rt| (rt.preview_zoom, rt.preview_pan_x, rt.preview_pan_y));
    let exists = !item.image_path.is_empty() && std::path::Path::new(&item.image_path).is_file();
    let max_w = 400.0 * s;
    let max_h = 170.0 * s;
    let iw = item.image_width.max(1) as f32;
    let ih = item.image_height.max(1) as f32;
    let ratio = (max_w / iw).min(max_h / ih).min(1.0);
    let width = iw * ratio * zoom;
    let height = ih * ratio * zoom;
    let viewport = view()
        .w_full()
        .h(px(210.0 * s))
        .items_center()
        .justify_center()
        .rounded(px(radius::MD * s))
        .bg(p.hover)
        .overflow_hidden()
        .on_wheel(move |event: &WheelEvent| {
            let dy = event.delta.points(px(16.0)).y.0;
            if dy.abs() > 0.01 {
                store::preview_zoom_by(if dy > 0.0 { 0.1 } else { -0.1 });
            }
        })
        .on_press_down(move |event: &PressEvent| {
            store::preview_pan_start(event.page_position.x.0, event.page_position.y.0);
        })
        .on_mouse_move(move |event: &MouseEvent| {
            if event.pressed_button.is_some() {
                store::preview_pan_move(event.page_position.x.0, event.page_position.y.0);
            }
        })
        .on_mouse_up(move |_: &MouseEvent| store::preview_pan_end());
    let viewport = if exists {
        viewport.child(
            image(item.image_path.clone())
                .w(px(width))
                .h(px(height))
                .translate_x(px(pan_x))
                .translate_y(px(pan_y)),
        )
    } else {
        viewport.child(
            text(I18nKey::PreviewImageMissing.text())
                .text_size(px(11.5 * s))
                .text_color(p.ink_3),
        )
    };
    let percent = (zoom * 100.0).round() as u32;
    view()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(space::SM * s))
        .child(viewport)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0 * s))
                .child(ui::chip_with_id(
                    p,
                    s,
                    "preview-zoom-out",
                    "−".to_owned(),
                    false,
                    || store::preview_zoom_by(-0.1),
                ))
                .child(
                    text(I18nKey::PreviewZoom.fmt(&[&percent.to_string()]))
                        .text_size(px(11.0 * s))
                        .text_color(p.ink_2),
                )
                .child(ui::chip_with_id(
                    p,
                    s,
                    "preview-zoom-in",
                    "＋".to_owned(),
                    false,
                    || store::preview_zoom_by(0.1),
                ))
                .child(ui::chip_with_id(
                    p,
                    s,
                    "preview-reset-zoom",
                    I18nKey::PreviewResetZoom.text().to_owned(),
                    false,
                    store::preview_reset_zoom,
                ))
                .child(view().flex_1())
                .child(
                    text(info)
                        .text_size(px(10.5 * s))
                        .text_color(p.ink_3)
                        .number_of_lines(2),
                ),
        )
        .into_element()
}

/// 独立预览窗口内容：随运行时 preview_window_id 刷新，关闭按钮收起窗口。
pub fn window_screen() -> impl IntoElement {
    let p = store::current_palette();
    let s = store::current_font_scale();
    let id = store::read(|rt| rt.preview_window_id);
    match id.and_then(|id| preview_parts(p, s, id)) {
        Some(PreviewParts {
            badge,
            time,
            item_id,
            content,
        }) => view()
            .w(relative(1.0))
            .h(relative(1.0))
            .flex()
            .flex_col()
            .bg(p.air)
            .test_id("preview-window")
            .child(
                view()
                    .flex_none()
                    .flex_row()
                    .items_center()
                    .gap(px(space::SM * s))
                    .px(px(space::LG * s))
                    .py(px(space::MD * s))
                    .border_b_1()
                    .border_color(p.stroke)
                    .bg(p.layer)
                    .child(
                        text(badge)
                            .text_size(px(10.5 * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.accent)
                            .px(px(6.0 * s))
                            .py(px(2.0 * s))
                            .rounded(px(radius::SM * s))
                            .bg(p.accent_soft),
                    )
                    .child(
                        text(I18nKey::PreviewTitle.text())
                            .text_size(px(13.0 * s))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.ink),
                    )
                    .child(text(time).text_size(px(10.5 * s)).text_color(p.ink_3))
                    .child(view().flex_1())
                    .child(ui::action_button(
                        p,
                        s,
                        I18nKey::PreviewCopy.text(),
                        true,
                        false,
                        true,
                        move || store::copy_item(item_id),
                    ))
                    .child(ui::action_button(
                        p,
                        s,
                        I18nKey::CtxEdit.text(),
                        false,
                        false,
                        true,
                        move || store::open_edit(item_id),
                    ))
                    .child(ui::icon_button(
                        p,
                        s,
                        "✕",
                        "preview-window-close",
                        false,
                        store::close_preview_window,
                    )),
            )
            .child(
                scroll()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .p(px(space::LG * s))
                    .child(content),
            )
            .into_element(),
        None => view()
            .w(relative(1.0))
            .h(relative(1.0))
            .items_center()
            .justify_center()
            .bg(p.air)
            .child(
                text(I18nKey::PreviewEmpty.text())
                    .text_size(px(12.0 * s))
                    .text_color(p.ink_2),
            )
            .into_element(),
    }
}
