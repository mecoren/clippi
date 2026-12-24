//! 主窗口：标题栏、搜索与筛选、虚拟化卡片列表、批量条、底部状态与浮层。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::i18n_keys::text_transform_label;
use clippi_core::core::text_transform::TextTransform;
use clippi_core::core::types::{ClipboardItem, DisplayKind, FileData};
use nsh_base::input;
use nsh_core::desktop::{WindowControl, WindowMode};
use nsh_core::element::desktop::{MenuItem, current_window, popup_menu_at};
use nsh_core::prelude::*;

use crate::store::{self, ConfirmKind, Route};
use crate::theme::{Palette, radius, space};
use crate::ui;

/// 标题栏 + 分隔线：由根组件的动态区域调用（无输入框）。
pub fn top_bar() -> impl IntoElement {
    let p = store::current_palette();
    let s = store::current_font_scale();
    view()
        .flex_none()
        .w_full()
        .flex()
        .flex_col()
        .child(titlebar(p, s))
        .child(ui::hairline(&p))
}

/// 主页面静态壳：搜索框常驻，下面的筛选/列表/底栏在动态区域里刷新。
pub fn main_shell() -> impl IntoElement {
    let p = store::current_palette();
    let s = store::current_font_scale();
    view()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(
            view()
                .flex_none()
                .w_full()
                .px(px(space::MD * s))
                .pt(px(space::MD * s))
                .child(search_row(p, s)),
        )
        .child(dynamic(main_body))
}

fn main_body() -> impl IntoElement {
    let p = store::current_palette();
    let s = store::current_font_scale();
    let load_error = store::read(|rt| rt.load_error.clone());
    view()
        .relative()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(
            view()
                .flex_none()
                .flex_col()
                .gap(px(space::SM * s))
                .px(px(space::MD * s))
                .pt(px(space::SM * s))
                .pb(px(space::SM * s))
                .child(filter_row(p, s))
                .child(batch_or_source_row(p, s)),
        )
        .child(list_area(p, s, load_error))
        .child(bottom_bar(p, s))
}

fn titlebar(p: Palette, s: f32) -> impl IntoElement {
    let window = current_window();
    let runtime = store::read(|rt| {
        (
            rt.route,
            rt.settings_tab,
            rt.emoji_tab,
            rt.confirm.is_some(),
            rt.preview_id.is_some(),
        )
    });
    let fav_active = store::favorites_only();
    let emoji_enabled = store::with_settings(|settings| settings.emoji_panel_enabled);
    let transfer_enabled = store::with_app(|app| app.transfer_available()).unwrap_or(false);
    let count = store::read(|rt| rt.rev).min(i64::MAX as u64);
    let _ = count;
    let total = store::total_count();
    let min_win = window.clone();
    let max_win = window.clone();
    let close_win = window.clone();
    let bar = view()
        .h(px(44.0 * s))
        .w_full()
        .flex_none()
        .flex_row()
        .items_center()
        .gap(px(space::SM * s))
        .px(px(space::MD * s))
        .bg(p.layer)
        .window_drag(true)
        .child(
            view()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(space::SM * s))
                .flex_1()
                .min_w(px(0.0))
                .window_drag(false)
                .child(
                    text("Clippi")
                        .text_size(px(14.0 * s))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.ink),
                )
                .child(
                    text(format!("{}", total))
                        .text_size(px(10.5 * s))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink_2)
                        .px(px(6.0 * s))
                        .py(px(2.0 * s))
                        .rounded(px(radius::PILL))
                        .bg(p.hover),
                )
                .child(
                    text(clippi_core::core::channel::display_name())
                        .text_size(px(10.0 * s))
                        .text_color(p.ink_3)
                        .number_of_lines(1),
                ),
        )
        .child(
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(px(4.0 * s))
                .window_drag(false)
                .when(emoji_enabled, |row| {
                    row.child(ui::icon_button(
                        p,
                        s,
                        "☺",
                        "Emoji",
                        runtime.0 == Route::Emoji,
                        || store::set_route(Route::Emoji),
                    ))
                })
                .when(transfer_enabled, |row| {
                    row.child(ui::icon_button(
                        p,
                        s,
                        "⇅",
                        "Transfer",
                        runtime.0 == Route::Transfer,
                        store::open_transfer,
                    ))
                })
                .child(ui::icon_button(
                    p,
                    s,
                    "★",
                    "Favorites",
                    fav_active,
                    store::toggle_favorites_filter,
                ))
                .child(ui::icon_button(
                    p,
                    s,
                    "⚙",
                    "Settings",
                    runtime.0 == Route::Settings,
                    || store::open_settings(0),
                )),
        )
        .child(
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(px(2.0 * s))
                .window_drag(false)
                .child(window_button(p, s, "—", move || min_win.minimize()))
                .child(window_button(p, s, "□", move || {
                    let maximized = max_win
                        .state()
                        .is_some_and(|state| state.mode == WindowMode::Maximized);
                    max_win.set_mode(if maximized {
                        WindowMode::Normal
                    } else {
                        WindowMode::Maximized
                    });
                }))
                .child(window_button(p, s, "✕", move || {
                    let _ = WindowControl::Close;
                    close_win.hide();
                })),
        );
    if runtime.0 == Route::Settings {
        let label = I18nKey::TabVersion.text();
        _ = label;
    }
    if runtime.1 == 0 && runtime.2 == 0 {
        // 保留读取，避免未使用告警。
    }
    if runtime.3 || runtime.4 {
        // 状态仅参与根信号追踪。
    }
    bar
}

