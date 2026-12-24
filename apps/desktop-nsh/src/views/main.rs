//! 主窗口：标题栏、搜索与筛选、虚拟化卡片列表、批量条、底部状态与浮层。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::i18n_keys::text_transform_label;
use clippi_core::core::text_transform::TextTransform;
use clippi_core::core::types::{ClipboardItem, DisplayKind, FileData, HotkeyPasteFormat, TagInfo};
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
    let sidebar_tags: Vec<TagInfo> = store::tags()
        .into_iter()
        .filter(|tag| store::tag_pinned(tag.id) || store::tag_filter_active(tag.id))
        .collect();
    let mut body = view()
        .relative()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .flex()
        .flex_row();
    if !sidebar_tags.is_empty() {
        body = body.child(
            view()
                .flex_none()
                .h_full()
                .w(px(64.0 * s))
                .flex()
                .flex_col()
                .gap(px(2.0 * s))
                .py(px(space::SM * s))
                .border_r_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .test_id("tag-sidebar")
                .children(sidebar_tags.into_iter().map(|tag| sidebar_tag(p, s, tag))),
        );
    }
    body.child(
        view()
            .flex_1()
            .min_w(px(0.0))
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
            .child(bottom_bar(p, s)),
    )
}

fn sidebar_tag(p: Palette, s: f32, tag: TagInfo) -> impl IntoElement {
    let id = tag.id;
    let active = store::tag_filter_active(id);
    let pinned = store::tag_pinned(id);
    let dot = crate::views::tag_filter::parse_color(&tag.color, p.accent);
    view()
        .mx(px(4.0 * s))
        .h(px(24.0 * s))
        .flex_none()
        .flex_row()
        .items_center()
        .gap(px(5.0 * s))
        .px(px(5.0 * s))
        .rounded(px(radius::SM * s))
        .bg(if active {
            p.accent_soft
        } else {
            p.layer.opacity(0.0)
        })
        .hover(move |style| style.bg(p.hover))
        .test_id(&format!("sidebar-tag-{id}"))
        .on_press(move || store::toggle_tag_filter(id))
        .on_context_menu(move |_: &ContextMenuEvent| store::toggle_pinned_tag(id))
        .child(
            view()
                .w(px(7.0 * s))
                .h(px(7.0 * s))
                .flex_none()
                .rounded(px(radius::PILL))
                .bg(dot),
        )
        .child(
            text(tag.name.clone())
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(10.5 * s))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    p.accent
                } else if pinned {
                    p.ink
                } else {
                    p.ink_3
                })
                .number_of_lines(1),
        )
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
            rt.alt_pressed,
        )
    });
    let alt_hints = runtime.5 && store::with_settings(|settings| settings.alt_shortcuts_enabled);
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
                    row.child(alt_hint_wrap(
                        p,
                        s,
                        alt_hints.then_some("E".to_owned()),
                        ui::icon_button(p, s, "☺", "Emoji", runtime.0 == Route::Emoji, || {
                            store::set_route(Route::Emoji)
                        }),
                    ))
                })
                .when(transfer_enabled, |row| {
                    row.child(alt_hint_wrap(
                        p,
                        s,
                        alt_hints.then_some("T".to_owned()),
                        ui::icon_button(
                            p,
                            s,
                            "⇅",
                            "Transfer",
                            runtime.0 == Route::Transfer,
                            store::open_transfer,
                        ),
                    ))
                })
                .child(alt_hint_wrap(
                    p,
                    s,
                    alt_hints.then_some("D".to_owned()),
                    ui::icon_button(
                        p,
                        s,
                        "★",
                        "Favorites",
                        fav_active,
                        store::toggle_favorites_filter,
                    ),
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

fn alt_hint_wrap(
    p: Palette,
    s: f32,
    hint: Option<String>,
    child: impl IntoElement,
) -> impl IntoElement {
    view()
        .relative()
        .flex_none()
        .child(child)
        .when_some(hint, move |el, label| {
            el.child(
                view()
                    .absolute()
                    .top(px(-4.0 * s))
                    .right(px(-4.0 * s))
                    .h(px(14.0 * s))
                    .min_w(px(14.0 * s))
                    .px(px(3.0 * s))
                    .items_center()
                    .justify_center()
                    .rounded(px(radius::SM * s))
                    .bg(p.accent)
                    .child(
                        text(label)
                            .text_size(px(8.5 * s))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.on_accent),
                    ),
            )
        })
}

fn search_row(p: Palette, s: f32) -> impl IntoElement {
    let search_ref = element_ref();
    store::bind_search_ref(search_ref);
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
                        .element_ref(&search_ref)
                        .value(move || store::read(|rt| rt.search.clone()))
                        .on_change(move |value: &str| {
                            if let Some((token, delay)) =
                                store::set_search_debounced(value.to_owned())
                            {
                                set_timeout(std::time::Duration::from_millis(delay), move || {
                                    store::commit_search(token)
                                });
                            }
                        })
                        .on_submit(move |_: &str| store::paste_selected_default())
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

pub(crate) fn type_label(key: &str) -> String {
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
    let hotkeys = store::hotkeys_only();
    let has_search = store::read(|rt| !rt.search.is_empty());
    let alt_hints = store::read(|rt| rt.alt_pressed)
        && store::with_settings(|settings| settings.alt_shortcuts_enabled);
    let mut row = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0 * s))
        .child(ui::chip_with_id(
            p,
            s,
            "tag-filter-toggle",
            I18nKey::FilterTagsTooltip.text().to_owned(),
            store::read(|rt| rt.tag_panel_open)
                || store::tags()
                    .iter()
                    .any(|tag| store::tag_filter_active(tag.id)),
            store::toggle_tag_panel,
        ))
        .children(keys.into_iter().enumerate().map(move |(index, key)| {
            let active = store::type_filter_active(key);
            let hint = (alt_hints && index < 9).then(|| (index + 1).to_string());
            alt_hint_wrap(
                p,
                s,
                hint,
                ui::chip(p, s, type_label(key), active, move || {
                    store::toggle_type_filter(key)
                }),
            )
            .into_element()
        }));
    if store::has_hotkey_items() {
        row = row.child(alt_hint_wrap(
            p,
            s,
            alt_hints.then_some("H".to_owned()),
            ui::chip(
                p,
                s,
                I18nKey::TitlebarTooltipHotkeys.text().to_owned(),
                hotkeys,
                store::toggle_hotkeys_filter,
            ),
        ));
    }
    row.children(store::tags().into_iter().map(|tag| {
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
    .child(alt_hint_wrap(
        p,
        s,
        alt_hints.then_some("D".to_owned()),
        ui::chip(
            p,
            s,
            I18nKey::CtxFav.text().to_owned(),
            fav,
            store::toggle_favorites_filter,
        ),
    ))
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
    .child(ui::chip_with_id(
        p,
        s,
        "type-config-toggle",
        I18nKey::FilterConfigTitle.text().to_owned(),
        store::read(|rt| rt.type_config_open),
        store::toggle_type_config_panel,
    ))
    .on_context_menu(move |_: &ContextMenuEvent| store::toggle_type_config_panel())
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
                || {
                    let plain = store::with_settings(|settings| settings.copy_as_plain_text);
                    store::batch_paste(plain);
                },
            ))
            .child(ui::chip(
                p,
                s,
                I18nKey::CtxBatchTag.text().to_owned(),
                false,
                store::open_tag_picker_for_selection,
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
        .test_id("clipboard-list")
        .keys(|| store::read(|rt| rt.item_ids()))
        .on_load_more(store::load_more_items)
        .load_more_threshold(3.0)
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

fn card_favicon_path(item: &ClipboardItem) -> Option<String> {
    if item.display_kind() != DisplayKind::Link {
        return None;
    }
    let domain = clippi_core::core::types::url_domain(&item.full_text);
    if domain.is_empty() {
        return None;
    }
    clippi_core::services::favicon::favicon_cache_path(&domain)
}

fn card_image_thumb_path(item: &ClipboardItem) -> Option<String> {
    if item.display_kind() != DisplayKind::Image {
        return None;
    }
    if let Some(thumb) = clippi_core::platform::clipboard::image_thumbnail_path(item.content_hash) {
        return Some(thumb.to_string_lossy().to_string());
    }
    if !item.image_path.is_empty() {
        clippi_core::platform::clipboard::ensure_thumbnail_for_image(
            &item.image_path,
            item.content_hash,
        );
    }
    None
}

fn card_source_icon_path(item: &ClipboardItem) -> Option<String> {
    if item.source_app_name.is_empty() {
        return None;
    }
    clippi_core::core::paths::cache_app_icon(&item.source_app_name, &item.source_app_icon)
        .filter(|path| path.exists())
        .map(|path| path.to_string_lossy().to_string())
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
    let note_editing = store::read(|rt| rt.note_edit.as_ref().is_some_and(|state| state.id == id));
    let hotkey_recording = store::read(|rt| {
        rt.hotkey_record
            .as_ref()
            .filter(|state| state.id == id)
            .cloned()
    });
    let context = store::item_context(&item);
    let favicon = card_favicon_path(&item);
    let thumb = card_image_thumb_path(&item);
    let source_icon = card_source_icon_path(&item);
    let uploading = context.is_file
        && store::with_app(|app| {
            FileData::from_json(&item.file_data)
                .files
                .iter()
                .any(|file| app.pending_transfer_uploads.contains(&file.path))
        })
        .unwrap_or(false);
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
        .test_id(&format!("card-{id}"))
        .rounded(px(radius::LG * s))
        .bg(bg)
        .border_1()
        .border_color(if selected { p.accent } else { p.stroke })
        .overflow_hidden()
        .hover(move |style| style.bg(if selected { p.selected } else { p.hover }))
        .on_press_down(move |event: &PressEvent| {
            store::drag_candidate_begin(id, event.page_position.x.0, event.page_position.y.0);
        })
        .on_mouse_move(move |event: &MouseEvent| {
            if event.pressed_button.is_some() {
                store::drag_candidate_move(id, event.page_position.x.0, event.page_position.y.0);
            }
        })
        .on_mouse_up(move |_: &MouseEvent| store::drag_candidate_end())
        .on_mouse_enter(move |event: &MouseEvent| {
            hovered.set(true);
            if let Some((token, delay)) =
                store::hover_preview_enter(id, event.page_position.x.0, event.page_position.y.0)
            {
                set_timeout(std::time::Duration::from_millis(delay), move || {
                    store::hover_preview_commit(token)
                });
            }
        })
        .on_mouse_leave(move |_: &MouseEvent| {
            hovered.set(false);
            if let Some((token, item_id)) = store::hover_preview_leave(id) {
                set_timeout(std::time::Duration::from_millis(180), move || {
                    store::hover_preview_maybe_hide(token, item_id)
                });
            }
        })
        .on_context_menu(move |event: &ContextMenuEvent| {
            let selected_ids = store::read(|rt| rt.selected.clone());
            if selected_ids.len() > 1 && selected_ids.contains(&id) {
                open_batch_menu(event.page_position);
            } else {
                store::select_item(id, false, false);
                open_card_menu(id, event.page_position);
            }
        })
        .on_press(move |event: &PressEvent| {
            let ctrl = event.modifiers.ctrl || event.modifiers.cmd;
            let shift = event.modifiers.shift;
            if !ctrl && !shift && event.clicks >= 2 {
                store::select_item(id, false, false);
                store::paste_item_default(id);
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
                .when_some(favicon, |row, path| {
                    row.child(
                        image(path)
                            .w(px(14.0 * s))
                            .h(px(14.0 * s))
                            .rounded(px(3.0 * s)),
                    )
                })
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
            view()
                .flex_row()
                .gap(px(6.0 * s))
                .items_center()
                .when_some(thumb, |row, path| {
                    row.child(
                        image(path)
                            .w(px(46.0 * s))
                            .h(px(36.0 * s))
                            .rounded(px(radius::SM * s)),
                    )
                })
                .child(
                    text(preview)
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(12.5 * s))
                        .text_color(p.ink)
                        .number_of_lines(2),
                ),
        );
    if note_editing {
        body = body.child(inline_note_editor(p, s, item.note.clone()));
    } else if !item.note.trim().is_empty() {
        body = body.child(
            text(format!("✎ {}", item.note.trim()))
                .text_size(px(11.0 * s))
                .text_color(p.ink_2)
                .number_of_lines(1),
        );
    }
    if let Some(record) = hotkey_recording {
        body = body.child(inline_hotkey_recorder(p, s, &item, &record));
    }
    let mut meta = view().flex_row().items_center().gap(px(6.0 * s));
    if !item.source_app_name.is_empty() {
        let app_row = view().flex_row().items_center().gap(px(4.0 * s));
        let app_row = if let Some(path) = source_icon {
            app_row.child(image(path).w(px(12.0 * s)).h(px(12.0 * s)))
        } else {
            app_row
        };
        meta = meta.child(
            app_row.child(
                text(item.source_app_name.clone())
                    .text_size(px(10.0 * s))
                    .text_color(p.ink_3)
                    .number_of_lines(1),
            ),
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
    if uploading {
        meta = meta.child(
            text(I18nKey::TransferUploading.text())
                .text_size(px(10.0 * s))
                .text_color(p.accent)
                .px(px(5.0 * s))
                .py(px(1.0 * s))
                .rounded(px(radius::SM * s))
                .bg(p.accent_soft),
        );
    }
    meta = meta.child(view().flex_1());
    if context.has_hotkey {
        meta = meta.child(
            text(format!("⌨ {}", item.custom_hotkey))
                .text_size(px(10.0 * s))
                .text_color(p.accent),
        );
    }
    body = body.child(meta);
    body = body.child(when(
        move || selected || hovered.get(),
        move || card_actions(p, s, id, favorite, pinned, context),
    ));
    view()
        .w_full()
        .px(px(space::MD * s))
        .pb(px(space::SM * s))
        .child(card.child(body))
        .into_element()
}

fn inline_note_editor(p: Palette, s: f32, initial: String) -> impl IntoElement {
    let value = signal(initial);
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0 * s))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .h(px(28.0 * s))
                .flex_row()
                .items_center()
                .px(px(space::SM * s))
                .rounded(px(radius::SM * s))
                .bg(p.flyout)
                .border_1()
                .border_color(p.accent)
                .child(
                    input()
                        .value(move || value.get())
                        .on_change(move |text: &str| value.set(text.to_owned()))
                        .on_submit(move |_: &str| store::save_note_edit(value.get_untracked()))
                        .auto_focus(true)
                        .placeholder(I18nKey::EditNote.text().to_owned())
                        .placeholder_color(p.ink_3)
                        .text_size(px(11.0 * s))
                        .text_color(p.ink)
                        .flex_1()
                        .min_w(px(0.0)),
                ),
        )
        .child(ui::chip(
            p,
            s,
            I18nKey::EditSave.text().to_owned(),
            true,
            move || store::save_note_edit(value.get_untracked()),
        ))
        .child(ui::chip(
            p,
            s,
            I18nKey::BtnCancel.text().to_owned(),
            false,
            store::cancel_note_edit,
        ))
}

fn hotkey_format_label(format: HotkeyPasteFormat) -> I18nKey {
    match format {
        HotkeyPasteFormat::Default => I18nKey::HotkeyFormatDefault,
        HotkeyPasteFormat::PlainText => I18nKey::HotkeyFormatPlainText,
        HotkeyPasteFormat::ImageBitmap => I18nKey::HotkeyFormatBitmap,
        HotkeyPasteFormat::ImagePath => I18nKey::HotkeyFormatImagePath,
        HotkeyPasteFormat::OcrText => I18nKey::HotkeyFormatOcr,
        HotkeyPasteFormat::FilePath => I18nKey::HotkeyFormatFilePath,
        HotkeyPasteFormat::Rgb => I18nKey::HotkeyFormatRgb,
        HotkeyPasteFormat::Hex => I18nKey::HotkeyFormatHex,
    }
}

fn inline_hotkey_recorder(
    p: Palette,
    s: f32,
    item: &ClipboardItem,
    record: &store::HotkeyRecordState,
) -> impl IntoElement {
    let formats = store::hotkey_formats_for_item(item);
    let selected = store::parse_hotkey_format(&record.format);
    let pending = record.pending_single.clone();
    let prompt = if let Some(ref candidate) = pending {
        format!("{} · {candidate}", I18nKey::HotkeySingleAwaiting.text())
    } else {
        I18nKey::HotkeyPressToRecord.text().to_owned()
    };
    view()
        .flex()
        .flex_col()
        .gap(px(6.0 * s))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0 * s))
                .child(
                    text(prompt)
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(11.0 * s))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.accent),
                )
                .when(pending.is_some(), |row| {
                    row.child(ui::chip(
                        p,
                        s,
                        I18nKey::HotkeyConfirmSingle.text().to_owned(),
                        true,
                        store::confirm_pending_single_hotkey,
                    ))
                })
                .child(ui::chip(
                    p,
                    s,
                    I18nKey::BtnCancel.text().to_owned(),
                    false,
                    store::cancel_hotkey_recording,
                )),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(4.0 * s))
                .children(formats.into_iter().map(move |format| {
                    ui::chip(
                        p,
                        s,
                        hotkey_format_label(format).text().to_owned(),
                        selected == format,
                        move || store::set_hotkey_record_format(format),
                    )
                    .into_element()
                })),
        )
}

