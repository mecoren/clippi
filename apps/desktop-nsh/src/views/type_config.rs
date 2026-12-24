//! 类型筛选配置面板：开关类型胶囊显隐、拖拽调整顺序。

use clippi_core::core::i18n_keys::I18nKey;
use nsh_core::prelude::*;

use crate::store::{self, ReorderDrag};
use crate::theme::{Palette, radius, space};
use crate::ui;

pub fn overlay(p: Palette, s: f32) -> AnyElement {
    if !store::read(|rt| rt.type_config_open) {
        return view().into_element();
    }
    let entries = store::type_filter_entries();
    let can_drop = CanDrop::new(|value| {
        matches!(
            value.downcast_ref::<ReorderDrag>(),
            Some(ReorderDrag::TypeKey(_))
        )
    });
    let rows: Vec<AnyElement> = entries
        .into_iter()
        .map(|entry| {
            let key = entry.key.clone();
            let visible = entry.visible;
            let label = store::type_label_for_key(&key);
            let drag = DragValue::new(ReorderDrag::TypeKey(key.clone()));
            let drop_key = key.clone();
            let press_key = key.clone();
            view()
                .w_full()
                .h(px(28.0 * s))
                .flex_row()
                .items_center()
                .gap(px(space::SM * s))
                .px(px(space::XS * s))
                .rounded(px(radius::SM * s))
                .bg(if visible { p.accent_soft } else { p.hover })
                .test_id(&format!("type-config-{key}"))
                .drag_value(drag)
                .can_drop(can_drop.clone())
                .on_drop(move |event: &DragEvent| {
                    if let Some(ReorderDrag::TypeKey(source)) =
                        event.value.downcast_ref::<ReorderDrag>()
                    {
                        let after = event.position.y.0 > event.size.height.0 / 2.0;
                        store::reorder_type_filter(source, &drop_key, after);
                    }
                })
                .on_press(move || store::toggle_type_visible(&press_key))
                .child(
                    text(if visible { "✓" } else { "○" })
                        .w(px(14.0 * s))
                        .text_size(px(11.0 * s))
                        .font_weight(FontWeight::BOLD)
                        .text_color(if visible { p.accent } else { p.ink_3 }),
                )
                .child(text("⋮⋮").text_size(px(9.0 * s)).text_color(p.ink_3))
                .child(
                    text(label)
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(11.5 * s))
                        .text_color(if visible { p.ink } else { p.ink_3 })
                        .number_of_lines(1),
                )
                .into_element()
        })
        .collect();
    view()
        .absolute()
        .top(px(140.0 * s))
        .right(px(space::MD * s))
        .w(px(240.0 * s))
        .max_w(relative(0.94))
        .flex()
        .flex_col()
        .gap(px(space::SM * s))
        .p(px(space::MD * s))
        .rounded(px(radius::LG * s))
        .bg(p.flyout)
        .border_1()
        .border_color(p.stroke)
        .test_id("type-config-panel")
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(space::SM * s))
                .child(
                    text(I18nKey::FilterConfigTitle.text())
                        .text_size(px(12.5 * s))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.ink),
                )
                .child(view().flex_1())
                .child(ui::icon_button(
                    p,
                    s,
                    "✕",
                    "type-config-close",
                    false,
                    store::close_type_config_panel,
                )),
        )
        .child(ui::hairline(&p))
        .child(view().flex().flex_col().gap(px(4.0 * s)).children(rows))
        .into_element()
}