fn window_button(
    p: Palette,
    s: f32,
    glyph: &'static str,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .w(px(28.0 * s))
        .h(px(26.0 * s))
        .items_center()
        .justify_center()
        .rounded(px(radius::SM * s))
        .hover(move |style| style.bg(p.selected))
        .active(|style| style.opacity(0.55))
        .on_press(on_press)
        .child(text(glyph).text_size(px(11.0 * s)).text_color(p.ink_2))
}

fn search_row(p: Palette, s: f32) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(space::SM * s))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .h(px(36.0 * s))
                .flex_row()
                .items_center()
                .gap(px(6.0 * s))
                .px(px(space::MD * s))
                .rounded(px(radius::MD * s))
                .bg(p.layer)
                .border_1()
                .border_color(p.stroke)
                .child(text("⌕").text_size(px(15.0 * s)).text_color(p.ink_3))
                .child(
                    input()
                        .value(move || store::read(|rt| rt.search.clone()))
                        .on_change(move |value: &str| store::set_search(value.to_owned()))
                        .on_submit(move |_: &str| {
                            let selected = store::read(|rt| rt.selected_id);
                            if let Some(id) = selected {
                                store::paste_item(id, false);
                            }
                        })
                        .placeholder(I18nKey::SearchPlaceholderFull.text().to_owned())
                        .placeholder_color(p.ink_3)
                        .text_size(px(13.0 * s))
                        .text_color(p.ink)
                        .flex_1()
                        .min_w(px(0.0)),
                ),
        )
        .child(
            view()
                .flex_none()
                .h(px(36.0 * s))
                .px(px(space::MD * s))
                .flex_row()
                .items_center()
                .justify_center()
                .rounded(px(radius::MD * s))
                .bg(p.accent)
                .hover(move |style| style.opacity(0.85))
                .active(|style| style.opacity(0.65))
                .test_id("new-item")
                .on_press(store::open_new_item)
                .child(
                    text(format!("＋ {}", I18nKey::EditNewItem.text()))
                        .text_size(px(12.0 * s))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.on_accent),
                ),
        )
}