fn card_action_chip(
    p: Palette,
    s: f32,
    label: String,
    accent: bool,
    color: Option<Rgba>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    text(label)
        .text_size(px(10.5 * s))
        .text_color(color.unwrap_or(if accent { p.on_accent } else { p.ink_2 }))
        .px(px(6.0 * s))
        .py(px(2.0 * s))
        .rounded(px(radius::SM * s))
        .bg(if accent { p.accent } else { p.hover })
        .on_press(on_press)
}

fn card_icon_action(
    p: Palette,
    s: f32,
    glyph: &'static str,
    color: Option<Rgba>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    text(glyph)
        .text_size(px(11.0 * s))
        .text_color(color.unwrap_or(p.ink_2))
        .px(px(5.0 * s))
        .py(px(2.0 * s))
        .rounded(px(radius::SM * s))
        .bg(p.hover)
        .on_press(on_press)
}

fn card_icon_action_event(
    p: Palette,
    s: f32,
    glyph: &'static str,
    color: Option<Rgba>,
    on_press: impl Fn(&PressEvent) + 'static,
) -> impl IntoElement {
    text(glyph)
        .text_size(px(11.0 * s))
        .text_color(color.unwrap_or(p.ink_2))
        .px(px(5.0 * s))
        .py(px(2.0 * s))
        .rounded(px(radius::SM * s))
        .bg(p.hover)
        .on_press(on_press)
}

