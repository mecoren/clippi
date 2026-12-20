//! Emoji / 颜文字 / 符号选择面板（对齐 gpui 壳 `ui/emoji_panel.rs`）：
//! 三标签、分类条（最近使用 + 各分类）、搜索、虚拟化网格、点击即粘贴、方向键 / Enter / Esc。

use std::borrow::Cow;

use clippi_core::core::emoji::{self, EmojiEntry};
use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::{kaomoji, symbols};
use rune::{
    El, GrowthSpec, Icon, Key, KeyEvent, ScrollSpec, TextStyle, Tx, col, el, row, text, text_input,
};

use crate::state::{State, View};
use crate::theme::{Palette, Typography, WEIGHT_NORMAL, radius, space};
use crate::ui::{self, icons};

/// 单元格高度（虚拟行高）。
const CELL_H: f32 = 40.0;

/// Emoji 标签页的分类表（最近使用 + `PICKER_GROUPS` 对应的 9 组）。
const EMOJI_CATEGORIES: [I18nKey; 10] = [
    I18nKey::EmojiRecent,
    I18nKey::EmojiCategorySmileys,
    I18nKey::EmojiCategoryPeople,
    I18nKey::EmojiCategoryNature,
    I18nKey::EmojiCategoryFood,
    I18nKey::EmojiCategoryTravel,
    I18nKey::EmojiCategoryActivities,
    I18nKey::EmojiCategoryObjects,
    I18nKey::EmojiSymbols,
    I18nKey::EmojiCategoryFlags,
];

fn category_icon(tab: u8, index: usize) -> &'static Icon {
    if index == 0 {
        return &icons::CLOCK;
    }
    match tab {
        0 => match index {
            1 => &icons::FACE_SMILE,
            2 => &icons::CONTACT,
            3 => &icons::ARCHIVE,
            4 => &icons::STAR,
            5 => &icons::FOLDER,
            6 => &icons::FLAG,
            7 => &icons::FILE_TEXT,
            8 => &icons::HASH,
            _ => &icons::FLAG,
        },
        1 => &icons::STICKY_NOTE,
        _ => &icons::HASH,
    }
}

/// 当前标签页的分类名称列表（索引 0 = 最近使用）。
pub fn categories(tab: u8) -> Vec<I18nKey> {
    let mut out = vec![I18nKey::EmojiRecent];
    match tab {
        1 => out.extend(kaomoji::CATEGORIES.iter().map(|(key, _)| *key)),
        2 => out.extend(symbols::CATEGORIES.iter().map(|(key, _)| *key)),
        _ => out.extend(EMOJI_CATEGORIES.iter().skip(1).copied()),
    }
    out
}

/// 网格列数：宽窗口多列，窄面板（324）6 列（颜文字 2 列）。
pub fn columns(window_width: f32, tab: u8) -> usize {
    let cell = if tab == 1 { 125.0 } else { 40.0 };
    let min = if tab == 1 { 2.0 } else { 4.0 };
    (((window_width - 54.0) / cell).floor().max(min)) as usize
}

/// 根据当前状态计算要展示的条目与「最近使用」前缀长度。
pub fn entries_for(s: &State, columns: usize) -> (Vec<&'static EmojiEntry>, usize) {
    let emoji = &s.ui.emoji;
    let source: &'static [EmojiEntry] = match emoji.tab {
        1 => kaomoji::entries(),
        2 => symbols::entries(),
        _ => emoji::emojis(),
    };
    let query = emoji.query.text.trim().to_lowercase();
    let searching = !query.is_empty();
    let mut entries: Vec<&'static EmojiEntry> = Vec::new();
    let mut recent_len = 0;
    if !searching && (emoji.category == 0 || (emoji.tab == 0 && emoji.category == 1)) {
        let settings = &s.app.settings;
        let recent = match emoji.tab {
            1 => &settings.recent_kaomojis,
            2 => &settings.recent_symbols,
            _ => &settings.recent_emojis,
        };
        for text in recent {
            if let Some(entry) = source.iter().find(|entry| entry.text == *text)
                && !entries.iter().any(|old| old.text == entry.text)
            {
                entries.push(entry);
            }
        }
        if emoji.category == 1 {
            entries.truncate(columns);
        }
        recent_len = entries.len();
    }
    if searching || emoji.category != 0 {
        entries.extend(source.iter().filter(|entry| {
            if searching {
                entry.matches(&query)
            } else if emoji.tab == 2 {
                symbols::in_category(entry, emoji.category - 1)
            } else if emoji.tab == 1 {
                kaomoji::in_category(entry, emoji.category - 1)
            } else {
                !entry.variant && entry.group == emoji::PICKER_GROUPS[emoji.category - 1]
            }
        }));
    }
    if emoji.tab == 2 && emoji.category == 1 && !searching {
        entries.sort_by_key(|entry| {
            symbols::COMMON
                .find(entry.text.as_str())
                .unwrap_or(usize::MAX)
        });
    }
    (entries, recent_len)
}

