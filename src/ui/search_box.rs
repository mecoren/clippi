//! Search box — keyword input with list navigation keyboard shortcuts.
//!
//! Split out of the legacy combined `SearchBar`: this component owns only the
//! input field and its keyboard behavior. Type/tag filters live in `FilterBar`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::InteractiveElement;
use gpui::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};

use crate::ui::transition::keyed_transition;

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::state::app::AppState;

use super::clipboard_list::{ClipboardListEvent, ClipboardListView};
use super::design::palette::Palette;
use super::design::size::{Ctrl, IconSize, Radius, Space};
use super::design::typography::{self, type_role};
use super::emoji_panel::EmojiPanel;
use super::widgets;

/// Debounce for applying search keywords: only the last stable keyword typed
/// within this window is submitted.
const SEARCH_DEBOUNCE_MS: u64 = 150;

/// Collapsed width/height of the new-entry button — matches the search field.
const NEW_ITEM_BUTTON_SIZE: f32 = 28.0;
/// How much wider the button gets when its label is revealed.
const NEW_ITEM_LABEL_SPAN: f32 = 62.0;
/// Width reserved for the label itself, inside the expanded button.
const NEW_ITEM_LABEL_WIDTH: f32 = 58.0;
/// Hover expansion duration.
const NEW_ITEM_EXPAND_MS: u64 = 240;

fn primary_modifier_pressed(modifiers: Modifiers) -> bool {
    // gpui 0.3 起 `secondary()` 需要 `&App`；与 clipboard_list 同理保持旧语义。
    if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.control
    }
}

// 混色与缓动统一取自 `design::motion`（AC-9）。
use super::design::motion::{ease_out_damped, mix_rgba as mix};

/// User actions the search box raises for the root view to resolve.
pub enum SearchBoxEvent {
    /// Compose a new clipboard entry in the editor.
    NewItem,
}

impl EventEmitter<SearchBoxEvent> for SearchBox {}

pub struct SearchBox {
    input: Entity<InputState>,
    picker: Option<Entity<EmojiPanel>>,
    state: Entity<AppState>,
    list_view: Entity<ClipboardListView>,
    last_lang_version: u64,
    /// The list's empty-state "clear filters" action asks for the text field
    /// to be emptied; `InputState::set_value` needs a `Window`, so it is
    /// applied on the next render instead of from the event handler.
    pending_clear_text: bool,
    /// Whether the cursor is over the new-entry button, which drives its
    /// expand/collapse transition.
    new_item_hovered: bool,
    _subscriptions: Vec<Subscription>,
}

