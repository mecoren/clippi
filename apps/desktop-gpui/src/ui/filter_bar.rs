//! Filter bar — content type filter buttons + tag filter button.
//!
//! Split out of the legacy combined `SearchBar`: this component owns the type
//! and tag filter UI plus their floating-panel open states. Keyword input
//! lives in `SearchBox`.

use crate::ui::font::fs;
use gpui::prelude::FluentBuilder;
use gpui::*;
use gpui::{InteractiveElement, StatefulInteractiveElement};
use std::rc::Rc;

use clippi_core::core::frontend::PANEL_OFFSET_X;
use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::state::app::AppState;

use super::clipboard_list::ClipboardListView;
use super::components::shortcut_hint::external_shortcut;
use super::design::palette::Palette;
use super::design::size::{Ctrl, IconSize, Radius, Space};
use super::design::typography::{self, type_role};
use super::widgets;

pub(crate) struct FilterDef {
    pub key: &'static str,
    pub icon: &'static str,
    pub label_key: I18nKey,
}

type ChipAction = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) const FILTER_TYPES: &[FilterDef] = &[
    FilterDef {
        label_key: I18nKey::FilterTextLabel,
        key: "plain_text",
        icon: "TextIcon",
    },
    FilterDef {
        label_key: I18nKey::FilterRtfLabel,
        key: "rich_text",
        icon: "RichTextIcon",
    },
    FilterDef {
        label_key: I18nKey::FilterImageLabel,
        key: "image",
        icon: "ImageIcon",
    },
    FilterDef {
        label_key: I18nKey::FilterFilesLabel,
        key: "file",
        icon: "FilesIcon",
    },
    FilterDef {
        label_key: I18nKey::FilterLinksLabel,
        key: "link",
        icon: "LinkIcon",
    },
    FilterDef {
        label_key: I18nKey::FilterPathLabel,
        key: "path",
        icon: "PathIcon",
    },
    FilterDef {
        label_key: I18nKey::FilterColorLabel,
        key: "color",
        icon: "ColorIcon",
    },
    FilterDef {
        label_key: I18nKey::FilterContactLabel,
        key: "contact",
        icon: "ContactIcon",
    },
];
const SEARCH_BAR_HORIZONTAL_PADDING: f32 = 16.0;

/// Look up the display icon and label for a built-in filter type key.
pub(crate) fn filter_type_display(key: &str) -> Option<(&'static str, String)> {
    FILTER_TYPES
        .iter()
        .find(|f| f.key == key)
        .map(|f| (f.icon, f.label_key.text().to_string()))
}
const TOOLBAR_GROUP_GAP: f32 = 6.0;
const TOOLBAR_DIVIDER_WIDTH: f32 = 1.0;
const TAG_FILTER_BUTTON_WIDTH: f32 = 24.0;
const TYPE_FILTER_TEXT_GAP: f32 = 4.0;
const TYPE_FILTER_ICON_GAP: f32 = 3.0;

/// Rendering and Alt dispatch must use this exact same ordered set.
pub(crate) fn visible_filter_types(
    config: &[clippi_core::core::settings::TypeFilterEntry],
) -> Vec<&'static FilterDef> {
    config
        .iter()
        .filter(|entry| entry.visible)
        .filter_map(|entry| FILTER_TYPES.iter().find(|filter| filter.key == entry.key))
        .collect()
}

/// Resolve a numbered shortcut against the same ordered filters the bars render.
pub(crate) fn type_filter_for_shortcut(
    config: &[clippi_core::core::settings::TypeFilterEntry],
    enabled: bool,
    slot: usize,
) -> Option<&'static str> {
    if !enabled || slot >= 9 {
        return None;
    }
    visible_filter_types(config)
        .get(slot)
        .map(|filter| filter.key)
}

fn filter_label_width(label: &'static str, window: &Window) -> f32 {
    let text: SharedString = label.into();
    let mut style = window.text_style();
    style.font_weight = FontWeight::BOLD;
    let run = style.to_run(text.len());
    f32::from(
        window
            .text_system()
            .shape_line(text, fs(11.), &[run], None)
            .width,
    )
}

/// Shared toolbar geometry for clipboard types and picker categories.
pub(crate) fn filter_toolbar() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_start()
        .gap(px(TOOLBAR_GROUP_GAP))
        .h(Ctrl::Chip.scaled())
        .w_full()
        .px(Space::Md.scaled())
        .pb(Space::Xxs.scaled())
        .flex_shrink_0()
}

