//! Compact window chrome with animated shortcut hints.

use gpui::prelude::*;
use gpui::*;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use clippi_core::core::i18n_keys::I18nKey;
use clippi_core::state::app::AppState;

use super::clipboard_list::ClipboardListView;
use super::components::shortcut_hint::{shortcut_popover, shortcut_progress};
use super::design::palette::Palette;
use super::design::size::{Ctrl, IconSize, Radius, Space};
use super::design::typography::{self, type_role};
use super::widgets;

/// Shared hit area and hover treatment for every titlebar action. Call sites
/// add `.aria_label(...)` so the accessible name matches the tooltip.
fn titlebar_button(id: &'static str, p: &Palette, focus: &FocusHandle) -> Stateful<Div> {
    let p = *p;
    // 悬停/按下与按钮工厂同源：叠一层 `ink` 遮罩，而不是换一整块灰底。
    let hover_scrim = p.ink.opacity(0.06);
    let press_scrim = p.ink.opacity(0.10);
    div()
        .id(id)
        .role(Role::Button)
        .tab_stop(true)
        .track_focus(focus)
        .focus_visible(|style| style.border_2().border_color(p.accent))
        // 图标动效探针覆盖整枚按钮，宿主必须 relative。
        .relative()
        .size(Ctrl::Input.scaled())
        .rounded(Radius::Md.scaled())
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |style| style.bg(hover_scrim))
        .active(move |style| style.bg(press_scrim))
}

/// In-app titlebar name: `Clippi`, or `Clippi (dev)` for a build that is not
/// from the release pipeline, so a local build is recognisable next to an
/// installed release.
///
/// The i18n value itself stays unprefixed — it doubles as the source-app name
/// stored for entries created in the editor (`platform::source::own_app_info`),
/// which must not change with the channel.
fn titlebar_app_name() -> String {
    let name = I18nKey::TitlebarAppName.text();
    if clippi_core::core::channel::is_release() {
        name.to_string()
    } else {
        format!("{name} (dev)")
    }
}

fn titlebar_logo_image() -> Arc<Image> {
    static LOGO: OnceLock<Arc<Image>> = OnceLock::new();
    LOGO.get_or_init(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../../../assets/LOGO_notext.png").to_vec(),
        ))
    })
    .clone()
}

type TitlebarAction = Rc<dyn Fn(&mut Window, &mut App)>;

fn is_activation_key(ev: &KeyDownEvent) -> bool {
    matches!(ev.keystroke.key.as_str(), "enter" | "space")
}

pub enum TitlebarEvent {
    TogglePin,
    ToggleTransfer,
    ToggleEmoji,
    OpenSettings,
}

pub struct Titlebar {
    state: Entity<AppState>,
    list_view: Entity<ClipboardListView>,
    button_focus: HashMap<&'static str, FocusHandle>,
    pinned: bool,
    emoji_active: bool,
    alt_shortcuts_available: bool,
    emoji_shortcut_available: bool,
    hotkeys_shortcut_available: bool,
    transfer_shortcut_available: bool,
}

impl Titlebar {
    pub fn new(
        state: Entity<AppState>,
        list_view: Entity<ClipboardListView>,
        cx: &mut Context<Self>,
    ) -> Self {
        let button_focus = [
            "titlebar-emoji",
            "titlebar-hotkeys-filter",
            "titlebar-transfer-filter",
            "titlebar-favorites-filter",
            "titlebar-pin",
            "titlebar-settings",
        ]
        .into_iter()
        .map(|id| (id, cx.focus_handle().tab_stop(true)))
        .collect();
        Self {
            state,
            list_view,
            button_focus,
            pinned: false,
            emoji_active: false,
            alt_shortcuts_available: false,
            emoji_shortcut_available: false,
            hotkeys_shortcut_available: false,
            transfer_shortcut_available: false,
        }
    }

    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.pinned = pinned;
        cx.notify();
    }

    pub fn set_emoji_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.emoji_active != active {
            self.emoji_active = active;
            cx.notify();
        }
    }

    pub fn set_alt_shortcuts_available(
        &mut self,
        available: bool,
        emoji_available: bool,
        hotkeys_available: bool,
        transfer_available: bool,
        cx: &mut Context<Self>,
    ) {
        if self.alt_shortcuts_available != available
            || self.emoji_shortcut_available != emoji_available
            || self.hotkeys_shortcut_available != hotkeys_available
            || self.transfer_shortcut_available != transfer_available
        {
            self.alt_shortcuts_available = available;
            self.emoji_shortcut_available = emoji_available;
            self.hotkeys_shortcut_available = hotkeys_available;
            self.transfer_shortcut_available = transfer_available;
            cx.notify();
        }
    }
}

