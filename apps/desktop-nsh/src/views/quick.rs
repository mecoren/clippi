//! 快速粘贴窗口：独立非激活小窗，键盘输入来自低层键盘钩子，点击行也可粘贴。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::types::{ClipboardItem, DisplayKind, FileData};
use nsh_core::prelude::*;

use crate::store;
use crate::theme::{Palette, radius, space};
use crate::ui;

pub fn screen() -> impl IntoElement {
    let p = store::current_palette();
    let s = store::current_font_scale();
    view()
        .w(relative(1.0))
        .h(relative(1.0))
        .flex()
        .flex_col()
        .bg(p.flyout)
        .border_1()
        .border_color(p.stroke)
        .overflow_hidden()
        .test_id("quick-window")
        .child(dynamic(move || quick_body(p, s)))
}

fn quick_body(p: Palette, s: f32) -> impl IntoElement {
    let (query, selected, first, armed, alt_index, pending_delete) = store::read(|rt| {
        (
            rt.quick_query.clone(),
            rt.quick_selected,
            rt.quick_first_visible,
            rt.quick_search_armed,
            rt.quick_alt_index,
            rt.quick_pending_delete,
        )
    });
    let total = store::quick_count();
    let type_keys = if store::with_settings(|settings| settings.alt_shortcuts_enabled) {
        store::visible_type_keys()
    } else {
        Vec::new()
    };
    let visible_rows = store::QUICK_VISIBLE_ROWS.min(total.saturating_sub(first));
    let mut body = view()
        .w_full()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(
            view()
                .flex_none()
                .w_full()
                .h(px(40.0 * s))
                .flex_row()
                .items_center()
                .gap(px(6.0 * s))
                .px(px(space::LG * s))
                .border_b_1()
                .border_color(p.stroke)
                .child(text("⌕").text_size(px(14.0 * s)).text_color(p.ink_3))
                .child(
                    text(if query.is_empty() {
                        I18nKey::QuickSearchPlaceholder.text().to_owned()
                    } else {
                        query.clone()
                    })
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(12.5 * s))
                    .text_color(if query.is_empty() { p.ink_3 } else { p.ink })
                    .number_of_lines(1),
                )
                .when(armed, |row| {
                    row.child(text("▏").text_size(px(13.0 * s)).text_color(p.accent))
                })
                .child(
                    text(format!("{total}"))
                        .text_size(px(10.5 * s))
                        .text_color(p.ink_3),
                ),
        );
    if !type_keys.is_empty() {
        body = body.child(
            view()
                .flex_none()
                .w_full()
                .h(px(30.0 * s))
                .flex_row()
                .items_center()
                .gap(px(4.0 * s))
                .px(px(space::LG * s))
                .children(type_keys.iter().enumerate().map(|(index, key)| {
                    let active = store::quick_type_active(key);
                    let key_owned = (*key).to_owned();
                    ui::chip_with_id(
                        p,
                        s,
                        &format!("quick-type-{index}"),
                        format!(
                            "{} · Alt+{}",
                            crate::views::main::type_label(key),
                            index + 1
                        ),
                        active,
                        move || store::quick_toggle_type_filter(&key_owned),
                    )
                    .into_element()
                })),
        );
    }
    let mut list = view()
        .w_full()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .px(px(space::SM * s))
        .py(px(4.0 * s));
    if total == 0 {
        list = list.child(
            view().flex_1().items_center().justify_center().child(
                text(if query.trim().is_empty() {
                    I18nKey::ListNoItems.text()
                } else {
                    I18nKey::QuickNoMatches.text()
                })
                .text_size(px(12.0 * s))
                .text_color(p.ink_3),
            ),
        );
    } else {
        for slot in 0..visible_rows {
            let index = first + slot;
            if let Some(item) = store::quick_item_at(index) {
                list = list.child(quick_row(
                    p,
                    s,
                    slot,
                    &item,
                    index == selected,
                    pending_delete,
                ));
            }
        }
    }
    body = body.child(list);
    body = body.child(quick_hint_bar(p, s, alt_index, pending_delete));
    body
}

