//! 预览浮层：文本 / 富文本 / 图片信息 / 文件列表，复制、编辑与关闭。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::types::{DisplayKind, FileData};
use nsh_core::prelude::*;

use crate::store;
use crate::theme::{Palette, radius, space};
use crate::ui;

pub fn overlay(p: Palette, s: f32, id: i64) -> AnyElement {
    let Some(item) = store::item_by_id(id) else {
        return view().into_element();
    };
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
        DisplayKind::Image => view()
            .flex()
            .flex_col()
            .gap(px(space::SM * s))
            .child(
                view()
                    .w_full()
                    .h(px(180.0 * s))
                    .items_center()
                    .justify_center()
                    .rounded(px(radius::MD * s))
                    .bg(p.hover)
                    .child(text("🖼").text_size(px(42.0 * s))),
            )
            .child(
                text(image_info)
                    .text_size(px(11.0 * s))
                    .text_color(p.ink_2)
                    .number_of_lines(2),
            )
            .into_element(),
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