impl SearchBox {
    pub fn new(
        state: Entity<AppState>,
        list_view: Entity<ClipboardListView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(I18nKey::SearchPlaceholderFull.text())
        });
        let state_for_input = state.clone();
        let list_for_input = list_view.clone();
        let input_for_read = input.clone();

        // The input engine binds Tab to inline indentation and consumes it
        // before the root can see the key. Intercept Tab globally for the
        // window: from the search box, jump straight into the list; elsewhere
        // continue the normal tab-order walk.
        let input_focus = input.read(cx).focus_handle(cx);
        // The input's own focus handle is a tab stop by default; our
        // interceptor already routes Tab out of the search box, so keeping it
        // would make the walk bounce straight back into the input.
        input_focus.clone().tab_stop(false);
        let list_for_tab = list_view.clone();
        let list_focus = list_view.read(cx).focus_handle(cx);
        let tab_interceptor = cx.intercept_keystrokes(move |event, window, cx| {
            if event.keystroke.key != "tab" {
                return;
            }
            let on_search = window
                .focused(cx)
                .map(|h| h == input_focus)
                .unwrap_or(false);
            if on_search && !event.keystroke.modifiers.shift {
                list_for_tab.update(cx, |list, cx| list.focus(window, cx));
            } else if event.keystroke.modifiers.shift {
                // The input's tab stop is disabled (see above), so Shift+Tab
                // from the list must jump back into the search box explicitly.
                if window.focused(cx).map(|h| h == list_focus).unwrap_or(false) {
                    input_focus.focus(window, cx);
                } else {
                    window.focus_prev(cx);
                }
            } else {
                window.focus_next(cx);
            }
            cx.stop_propagation();
        });

        // Each keystroke bumps the generation; a debounced task only applies
        // its keyword if no newer keystroke superseded it.
        let generation = Arc::new(AtomicU64::new(0));
        let mut _subscriptions =
            vec![cx.subscribe(&input, move |_this, _, ev: &InputEvent, cx| {
                if !matches!(ev, InputEvent::Change) {
                    return;
                }

                let my_generation = generation.fetch_add(1, Ordering::SeqCst) + 1;
                let generation = generation.clone();
                let keyword = input_for_read.read(cx).value().to_string();
                let state_for_input = state_for_input.clone();
                let list_for_input = list_for_input.clone();
                cx.spawn(async move |_this, cx| {
                    // Trailing-edge debounce: wait for the input to stabilize.
                    cx.background_executor()
                        .timer(Duration::from_millis(SEARCH_DEBOUNCE_MS))
                        .await;
                    if generation.load(Ordering::SeqCst) != my_generation {
                        return; // superseded by a newer keystroke
                    }
                    // gpui 0.3 起 async 上下文的 `update` 直接返回值（旧版的
                    // fallible 语义已移除），错误分支随之取消。
                    let items = state_for_input.update(cx, |state, _cx| {
                        state.set_keyword(&keyword);
                        state.visible_items()
                    });
                    list_for_input.update(cx, |list, cx| {
                        list.set_items(items, cx);
                        // Typing a keyword is an explicit reorder intent: when
                        // favorites-first applies, follow the reorder to the top.
                        list.select_and_scroll_to_top_if_favorites_first(cx);
                    });
                })
                .detach();
            })];

        _subscriptions.push(tab_interceptor);

        Self {
            input,
            picker: None,
            state,
            list_view,
            last_lang_version: clippi_core::core::i18n::lang_version(),
            pending_clear_text: false,
            new_item_hovered: false,
            _subscriptions,
        }
    }

    /// Reuse the complete search row, including its add button, for the picker.
    /// The two inputs remain independent so switching modes preserves history search.
    pub fn set_picker(&mut self, picker: Option<Entity<EmojiPanel>>, cx: &mut Context<Self>) {
        if self.picker.is_some() != picker.is_some() {
            self.picker = picker;
            self.new_item_hovered = false;
            cx.notify();
        }
    }

    /// Focus the search input. Called when the window opens and
    /// `auto_focus_search` setting is enabled.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = &self.picker {
            picker.update(cx, |picker, cx| picker.focus(window, cx));
        } else {
            self.input.focus_handle(cx).focus(window, cx);
        }
    }

    /// Clear the search input text. Called when the window opens and
    /// clear_search_on_show setting is enabled.
    pub fn clear_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
    }

    /// Ask the next render to empty the search input (used by the list's
    /// empty-state "clear filters" action, which has no `Window`).
    pub fn request_clear_text(&mut self, cx: &mut Context<Self>) {
        self.pending_clear_text = true;
        cx.notify();
    }
}