fn type_label(key: &str) -> String {
    let label = match key {
        "plain_text" => I18nKey::FilterTextLabel,
        "rich_text" => I18nKey::FilterRtfLabel,
        "image" => I18nKey::FilterImageLabel,
        "file" => I18nKey::FilterFilesLabel,
        "link" => I18nKey::FilterLinksLabel,
        "path" => I18nKey::FilterPathLabel,
        "color" => I18nKey::FilterColorLabel,
        _ => I18nKey::FilterContactLabel,
    };
    label.text().to_owned()
}

fn filter_row(p: Palette, s: f32) -> impl IntoElement {
    let keys = store::visible_type_keys();
    let fav = store::favorites_only();
    let has_search = store::read(|rt| !rt.search.is_empty());
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0 * s))
        .children(keys.into_iter().map(move |key| {
            let active = store::type_filter_active(key);
            ui::chip(p, s, type_label(key), active, move || {
                store::toggle_type_filter(key)
            })
            .into_element()
        }))
        .children(store::tags().into_iter().map(|tag| {
            let active = store::tag_filter_active(tag.id);
            ui::chip(p, s, format!("#{}", tag.name), active, move || {
                store::toggle_tag_filter(tag.id)
            })
            .into_element()
        }))
        .when(!store::tags().is_empty(), |row| {
            row.child(
                ui::chip(
                    p,
                    s,
                    if store::tag_match_all() {
                        "AND".to_owned()
                    } else {
                        "OR".to_owned()
                    },
                    store::tag_match_all(),
                    store::toggle_tag_match_mode,
                )
                .into_element(),
            )
        })
        .child(
            ui::chip(
                p,
                s,
                I18nKey::CtxFav.text().to_owned(),
                fav,
                store::toggle_favorites_filter,
            )
            .into_element(),
        )
        .when(has_search || store::has_active_filters(), |row| {
            row.child(
                ui::chip(
                    p,
                    s,
                    I18nKey::ListClearFilters.text().to_owned(),
                    false,
                    store::clear_filters,
                )
                .into_element(),
            )
        })
}

fn batch_or_source_row(p: Palette, s: f32) -> impl IntoElement {
    let selected = store::read(|rt| rt.selected.clone());
    if selected.len() > 1 {
        let n = selected.len();
        return view()
            .flex_row()
            .items_center()
            .gap(px(space::SM * s))
            .px(px(space::SM * s))
            .py(px(6.0 * s))
            .rounded(px(radius::MD * s))
            .bg(p.selected)
            .child(
                text(I18nKey::CtxBatchPasteN.fmt(&[&n.to_string()]))
                    .text_size(px(11.5 * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink),
            )
            .child(ui::chip(
                p,
                s,
                I18nKey::CtxPaste.text().to_owned(),
                true,
                || store::batch_paste(false),
            ))
            .child(ui::chip(
                p,
                s,
                I18nKey::CtxMergeSelected.text().to_owned(),
                false,
                store::merge_selected,
            ))
            .child(ui::chip(
                p,
                s,
                I18nKey::CtxBatchFav.text().to_owned(),
                false,
                store::batch_toggle_favorite,
            ))
            .child(ui::chip(
                p,
                s,
                I18nKey::CtxBatchPin.text().to_owned(),
                false,
                store::batch_toggle_pin,
            ))
            .child(ui::chip(
                p,
                s,
                I18nKey::CtxBatchDelete.text().to_owned(),
                false,
                store::request_delete_selected,
            ))
            .into_element();
    }
    let show_source = store::with_settings(|settings| {
        settings.show_source_app && settings.source_app_filter_enabled
    });
    let sources = if show_source {
        store::source_app_names()
    } else {
        Vec::new()
    };
    if sources.is_empty() {
        return view().into_element();
    }
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0 * s))
        .child(
            ui::chip(
                p,
                s,
                I18nKey::SourceAppFilterAll.text().to_owned(),
                store::active_source_app().is_none(),
                || store::set_source_filter(None),
            )
            .into_element(),
        )
        .children(sources.into_iter().map(|name| {
            ui::chip(
                p,
                s,
                name.clone(),
                store::active_source_app().as_deref() == Some(name.as_str()),
                move || store::set_source_filter(Some(name.clone())),
            )
            .into_element()
        }))
        .into_element()
}