fn search_placeholder(tab: u8) -> I18nKey {
    match tab {
        1 => I18nKey::EmojiSearchKaomoji,
        2 => I18nKey::EmojiSearchSymbols,
        _ => I18nKey::EmojiSearch,
    }
}

fn title_key(s: &State, recent_len: usize) -> I18nKey {
    let emoji = &s.ui.emoji;
    if emoji.tab == 0 && emoji.category == 1 && emoji.query.text.is_empty() && recent_len > 0 {
        I18nKey::EmojiRecent
    } else if !emoji.query.text.trim().is_empty() {
        I18nKey::EmojiSearchResults
    } else {
        categories(emoji.tab)
            .get(emoji.category)
            .copied()
            .unwrap_or(I18nKey::EmojiRecent)
    }
}

pub fn select_tab(s: &mut State, tab: u8) {
    s.ui.emoji.tab = tab;
    s.ui.emoji.category = 1;
    s.ui.emoji.query.replace_text("");
    s.ui.emoji.applied.clear();
    s.ui.emoji.selected = 0;
}

pub fn choose_category(s: &mut State, category: usize) {
    s.ui.emoji.category = category;
    s.ui.emoji.query.replace_text("");
    s.ui.emoji.applied.clear();
    s.ui.emoji.selected = 0;
}

/// 粘贴第 `index` 个条目（必要时按当前列数夹取选中项）。
pub fn paste_at(s: &mut State, index: usize) {
    let tab = s.ui.emoji.tab;
    let cols = columns(s.ui.emoji.last_width.get(), tab);
    let (entries, _) = entries_for(s, cols);
    let Some(entry) = entries.get(index) else {
        return;
    };
    let text = entry.text.clone();
    if s.app.paste_picker_text(&text, tab as usize) {
        s.ui.emoji.selected = index;
    } else {
        s.show_toast(I18nKey::EmojiPasteFailed.text(), true);
    }
}

/// 选择当前位置的条目（Enter）。
pub fn paste_selected(s: &mut State) {
    let index = s.ui.emoji.selected;
    paste_at(s, index);
}

/// 方向键在网格里移动选中项（返回是否消费）。
fn move_selection(s: &mut State, key: &Key) -> bool {
    let tab = s.ui.emoji.tab;
    let cols = columns(s.ui.emoji.last_width.get(), tab);
    let (entries, _) = entries_for(s, cols);
    if entries.is_empty() {
        return true;
    }
    let len = entries.len();
    let current = s.ui.emoji.selected.min(len - 1);
    let next = match key {
        Key::Left => current.saturating_sub(1),
        Key::Right => (current + 1).min(len - 1),
        Key::Up => current.saturating_sub(cols),
        Key::Down => (current + cols).min(len - 1),
        _ => return false,
    };
    s.ui.emoji.selected = next;
    true
}

/// Emoji 视图的按键（在 `state::on_key` 里转发）。
pub fn on_key(s: &mut State, key: &KeyEvent, _tx: &mut Tx) -> bool {
    match &key.key {
        Key::Escape => {
            s.view = View::Clipboard;
            true
        }
        Key::Enter => {
            paste_selected(s);
            true
        }
        Key::Left | Key::Right | Key::Up | Key::Down => move_selection(s, &key.key),
        _ => false,
    }
}