fn card_actions(
    p: Palette,
    s: f32,
    id: i64,
    favorite: bool,
    pinned: bool,
    context: store::ItemContext,
) -> impl IntoElement {
    let text_item = !context.is_image && !context.is_file;
    let has_links = context.has_links;
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0 * s))
        .justify_end()
        .child(card_action_chip(
            p,
            s,
            I18nKey::CtxCopy.text().to_owned(),
            false,
            None,
            move || store::copy_item(id),
        ))
        .child(card_action_chip(
            p,
            s,
            I18nKey::CtxPaste.text().to_owned(),
            true,
            None,
            move || store::paste_item_default(id),
        ))
        .when(has_links, |row| {
            row.child(card_icon_action(p, s, "🔗", Some(p.accent), move || {
                store::extract_links(id)
            }))
        })
        .when(text_item, |row| {
            row.child(card_icon_action_event(
                p,
                s,
                "✂",
                None,
                move |event: &PressEvent| open_clean_menu(id, event.page_position),
            ))
        })
        .child(card_icon_action(p, s, "✎", None, move || {
            store::open_edit(id)
        }))
        .child(card_icon_action(
            p,
            s,
            "★",
            Some(if favorite { p.fav } else { p.ink_2 }),
            move || store::toggle_favorite(id),
        ))
        .child(card_icon_action(
            p,
            s,
            "⚲",
            Some(if pinned { p.pin } else { p.ink_2 }),
            move || store::toggle_pin(id),
        ))
        .child(card_icon_action(p, s, "⤢", None, move || {
            store::open_preview(id)
        }))
        .child(card_icon_action_event(
            p,
            s,
            "⋯",
            None,
            move |event: &PressEvent| open_card_more_menu(id, event.page_position),
        ))
        .child(card_icon_action(p, s, "🗑", None, move || {
            store::request_delete(id)
        }))
}