fn list_area(p: Palette, s: f32, load_error: Option<String>) -> impl IntoElement {
    let count = store::item_count();
    let app_error = load_error.or_else(store::load_error);
    if let Some(error) = app_error {
        return view()
            .flex_1()
            .w_full()
            .items_center()
            .justify_center()
            .p(px(space::XL * s))
            .child(
                view()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(space::SM * s))
                    .child(
                        text(I18nKey::ErrDatabaseOpenTitle.text())
                            .text_size(px(14.0 * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink),
                    )
                    .child(
                        text(error)
                            .text_size(px(11.0 * s))
                            .text_color(p.danger)
                            .number_of_lines(4),
                    ),
            )
            .into_element();
    }
    if count == 0 {
        let has_filters = store::read(|rt| !rt.search.is_empty()) || store::has_active_filters();
        return view()
            .flex_1()
            .w_full()
            .items_center()
            .justify_center()
            .child(
                view()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(space::SM * s))
                    .child(text("◫").text_size(px(30.0 * s)).text_color(p.ink_3))
                    .child(
                        text(if has_filters {
                            I18nKey::QuickNoMatches.text()
                        } else {
                            I18nKey::ListNoItems.text()
                        })
                        .text_size(px(13.0 * s))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink),
                    )
                    .child(
                        text(if has_filters {
                            I18nKey::ListNoMatchesHint.text()
                        } else {
                            I18nKey::ListEmptyHint.text()
                        })
                        .text_size(px(11.0 * s))
                        .text_color(p.ink_3),
                    )
                    .when(has_filters, |el| {
                        el.child(ui::action_button(
                            p,
                            s,
                            I18nKey::ListClearFilters.text(),
                            false,
                            false,
                            true,
                            store::clear_filters,
                        ))
                    }),
            )
            .into_element();
    }
    list(store::item_count, card_row)
        .keys(|| store::read(|rt| rt.item_ids()))
        .estimated_item_size(px(116.0 * s))
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .into_element()
}

fn content_preview(item: &ClipboardItem) -> String {
    match item.display_kind() {
        DisplayKind::Image => {
            format!(
                "{} {}×{}",
                I18nKey::CardTypeImage.text(),
                item.image_width,
                item.image_height
            )
        }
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
                text.replace('\r', "")
            }
        }
    }
}

fn type_badge(item: &ClipboardItem) -> &'static str {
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

