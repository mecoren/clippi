//! 标签筛选面板与标签编辑浮层：筛选开关、AND/OR 模式、创建、编辑、删除与拖拽排序。

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::core::types::{TagInfo, tag_preset_colors};
use nsh_base::input;
use nsh_core::prelude::*;

use crate::store::{self, ReorderDrag};
use crate::theme::{Palette, radius, space};
use crate::ui;

pub(crate) fn parse_color(hex: &str, fallback: Rgba) -> Rgba {
    let hex = hex.trim().trim_start_matches('#');
    if hex.len() == 6
        && let Ok(value) = u32::from_str_radix(hex, 16)
    {
        return nsh_core::prelude::rgb(value);
    }
    fallback
}

pub fn panel_overlay(p: Palette, s: f32) -> AnyElement {
    if !store::read(|rt| rt.tag_panel_open) {
        return view().into_element();
    }
    let tags = store::tags();
    let has_filter = tags.iter().any(|tag| store::tag_filter_active(tag.id));
    let match_all = store::tag_match_all();
    let query = signal(String::new());
    let submit = move || {
        let value = query.get_untracked();
        store::tag_filter_panel_submit(&value);
        query.set(String::new());
    };
    let input_element = input()
        .value(move || query.get())
        .on_change(move |value: &str| query.set(value.to_owned()))
        .on_submit(move |_: &str| submit())
        .auto_focus(true)
        .placeholder(I18nKey::TagCreatePlaceholder.text().to_owned())
        .placeholder_color(p.ink_3)
        .text_size(px(12.0 * s))
        .text_color(p.ink)
        .flex_1()
        .min_w(px(0.0));
    let list = dynamic(move || {
        let filter = query.get().trim().to_lowercase();
        let visible: Vec<TagInfo> = store::tags()
            .into_iter()
            .filter(|tag| {
                filter.is_empty()
                    || tag.name.to_lowercase().contains(&filter)
                    || clippi_core::core::search::text_matches_term(&tag.name, &filter)
            })
            .collect();
        if visible.is_empty() {
            return view()
                .w_full()
                .items_center()
                .justify_center()
                .py(px(space::LG * s))
                .child(
                    text(I18nKey::TagFilterNoTags.text())
                        .text_size(px(11.0 * s))
                        .text_color(p.ink_3),
                )
                .into_element();
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        let can_drop = CanDrop::new(|value| {
            matches!(
                value.downcast_ref::<ReorderDrag>(),
                Some(ReorderDrag::Tag(_))
            )
        });
        for chunk in visible.chunks(2) {
            let mut row = view().flex_row().gap(px(6.0 * s));
            for tag in chunk {
                let tag_id = tag.id;
                let active = store::tag_filter_active(tag_id);
                let pinned = store::tag_pinned(tag_id);
                let dot = parse_color(&tag.color, p.accent);
                let drag = DragValue::new(ReorderDrag::Tag(tag_id));
                let can_drop = can_drop.clone();
                let cell = view()
                    .flex_1()
                    .min_w(px(0.0))
                    .h(px(30.0 * s))
                    .flex_row()
                    .items_center()
                    .gap(px(4.0 * s))
                    .px(px(space::SM * s))
                    .rounded(px(radius::MD * s))
                    .bg(if active { p.accent_soft } else { p.hover })
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0 * s))
                            .test_id(&format!("tag-filter-cell-{tag_id}"))
                            .drag_value(drag)
                            .can_drop(can_drop)
                            .on_drop(move |event: &DragEvent| {
                                if let Some(ReorderDrag::Tag(source)) =
                                    event.value.downcast_ref::<ReorderDrag>()
                                {
                                    let after = event.position.y.0 > event.size.height.0 / 2.0;
                                    store::reorder_tag(*source, tag_id, after);
                                }
                            })
                            .on_press(move || store::toggle_tag_filter(tag_id))
                            .child(if pinned {
                                text("⚲")
                                    .text_size(px(10.0 * s))
                                    .text_color(dot)
                                    .into_element()
                            } else {
                                view()
                                    .w(px(8.0 * s))
                                    .h(px(8.0 * s))
                                    .rounded(px(radius::PILL))
                                    .bg(dot)
                                    .into_element()
                            })
                            .child(
                                text(tag.name.clone())
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .text_size(px(11.5 * s))
                                    .font_weight(if active {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if active { p.accent } else { p.ink })
                                    .number_of_lines(1),
                            ),
                    )
                    .child(
                        text("⚲")
                            .text_size(px(10.5 * s))
                            .text_color(if pinned { p.accent } else { p.ink_3 })
                            .px(px(3.0 * s))
                            .py(px(2.0 * s))
                            .rounded(px(radius::SM * s))
                            .test_id(&format!("tag-filter-pin-{tag_id}"))
                            .on_press(move || store::toggle_pinned_tag(tag_id)),
                    )
                    .child(
                        text("✎")
                            .text_size(px(10.5 * s))
                            .text_color(p.ink_3)
                            .px(px(3.0 * s))
                            .py(px(2.0 * s))
                            .rounded(px(radius::SM * s))
                            .test_id(&format!("tag-filter-edit-{tag_id}"))
                            .on_press(move || store::start_tag_edit(tag_id)),
                    )
                    .child(
                        text("🗑")
                            .text_size(px(10.0 * s))
                            .text_color(p.ink_3)
                            .px(px(3.0 * s))
                            .py(px(2.0 * s))
                            .rounded(px(radius::SM * s))
                            .test_id(&format!("tag-filter-delete-{tag_id}"))
                            .on_press(move || store::request_delete_tag(tag_id)),
                    );
                row = row.child(cell);
            }
            rows.push(row.into_element());
        }
        view()
            .flex()
            .flex_col()
            .gap(px(6.0 * s))
            .children(rows)
            .into_element()
    });
    view()
        .absolute()
        .top(px(140.0 * s))
        .right(px(space::MD * s))
        .w(px(320.0 * s))
        .max_w(relative(0.94))
        .flex()
        .flex_col()
        .gap(px(space::SM * s))
        .p(px(space::MD * s))
        .rounded(px(radius::LG * s))
        .bg(p.flyout)
        .border_1()
        .border_color(p.stroke)
        .test_id("tag-filter-panel")
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.0 * s))
                .child(
                    text(I18nKey::TagFilterTitle.text())
                        .text_size(px(12.5 * s))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink),
                )
                .child(view().flex_1())
                .child(ui::chip_with_id(
                    p,
                    s,
                    "tag-filter-mode",
                    if match_all {
                        "AND".to_owned()
                    } else {
                        "OR".to_owned()
                    },
                    match_all,
                    store::toggle_tag_match_mode,
                ))
                .when(has_filter, |row| {
                    row.child(ui::chip(
                        p,
                        s,
                        I18nKey::TagTooltipClear.text().to_owned(),
                        false,
                        store::clear_tag_filters,
                    ))
                })
                .child(ui::icon_button(
                    p,
                    s,
                    "✕",
                    "tag-filter-close",
                    false,
                    store::close_tag_panel,
                )),
        )
        .child(ui::hairline(&p))
        .child(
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
                        .rounded(px(radius::MD * s))
                        .bg(p.hover)
                        .border_1()
                        .border_color(p.stroke)
                        .child(input_element),
                )
                .child(
                    text(I18nKey::TagFilterAdd.text())
                        .text_size(px(14.0 * s))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.on_accent)
                        .w(px(28.0 * s))
                        .h(px(28.0 * s))
                        .items_center()
                        .justify_center()
                        .rounded(px(radius::MD * s))
                        .bg(p.accent)
                        .test_id("tag-filter-add")
                        .on_press(submit),
                ),
        )
        .child(ui::hairline(&p))
        .child(scroll().max_h(px(200.0 * s)).w_full().child(list))
        .into_element()
}