fn menu_item(
    label: impl Into<String>,
    shortcut: Option<&str>,
    action: impl Fn() + 'static,
) -> MenuItem {
    let item = MenuItem::new(label.into()).on_select(action);
    match shortcut {
        Some(shortcut) => item.shortcut(shortcut),
        None => item,
    }
}

fn open_card_menu(id: i64, at: nsh_core::Point<nsh_core::Points>) {
    let Some((_item, ctx)) = store::context_for_id(id) else {
        return;
    };
    let label = |key: I18nKey| key.text().to_owned();
    let mut items = vec![
        menu_item(label(I18nKey::CtxCopy), Some("mod+c"), move || {
            store::copy_item(id)
        }),
        menu_item(label(I18nKey::CtxPreview), Some("mod+p"), move || {
            store::open_preview(id)
        }),
        menu_item(label(I18nKey::CtxPaste), Some("enter"), move || {
            store::paste_item_default(id)
        }),
    ];
    if ctx.is_rich_text {
        items.push(menu_item(
            label(I18nKey::CtxPastePlain),
            Some("shift+enter"),
            move || store::paste_item_plain(id),
        ));
    }
    if ctx.is_color {
        if ctx.is_hex {
            items.push(menu_item(label(I18nKey::CtxPasteAsRgb), None, move || {
                store::paste_variant(id, "rgb")
            }));
        } else {
            items.push(menu_item(label(I18nKey::CtxPasteAsHex), None, move || {
                store::paste_variant(id, "hex")
            }));
        }
    }
    items.push(MenuItem::separator());
    if !ctx.is_image && !ctx.is_file {
        items.push(menu_item(
            label(I18nKey::CtxEdit),
            Some("mod+e"),
            move || store::open_edit(id),
        ));
    }
    items.push(menu_item(label(I18nKey::EditNote), Some("f2"), move || {
        store::start_note_edit(id)
    }));
    if ctx.has_hotkey {
        items.push(menu_item(
            label(I18nKey::CtxChangeHotkey),
            None,
            move || store::start_hotkey_recording(id),
        ));
        items.push(menu_item(
            label(I18nKey::CtxRemoveHotkey),
            None,
            move || store::remove_item_hotkey(id),
        ));
    } else {
        items.push(menu_item(label(I18nKey::CtxSetHotkey), None, move || {
            store::start_hotkey_recording(id)
        }));
    }
    if ctx.is_image {
        items.push(menu_item(
            label(I18nKey::CtxOpenImage),
            Some("space"),
            move || store::open_original_image(id),
        ));
        items.push(menu_item(
            label(I18nKey::CtxPasteImagePath),
            None,
            move || store::paste_variant(id, "image_path"),
        ));
        items.push(menu_item(
            label(I18nKey::CtxPasteImageBitmap),
            Some("mod+enter"),
            move || store::paste_variant(id, "bitmap"),
        ));
        items.push(menu_item(label(I18nKey::CtxPasteOcr), None, move || {
            store::paste_variant(id, "ocr")
        }));
        items.push(menu_item(label(I18nKey::CtxDetectQr), None, move || {
            store::qr_detect(id)
        }));
    }
    items.push(menu_item(
        label(I18nKey::CtxTag),
        Some("mod+t"),
        move || store::open_tag_picker_for_item(id),
    ));
    if ctx.is_link {
        items.push(menu_item(
            label(I18nKey::CtxOpenLink),
            Some("space"),
            move || store::open_item_location(id),
        ));
    }
    if ctx.is_path || ctx.is_file {
        items.push(menu_item(
            label(I18nKey::CtxOpenFolder),
            Some("space"),
            move || store::open_item_location(id),
        ));
    }
    if ctx.opens_in_editor {
        items.push(menu_item(
            label(I18nKey::CtxOpenText),
            Some("space"),
            move || store::open_item_in_editor(id),
        ));
    }
    if ctx.is_file {
        items.push(menu_item(
            label(I18nKey::CtxPasteFilePath),
            None,
            move || store::paste_variant(id, "file_path"),
        ));
    }
    if ctx.is_file && !ctx.is_transfer && ctx.transfer_enabled {
        items.push(menu_item(
            label(I18nKey::UploadToTransfer),
            None,
            move || store::upload_to_transfer(id),
        ));
    }
    if ctx.has_links {
        items.push(menu_item(label(I18nKey::ExtractLinks), None, move || {
            store::extract_links(id)
        }));
    }
    items.push(MenuItem::separator());
    items.push(menu_item(
        label(if ctx.is_pinned {
            I18nKey::CtxUnpin
        } else {
            I18nKey::CtxPin
        }),
        None,
        move || store::toggle_pin(id),
    ));
    items.push(menu_item(
        label(if ctx.is_favorite {
            I18nKey::CtxUnfav
        } else {
            I18nKey::CtxFav
        }),
        Some("mod+d"),
        move || store::toggle_favorite(id),
    ));
    items.push(MenuItem::separator());
    items.push(menu_item(
        label(I18nKey::CtxDelete),
        Some("delete"),
        move || store::request_delete(id),
    ));
    store::mark_menu_opened();
    drop(popup_menu_at(items, at));
}