impl EventEmitter<TitlebarEvent> for Titlebar {}

impl Render for Titlebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (hotkeys_active, fav_active, show_hotkeys_filter, show_favorites_filter) = {
            let state = self.state.read(cx);
            let hotkeys_active = state.filters.is_hotkeys_active();
            let fav_active = state.filters.is_favorites_active();
            (
                hotkeys_active,
                fav_active,
                hotkeys_active || state.has_hotkey_items,
                fav_active || state.has_favorite_items,
            )
        };
        let state = self.state.read(cx);
        let alt_pressed = state.alt_pressed && state.settings.alt_shortcuts_enabled;
        let emoji_enabled = state.settings.emoji_panel_enabled;
        // 计数在这里拷出来：后面要用 `cx` 做可变操作，不能再握着 state 的读锁。
        let item_count = state.total_item_count.to_string();
        // Hiding the window leaves the fade transitions mid-flight (no final
        // frame is rendered), so key them by the hide generation: the next
        // show starts from settled instead of flashing a stale hint.
        let hint_generation = state.alt_hint_generation;
        let favorite_hint_progress = shortcut_progress(
            ("titlebar-favorites-shortcut", hint_generation),
            alt_pressed && self.alt_shortcuts_available && show_favorites_filter,
            window,
            cx,
        );
        let pin_hint_progress = shortcut_progress(
            ("titlebar-pin-shortcut", hint_generation),
            alt_pressed && self.alt_shortcuts_available,
            window,
            cx,
        );
        let emoji_hint_progress = shortcut_progress(
            ("titlebar-emoji-shortcut", hint_generation),
            alt_pressed && self.emoji_shortcut_available && emoji_enabled,
            window,
            cx,
        );
        let (transfer_active, show_transfer_filter) = {
            let state = self.state.read(cx);
            (
                state.transfer_filter_active,
                state.settings.transfer_station_enabled,
            )
        };
        let hotkeys_hint_progress = shortcut_progress(
            ("titlebar-hotkeys-shortcut", hint_generation),
            alt_pressed && self.hotkeys_shortcut_available && show_hotkeys_filter,
            window,
            cx,
        );
        let transfer_hint_progress = shortcut_progress(
            ("titlebar-transfer-shortcut", hint_generation),
            alt_pressed && self.transfer_shortcut_available && show_transfer_filter,
            window,
            cx,
        );
        let pinned = self.pinned;
        let emoji_active = self.emoji_active;
        let emoji_titlebar = cx.entity().clone();
        let p = Palette::current(cx);
        let accent = p.accent;
        let text_2 = p.ink_2;
        let accent_soft = p.accent_soft();
        let fav_color = p.fav;
        let hotkey_state = self.state.clone();
        let hotkey_list_view = self.list_view.clone();
        let fav_state = self.state.clone();
        let fav_list_view = self.list_view.clone();
        let transfer_titlebar = cx.entity().clone();
        let hotkey_titlebar = cx.entity().clone();
        let fav_titlebar = cx.entity().clone();
        let pin_titlebar = cx.entity().clone();
        let settings_titlebar = cx.entity().clone();
        let logo = titlebar_logo_image();
        // DWM clips the rounded window on Windows, so the bar must stay square
        // or its own arc would show inside the system corner.
        let top_radius = if clippi_core::core::frontend::SYSTEM_DRAWN_FRAME {
            0.
        } else {
            clippi_core::core::frontend::PANEL_RADIUS
        };
        let focus_emoji = self.button_focus["titlebar-emoji"].clone();
        let focus_hotkeys = self.button_focus["titlebar-hotkeys-filter"].clone();
        let focus_transfer = self.button_focus["titlebar-transfer-filter"].clone();
        let focus_favorites = self.button_focus["titlebar-favorites-filter"].clone();
        let focus_pin = self.button_focus["titlebar-pin"].clone();
        let focus_settings = self.button_focus["titlebar-settings"].clone();
        let emoji_action: TitlebarAction = {
            let entity = emoji_titlebar.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |_, cx| cx.emit(TitlebarEvent::ToggleEmoji));
            })
        };
        let hotkeys_action: TitlebarAction = {
            let state = hotkey_state.clone();
            let list_view = hotkey_list_view.clone();
            let entity = hotkey_titlebar.clone();
            Rc::new(move |_window, cx| {
                let items = state.update(cx, |state, _cx| {
                    state.toggle_hotkeys_filter();
                    state.visible_items()
                });
                list_view.update(cx, |list, cx| list.set_items(items, cx));
                entity.update(cx, |_titlebar, cx| cx.notify());
            })
        };
        let transfer_action: TitlebarAction = {
            let entity = transfer_titlebar.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |_, cx| cx.emit(TitlebarEvent::ToggleTransfer));
            })
        };
        let favorites_action: TitlebarAction = {
            let state = fav_state.clone();
            let list_view = fav_list_view.clone();
            let entity = fav_titlebar.clone();
            Rc::new(move |_window, cx| {
                let items = state.update(cx, |state, _cx| {
                    state.toggle_favorites_filter();
                    state.visible_items()
                });
                list_view.update(cx, |list, cx| list.set_items(items, cx));
                entity.update(cx, |_titlebar, cx| cx.notify());
            })
        };
        let pin_action: TitlebarAction = {
            let entity = pin_titlebar.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |_titlebar, cx| cx.emit(TitlebarEvent::TogglePin));
            })
        };
        let settings_action: TitlebarAction = {
            let entity = settings_titlebar.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |_titlebar, cx| cx.emit(TitlebarEvent::OpenSettings));
            })
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .h(super::design::tokens::dimension("titlebarHeight"))
            .flex_shrink_0()
            .rounded_t(px(top_radius))
            .bg(p.background)
            // --- Left: logo + app name (also serves as drag area) ---
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .pl(Space::Lg.scaled())
                    .pr(Space::Xs.scaled())
                    .gap(Space::Md.scaled())
                    .window_control_area(WindowControlArea::Drag)
                    // --- Logo (20x20, loaded from assets) ---
                    .child(gpui::img(logo).w(px(20.)).h(px(20.)))
                    // --- App name ---
                    .child(
                        div()
                            .text_size(typography::font(type_role::BODY))
                            .font_weight(typography::LABEL_WEIGHT)
                            .text_color(text_2)
                            .child(titlebar_app_name()),
                    )
                    // --- 条目总数：库里一共多少条剪贴数据（与筛选、分页无关） ---
                    .child(
                        div()
                            .text_size(typography::font(type_role::CAPTION))
                            .text_color(p.ink_2)
                            .child(I18nKey::TitlebarItemCount.fmt(&[&item_count])),
                    ),
            )
            // --- Spacer ---
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            // --- Right: icon buttons ---
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(Space::Xxs.scaled())
                    .pr(Space::Xs.scaled())
                    .when(emoji_enabled, |bar| {
                        bar.child(
                            div()
                                .relative()
                                .child(
                                    titlebar_button("titlebar-emoji", &p, &focus_emoji)
                                        .aria_label(I18nKey::EmojiPanel.text())
                                        .when(emoji_active, |button| button.bg(accent_soft))
                                        .tooltip(|window, cx| {
                                            widgets::tooltip(I18nKey::EmojiPanel.text(), window, cx)
                                        })
                                        .on_key_down({
                                            let action = emoji_action.clone();
                                            move |ev: &KeyDownEvent, window, cx| {
                                                if is_activation_key(ev) {
                                                    cx.stop_propagation();
                                                    action(window, cx);
                                                }
                                            }
                                        })
                                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                            emoji_action(window, cx);
                                        })
                                        .child(widgets::icon_moving(
                                            "titlebar-emoji",
                                            "FaceSmileIcon",
                                            IconSize::Md.scaled(),
                                            if emoji_active { accent } else { text_2 },
                                        ))
                                        .child(widgets::icon_probe(
                                            "titlebar-emoji",
                                            CursorStyle::PointingHand,
                                        )),
                                )
                                .when(
                                    self.emoji_shortcut_available && emoji_hint_progress > 0.001,
                                    |slot| {
                                        slot.child(shortcut_popover("E", emoji_hint_progress, &p))
                                    },
                                ),
                        )
                    })
                    // --- Custom hotkey filter button (28x28) ---
                    .when(show_hotkeys_filter, |bar| {
                        bar.child(
                            div()
                                .relative()
                                .child(
                                    titlebar_button("titlebar-hotkeys-filter", &p, &focus_hotkeys)
                                        .aria_label(I18nKey::TitlebarTooltipHotkeys.text())
                                        .tooltip(|window, cx| {
                                            widgets::tooltip(
                                                I18nKey::TitlebarTooltipHotkeys.text(),
                                                window,
                                                cx,
                                            )
                                        })
                                        .on_key_down({
                                            let action = hotkeys_action.clone();
                                            move |ev: &KeyDownEvent, window, cx| {
                                                if is_activation_key(ev) {
                                                    cx.stop_propagation();
                                                    action(window, cx);
                                                }
                                            }
                                        })
                                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                            hotkeys_action(window, cx);
                                        })
                                        .child(widgets::icon_moving(
                                            "titlebar-hotkeys-filter",
                                            "KeyboardIcon",
                                            IconSize::Md.scaled(),
                                            if hotkeys_active { accent } else { text_2 },
                                        ))
                                        .child(widgets::icon_probe(
                                            "titlebar-hotkeys-filter",
                                            CursorStyle::PointingHand,
                                        )),
                                )
                                .when(
                                    self.hotkeys_shortcut_available
                                        && hotkeys_hint_progress > 0.001,
                                    |slot| {
                                        slot.child(shortcut_popover("H", hotkeys_hint_progress, &p))
                                    },
                                ),
                        )
                    })
                    // --- Transfer station filter button (28x28) ---
                    .when(show_transfer_filter, |bar| {
                        bar.child(
                            div()
                                .relative()
                                .child(
                                    titlebar_button(
                                        "titlebar-transfer-filter",
                                        &p,
                                        &focus_transfer,
                                    )
                                    .aria_label(I18nKey::TransferStation.text())
                                    .tooltip(|window, cx| {
                                        widgets::tooltip(
                                            I18nKey::TransferStation.text(),
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_key_down({
                                        let action = transfer_action.clone();
                                        move |ev: &KeyDownEvent, window, cx| {
                                            if is_activation_key(ev) {
                                                cx.stop_propagation();
                                                action(window, cx);
                                            }
                                        }
                                    })
                                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                        transfer_action(window, cx);
                                    })
                                    .child(widgets::icon_moving(
                                        "titlebar-transfer-filter",
                                        "CloudIcon",
                                        IconSize::Md.scaled(),
                                        if transfer_active { accent } else { text_2 },
                                    ))
                                    .child(
                                        widgets::icon_probe(
                                            "titlebar-transfer-filter",
                                            CursorStyle::PointingHand,
                                        ),
                                    ),
                                )
                                .when(
                                    self.transfer_shortcut_available
                                        && transfer_hint_progress > 0.001,
                                    |slot| {
                                        slot.child(shortcut_popover(
                                            "T",
                                            transfer_hint_progress,
                                            &p,
                                        ))
                                    },
                                ),
                        )
                    })
                    // --- Fav filter button (28x28) ---
                    .when(show_favorites_filter, |bar| {
                        bar.child(
                            div()
                                .relative()
                                .child(
                                    titlebar_button(
                                        "titlebar-favorites-filter",
                                        &p,
                                        &focus_favorites,
                                    )
                                    .aria_label(I18nKey::TitlebarTooltipFavorites.text())
                                    .tooltip(|window, cx| {
                                        widgets::tooltip(
                                            I18nKey::TitlebarTooltipFavorites.text(),
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_key_down({
                                        let action = favorites_action.clone();
                                        move |ev: &KeyDownEvent, window, cx| {
                                            if is_activation_key(ev) {
                                                cx.stop_propagation();
                                                action(window, cx);
                                            }
                                        }
                                    })
                                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                        favorites_action(window, cx);
                                    })
                                    .child(widgets::icon_moving(
                                        "titlebar-favorites-filter",
                                        "StarIcon",
                                        IconSize::Md.scaled(),
                                        if fav_active { fav_color } else { text_2 },
                                    ))
                                    .child(
                                        widgets::icon_probe(
                                            "titlebar-favorites-filter",
                                            CursorStyle::PointingHand,
                                        ),
                                    ),
                                )
                                .when(
                                    self.alt_shortcuts_available && favorite_hint_progress > 0.001,
                                    |slot| {
                                        slot.child(shortcut_popover(
                                            "D",
                                            favorite_hint_progress,
                                            &p,
                                        ))
                                    },
                                ),
                        )
                    })
                    // --- Pin button (28x28) ---
                    .child(
                        div()
                            .relative()
                            .child(
                                titlebar_button("titlebar-pin", &p, &focus_pin)
                                    .aria_label(if pinned {
                                        I18nKey::TitlebarTooltipUnpin.text()
                                    } else {
                                        I18nKey::TitlebarTooltipPin.text()
                                    })
                                    .tooltip(move |window, cx| {
                                        let label = if pinned {
                                            I18nKey::TitlebarTooltipUnpin.text()
                                        } else {
                                            I18nKey::TitlebarTooltipPin.text()
                                        };
                                        widgets::tooltip(label, window, cx)
                                    })
                                    .on_key_down({
                                        let action = pin_action.clone();
                                        move |ev: &KeyDownEvent, window, cx| {
                                            if is_activation_key(ev) {
                                                cx.stop_propagation();
                                                action(window, cx);
                                            }
                                        }
                                    })
                                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                        pin_action(window, cx);
                                    })
                                    .child(widgets::icon_moving(
                                        "titlebar-pin",
                                        "PinIcon",
                                        IconSize::Md.scaled(),
                                        if pinned { accent } else { text_2 },
                                    ))
                                    .child(widgets::icon_probe(
                                        "titlebar-pin",
                                        CursorStyle::PointingHand,
                                    )),
                            )
                            .when(
                                self.alt_shortcuts_available && pin_hint_progress > 0.001,
                                |slot| slot.child(shortcut_popover("P", pin_hint_progress, &p)),
                            ),
                    )
                    // --- Settings button (28x28) ---
                    .child(
                        titlebar_button("titlebar-settings", &p, &focus_settings)
                            .aria_label(I18nKey::SettingsTitle.text())
                            .tooltip(|window, cx| {
                                widgets::tooltip(I18nKey::SettingsTitle.text(), window, cx)
                            })
                            .on_key_down({
                                let action = settings_action.clone();
                                move |ev: &KeyDownEvent, window, cx| {
                                    if is_activation_key(ev) {
                                        cx.stop_propagation();
                                        action(window, cx);
                                    }
                                }
                            })
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                settings_action(window, cx);
                            })
                            .child(widgets::icon_moving(
                                "titlebar-settings",
                                "SettingsIcon",
                                IconSize::Md.scaled(),
                                text_2,
                            ))
                            .child(widgets::icon_probe(
                                "titlebar-settings",
                                CursorStyle::PointingHand,
                            )),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::titlebar_logo_image;

    #[test]
    fn titlebar_logo_is_embedded_and_decodable() {
        let logo = titlebar_logo_image();
        assert_eq!(logo.format, gpui::ImageFormat::Png);
        assert!(image::load_from_memory(&logo.bytes).is_ok());
    }
}
