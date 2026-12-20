//! 浮层面板：右键菜单、确认弹窗、标签选择器、标签筛选面板、类型筛选配置。
//!
//! 都由 `state::UiState.panel` 驱动，渲染在根节点之上（`absolute` 全屏层）；点击面板项执行
//! [`crate::actions::dispatch`] 并关闭面板。

use clippi_core::core::i18n_keys::I18nKey;
use rune::{Color, El, Tx, col, el, row, text, text_input};

use crate::actions::{self, MenuEntry};
use crate::state::{Confirm, Panel, State};
use crate::theme::{self, Palette, Typography, radius};
use crate::ui::{self, icons};
use crate::views::filter_bar::{type_table, visible_type_keys};

/// 当前面板的浮层（无面板或内联备注编辑时返回 `None`）。
pub fn view(s: &State, p: &Palette, t: &Typography, window_width: f32) -> Option<El> {
    match s.ui.panel.as_ref()? {
        Panel::Menu {
            items,
            x,
            y,
            target,
        } => Some(menu(p, t, items.clone(), *x, *y, *target, window_width)),
        Panel::Confirm(confirm) => Some(confirm_dialog(s, p, t, confirm)),
        Panel::TagPicker { batch } => Some(tag_picker(s, p, t, *batch, window_width)),
        Panel::TagPanel => Some(tag_panel(s, p, t, window_width)),
        Panel::TypeConfig => Some(type_config(s, p, t, window_width)),
        Panel::NoteEdit { .. } => None,
    }
}

fn panel_left(window_width: f32, width: f32) -> f32 {
    (window_width - width - 8.0).max(8.0)
}

fn menu(
    p: &Palette,
    t: &Typography,
    items: Vec<MenuEntry>,
    x: f32,
    y: f32,
    target: Option<i64>,
    window_width: f32,
) -> El {
    let left = x.clamp(4.0, (window_width - 204.0).max(4.0));
    let mut panel = col()
        .key("menu-panel")
        .role("menu")
        .absolute(left, y.max(4.0))
        .w(196.0)
        .padding(4.0)
        .gap(2.0)
        .radius(radius::LG)
        .fill(theme::over(p.air, p.flyout))
        .border(1.0, p.hairline);
    for (index, entry) in items.into_iter().enumerate() {
        match entry {
            MenuEntry::Separator => {
                panel = panel.child(
                    el().key(format!("menu-sep-{index}"))
                        .h(1.0)
                        .w_full()
                        .my(2.0)
                        .fill(p.hairline),
                );
            }
            MenuEntry::Item(item) => {
                let action = item.action;
                let fg = if item.danger { p.ember } else { p.ink };
                let mut entry = row()
                    .key(format!("menu-item-{index}"))
                    .role("button")
                    .label(item.label.clone())
                    .h(28.0)
                    .w_full()
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(radius::SM)
                    .hover_fill(p.on_card(p.press))
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.ui.panel = None;
                        actions::dispatch(s, action, target, tx);
                    })
                    .child(text(item.label).font(t.body).color(fg).grow(1.0));
                if let Some(shortcut) = item.shortcut {
                    entry = entry.child(text(shortcut).font(t.caption).color(p.titanium_2));
                }
                panel = panel.child(entry);
            }
        }
    }
    modal_layer("menu-layer", p, panel)
}

/// 全屏浮层：半透明遮罩垫底，内容浮在上面（内容自身决定位置）。
fn modal_layer(key: &'static str, _p: &Palette, content: El) -> El {
    el().key(key)
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(
            el().key("modal-backdrop")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .on_press(|s: &mut State, _tx: &mut Tx| s.ui.panel = None),
        )
        .child(content)
}