fn quick_row(
    p: Palette,
    s: f32,
    slot: usize,
    item: &ClipboardItem,
    selected: bool,
    pending_delete: Option<i64>,
) -> impl IntoElement {
    let badge = item_badge(item);
    let preview = item_preview(item);
    let id = item.id;
    view()
        .w_full()
        .h(px(44.0 * s))
        .flex_row()
        .items_center()
        .gap(px(8.0 * s))
        .px(px(8.0 * s))
        .rounded(px(radius::MD * s))
        .bg(if selected {
            p.accent_soft
        } else {
            p.flyout.opacity(0.0)
        })
        .border_1()
        .border_color(if selected {
            p.accent
        } else {
            p.flyout.opacity(0.0)
        })
        .test_id(&format!("quick-row-{slot}"))
        .on_press(move || store::quick_click_slot(slot))
        .child(
            text(format!("{}", slot + 1))
                .w(px(16.0 * s))
                .text_size(px(10.5 * s))
                .font_weight(FontWeight::BOLD)
                .text_color(if selected { p.accent } else { p.ink_3 }),
        )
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
            text(preview)
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(12.0 * s))
                .text_color(p.ink)
                .number_of_lines(1),
        )
        .when(item.is_favorite, |row| {
            row.child(text("★").text_size(px(11.0 * s)).text_color(p.fav))
        })
        .when(pending_delete == Some(id), |row| {
            row.child(
                text(I18nKey::ConfirmDeleteSingleTitle.text())
                    .text_size(px(10.0 * s))
                    .text_color(p.danger),
            )
        })
}

fn quick_hint_bar(
    p: Palette,
    s: f32,
    alt_index: usize,
    pending_delete: Option<i64>,
) -> impl IntoElement {
    let selected_item = store::quick_item_at(store::read(|rt| rt.quick_selected));
    let mode_label = selected_item.map(|item| {
        let image_alt = store::with_settings(|settings| settings.image_alt_mode.clone());
        let (modes, _) = store::quick_alt_modes(&item, &image_alt);
        let index = alt_index.min(modes.len().saturating_sub(1));
        let mode = modes.get(index).copied().unwrap_or("default");
        mode_label(mode, item.is_favorite, pending_delete == Some(item.id))
    });
    view()
        .flex_none()
        .w_full()
        .h(px(34.0 * s))
        .flex_row()
        .items_center()
        .gap(px(10.0 * s))
        .px(px(space::LG * s))
        .border_t_1()
        .border_color(p.stroke)
        .child(
            text(I18nKey::QuickHintEnterPaste.text())
                .text_size(px(10.0 * s))
                .text_color(p.ink_3),
        )
        .child(
            text(I18nKey::QuickHintShiftPlain.text())
                .text_size(px(10.0 * s))
                .text_color(p.ink_3),
        )
        .child(
            text(I18nKey::QuickHintAdvanced.fmt(&["Ctrl"]))
                .text_size(px(10.0 * s))
                .text_color(p.ink_3),
        )
        .child(view().flex_1())
        .when_some(mode_label, |bar, label| {
            bar.child(
                text(label)
                    .text_size(px(10.5 * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.accent)
                    .number_of_lines(1),
            )
        })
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

fn item_preview(item: &ClipboardItem) -> String {
    match item.display_kind() {
        DisplayKind::Image => format!("{}×{}", item.image_width, item.image_height),
        DisplayKind::File => {
            let data = FileData::from_json(&item.file_data);
            let names: Vec<String> = data
                .files
                .iter()
                .take(3)
                .map(|file| file.name.clone())
                .collect();
            if names.is_empty() {
                I18nKey::CardTypeFile.text().to_owned()
            } else if data.files.len() > 3 {
                format!("{} … +{}", names.join(" · "), data.files.len() - 3)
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
                text.replace(['\r', '\n'], " ").chars().take(120).collect()
            }
        }
    }
}

fn mode_label(mode: &str, favorite: bool, pending_delete: bool) -> String {
    match mode {
        "bitmap" => I18nKey::CtxPasteImageBitmap.text().to_owned(),
        "path" => I18nKey::CtxPasteImagePath.text().to_owned(),
        "ocr" => I18nKey::CtxPasteOcr.text().to_owned(),
        "rgb" => I18nKey::CtxPasteAsRgb.text().to_owned(),
        "hex" => I18nKey::CtxPasteAsHex.text().to_owned(),
        "file_path" => I18nKey::CtxPasteFilePath.text().to_owned(),
        "default" => I18nKey::CtxPaste.text().to_owned(),
        "favorite" if favorite => I18nKey::CtxUnfav.text().to_owned(),
        "favorite" => I18nKey::CtxFav.text().to_owned(),
        "delete" if pending_delete => I18nKey::ConfirmDeleteSingleTitle.text().to_owned(),
        "delete" => I18nKey::CtxDelete.text().to_owned(),
        _ => I18nKey::QuickAdvancedPaste.text().to_owned(),
    }
}