pub fn view(s: &State, p: &Palette, t: &Typography, window_width: f32) -> El {
    let emoji = &s.ui.emoji;
    emoji.last_width.set(window_width);
    let tab = emoji.tab;
    let cols = columns(window_width, tab);
    let (entries, recent_len) = entries_for(s, cols);

    let mut tabs = row().key("emoji-tabs").w_full().gap(4.0).center_y();
    let labels = [
        I18nKey::EmojiTab,
        I18nKey::EmojiKaomoji,
        I18nKey::EmojiSymbols,
    ];
    for (index, label) in labels.into_iter().enumerate() {
        let idx = index as u8;
        let active = tab == idx;
        let mut chip = row()
            .key(format!("emoji-tab-{index}"))
            .role("button")
            .label(label.text().to_owned())
            .checked(active)
            .focusable(true)
            .h(24.0)
            .px(10.0)
            .radius(radius::PILL)
            .gap(4.0)
            .center_y()
            .fill(if active { p.accent_soft() } else { p.glass })
            .border(1.0, p.glass_rim)
            .hover_fill(if active {
                p.accent_soft()
            } else {
                p.glass_hover
            })
            .on_press(move |s: &mut State, _tx: &mut Tx| select_tab(s, idx))
            .child(
                text(label.text().to_owned())
                    .font(t.caption)
                    .color(if active { p.accent } else { p.titanium }),
            );
        if active {
            chip = chip.border(1.0, crate::theme::mix(p.glass_rim, p.accent, 0.3));
        }
        tabs = tabs.child(chip);
    }

    let placeholder_key = search_placeholder(tab);
    let search = text_input(&emoji.query, t.body)
        .key("emoji-search")
        .role("searchbox")
        .label(placeholder_key.text().to_owned())
        .placeholder(placeholder_key.text(), p.titanium_2)
        .color(p.ink)
        .grow(1.0)
        .min_w(0.0)
        .h(28.0)
        .on_edit(|s: &mut State| &mut s.ui.emoji.query)
        .on_submit(|s: &mut State, _tx: &mut Tx| paste_selected(s));
    let search_row = row()
        .key("emoji-search-row")
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(4.0)
        .center_y()
        .radius(radius::CARD)
        .fill(p.glass)
        .border(1.0, p.glass_rim)
        .child(ui::glyph(&icons::SEARCH, 13.0, p.titanium_2))
        .child(search);

    let cats = categories(tab);
    let mut cat_row = row().key("emoji-categories").w_full().gap(2.0).flex_wrap();
    for (index, label) in cats.iter().enumerate() {
        let active = emoji.category == index;
        let ic = category_icon(tab, index);
        cat_row = cat_row.child(
            el().key(format!("emoji-cat-{index}"))
                .role("button")
                .label(label.text().to_owned())
                .help(label.text().to_owned())
                .checked(active)
                .focusable(true)
                .size(24.0, 24.0)
                .radius(radius::SM)
                .center()
                .fill(if active { p.accent_soft() } else { p.glass })
                .border(
                    1.0,
                    if active {
                        crate::theme::mix(p.glass_rim, p.accent, 0.3)
                    } else {
                        p.hairline
                    },
                )
                .hover_fill(if active {
                    p.accent_soft()
                } else {
                    p.glass_hover
                })
                .on_press(move |s: &mut State, _tx: &mut Tx| choose_category(s, index))
                .child(ui::glyph(
                    ic,
                    12.0,
                    if active { p.accent } else { p.titanium },
                )),
        );
    }

    let heading = row().key("emoji-heading").w_full().px(4.0).child(
        text(title_key(s, recent_len).text().to_owned())
            .font(t.caption)
            .color(p.titanium_2),
    );

    let body: El = if entries.is_empty() {
        let key = if emoji.category == 0 && emoji.query.text.is_empty() {
            I18nKey::EmojiRecentEmpty
        } else {
            I18nKey::EmojiEmpty
        };
        col().key("emoji-empty").w_full().grow(1.0).center().child(
            text(key.text().to_owned())
                .font(t.caption)
                .color(p.titanium_2),
        )
    } else {
        let row_count = entries.len().div_ceil(cols);
        let pal = *p;
        let rows = col()
            .key("emoji-grid")
            .w_full()
            .growth(GrowthSpec::default())
            .virtual_rows(
                row_count,
                CELL_H,
                |_s: &State, i| Cow::Owned(format!("emoji-row-{i}")),
                move |s: &State, row_index| {
                    let (entries, _) = entries_for(s, cols);
                    let mut line = row()
                        .key(format!("emoji-line-{row_index}"))
                        .w_full()
                        .h(CELL_H)
                        .gap(2.0)
                        .center_y();
                    let start = row_index * cols;
                    let end = (start + cols).min(entries.len());
                    for index in start..end {
                        let Some(entry) = entries.get(index) else {
                            continue;
                        };
                        let selected = index == s.ui.emoji.selected;
                        let label = entry.label().to_owned();
                        let glyph_size = match s.ui.emoji.tab {
                            1 => 12.0,
                            _ => 20.0,
                        } * s.theme.scale;
                        let style = TextStyle::new(glyph_size, WEIGHT_NORMAL);
                        line = line.child(
                            el().key(format!("emoji-cell-{index}"))
                                .role("button")
                                .label(label.clone())
                                .help(label)
                                .checked(selected)
                                .focusable(true)
                                .grow(1.0)
                                .min_w(0.0)
                                .h(36.0)
                                .radius(radius::SM)
                                .center()
                                .fill(if selected {
                                    pal.accent_soft()
                                } else if s.ui.emoji.tab == 1 {
                                    pal.tile
                                } else {
                                    crate::theme::rgba(0xFFFFFF, 0.0)
                                })
                                .border(
                                    1.0,
                                    if selected {
                                        pal.accent
                                    } else {
                                        crate::theme::rgba(0xFFFFFF, 0.0)
                                    },
                                )
                                .hover_fill(if selected {
                                    pal.accent_soft()
                                } else {
                                    pal.on_card(pal.hover)
                                })
                                .on_press(move |s: &mut State, _tx: &mut Tx| {
                                    s.ui.emoji.selected = index;
                                    paste_at(s, index);
                                })
                                .child(
                                    text(entry.text.clone())
                                        .font(style)
                                        .color(pal.ink)
                                        .truncate(),
                                ),
                        );
                    }
                    // 补齐空位，让最后一行左对齐。
                    for _ in end..(start + cols) {
                        line = line.child(el().grow(1.0));
                    }
                    line
                },
            );
        col()
            .key("emoji-viewport")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .scroll_edge_fade(10.0)
            .child(rows)
    };

    col()
        .key("emoji-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(space::LG)
        .pt(4.0)
        .pb(8.0)
        .gap(6.0)
        .child(tabs)
        .child(search_row)
        .child(cat_row)
        .child(heading)
        .child(body)
}