fn confirm_dialog(s: &State, p: &Palette, t: &Typography, confirm: &Confirm) -> El {
    let holding = confirm.hold_seconds > 0 && s.ui.hold_left > 0;
    let label = if holding {
        I18nKey::DialogHoldLabel.fmt(&[&confirm.confirm_label, &s.ui.hold_left.to_string()])
    } else {
        confirm.confirm_label.clone()
    };
    let (bg, fg) = if confirm.danger {
        (p.control, p.ember)
    } else {
        (p.primary_glass(), p.on_primary_glass())
    };
    let ok = el()
        .key("confirm-ok")
        .role("button")
        .label(label.clone())
        .h(30.0)
        .px(14.0)
        .radius(radius::PILL)
        .center()
        .fill(if holding { p.control } else { bg })
        .border(
            1.0,
            if holding {
                p.hairline
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if holding { p.control } else { bg })
        .on_press(|s: &mut State, _tx: &mut Tx| {
            let Some(Panel::Confirm(c)) = s.ui.panel.as_ref() else {
                return;
            };
            if c.hold_seconds > 0 && s.ui.hold_left > 0 {
                return;
            }
            let action = c.action.clone();
            s.ui.panel = None;
            actions::run_confirm(s, &action);
        })
        .child(
            text(label)
                .font(t.body_medium)
                .color(if holding { p.titanium_2 } else { fg }),
        );
    let card = col()
        .key("confirm-card")
        .w(280.0)
        .padding(16.0)
        .gap(8.0)
        .radius(radius::CARD)
        .fill(theme::over(p.air, p.flyout))
        .border(1.0, p.hairline)
        .child(text(confirm.title.clone()).font(t.title).color(p.ink))
        .child(
            text(confirm.message.clone())
                .font(t.body)
                .color(p.titanium)
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(8.0)
                .mt(8.0)
                .child(
                    el().key("confirm-cancel")
                        .role("button")
                        .label(I18nKey::BtnCancel.text().to_owned())
                        .h(30.0)
                        .px(14.0)
                        .radius(radius::PILL)
                        .center()
                        .fill(p.glass)
                        .border(1.0, p.glass_rim)
                        .hover_fill(p.glass_hover)
                        .on_press(|s: &mut State, _tx: &mut Tx| s.ui.panel = None)
                        .child(
                            text(I18nKey::BtnCancel.text().to_owned())
                                .font(t.body_medium)
                                .color(p.ink),
                        ),
                )
                .child(ok),
        );
    el().key("modal-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .child(
            el().key("modal-scrim")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(p.scrim),
        )
        .child(card)
}

fn tag_input_row(s: &State, p: &Palette, t: &Typography, key: &'static str) -> El {
    let input = text_input(&s.ui.tag_query, t.body)
        .key(key)
        .role("textbox")
        .label(I18nKey::TagCreatePlaceholder.text().to_owned())
        .color(p.ink)
        .grow(1.0)
        .h(26.0)
        .on_edit(|s: &mut State| &mut s.ui.tag_query)
        .on_submit(|s: &mut State, _tx: &mut Tx| s.submit_tag_query());
    row()
        .w_full()
        .gap(4.0)
        .center_y()
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .h(28.0)
                .px(6.0)
                .radius(radius::MD)
                .fill(p.control)
                .border(1.0, p.hairline)
                .child(input),
        )
        .child(
            ui::glyph_button(
                p,
                format!("{key}-add"),
                &icons::PLUS,
                I18nKey::TagFilterAdd.text(),
                |s: &mut State, _tx: &mut Tx| s.submit_tag_query(),
            )
            .fill(p.accent_soft()),
        )
}

fn tag_dot(p: &Palette, color: &str) -> El {
    el().size(8.0, 8.0)
        .radius(4.0)
        .fill(theme::parse_hex(color, p.titanium))
}