fn open_batch_menu(at: nsh_core::Point<nsh_core::Points>) {
    let ids = store::read(|rt| rt.selected.clone());
    if ids.is_empty() {
        return;
    }
    let count = ids.len();
    let can_merge = store::with_app(|app| app.can_merge_selected_items()).unwrap_or(false);
    let label = |key: I18nKey| key.text().to_owned();
    let mut items = vec![menu_item(
        I18nKey::CtxBatchPasteN.fmt(&[&count.to_string()]),
        None,
        move || {
            let plain = store::with_settings(|settings| settings.copy_as_plain_text);
            store::batch_paste(plain);
        },
    )];
    if can_merge {
        items.push(menu_item(
            label(I18nKey::CtxMergeSelected),
            None,
            store::merge_selected,
        ));
    }
    items.push(MenuItem::separator());
    items.push(menu_item(
        label(I18nKey::CtxBatchTag),
        Some("mod+t"),
        store::open_tag_picker_for_selection,
    ));
    items.push(MenuItem::separator());
    items.push(menu_item(
        label(I18nKey::CtxBatchPin),
        None,
        store::batch_toggle_pin,
    ));
    items.push(menu_item(
        label(I18nKey::CtxBatchFav),
        Some("mod+d"),
        store::batch_toggle_favorite,
    ));
    items.push(MenuItem::separator());
    items.push(menu_item(
        label(I18nKey::CtxBatchDelete),
        Some("delete"),
        store::request_delete_selected,
    ));
    store::mark_menu_opened();
    drop(popup_menu_at(items, at));
}

