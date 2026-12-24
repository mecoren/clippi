//! 标签选择器浮层：为单条或批量条目分配 / 移除标签，支持搜索与即时新建。

use clippi_core::core::i18n_keys::I18nKey;
use nsh_base::input;
use nsh_core::prelude::*;

use crate::store::{self, TagPickState};
use crate::theme::{Palette, radius, space};
use crate::ui;

fn tag_color(hex: &str, fallback: Rgba) -> Rgba {
    let hex = hex.trim().trim_start_matches('#');
    if hex.len() == 6
        && let Ok(value) = u32::from_str_radix(hex, 16)
    {
        return nsh_core::prelude::rgb(value);
    }
    fallback
}

pub fn overlay(p: Palette, s: f32) -> AnyElement {
    let Some(picker) = store::read(|rt| rt.tag_picker.clone()) else {
        return view().into_element();
    };
    let title = if picker.batch {
        I18nKey::CtxBatchTag.text()
    } else {
        I18nKey::CtxTag.text()
    };
    let tags = store::tags();
    let query = signal(String::new());
    let submit_query = move || {
        let value = query.get_untracked();
        store::tag_picker_submit(&value);
        query.set(String::new());
    };
    let input_element = input()
        .value(move || query.get())
        .on_change(move |value: &str| query.set(value.to_owned()))
        .on_submit(move |_: &str| submit_query())
        .auto_focus(true)
        .placeholder(I18nKey::TagCreatePlaceholder.text().to_owned())
        .placeholder_color(p.ink_3)
        .text_size(px(12.0 * s))
        .text_color(p.ink)
        .flex_1()
        .min_w(px(0.0));
    let list = dynamic(move || {
        let filter = query.get().trim().to_lowercase();
        let visible: Vec<_> = tags
            .iter()
            .filter(|tag| {
                filter.is_empty()
                    || tag.name.to_lowercase().contains(&filter)
                    || clippi_core::core::search::text_matches_term(&tag.name, &filter)
            })
            .cloned()
            .collect();
        if visible.is_empty() {
            return view()
                .w_full()
                .items_center()
                .justify_center()
                .py(px(space::LG * s))
                .child(
                    text(I18nKey::TagPickerNoTags.text())
                        .text_size(px(11.0 * s))
                        .text_color(p.ink_3),
                )
                .into_element();
        }
        let mut rows: Vec<AnyElement> = Vec::new();
        for chunk in visible.chunks(2) {
            let mut row = view().flex_row().gap(px(6.0 * s));
            for tag in chunk {
                let state = store::tag_picker_state(tag.id);
                let active = state != TagPickState::None;
                let tag_id = tag.id;
                let dot = tag_color(&tag.color, p.accent);
                let marker = match state {
                    TagPickState::All => "✓",
                    TagPickState::Partial => "–",
                    TagPickState::None => "",
                };
                row = row.child(
                    view()
                        .flex_1()
                        .min_w(px(0.0))
                        .h(px(28.0 * s))
                        .flex_row()
                        .items_center()
                        .gap(px(6.0 * s))
                        .px(px(space::SM * s))
                        .rounded(px(radius::MD * s))
                        .bg(if active { p.accent_soft } else { p.hover })
                        .hover(move |style| style.bg(p.selected))
                        .on_press(move || store::tag_picker_toggle(tag_id))
                        .child(
                            view()
                                .w(px(8.0 * s))
                                .h(px(8.0 * s))
                                .rounded(px(radius::PILL))
                                .bg(dot),
                        )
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
                        )
                        .child(text(marker).text_size(px(10.5 * s)).text_color(p.accent)),
                );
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
        .top(px(0.0))
        .left(px(0.0))
        .w(relative(1.0))
        .h(relative(1.0))
        .items_center()
        .justify_center()
        .bg(rgba(0x00000040))
        .child(
            view()
                .w(relative(0.9))
                .max_w(px(340.0 * s))
                .flex()
                .flex_col()
                .gap(px(space::SM * s))
                .p(px(space::MD * s))
                .rounded(px(radius::LG * s))
                .bg(p.flyout)
                .border_1()
                .border_color(p.stroke)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(space::SM * s))
                        .child(
                            text(title)
                                .text_size(px(13.0 * s))
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.ink),
                        )
                        .child(view().flex_1())
                        .child(
                            text(I18nKey::TagTooltipClear.text())
                                .text_size(px(10.5 * s))
                                .text_color(p.ink_2)
                                .px(px(6.0 * s))
                                .py(px(3.0 * s))
                                .rounded(px(radius::SM * s))
                                .bg(p.hover)
                                .on_press(store::tag_picker_clear),
                        )
                        .child(ui::icon_button(
                            p,
                            s,
                            "✕",
                            "tag-picker-close",
                            false,
                            store::close_tag_picker,
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0 * s))
                        .child(
                            view()
                                .flex_1()
                                .min_w(px(0.0))
                                .h(px(30.0 * s))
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
                                .w(px(30.0 * s))
                                .h(px(30.0 * s))
                                .items_center()
                                .justify_center()
                                .rounded(px(radius::MD * s))
                                .bg(p.accent)
                                .on_press(submit_query),
                        ),
                )
                .child(scroll().max_h(px(220.0 * s)).w_full().child(list)),
        )
        .into_element()
}