fn tag_picker(s: &State, p: &Palette, t: &Typography, batch: bool, window_width: f32) -> El {
    let title = if batch {
        I18nKey::CtxBatchTag.text()
    } else {
        I18nKey::CtxTag.text()
    };
    let single_id = s.ui.selected_ids.first().copied();
    let mut panel = col()
        .key("tag-picker")
        .absolute(panel_left(window_width, 304.0), 96.0)
        .w(304.0)
        .padding(8.0)
        .gap(4.0)
        .radius(radius::LG)
        .fill(theme::over(p.air, p.flyout))
        .border(1.0, p.hairline)
        .child(
            row()
                .w_full()
                .h(24.0)
                .center_y()
                .gap(6.0)
                .child(
                    text(title.to_owned())
                        .font(t.body_medium)
                        .color(p.ink)
                        .grow(1.0),
                )
                .child(ui::glyph_button(
                    p,
                    "tag-picker-clear",
                    &icons::ERASER,
                    I18nKey::TagTooltipClear.text(),
                    move |s: &mut State, _tx: &mut Tx| {
                        let ids = s.ui.selected_ids.clone();
                        if ids.len() > 1 {
                            s.app.selected_ids = ids.clone();
                            s.app.clear_tags_for_items(&ids);
                        } else if let Some(id) = ids.first().copied() {
                            s.app.clear_item_tags(id);
                        }
                    },
                ))
                .child(ui::glyph_button(
                    p,
                    "tag-picker-close",
                    &icons::X,
                    title.to_owned(),
                    |s: &mut State, _tx: &mut Tx| s.ui.panel = None,
                )),
        )
        .child(el().h(1.0).w_full().fill(p.hairline))
        .child(tag_input_row(s, p, t, "tag-picker-input"));
    if s.app.tags.is_empty() {
        panel = panel.child(
            text(I18nKey::TagPickerNoTags.text())
                .font(t.caption)
                .color(p.titanium_2)
                .padding(8.0),
        );
    } else {
        let mut list = col().w_full().gap(2.0);
        for tag in &s.app.tags {
            let tag_id = tag.id;
            let checked = if batch {
                let ids = &s.ui.selected_ids;
                !ids.is_empty()
                    && ids.iter().all(|id| {
                        s.app
                            .items
                            .iter()
                            .find(|item| item.id == *id)
                            .is_some_and(|item| item.tags.iter().any(|x| x.id == tag_id))
                    })
            } else {
                single_id.is_some_and(|id| {
                    s.app
                        .items
                        .iter()
                        .find(|item| item.id == id)
                        .is_some_and(|item| item.tags.iter().any(|x| x.id == tag_id))
                })
            };
            list = list.child(
                row()
                    .key(format!("tag-cell-{tag_id}"))
                    .role("button")
                    .label(tag.name.clone())
                    .h(28.0)
                    .w_full()
                    .px(8.0)
                    .gap(6.0)
                    .center_y()
                    .radius(radius::SM)
                    .fill(if checked {
                        p.accent_soft()
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(p.on_card(p.hover))
                    .on_press(move |s: &mut State, _tx: &mut Tx| s.toggle_tag_on_target(tag_id))
                    .child(tag_dot(p, &tag.color))
                    .child(
                        text(tag.name.clone())
                            .font(t.body)
                            .color(if checked { p.accent } else { p.ink })
                            .grow(1.0),
                    ),
            );
        }
        panel = panel.child(list);
    }
    modal_layer("tag-picker-layer", p, panel)
}

fn tag_panel(s: &State, p: &Palette, t: &Typography, window_width: f32) -> El {
    let match_all = s.app.filters.is_tag_match_all();
    let mut mode_button = ui::glyph_button(
        p,
        "tag-filter-mode",
        &icons::FILES,
        I18nKey::TagTooltipToggleMode.text(),
        |s: &mut State, _tx: &mut Tx| s.app.toggle_tag_match_mode(),
    );
    if match_all {
        mode_button = mode_button.fill(p.accent_soft());
    }
    let mut panel = col()
        .key("tag-panel")
        .absolute(panel_left(window_width, 304.0), 96.0)
        .w(304.0)
        .padding(8.0)
        .gap(4.0)
        .radius(radius::LG)
        .fill(theme::over(p.air, p.flyout))
        .border(1.0, p.hairline)
        .child(
            row()
                .w_full()
                .h(24.0)
                .center_y()
                .gap(6.0)
                .child(
                    text(I18nKey::TagFilterTitle.text())
                        .font(t.body_medium)
                        .color(p.ink)
                        .grow(1.0),
                )
                .child(mode_button)
                .child(ui::glyph_button(
                    p,
                    "tag-filter-clear",
                    &icons::ERASER,
                    I18nKey::TagTooltipClear.text(),
                    |s: &mut State, _tx: &mut Tx| s.app.clear_tag_filters(),
                ))
                .child(ui::glyph_button(
                    p,
                    "tag-filter-close",
                    &icons::X,
                    I18nKey::TagFilterTitle.text(),
                    |s: &mut State, _tx: &mut Tx| s.ui.panel = None,
                )),
        )
        .child(el().h(1.0).w_full().fill(p.hairline))
        .child(tag_input_row(s, p, t, "tag-filter-input"))
        .child(el().h(1.0).w_full().fill(p.hairline));
    if s.app.tags.is_empty() {
        panel = panel.child(
            text(I18nKey::TagFilterNoTags.text())
                .font(t.caption)
                .color(p.titanium_2)
                .padding(8.0),
        );
    } else {
        let mut list = col().w_full().gap(2.0);
        for tag in &s.app.tags {
            let tag_id = tag.id;
            let active = s.app.filters.tag_ids.contains(&tag_id);
            list = list.child(
                row()
                    .key(format!("tag-filter-{tag_id}"))
                    .role("button")
                    .label(tag.name.clone())
                    .checked(active)
                    .h(28.0)
                    .w_full()
                    .px(8.0)
                    .gap(6.0)
                    .center_y()
                    .radius(radius::SM)
                    .fill(if active {
                        p.accent_soft()
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover_fill(p.on_card(p.hover))
                    .on_press(move |s: &mut State, _tx: &mut Tx| s.app.toggle_tag_filter(tag_id))
                    .child(tag_dot(p, &tag.color))
                    .child(
                        text(tag.name.clone())
                            .font(t.body)
                            .color(if active { p.accent } else { p.ink })
                            .grow(1.0),
                    ),
            );
        }
        panel = panel.child(list);
    }
    modal_layer("tag-panel-layer", p, panel)
}

fn type_config(s: &State, p: &Palette, t: &Typography, window_width: f32) -> El {
    let visible = visible_type_keys(&s.app.settings);
    let mut panel = col()
        .key("type-config")
        .absolute(panel_left(window_width, 240.0), 96.0)
        .w(240.0)
        .padding(8.0)
        .gap(4.0)
        .radius(radius::LG)
        .fill(theme::over(p.air, p.flyout))
        .border(1.0, p.hairline)
        .child(
            row()
                .w_full()
                .h(24.0)
                .center_y()
                .gap(6.0)
                .child(
                    text(I18nKey::FilterConfigTitle.text())
                        .font(t.body_medium)
                        .color(p.ink)
                        .grow(1.0),
                )
                .child(ui::glyph_button(
                    p,
                    "type-config-close",
                    &icons::X,
                    I18nKey::FilterConfigTitle.text(),
                    |s: &mut State, _tx: &mut Tx| s.ui.panel = None,
                )),
        )
        .child(el().h(1.0).w_full().fill(p.hairline));
    for (key, icon, label) in type_table() {
        let shown = visible.contains(&key);
        let name = label.text();
        panel = panel.child(
            row()
                .key(format!("type-config-{key}"))
                .role("checkbox")
                .label(name.to_owned())
                .checked(shown)
                .focusable(true)
                .h(28.0)
                .w_full()
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(radius::SM)
                .hover_fill(p.on_card(p.hover))
                .on_press(move |s: &mut State, _tx: &mut Tx| s.toggle_type_filter_visible(key))
                .child(ui::glyph(
                    if shown {
                        &icons::CIRCLE_CHECK
                    } else {
                        &icons::CIRCLE
                    },
                    14.0,
                    if shown { p.accent } else { p.titanium_2 },
                ))
                .child(ui::glyph(icon, 13.0, p.titanium))
                .child(text(name.to_owned()).font(t.body).color(if shown {
                    p.ink
                } else {
                    p.titanium_2
                })),
        );
    }
    modal_layer("type-config-layer", p, panel)
}