fn open_card_more_menu(id: i64, at: nsh_core::Point<nsh_core::Points>) {
    let Some((_item, ctx)) = store::context_for_id(id) else {
        return;
    };
    let label = |key: I18nKey| key.text().to_owned();
    let mut items = vec![menu_item(
        label(I18nKey::CtxPreview),
        Some("mod+p"),
        move || store::open_preview(id),
    )];
    if ctx.is_link {
        items.push(menu_item(label(I18nKey::CtxOpenLink), None, move || {
            store::open_item_location(id)
        }));
    } else if ctx.is_path || ctx.is_file {
        items.push(menu_item(
            label(I18nKey::CtxOpenFolder),
            Some("space"),
            move || store::open_item_location(id),
        ));
    } else if ctx.opens_in_editor {
        items.push(menu_item(
            label(I18nKey::CtxOpenText),
            Some("space"),
            move || store::open_item_in_editor(id),
        ));
    }
    if ctx.is_image {
        items.push(menu_item(
            label(I18nKey::CtxPasteImageBitmap),
            None,
            move || store::paste_variant(id, "bitmap"),
        ));
        items.push(menu_item(label(I18nKey::CtxOpenImage), None, move || {
            store::open_original_image(id)
        }));
    }
    items.push(menu_item(label(I18nKey::EditNote), Some("f2"), move || {
        store::start_note_edit(id)
    }));
    items.push(menu_item(
        label(I18nKey::CtxTag),
        Some("mod+t"),
        move || store::open_tag_picker_for_item(id),
    ));
    store::mark_menu_opened();
    drop(popup_menu_at(items, at));
}

