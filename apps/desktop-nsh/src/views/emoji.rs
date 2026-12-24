//! Emoji / 颜文字 / 符号面板：三标签、搜索、最近使用与虚拟网格，点击即粘贴。

use clippi_core::core::i18n_keys::I18nKey;
use nsh_base::input;
use nsh_core::prelude::*;

use crate::store;
use crate::theme::{Palette, radius, space};
use crate::ui;

fn tab_label(tab: usize) -> I18nKey {
    match tab {
        1 => I18nKey::EmojiKaomoji,
        2 => I18nKey::EmojiSymbols,
        _ => I18nKey::EmojiTab,
    }
}

fn search_placeholder(tab: usize) -> I18nKey {
    match tab {
        1 => I18nKey::EmojiSearchKaomoji,
        2 => I18nKey::EmojiSearchSymbols,
        _ => I18nKey::EmojiSearch,
    }
}

/// 页面壳只建一次：搜索框用局部信号，标签/结果在动态区域刷新。
pub fn screen() -> impl IntoElement {
    let p = store::current_palette();
    let s = store::current_font_scale();
    let initial_tab = store::read(|rt| rt.emoji_tab);
    let tab_value = signal(initial_tab);
    let query_value = signal(String::new());
    let grid_ref = element_ref();
    effect(move || {
        let (route, selected, nav, count) = store::read(|rt| {
            (
                rt.route,
                rt.emoji_selected,
                rt.emoji_keyboard_nav,
                rt.emoji_items.len(),
            )
        });
        if route != store::Route::Emoji || !nav || count == 0 {
            return;
        }
        let row = selected / store::EMOJI_COLUMNS;
        grid_ref.scroll_to_index(row as u32, Percentage(0.5), px(0.0), false);
    });
    view()
        .flex_1()
        .w_full()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(
            view()
                .flex_none()
                .flex_row()
                .items_center()
                .gap(px(space::SM * s))
                .px(px(space::MD * s))
                .h(px(44.0 * s))
                .border_b_1()
                .border_color(p.stroke)
                .bg(p.layer)
                .child(
                    text("←")
                        .text_size(px(15.0 * s))
                        .text_color(p.ink_2)
                        .px(px(6.0 * s))
                        .py(px(4.0 * s))
                        .rounded(px(radius::SM * s))
                        .hover(move |style| style.bg(p.hover))
                        .on_press(|| store::set_route(store::Route::Main)),
                )
                .child(
                    text(I18nKey::EmojiPanel.text())
                        .text_size(px(13.0 * s))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.ink),
                )
                .child(view().flex_1())
                .child(dynamic(move || {
                    let tab = tab_value.get();
                    view()
                        .flex_row()
                        .gap(px(6.0 * s))
                        .children((0..3).map(|index| {
                            ui::chip_with_id(
                                p,
                                s,
                                &format!("emoji-kind-{index}"),
                                tab_label(index).text().to_owned(),
                                tab == index,
                                move || {
                                    tab_value.set(index);
                                    query_value.set(String::new());
                                    store::emoji_set_tab(index);
                                },
                            )
                            .into_element()
                        }))
                })),
        )
        .child(dynamic(move || {
            let (tab, category) = store::read(|rt| (rt.emoji_tab, rt.emoji_category));
            let labels = store::emoji_category_labels(tab);
            scroll()
                .horizontal()
                .scrollbar(false)
                .flex_none()
                .w_full()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0 * s))
                        .px(px(space::MD * s))
                        .pb(px(space::XS * s))
                        .children(labels.into_iter().enumerate().map(|(index, label)| {
                            ui::chip_with_id(
                                p,
                                s,
                                &format!("emoji-cat-{index}"),
                                label.text().to_owned(),
                                category == index,
                                move || {
                                    query_value.set(String::new());
                                    store::emoji_set_category(index);
                                },
                            )
                            .into_element()
                        })),
                )
        }))
        .child(
            view()
                .flex_none()
                .px(px(space::MD * s))
                .py(px(space::SM * s))
                .child(
                    view()
                        .w_full()
                        .h(px(34.0 * s))
                        .flex_row()
                        .items_center()
                        .gap(px(6.0 * s))
                        .px(px(space::SM * s))
                        .rounded(px(radius::MD * s))
                        .bg(p.layer)
                        .border_1()
                        .border_color(p.stroke)
                        .child(text("⌕").text_size(px(14.0 * s)).text_color(p.ink_3))
                        .child(
                            input()
                                .value(move || query_value.get())
                                .on_change(move |value: &str| {
                                    query_value.set(value.to_owned());
                                    store::emoji_set_query(value.to_owned());
                                })
                                .on_key_press(move |key: &str| match key {
                                    "ArrowUp" => store::emoji_move_vertical(false),
                                    "ArrowDown" => store::emoji_move_vertical(true),
                                    _ => {}
                                })
                                .on_submit(move |_: &str| store::emoji_paste_selected())
                                .placeholder(move || {
                                    search_placeholder(tab_value.get()).text().to_owned()
                                })
                                .placeholder_color(p.ink_3)
                                .text_size(px(12.0 * s))
                                .text_color(p.ink)
                                .flex_1()
                                .min_w(px(0.0)),
                        ),
                ),
        )
        .child(dynamic(move || emoji_results(p, s, grid_ref)))
}