/// Identical trailing action slot for the type and source toolbars.
pub(crate) fn filter_action_slot() -> Div {
    div()
        .w(px(TAG_FILTER_BUTTON_WIDTH))
        .min_w(px(TAG_FILTER_BUTTON_WIDTH))
        .max_w(px(TAG_FILTER_BUTTON_WIDTH))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
}

/// Keep picker choices visually identical to the existing clipboard type chips.
pub(crate) fn filter_chip(id: impl Into<ElementId>, active: bool, p: &Palette) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .tab_stop(true)
        .h(Ctrl::Chip.scaled())
        .flex_1()
        .min_w(px(0.))
        .flex_shrink_0()
        .rounded(Radius::Md.scaled())
        .bg(if active { p.accent_soft() } else { p.hover })
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .cursor(CursorStyle::PointingHand)
}

/// Usable width of a toolbar row: whole bar minus padding, divider and action slot.
fn toolbar_available(bar_width: f32) -> f32 {
    (bar_width
        - SEARCH_BAR_HORIZONTAL_PADDING
        - TAG_FILTER_BUTTON_WIDTH
        - TOOLBAR_DIVIDER_WIDTH
        - TOOLBAR_GROUP_GAP * 2.)
        .max(0.)
}

/// Whole-pixel column width. Fractional widths are laid out at sub-pixel
/// offsets in the type row but snapped inside the scrolling source strip, so
/// the two rows would drift apart column by column; an integer width keeps
/// every chip edge on the same pixel in both.
fn toolbar_column_width(available: f32, columns: usize, gap: f32) -> f32 {
    let columns = columns.max(1) as f32;
    ((available - gap * (columns - 1.)).max(0.) / columns).floor()
}

/// Column width of the type row. Both toolbars are rendered with this fixed
/// width (never `flex_1`) so their chip edges land on exactly the same pixels.
fn type_filter_chip_width(bar_width: f32, visible_types: usize, gap: f32) -> f32 {
    toolbar_column_width(toolbar_available(bar_width), visible_types, gap)
}

/// Always reserve at least two slots: all sources and an application choice.
pub(crate) fn source_app_chip_width(bar_width: f32, visible_types: usize, gap: f32) -> f32 {
    toolbar_column_width(toolbar_available(bar_width), visible_types.max(2), gap)
}

/// Source choices and interactions shared by the main and nonactivating quick window.
#[allow(clippy::too_many_arguments)] // layout + focus handles + activation all belong to one strip
pub(crate) fn source_app_filter_bar(
    snapshot: &AppState,
    filters: &clippi_core::core::filters::ClipboardFilters,
    p: &Palette,
    scroll: &ScrollHandle,
    owner: EntityId,
    layout: super::components::scroll_filter_bar::ScrollFilterLayout<'_>,
    focus: &[FocusHandle],
    on_select: impl Fn(Option<&str>, &mut App) + 'static,
) -> Div {
    let chip_width = layout.chip_width;
    let on_select = std::rc::Rc::new(on_select);
    let mut choices = vec![None];
    choices.extend(snapshot.source_app_names.iter().cloned().map(Some));
    let mut choices_ui = Vec::new();
    for (index, name) in choices.into_iter().enumerate() {
        let active = name
            .as_deref()
            .map_or(!filters.has_source_app_filter(), |name| {
                filters.is_source_app_active(name)
            });
        let label = name
            .clone()
            .unwrap_or_else(|| I18nKey::SourceAppFilterAll.text().to_string());
        let content = if let Some(path) = name
            .as_ref()
            .and_then(|name| snapshot.source_app_icons.get(name))
        {
            img(path.clone())
                .size(IconSize::Md.scaled())
                .into_any_element()
        } else if name.is_none() {
            widgets::icon_moving(
                format!("source-app:{index}"),
                "LayoutGridIcon",
                IconSize::Sm.scaled(),
                if active { p.accent } else { p.ink_2 },
            )
        } else {
            // Apps without an icon keep the same fixed target size.
            widgets::icon_moving(
                format!("source-app:{index}"),
                "ContactIcon",
                IconSize::Sm.scaled(),
                if active { p.accent } else { p.ink_2 },
            )
        };
        let tooltip = SharedString::from(label.clone());
        let on_select = on_select.clone();
        let scroll = scroll.clone();
        let name_for_activate = name.clone();
        let activate: ChipAction = {
            let on_select = on_select.clone();
            let scroll = scroll.clone();
            Rc::new(move |_window, cx| {
                if name_for_activate.is_none() {
                    scroll.set_offset(Point::default());
                }
                on_select(name_for_activate.as_deref(), cx);
            })
        };
        choices_ui.push(
            super::components::scroll_filter_bar::scroll_filter_chip(
                ("source-app", index),
                active,
                p,
                chip_width,
            )
            .relative()
            .overflow_hidden()
            .aria_label(label.clone())
            .text_size(typography::font(type_role::BODY))
            .text_color(if active { p.accent } else { p.ink_2 })
            .tooltip(move |window, cx| widgets::tooltip(tooltip.clone(), window, cx))
            .track_focus(&focus[index])
            .focus_visible(|style| style.border_2().border_color(p.accent))
            .on_key_down({
                let activate = activate.clone();
                move |ev: &KeyDownEvent, window, cx| {
                    if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        activate(window, cx);
                    }
                }
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                activate(window, cx);
            })
            .child(widgets::icon_probe(
                format!("source-app:{index}"),
                CursorStyle::PointingHand,
            ))
            .child(content),
        );
    }
    super::components::scroll_filter_bar::scroll_filter_bar(
        "source-apps",
        p,
        scroll,
        owner,
        choices_ui,
        layout,
    )
}