fn open_clean_menu(id: i64, at: nsh_core::Point<nsh_core::Points>) {
    let items: Vec<MenuItem> = TextTransform::ALL
        .into_iter()
        .map(|transform| {
            let transform_id = transform.id();
            menu_item(text_transform_label(transform), None, move || {
                store::paste_clean(id, transform_id)
            })
        })
        .collect();
    store::mark_menu_opened();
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
    out.push(crate::views::hover_preview::overlay(p, s));
    if let Some(id) = preview_id {
        out.push(crate::views::preview::overlay(p, s, id));
    }
    out.push(crate::views::tag_filter::panel_overlay(p, s));
    out.push(crate::views::type_config::overlay(p, s));
    if store::read(|rt| rt.tag_edit.is_some()) {
        out.push(crate::views::tag_filter::edit_overlay(p, s));
    }
    if store::read(|rt| rt.tag_picker.is_some()) {
        out.push(crate::views::tag_picker::overlay(p, s));
    }
    out.push(crate::views::dialogs::privacy_overlay(p, s));
    out.push(crate::views::dialogs::blacklist_overlay(p, s));
    out.push(crate::views::dialogs::font_picker_overlay(p, s));
    out.push(crate::views::backend_editor::overlay(p, s));
    out.push(crate::views::dialogs::data_dialog_overlay(p, s));
    out.extend(crate::views::dialogs::config_sync_overlays(p, s));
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
    let (ready, step, kind) = (confirm.ready, confirm.step, confirm.kind.clone());
    match &kind {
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
        ConfirmKind::RestoreBackup => {
            title = if step == 1 {
                I18nKey::RestoreConfirmStep1Title.text().to_owned()
            } else {
                I18nKey::RestoreConfirmStep2Title.text().to_owned()
            };
            message = if step == 1 {
                format!(
                    "{} {}",
                    I18nKey::RestoreConfirmStep1Msg.text(),
                    store::pending_restore_selection_labels()
                )
            } else {
                I18nKey::RestoreConfirmStep2Msg.text().to_owned()
            };
            action_label = if step == 1 {
                I18nKey::DialogStepContinue.text().to_owned()
            } else {
                I18nKey::RestoreConfirmFinalLabel.text().to_owned()
            };
        }
        ConfirmKind::MigrateDb => {
            title = if step == 1 {
                I18nKey::ConfirmMoveDbStep1Title.text().to_owned()
            } else {
                I18nKey::ConfirmMoveDbStep2Title.text().to_owned()
            };
            message = if step == 1 {
                I18nKey::ConfirmMoveDbMsg.text().to_owned()
            } else {
                I18nKey::ConfirmMoveDbStep2Msg.text().to_owned()
            };
            action_label = if step == 1 {
                I18nKey::DialogStepContinue.text().to_owned()
            } else {
                I18nKey::DialogConfirm.text().to_owned()
            };
        }
        ConfirmKind::DeleteTag(id) => {
            let name = store::tags()
                .into_iter()
                .find(|tag| tag.id == *id)
                .map(|tag| tag.name)
                .unwrap_or_default();
            title = if step == 1 {
                I18nKey::ConfirmDeleteTagTitle.text().to_owned()
            } else {
                I18nKey::ConfirmDeleteTagStep2Title.text().to_owned()
            };
            message = I18nKey::ConfirmDeleteTagMsg.fmt(&[&name]);
            action_label = I18nKey::ConfirmDeleteLabel.text().to_owned();
        }
        ConfirmKind::DeleteTransfer(_) => {
            title = I18nKey::ConfirmDeleteSingleTitle.text().to_owned();
            message = I18nKey::ConfirmDeleteSingleMsg.text().to_owned();
            action_label = I18nKey::ConfirmDeleteLabel.text().to_owned();
        }
        ConfirmKind::DeleteTransferBatch(hashes) => {
            title = I18nKey::ConfirmBatchTitle.text().to_owned();
            message = I18nKey::ConfirmBatchMsg.fmt(&[&hashes.len().to_string()]);
            action_label = I18nKey::ConfirmDeleteLabel.text().to_owned();
        }
    }
    let hold = confirm_hold_seconds(&confirm);
    if hold > 0 {
        action_label = I18nKey::DialogHoldLabel.fmt(&[&action_label, &hold.to_string()]);
    }
    let needs_hold = matches!(
        &kind,
        ConfirmKind::ClearData
            | ConfirmKind::DeleteTag(_)
            | ConfirmKind::RestoreBackup
            | ConfirmKind::MigrateDb
    );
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
                                &kind,
                                ConfirmKind::DeleteItem(_)
                                    | ConfirmKind::DeleteTransfer(_)
                                    | ConfirmKind::DeleteTransferBatch(_)
                                    | ConfirmKind::DeleteTag(_)
                                    | ConfirmKind::RestoreBackup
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
    if confirm.ready
        || !matches!(
            &confirm.kind,
            ConfirmKind::ClearData
                | ConfirmKind::DeleteTag(_)
                | ConfirmKind::RestoreBackup
                | ConfirmKind::MigrateDb
        )
    {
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