pub fn edit_overlay(p: Palette, s: f32) -> AnyElement {
    let Some(edit) = store::read(|rt| rt.tag_edit.clone()) else {
        return view().into_element();
    };
    let name = signal(edit.name.clone());
    let color = signal(edit.color.clone());
    let tag_id = edit.id;
    let save = move || {
        store::update_tag_edit(tag_id, &name.get_untracked(), &color.get_untracked());
    };
    let presets: Vec<(&'static str, &'static str)> = tag_preset_colors().to_vec();
    let swatches = dynamic(move || {
        let selected_raw = color.get();
        let mut color_rows: Vec<AnyElement> = Vec::new();
        for chunk in presets.chunks(6) {
            let mut row = view().flex_row().gap(px(4.0 * s));
            for (_, hex) in chunk {
                let hex = *hex;
                let rgba_hex = parse_color(hex, p.accent);
                let selected = parse_color(&selected_raw, p.accent) == rgba_hex;
                row = row.child(
                    view()
                        .w(px(36.0 * s))
                        .h(px(24.0 * s))
                        .rounded(px(4.0 * s))
                        .bg(rgba_hex)
                        .border_2()
                        .border_color(if selected { p.ink } else { rgba_hex })
                        .test_id(&format!("tag-color-{hex}"))
                        .on_press(move || color.set(hex.to_owned())),
                );
            }
            color_rows.push(row.into_element());
        }
        view()
            .flex()
            .flex_col()
            .gap(px(4.0 * s))
            .children(color_rows)
            .into_element()
    });
    view()
        .absolute()
        .top(px(0.0))
        .left(px(0.0))
        .w(relative(1.0))
        .h(relative(1.0))
        .items_center()
        .justify_center()
        .bg(rgba(0x00000040))
        .child(
            view()
                .w(relative(0.86))
                .max_w(px(300.0 * s))
                .flex()
                .flex_col()
                .gap(px(space::SM * s))
                .p(px(space::LG * s))
                .rounded(px(radius::LG * s))
                .bg(p.flyout)
                .border_1()
                .border_color(p.stroke)
                .test_id("tag-edit-panel")
                .child(
                    text(I18nKey::TagEditTitle.text())
                        .text_size(px(13.0 * s))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.ink),
                )
                .child(ui::hairline(&p))
                .child(
                    text(I18nKey::TagNameLabel.text())
                        .text_size(px(11.0 * s))
                        .text_color(p.ink_2),
                )
                .child(
                    view()
                        .w_full()
                        .h(px(28.0 * s))
                        .flex_row()
                        .items_center()
                        .px(px(space::SM * s))
                        .rounded(px(radius::MD * s))
                        .bg(p.hover)
                        .border_1()
                        .border_color(p.stroke)
                        .child(
                            input()
                                .value(move || name.get())
                                .on_change(move |value: &str| name.set(value.to_owned()))
                                .on_submit(move |_: &str| save())
                                .auto_focus(true)
                                .test_id("tag-edit-name")
                                .placeholder(I18nKey::TagCreatePlaceholder.text().to_owned())
                                .placeholder_color(p.ink_3)
                                .text_size(px(12.0 * s))
                                .text_color(p.ink)
                                .flex_1()
                                .min_w(px(0.0)),
                        ),
                )
                .child(ui::hairline(&p))
                .child(
                    text(I18nKey::TagColor.text())
                        .text_size(px(11.0 * s))
                        .text_color(p.ink_2),
                )
                .child(swatches)
                .child(ui::hairline(&p))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_end()
                        .gap(px(6.0 * s))
                        .child(ui::chip(
                            p,
                            s,
                            I18nKey::BtnCancel.text().to_owned(),
                            false,
                            store::cancel_tag_edit,
                        ))
                        .child(ui::chip_with_id(
                            p,
                            s,
                            "tag-edit-save",
                            I18nKey::BackendSave.text().to_owned(),
                            true,
                            save,
                        )),
                ),
        )
        .into_element()
}