pub struct FilterBar {
    state: Entity<AppState>,
    list_view: Entity<ClipboardListView>,
    tag_panel_open: bool,
    filter_config_open: bool,
    alt_shortcuts_available: bool,
    source_scroll: ScrollHandle,
    measured_width: std::rc::Rc<std::cell::Cell<f32>>,
    source_scroll_left: std::cell::Cell<bool>,
}

impl FilterBar {
    pub fn new(state: Entity<AppState>, list_view: Entity<ClipboardListView>) -> Self {
        Self {
            source_scroll: ScrollHandle::new(),
            measured_width: Default::default(),
            source_scroll_left: std::cell::Cell::new(false),
            state,
            list_view,
            tag_panel_open: false,
            filter_config_open: false,
            alt_shortcuts_available: false,
        }
    }

    pub fn tag_panel_open(&self) -> bool {
        self.tag_panel_open
    }

    pub fn reset_source_scroll(&mut self, cx: &mut Context<Self>) {
        self.source_scroll.set_offset(Point::default());
        self.source_scroll_left.set(false);
        cx.notify();
    }

    pub fn close_tag_panel(&mut self, cx: &mut Context<Self>) {
        self.tag_panel_open = false;
        cx.notify();
    }

    pub fn filter_config_open(&self) -> bool {
        self.filter_config_open
    }

    pub fn close_filter_config(&mut self, cx: &mut Context<Self>) {
        self.filter_config_open = false;
        cx.notify();
    }

    pub fn set_alt_shortcuts_available(&mut self, available: bool, cx: &mut Context<Self>) {
        if self.alt_shortcuts_available != available {
            self.alt_shortcuts_available = available;
            cx.notify();
        }
    }

    fn source_bar(
        &self,
        chip_width: f32,
        chip_gap: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let state = self.state.clone();
        let list = self.list_view.clone();
        let p = Palette::current(cx);
        let source_count = self.state.read(cx).source_app_names.len();
        let focus: Vec<FocusHandle> = (0..=source_count)
            .map(|index| {
                window
                    .use_keyed_state(
                        ElementId::Name(format!("source-app-focus:{index}").into()),
                        cx,
                        |_, cx| cx.focus_handle().tab_stop(true),
                    )
                    .read(cx)
                    .clone()
            })
            .collect();
        source_app_filter_bar(
            self.state.read(cx),
            &self.state.read(cx).filters,
            &p,
            &self.source_scroll,
            cx.entity().entity_id(),
            super::components::scroll_filter_bar::ScrollFilterLayout {
                chip_width,
                chip_gap,
                scroll_left: &self.source_scroll_left,
            },
            &focus,
            move |name, cx| {
                let items = state.update(cx, |state, cx| {
                    state.set_source_app_filter(name);
                    cx.notify();
                    state.visible_items()
                });
                list.update(cx, |list, cx| list.set_items(items, cx));
            },
        )
    }

    fn apply_type_filter(
        state: &Entity<AppState>,
        list_view: &Entity<ClipboardListView>,
        type_name: &'static str,
        cx: &mut App,
    ) {
        let items = state.update(cx, |state, _cx| {
            state.toggle_type_filter(type_name);
            state.visible_items()
        });
        list_view.update(cx, |list, cx| list.set_items(items, cx));
    }
}