fn card_row(at: Position) -> impl IntoElement {
    let Some(item) = store::item_at(at.index()) else {
        return view().into_element();
    };
    let p = store::current_palette();
    let s = store::current_font_scale();
    let selected = store::read(|rt| rt.is_selected(item.id));
    let position = store::read(|rt| rt.selection_position(item.id));
    let hovered = signal(false);
    let id = item.id;
    let bg = if selected { p.selected } else { p.layer };
    let preview = content_preview(&item);
    let badge = type_badge(&item);
    let time = item
        .updated_at
        .with_timezone(&chrono::Local)
        .format("%m-%d %H:%M")
        .to_string();
    let edge_color = if item.pinned {
        Some(p.pin)
    } else if item.is_favorite {
        Some(p.fav)
    } else {
        None
    };
    let pinned = item.pinned;
    let favorite = item.is_favorite;
    let mut card = view()
        .relative()
        .w_full()
        .flex_row()
        .rounded(px(radius::LG * s))
        .bg(bg)
        .border_1()
        .border_color(if selected { p.accent } else { p.stroke })
        .overflow_hidden()
        .hover(move |style| style.bg(if selected { p.selected } else { p.hover }))
        .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
        .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
        .on_context_menu(move |event: &ContextMenuEvent| {
            store::select_item(id, false, false);
            open_card_menu(id, event.page_position, pinned, favorite);
        })
        .on_press(move |event: &PressEvent| {
            let ctrl = event.modifiers.ctrl || event.modifiers.cmd;
            let shift = event.modifiers.shift;
            if !ctrl && !shift && event.clicks >= 2 {
                store::select_item(id, false, false);
                store::paste_item(id, false);
            } else {
                store::select_item(id, ctrl, shift);
            }
        });
    if let Some(color) = edge_color {
        card = card.child(view().w(px(3.0)).flex_none().bg(color));
    }
    let mut body = view()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(6.0 * s))
        .px(px(space::MD * s))
        .py(px(space::SM * s))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0 * s))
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
                .when_some(position, |row, index| {
                    row.child(
                        text(format!("{index}"))
                            .text_size(px(10.0 * s))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.on_accent)
                            .w(px(16.0 * s))
                            .h(px(16.0 * s))
                            .items_center()
                            .justify_center()
                            .rounded(px(radius::PILL))
                            .bg(p.accent),
                    )
                })
                .child(view().flex_1())
                .when(item.pinned, |row| {
                    row.child(text("📌").text_size(px(11.0 * s)))
                })
                .when(item.is_favorite, |row| {
                    row.child(text("★").text_size(px(11.0 * s)).text_color(p.fav))
                })
                .child(text(time).text_size(px(10.0 * s)).text_color(p.ink_3)),
        )
        .child(
            view().flex_row().gap(px(6.0 * s)).items_center().child(
                text(preview)
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(12.5 * s))
                    .text_color(p.ink)
                    .number_of_lines(2),
            ),
        );
    if !item.note.trim().is_empty() {
        body = body.child(
            text(format!("✎ {}", item.note.trim()))
                .text_size(px(11.0 * s))
                .text_color(p.ink_2)
                .number_of_lines(1),
        );
    }
    let mut meta = view().flex_row().items_center().gap(px(6.0 * s));
    if !item.source_app_name.is_empty() {
        meta = meta.child(
            text(item.source_app_name.clone())
                .text_size(px(10.0 * s))
                .text_color(p.ink_3)
                .number_of_lines(1),
        );
    }
    for tag in item.tags.iter().take(3) {
        meta = meta.child(
            text(format!("#{}", tag.name))
                .text_size(px(10.0 * s))
                .text_color(p.tag_ink)
                .px(px(5.0 * s))
                .py(px(1.0 * s))
                .rounded(px(radius::SM * s))
                .bg(p.tag_bg),
        );
    }
    meta = meta.child(view().flex_1());
    body = body.child(meta);
    body = body.child(when(
        move || selected || hovered.get(),
        move || card_actions(p, s, id, favorite, pinned),
    ));
    view()
        .w_full()
        .px(px(space::MD * s))
        .pb(px(space::SM * s))
        .child(card.child(body))
        .into_element()
}