fn emoji_results(p: Palette, s: f32, grid_ref: ElementRef) -> impl IntoElement {
    let (count, query, tab, category, recent_len, selected) = store::read(|rt| {
        (
            rt.emoji_items.len(),
            rt.emoji_query.clone(),
            rt.emoji_tab,
            rt.emoji_category,
            rt.emoji_recent_len,
            rt.emoji_selected,
        )
    });
    let labels = store::emoji_category_labels(tab);
    let has_recent = tab == 0 && category == 1 && query.is_empty() && recent_len > 0;
    let title = if has_recent {
        I18nKey::EmojiRecent.text().to_owned()
    } else if !query.is_empty() {
        format!("{} · {count}", I18nKey::EmojiSearchResults.text())
    } else {
        labels
            .get(category)
            .map(|key| key.text())
            .unwrap_or_default()
            .to_owned()
    };
    let recent_empty = category == 0 && query.is_empty();
    let rows = count.div_ceil(store::EMOJI_COLUMNS);
    view()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .flex_col()
        .child(
            view()
                .flex_none()
                .px(px(space::MD * s))
                .pb(px(space::XS * s))
                .child(text(title).text_size(px(10.5 * s)).text_color(p.ink_3)),
        )
        .child(if count == 0 {
            view()
                .flex_1()
                .items_center()
                .justify_center()
                .child(
                    view()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(space::SM * s))
                        .child(
                            text(if recent_empty {
                                I18nKey::EmojiRecentEmptyTitle.text()
                            } else {
                                I18nKey::EmojiEmptyTitle.text()
                            })
                            .text_size(px(13.0 * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.ink),
                        )
                        .child(
                            text(if recent_empty {
                                I18nKey::EmojiRecentEmpty.text()
                            } else {
                                I18nKey::EmojiEmpty.text()
                            })
                            .text_size(px(11.0 * s))
                            .text_color(p.ink_3),
                        ),
                )
                .into_element()
        } else {
            list(
                move || rows,
                move |at| emoji_row(p, s, at.index(), tab, selected),
            )
            .keys(move || (0..rows as i64).collect::<Vec<_>>())
            .element_ref(&grid_ref)
            .estimated_item_size(px(44.0 * s))
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .into_element()
        })
}

fn emoji_row(p: Palette, s: f32, row: usize, tab: usize, selected: usize) -> impl IntoElement {
    let start = row * store::EMOJI_COLUMNS;
    let items: Vec<store::EmojiCell> = store::read(|rt| {
        rt.emoji_items
            .get(start..(start + store::EMOJI_COLUMNS).min(rt.emoji_items.len()))
            .map(|slice| slice.to_vec())
            .unwrap_or_default()
    });
    let mut cells: Vec<AnyElement> = Vec::with_capacity(store::EMOJI_COLUMNS);
    for index in 0..store::EMOJI_COLUMNS {
        if let Some(cell) = items.get(index) {
            let text_value = cell.text.clone();
            let click_value = text_value.clone();
            let cell_index = start + index;
            let is_selected = cell_index == selected;
            cells.push(
                view()
                    .w(px(42.0 * s))
                    .h(px(38.0 * s))
                    .items_center()
                    .justify_center()
                    .rounded(px(radius::SM * s))
                    .border_1()
                    .border_color(if is_selected {
                        p.accent
                    } else {
                        p.layer.opacity(0.0)
                    })
                    .when(is_selected, |el| el.bg(p.accent_soft))
                    .hover(move |style| style.bg(p.hover))
                    .active(|style| style.opacity(0.55))
                    .test_id(&format!("emoji-cell-{cell_index}"))
                    .on_press(move || store::emoji_pick(click_value.clone()))
                    .child(
                        text(text_value)
                            .text_size(px(match tab {
                                1 => 15.0 * s,
                                2 => 16.0 * s,
                                _ => 20.0 * s,
                            }))
                            .text_color(p.ink)
                            .number_of_lines(1),
                    )
                    .into_element(),
            );
        } else {
            cells.push(view().w(px(42.0 * s)).h(px(38.0 * s)).into_element());
        }
    }
    view()
        .flex_row()
        .items_center()
        .justify_start()
        .gap(px(2.0 * s))
        .px(px(space::SM * s))
        .child(view().flex_row().gap(px(2.0 * s)).children(cells))
}