impl Render for FilterBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let accent = p.accent;
        let text_2 = p.ink_2;
        let this = cx.entity().clone();
        let state_snapshot = self.state.read(cx);
        let alt_pressed = self.alt_shortcuts_available
            && state_snapshot.alt_pressed
            && state_snapshot.settings.alt_shortcuts_enabled;
        // Hiding the window leaves the fade transitions mid-flight (no final
        // frame is rendered), so key them by the hide generation: the next
        // show starts from settled instead of flashing a stale hint.
        let alt_hint_generation = state_snapshot.alt_hint_generation;
        let source_enabled = state_snapshot.settings.show_source_app_filter();
        let has_tag_filter = !state_snapshot.filters.tag_ids.is_empty();
        let viewport = window.viewport_size();
        let measured_width = self.measured_width.get();
        // Whole bar width including both side paddings: the type row and the
        // source row derive their column width from this same number.
        let bar_width = if measured_width > 0. {
            measured_width
        } else {
            f32::from(viewport.width) - PANEL_OFFSET_X
        };
        let visible_entries = visible_filter_types(&state_snapshot.settings.type_filter_config);
        let active_types: Vec<bool> = visible_entries
            .iter()
            .map(|filter| state_snapshot.filters.is_type_active(filter.key))
            .collect();
        // Measure the actual translated label in the selected font. Alt never
        // participates in this decision: labels and gaps stay stable on press.
        let label_width = visible_entries
            .iter()
            .map(|filter| filter_label_width(filter.label_key.text(), window))
            .fold(0.0_f32, f32::max);

        let text_slot_width = f32::from(fs(12.)) + 2.0 + label_width + 10.0;
        let icon_only =
            type_filter_chip_width(bar_width, visible_entries.len(), TYPE_FILTER_TEXT_GAP)
                < text_slot_width;
        let chip_gap = if icon_only {
            TYPE_FILTER_ICON_GAP
        } else {
            TYPE_FILTER_TEXT_GAP
        };
        let chip_width = type_filter_chip_width(bar_width, visible_entries.len(), chip_gap);
        // Stable per-type focus handles: each chip becomes one tab stop with
        // Enter/Space activation instead of a dead `tab_stop(true)`.
        let type_focus: Vec<FocusHandle> = visible_entries
            .iter()
            .map(|filter| {
                window
                    .use_keyed_state(
                        ElementId::Name(format!("filter-type-focus:{}", filter.key).into()),
                        cx,
                        |_, cx| cx.focus_handle().tab_stop(true),
                    )
                    .read(cx)
                    .clone()
            })
            .collect();
        let tag_focus = window
            .use_keyed_state(ElementId::Name("filter-tags-focus".into()), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let tag_action: ChipAction = {
            let this = this.clone();
            Rc::new(move |_window, cx| {
                this.update(cx, |bar, cx| {
                    bar.tag_panel_open = !bar.tag_panel_open;
                    cx.notify();
                });
            })
        };
        // Identical to `chip_width` whenever at least two types are visible.
        let source_chip_width = source_app_chip_width(bar_width, visible_entries.len(), chip_gap);

        let inactive_button_bg = p.hover;
        let toolbar_divider = p.stroke;

        let type_bar =
            filter_toolbar()
                .on_mouse_down(MouseButton::Right, {
                    let this = this.clone();
                    move |_ev, _window, cx| {
                        cx.stop_propagation();
                        this.update(cx, |bar, cx| {
                            bar.filter_config_open = !bar.filter_config_open;
                            cx.notify();
                        });
                    }
                })
                .when(!visible_entries.is_empty(), |toolbar| {
                    toolbar.child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_1()
                            .min_w(px(0.))
                            .items_center()
                            .gap(px(chip_gap))
                            .children(visible_entries.iter().enumerate().map(
                                |(index, filter_def)| {
                                    let icon = filter_def.icon;
                                    let label = filter_def.label_key.text();
                                    let key = filter_def.key;
                                    let is_active = active_types[index];
                                    let filter_text = if is_active { accent } else { text_2 };
                                    let filter_weight = if is_active {
                                        FontWeight::BOLD
                                    } else {
                                        FontWeight::default()
                                    };
                                    let state = self.state.clone();
                                    let list_view = self.list_view.clone();
                                    let this = this.clone();

                                    let control: SharedString = format!("filter-type:{key}").into();
                                    let content = div()
                                        .flex()
                                        .flex_shrink_0()
                                        .items_center()
                                        .gap(Space::Xxs.scaled())
                                        .child(widgets::icon_moving(
                                            control.clone(),
                                            icon,
                                            IconSize::Sm.scaled(),
                                            filter_text,
                                        ))
                                        .when(!icon_only, |group| {
                                            group.child(
                                                div()
                                                    .text_size(typography::font(type_role::BODY))
                                                    .font_weight(filter_weight)
                                                    .text_color(filter_text)
                                                    .child(label),
                                            )
                                        });

                                    // Fixed column width (same one the source row
                                    // uses) instead of `flex_1`: equal fractions
                                    // would round differently and drift the edges.
                                    let activate: ChipAction = {
                                        let state = state.clone();
                                        let list_view = list_view.clone();
                                        let this = this.clone();
                                        Rc::new(move |_window, cx| {
                                            Self::apply_type_filter(&state, &list_view, key, cx);
                                            this.update(cx, |_bar, cx| cx.notify());
                                        })
                                    };
                                    let button =
                                        super::components::scroll_filter_bar::scroll_filter_chip(
                                            ("filter-type", index),
                                            is_active,
                                            &p,
                                            chip_width,
                                        )
                                        .relative()
                                        .aria_label(label)
                                        .aria_toggled(Toggled::from(is_active))
                                        .overflow_hidden()
                                        .track_focus(&type_focus[index])
                                        .focus_visible(|style| {
                                            style.border_2().border_color(accent)
                                        })
                                        .when(icon_only, move |button| {
                                            button.tooltip(move |window, cx| {
                                                widgets::tooltip(label, window, cx)
                                            })
                                        })
                                        .on_key_down({
                                            let activate = activate.clone();
                                            move |ev: &KeyDownEvent, window, cx| {
                                                if matches!(
                                                    ev.keystroke.key.as_str(),
                                                    "enter" | "space"
                                                ) {
                                                    cx.stop_propagation();
                                                    activate(window, cx);
                                                }
                                            }
                                        })
                                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                            activate(window, cx);
                                        })
                                        .child(widgets::icon_probe(
                                            control,
                                            CursorStyle::PointingHand,
                                        ))
                                        .child(content);
                                    external_shortcut(
                                        SharedString::from(format!(
                                            "filter-shortcut-external-{key}-{alt_hint_generation}"
                                        )),
                                        (index + 1).to_string(),
                                        alt_pressed && index < 9,
                                        button,
                                        &p,
                                        window,
                                        cx,
                                    )
                                },
                            )),
                    )
                })
                .when(visible_entries.is_empty(), |toolbar| {
                    toolbar.child(div().flex_1())
                })
                .when(!visible_entries.is_empty(), |toolbar| {
                    toolbar.child(
                        div()
                            .w(px(TOOLBAR_DIVIDER_WIDTH))
                            .h(Space::Lg.scaled())
                            .flex_shrink_0()
                            .bg(toolbar_divider),
                    )
                })
                .child(
                    filter_action_slot().child(
                        div()
                            .id("filter-tags")
                            .role(Role::Button)
                            .tab_stop(true)
                            .aria_label(I18nKey::FilterTagsTooltip.text())
                            .aria_expanded(self.tag_panel_open)
                            .relative()
                            .w(px(24.))
                            .h(Ctrl::Chip.scaled())
                            .flex_shrink_0()
                            .rounded(Radius::Md.scaled())
                            .hover({
                                // 激活态带着强调底色，悬停只能在它上面叠墨，
                                // 不能把底色整块换掉。
                                let face: Hsla = if has_tag_filter {
                                    p.accent_soft()
                                } else {
                                    inactive_button_bg
                                };
                                move |style| style.bg(widgets::hover_of(face, p.ink))
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .tooltip(|window, cx| {
                                widgets::tooltip(I18nKey::FilterTagsTooltip.text(), window, cx)
                            })
                            .bg(if has_tag_filter {
                                p.accent_soft()
                            } else {
                                inactive_button_bg
                            })
                            .cursor(CursorStyle::PointingHand)
                            .track_focus(&tag_focus)
                            .focus_visible(|style| style.border_2().border_color(accent))
                            .on_key_down({
                                let action = tag_action.clone();
                                move |ev: &KeyDownEvent, window, cx| {
                                    if matches!(ev.keystroke.key.as_str(), "enter" | "space") {
                                        cx.stop_propagation();
                                        action(window, cx);
                                    }
                                }
                            })
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                tag_action(window, cx);
                            })
                            .child(widgets::icon_moving(
                                "filter-tags",
                                "TagIcon",
                                IconSize::Sm.scaled(),
                                if has_tag_filter { accent } else { text_2 },
                            ))
                            .child(widgets::icon_probe(
                                "filter-tags",
                                CursorStyle::PointingHand,
                            )),
                    ),
                );
        let measured_width = self.measured_width.clone();
        let owner = cx.entity().entity_id();
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .gap(px(4.))
            .child(type_bar)
            .when(source_enabled, |bar| {
                bar.child(self.source_bar(source_chip_width, chip_gap, window, cx))
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, _, cx| {
                        let width = f32::from(bounds.size.width);
                        if (measured_width.get() - width).abs() > 0.1 {
                            measured_width.set(width);
                            cx.notify(owner);
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::visible_filter_types;
    use clippi_core::core::settings::TypeFilterEntry;

    #[test]
    fn type_and_source_rows_share_the_same_column_grid() {
        for width in [324., 360., 430.] {
            for types in 2..=8 {
                for gap in [3., 4.] {
                    let type_slot = super::type_filter_chip_width(width, types, gap);
                    let source_slot = super::source_app_chip_width(width, types, gap);
                    assert!(
                        (type_slot - source_slot).abs() < f32::EPSILON,
                        "width {width} types {types} gap {gap}: {type_slot} != {source_slot}"
                    );
                    assert_eq!(
                        type_slot.fract(),
                        0.,
                        "width {width} types {types} gap {gap}: fractional column"
                    );
                }
            }
        }
        // A single type may use the whole row; the source row keeps an app slot.
        assert!(
            super::type_filter_chip_width(430., 1, 4.) > super::source_app_chip_width(430., 1, 4.)
        );
    }

    #[test]
    fn source_bar_leaves_room_for_an_app_when_types_are_hidden() {
        for width in [324., 430.] {
            for types in [0, 1] {
                let slot = super::source_app_chip_width(width, types, 4.);
                assert!(slot >= 24.);
                assert!(
                    slot < width / 2.,
                    "the pinned all-sources chip must not fill the row"
                );
            }
        }
    }

    #[test]
    fn hidden_and_unknown_types_do_not_consume_shortcut_positions() {
        let config: Vec<_> = [
            ("plain_text", true),
            ("rich_text", false),
            ("obsolete", true),
            ("image", false),
            ("file", true),
            ("link", true),
        ]
        .into_iter()
        .map(|(key, visible)| TypeFilterEntry {
            key: key.into(),
            visible,
        })
        .collect();
        let keys: Vec<_> = visible_filter_types(&config)
            .iter()
            .map(|filter| filter.key)
            .collect();
        assert_eq!(keys, ["plain_text", "file", "link"]);
    }

    #[test]
    fn shortcuts_follow_visible_order_and_respect_the_setting() {
        let config = [
            ("file", true),
            ("obsolete", true),
            ("image", false),
            ("plain_text", true),
        ]
        .into_iter()
        .map(|(key, visible)| TypeFilterEntry {
            key: key.into(),
            visible,
        })
        .collect::<Vec<_>>();
        assert_eq!(
            super::type_filter_for_shortcut(&config, true, 0),
            Some("file")
        );
        assert_eq!(
            super::type_filter_for_shortcut(&config, true, 1),
            Some("plain_text")
        );
        assert_eq!(super::type_filter_for_shortcut(&config, true, 2), None);
        assert_eq!(super::type_filter_for_shortcut(&config, false, 0), None);
    }

    #[test]
    fn reordered_single_and_empty_type_lists_keep_their_visible_order() {
        let mut config: Vec<_> = ["link", "plain_text", "file"]
            .into_iter()
            .map(|key| TypeFilterEntry {
                key: key.into(),
                visible: true,
            })
            .collect();
        assert_eq!(
            visible_filter_types(&config)
                .iter()
                .map(|filter| filter.key)
                .collect::<Vec<_>>(),
            ["link", "plain_text", "file"]
        );
        config[0].visible = false;
        config[1].visible = false;
        assert_eq!(visible_filter_types(&config)[0].key, "file");
        config[2].visible = false;
        assert!(visible_filter_types(&config).is_empty());
    }
}