fn card_actions(p: Palette, s: f32, id: i64, favorite: bool, pinned: bool) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0 * s))
        .justify_end()
        .child(
            text(I18nKey::CtxCopy.text())
                .text_size(px(10.5 * s))
                .text_color(p.ink_2)
                .px(px(6.0 * s))
                .py(px(2.0 * s))
                .rounded(px(radius::SM * s))
                .bg(p.hover)
                .on_press(move || store::copy_item(id)),
        )
        .child(
            text(I18nKey::CtxPaste.text())
                .text_size(px(10.5 * s))
                .text_color(p.on_accent)
                .px(px(6.0 * s))
                .py(px(2.0 * s))
                .rounded(px(radius::SM * s))
                .bg(p.accent)
                .on_press(move || store::paste_item(id, false)),
        )
        .child(
            text("✎")
                .text_size(px(11.0 * s))
                .text_color(p.ink_2)
                .px(px(5.0 * s))
                .py(px(2.0 * s))
                .rounded(px(radius::SM * s))
                .bg(p.hover)
                .on_press(move || store::open_edit(id)),
        )
        .child(
            text("★")
                .text_size(px(11.0 * s))
                .text_color(if favorite { p.fav } else { p.ink_2 })
                .px(px(5.0 * s))
                .py(px(2.0 * s))
                .rounded(px(radius::SM * s))
                .bg(p.hover)
                .on_press(move || store::toggle_favorite(id)),
        )
        .child(
            text("⚲")
                .text_size(px(11.0 * s))
                .text_color(if pinned { p.pin } else { p.ink_2 })
                .px(px(5.0 * s))
                .py(px(2.0 * s))
                .rounded(px(radius::SM * s))
                .bg(p.hover)
                .on_press(move || store::toggle_pin(id)),
        )
        .child(
            text("⤢")
                .text_size(px(11.0 * s))
                .text_color(p.ink_2)
                .px(px(5.0 * s))
                .py(px(2.0 * s))
                .rounded(px(radius::SM * s))
                .bg(p.hover)
                .on_press(move || store::open_preview(id)),
        )
        .child(
            text("🗑")
                .text_size(px(11.0 * s))
                .text_color(p.ink_2)
                .px(px(5.0 * s))
                .py(px(2.0 * s))
                .rounded(px(radius::SM * s))
                .bg(p.hover)
                .on_press(move || store::request_delete(id)),
        )
}

fn open_card_menu(id: i64, at: nsh_core::Point<nsh_core::Points>, pinned: bool, favorite: bool) {
    let label = |key: I18nKey| key.text().to_owned();
    let mut items = vec![
        MenuItem::new(label(I18nKey::CtxCopy)).on_select(move || store::copy_item(id)),
        MenuItem::new(label(I18nKey::CtxPaste)).on_select(move || store::paste_item(id, false)),
        MenuItem::new(label(I18nKey::CtxPastePlain)).on_select(move || store::paste_item(id, true)),
        MenuItem::new(label(I18nKey::CtxPreview)).on_select(move || store::open_preview(id)),
        MenuItem::new(label(I18nKey::CtxEdit)).on_select(move || store::open_edit(id)),
        MenuItem::separator(),
        MenuItem::new(label(if favorite {
            I18nKey::CtxUnfav
        } else {
            I18nKey::CtxFav
        }))
        .on_select(move || store::toggle_favorite(id)),
        MenuItem::new(label(if pinned {
            I18nKey::CtxUnpin
        } else {
            I18nKey::CtxPin
        }))
        .on_select(move || store::toggle_pin(id)),
        MenuItem::separator(),
        MenuItem::new(label(I18nKey::CtxOpenFolder))
            .on_select(move || store::open_item_location(id)),
        MenuItem::new(label(I18nKey::ExtractLinks)).on_select(move || store::extract_links(id)),
    ];
    let clean_items: Vec<MenuItem> = TextTransform::ALL
        .into_iter()
        .map(|transform| {
            let transform_id = transform.id();
            MenuItem::new(text_transform_label(transform).to_owned())
                .on_select(move || store::paste_clean(id, transform_id))
        })
        .collect();
    items.push(MenuItem::submenu(
        label(I18nKey::CtxCleanPaste),
        clean_items,
    ));
    items.push(MenuItem::separator());
    items.push(
        MenuItem::new(label(I18nKey::CtxDelete)).on_select(move || store::request_delete(id)),
    );
    drop(popup_menu_at(items, at));
}