impl Render for SearchBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.pending_clear_text {
            self.pending_clear_text = false;
            self.input.update(cx, |input, cx| {
                input.set_value("", window, cx);
            });
        }
        // 语言切换时刷新 InputState.placeholder
        let current = clippi_core::core::i18n::lang_version();
        if self.last_lang_version != current {
            self.last_lang_version = current;
            self.input.update(cx, |state, cx| {
                state.set_placeholder(I18nKey::SearchPlaceholderFull.text(), window, cx);
            });
        }

        let p = Palette::current(cx);
        let active_input = self
            .picker
            .as_ref()
            .map(|picker| picker.read(cx).input_entity())
            .unwrap_or_else(|| self.input.clone());
        // `mix_rgba` 与下游样式都按 `Rgba` 接口工作，这里一次性转换。
        let text_2: Rgba = p.ink_2.into();
        let text_3: Rgba = p.ink_3.into();
        let surface: Rgba = p.on_card("layer").into();
        let divider: Rgba = p.stroke.into();
        let accent: Rgba = p.accent.into();
        // Glyph and label are knocked out of the solid accent pill. The panel
        // background behind the button is `window-bg`, but the surface token is
        // a step brighter in both themes, which keeps the small text legible on
        // a saturated fill.
        let knockout: Rgba = p.on_card("layer").into();
        let this = cx.entity();

        // --- New-entry button: hovering expands it to reveal its label, which ---
        // --- squeezes the search field next to it. The transition retargets ---
        // --- from its current value, so entering and leaving mid-flight stays ---
        // --- continuous instead of snapping.
        let expand = keyed_transition(
            window,
            cx,
            "search-new-item-expand",
            Duration::from_millis(NEW_ITEM_EXPAND_MS),
            0.0_f32,
            ease_out_damped,
            if self.new_item_hovered { 1.0 } else { 0.0 },
        );
        let new_item_w = NEW_ITEM_BUTTON_SIZE + NEW_ITEM_LABEL_SPAN * expand;
        // Idle the button is a plain surface chip with a grey glyph. Once open
        // it is a solid accent pill — border and fill are the same color — and
        // the glyph/label are knocked out of it in the panel background color.
        let new_item_bg = mix(surface, accent, expand);
        let new_item_border = mix(divider, accent, expand);
        let new_item_fg = mix(text_2, knockout, expand);

        div()
            .flex()
            .flex_col()
            .w_full()
            .flex_shrink_0()
            .pt(px(2.))
            .px(px(8.))
            .when_some(self.picker.clone(), |row, picker| {
                row.capture_key_down(move |event, window, cx| {
                    picker.update(cx, |picker, cx| picker.handle_key(event, window, cx));
                })
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .gap(px(6.))
                    .mb(px(6.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_1()
                            .min_w(px(0.))
                            .h(Ctrl::Input.scaled())
                            .bg(surface)
                            .rounded(Radius::Card.scaled())
                            .border(px(1.))
                            .border_color(divider)
                            .overflow_hidden()
                            .on_key_down({
                                let picker_active = self.picker.is_some();
                                let list = self.list_view.clone();
                                let app_state = self.state.clone();
                                move |ev: &KeyDownEvent, window, cx| {
                                    if picker_active {
                                        return;
                                    }
                                    let key = ev.keystroke.key.as_str();
                                    let ctrl = primary_modifier_pressed(ev.keystroke.modifiers);
                                    let shift = ev.keystroke.modifiers.shift;

                                    // --- Navigation: up/down — keep search focus, move list selection ---
                                    if !ctrl && !shift {
                                        match key {
                                            "up" => {
                                                list.update(cx, |list, cx| {
                                                    list.select_previous(
                                                        gpui::ScrollStrategy::Top,
                                                        cx,
                                                    );
                                                });
                                                cx.stop_propagation();
                                                return;
                                            }
                                            "down" => {
                                                list.update(cx, |list, cx| {
                                                    list.select_next(
                                                        gpui::ScrollStrategy::Bottom,
                                                        cx,
                                                    );
                                                });
                                                cx.stop_propagation();
                                                return;
                                            }
                                            "escape" => {
                                                list.update(cx, |list, cx| {
                                                    if !list.handle_escape(cx) {
                                                        cx.emit(ClipboardListEvent::RequestHide);
                                                    }
                                                });
                                                cx.stop_propagation();
                                                return;
                                            }
                                            _ => {}
                                        }
                                    }

                                    // --- Action shortcuts: focus list + execute action ---
                                    match (ctrl, shift, key) {
                                        // Enter — paste with plain setting
                                        (false, false, "enter") => {
                                            let plain =
                                                app_state.read(cx).settings.copy_as_plain_text;
                                            list.update(cx, |list, cx| {
                                                list.focus(window, cx);
                                                list.action_paste(plain, cx);
                                            });
                                            cx.stop_propagation();
                                        }
                                        // Shift+Enter — paste as plain text
                                        (false, true, "enter") => {
                                            list.update(cx, |list, cx| {
                                                list.focus(window, cx);
                                                list.action_paste(true, cx);
                                            });
                                            cx.stop_propagation();
                                        }
                                        // Ctrl/Cmd+Enter — bitmap paste for a single selected
                                        // image, default paste otherwise. Floating-panel guard
                                        // lives inside the list's unified action method.
                                        (true, false, "enter") => {
                                            list.update(cx, |list, cx| {
                                                list.focus(window, cx);
                                                list.action_paste_bitmap_or_default(cx);
                                            });
                                            cx.stop_propagation();
                                        }
                                        // Ctrl+D — toggle favorite
                                        (true, false, "d") => {
                                            list.update(cx, |list, cx| {
                                                list.focus(window, cx);
                                                list.action_toggle_favorite(cx);
                                            });
                                            cx.stop_propagation();
                                        }
                                        // Ctrl+E — edit
                                        (true, false, "e") => {
                                            list.update(cx, |list, cx| {
                                                list.focus(window, cx);
                                                list.action_edit(cx);
                                            });
                                            cx.stop_propagation();
                                        }
                                        // Ctrl+T — tag picker
                                        (true, false, "t") => {
                                            list.update(cx, |list, cx| {
                                                list.focus(window, cx);
                                                list.action_show_tag_picker(cx);
                                            });
                                            cx.stop_propagation();
                                        }
                                        // F2 — edit note
                                        (false, false, "f2") => {
                                            list.update(cx, |list, cx| {
                                                list.focus(window, cx);
                                                list.action_edit_note(window, cx);
                                            });
                                            cx.stop_propagation();
                                        }
                                        // Delete — delete item(s)
                                        (false, false, "delete") => {
                                            list.update(cx, |list, cx| {
                                                list.focus(window, cx);
                                                list.action_delete(cx);
                                            });
                                            cx.stop_propagation();
                                        }
                                        _ => {}
                                    }
                                }
                            })
                            .child(
                                Input::new(&active_input)
                                    .appearance(false)
                                    .bordered(false)
                                    .focus_bordered(false)
                                    .w_full()
                                    .h_full()
                                    .px(px(0.))
                                    .text_size(typography::font(type_role::BODY))
                                    .prefix(
                                        div().pl(Space::Md.scaled()).pr(Space::Xxs.scaled()).child(
                                            widgets::icon(
                                                "SearchIcon",
                                                IconSize::Md.scaled(),
                                                text_3.into(),
                                            ),
                                        ),
                                    ),
                            ),
                    )
                    .child({
                        let this = this.clone();
                        let hover_this = this.clone();
                        // Same shape as the search field it sits next to. The
                        // content row is laid out at its expanded width and the
                        // button clips it, so growing the pill wipes the label
                        // into view instead of reflowing the text.
                        div()
                            .id("search-new-item")
                            .role(Role::Button)
                            .tab_stop(true)
                            .aria_label(I18nKey::EditNewItem.text())
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .w(px(new_item_w))
                            .h(Ctrl::Input.scaled())
                            .bg(new_item_bg)
                            .rounded(Radius::Card.scaled())
                            .border(px(1.))
                            .border_color(new_item_border)
                            .overflow_hidden()
                            .cursor(CursorStyle::PointingHand)
                            .on_hover(move |hovered, _window, cx| {
                                hover_this.update(cx, |search, cx| {
                                    if search.new_item_hovered != *hovered {
                                        search.new_item_hovered = *hovered;
                                        cx.notify();
                                    }
                                });
                            })
                            .on_mouse_down(MouseButton::Left, move |_ev, _window, cx| {
                                this.update(cx, |search, cx| {
                                    // The button unmounts with the clipboard view
                                    // while it is open, so a stale hover flag
                                    // would leave it expanded on the way back.
                                    search.new_item_hovered = false;
                                    cx.emit(SearchBoxEvent::NewItem);
                                });
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    // Fixed-width content the pill clips: without
                                    // this the row would be squashed by the
                                    // shrinking container and the label would
                                    // compress instead of wiping into view.
                                    .flex_shrink_0()
                                    // Centers the glyph inside the collapsed 28px pill.
                                    .pl(Space::Sm.scaled())
                                    .child(
                                        div()
                                            .w(IconSize::Md.scaled())
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_size(typography::font(type_role::TITLE))
                                            .text_color(new_item_fg)
                                            .child("+"),
                                    )
                                    .child(div().w(Space::Xs.scaled()))
                                    .child(
                                        div()
                                            .w(px(NEW_ITEM_LABEL_WIDTH))
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_size(typography::font(type_role::BODY))
                                            .text_color(new_item_fg)
                                            .opacity(expand)
                                            .child(I18nKey::EditNewItem.text()),
                                    ),
                            )
                    }),
            )
    }
}