fn bottom_bar(p: Palette, s: f32) -> impl IntoElement {
    let selected_n = store::read(|rt| rt.selected.len());
    let total = store::total_count();
    let version = clippi_core::core::channel::display_name();
    view()
        .flex_none()
        .w_full()
        .h(px(30.0 * s))
        .px(px(space::MD * s))
        .flex_row()
        .items_center()
        .gap(px(space::SM * s))
        .bg(p.layer)
        .border_t_1()
        .border_color(p.stroke)
        .child(
            text(format!("{version} · v{}", env!("CLIPPI_APP_VERSION")))
                .text_size(px(10.0 * s))
                .text_color(p.ink_3),
        )
        .child(view().flex_1())
        .when(selected_n > 0, |row| {
            row.child(
                text(format!("✓ {selected_n}"))
                    .text_size(px(10.0 * s))
                    .text_color(p.ink_2),
            )
        })
        .child(
            text(format!("{total}"))
                .text_size(px(10.0 * s))
                .text_color(p.ink_3),
        )
}

/// 全局浮层（Toast / 预览 / 确认弹窗）：作为根布局的直接子元素铺满窗口。
pub fn overlays_root() -> Vec<AnyElement> {
    let p = store::current_palette();
    let s = store::current_font_scale();
    let (preview_id, confirm, toast) =
        store::read(|rt| (rt.preview_id, rt.confirm.clone(), store::toast_message()));
    let mut out: Vec<AnyElement> = Vec::new();
    if let Some((message, warning)) = toast {
        out.push(toast_view(p, s, message, warning).into_element());
    }
    if let Some(id) = preview_id {
        out.push(crate::views::preview::overlay(p, s, id));
    }
    if let Some(confirm) = confirm {
        out.push(confirm_dialog(p, s, confirm).into_element());
    }
    out
}

fn toast_view(p: Palette, s: f32, message: String, warning: bool) -> impl IntoElement {
    view()
        .absolute()
        .left(px(space::MD * s))
        .right(px(space::MD * s))
        .bottom(px(42.0 * s))
        .px(px(space::MD * s))
        .py(px(space::SM * s))
        .rounded(px(radius::MD * s))
        .bg(if warning { p.danger } else { p.flyout })
        .border_1()
        .border_color(if warning { p.danger } else { p.stroke })
        .on_press(store::clear_toast)
        .child(
            text(message)
                .text_size(px(11.5 * s))
                .text_color(if warning { p.on_accent } else { p.ink })
                .number_of_lines(2),
        )
}

fn confirm_dialog(p: Palette, s: f32, confirm: store::ConfirmState) -> impl IntoElement {
    let title: String;
    let message: String;
    let mut action_label: String;
    let (ready, step, kind) = (confirm.ready, confirm.step, confirm.kind);
    match kind {
        ConfirmKind::DeleteItem(_) => {
            title = I18nKey::ConfirmDeleteSingleTitle.text().to_owned();
            message = I18nKey::ConfirmDeleteSingleMsg.text().to_owned();
            action_label = I18nKey::ConfirmDeleteLabel.text().to_owned();
        }
        ConfirmKind::ClearData => {
            let count = store::with_app(|app| app.clear_data_deletable_count()).unwrap_or(0);
            let clearable = store::with_app(|app| app.clearable_history_count()).unwrap_or(0);
            let n = count.max(clearable);
            title = if step == 1 {
                I18nKey::ConfirmClearDataStep1Title.text().to_owned()
            } else {
                I18nKey::ConfirmClearDataStep2Title.text().to_owned()
            };
            message = if step == 1 {
                I18nKey::ConfirmClearDataMsg.fmt(&[&n.to_string()])
            } else {
                I18nKey::ConfirmClearDataStep2Msg.fmt(&[&n.to_string()])
            };
            action_label = if step == 1 {
                I18nKey::DialogConfirm.text().to_owned()
            } else {
                I18nKey::BtnClearData.text().to_owned()
            };
        }
        ConfirmKind::DeleteTransfer(_) => {
            title = I18nKey::ConfirmDeleteSingleTitle.text().to_owned();
            message = I18nKey::ConfirmDeleteSingleMsg.text().to_owned();
            action_label = I18nKey::ConfirmDeleteLabel.text().to_owned();
        }
    }
    let hold = confirm_hold_seconds(&confirm);
    if hold > 0 {
        action_label = I18nKey::DialogHoldLabel.fmt(&[&action_label, &hold.to_string()]);
    }
    let needs_hold = matches!(kind, ConfirmKind::ClearData);
    let options = with_clear_options();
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
                .max_w(px(360.0 * s))
                .flex()
                .flex_col()
                .gap(px(space::MD * s))
                .p(px(space::LG * s))
                .rounded(px(radius::LG * s))
                .bg(p.flyout)
                .border_1()
                .border_color(p.stroke)
                .child(
                    text(title)
                        .text_size(px(14.0 * s))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.ink),
                )
                .child(
                    text(message)
                        .text_size(px(12.0 * s))
                        .text_color(p.ink_2)
                        .number_of_lines(6),
                )
                .when(needs_hold, |dialog| {
                    dialog.child(
                        view()
                            .flex()
                            .flex_col()
                            .gap(px(6.0 * s))
                            .child(clear_option(
                                p,
                                s,
                                I18nKey::ConfirmClearDataIncludeFavorites.text().to_owned(),
                                options.0,
                                0,
                            ))
                            .child(clear_option(
                                p,
                                s,
                                I18nKey::ConfirmClearDataIncludeTagged.text().to_owned(),
                                options.1,
                                1,
                            ))
                            .child(clear_option(
                                p,
                                s,
                                I18nKey::ConfirmClearDataIncludeNoted.text().to_owned(),
                                options.2,
                                2,
                            ))
                            .child(
                                text(I18nKey::ConfirmClearDataSyncWarning.text())
                                    .text_size(px(10.5 * s))
                                    .text_color(p.danger),
                            ),
                    )
                })
                .child(
                    view()
                        .flex_row()
                        .justify_end()
                        .items_center()
                        .gap(px(space::SM * s))
                        .child(ui::action_button(
                            p,
                            s,
                            I18nKey::BtnCancel.text(),
                            false,
                            false,
                            true,
                            store::confirm_cancel,
                        ))
                        .child(ui::action_button(
                            p,
                            s,
                            action_label,
                            true,
                            matches!(
                                kind,
                                ConfirmKind::DeleteItem(_) | ConfirmKind::DeleteTransfer(_)
                            ),
                            ready,
                            store::confirm_proceed,
                        )),
                ),
        )
}

fn clear_option(p: Palette, s: f32, label: String, on: bool, which: u8) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0 * s))
        .on_press(move || store::toggle_clear_option(which))
        .child(
            view()
                .w(px(14.0 * s))
                .h(px(14.0 * s))
                .rounded(px(4.0 * s))
                .border_1()
                .border_color(if on { p.accent } else { p.stroke })
                .bg(if on { p.accent } else { p.flyout })
                .items_center()
                .justify_center()
                .child(
                    text(if on { "✓" } else { "" })
                        .text_size(px(10.0 * s))
                        .text_color(p.on_accent),
                ),
        )
        .child(text(label).text_size(px(11.5 * s)).text_color(p.ink))
}

fn with_clear_options() -> (bool, bool, bool) {
    store::with_app(|app| {
        (
            app.clear_data_include_favorites,
            app.clear_data_include_tagged,
            app.clear_data_include_noted,
        )
    })
    .unwrap_or((false, false, false))
}

fn confirm_hold_seconds(confirm: &store::ConfirmState) -> u64 {
    if confirm.ready || !matches!(confirm.kind, ConfirmKind::ClearData) {
        return 0;
    }
    confirm
        .hold_until
        .map(|until| {
            let left = until.saturating_duration_since(std::time::Instant::now());
            left.as_secs() + u64::from(left.subsec_millis() > 0)
        })
        .unwrap_or(0)
}
