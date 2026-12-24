//! Clippi · Native Shell（NSH）原生桌面壳。
//!
//! 业务逻辑全部复用 `clippi-core`；本 crate 只负责 NSH 窗口、页面与交互。

pub mod boot;
mod editor;
pub mod runtime;
pub mod store;
mod theme;
pub mod ui;
mod views;
mod window_position;

use nsh_core::desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes};
use nsh_core::element::desktop::{current_window, quit, window as app_window};
use nsh_core::prelude::*;
use std::time::Duration;

/// TSX 可导入的模块。
#[native_module("clippi/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// 应用根：声明主窗口、注册快捷键与后台轮询，并挂载主界面。
#[component]
pub fn App() -> impl IntoElement {
    if !boot::prepare_process() {
        quit();
    }
    if let Some(error) = store::read(|rt| rt.load_error.clone()) {
        use std::sync::atomic::{AtomicBool, Ordering};
        static FATAL_SHOWN: AtomicBool = AtomicBool::new(false);
        if !FATAL_SHOWN.swap(true, Ordering::SeqCst) {
            let db_path =
                store::with_settings(|settings| settings.resolve_db_path().display().to_string());
            let body =
                clippi_core::core::i18n_keys::I18nKey::ErrDatabaseOpenBody.fmt(&[&db_path, &error]);
            clippi_core::platform::error_dialog::show_fatal(
                clippi_core::core::i18n_keys::I18nKey::ErrDatabaseOpenTitle.text(),
                &body,
            );
            quit();
        }
    }
    let route = signal(store::Route::Main);
    store::init_route_signal(route);
    bind_keys();
    start_ui_ticker();
    runtime::start();

    let content = move || {
        runtime::bind_window(current_window());
        view()
            .relative()
            .flex_1()
            .w_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .bg(move || store::current_palette().air)
            .text_color(move || store::current_palette().ink)
            .font_family(move || {
                let _ = store::read(|rt| rt.rev);
                let family = store::with_settings(|settings| settings.font_family.clone());
                if family.is_empty()
                    || !clippi_core::platform::system_font::family_is_registered(&family)
                {
                    SharedString::from("system-ui")
                } else {
                    SharedString::from(format!("\"{}\", system-ui", family.replace('"', "")))
                }
            })
            .child(dynamic(views::main::top_bar))
            .child(
                view()
                    .relative()
                    .flex_1()
                    .w_full()
                    .min_h(px(0.0))
                    .flex()
                    .flex_col()
                    .child(when(
                        move || route.get() == store::Route::Main,
                        views::main::main_shell,
                    ))
                    .child(when(
                        move || route.get() == store::Route::Settings,
                        || dynamic(views::settings::screen),
                    ))
                    .child(when(
                        move || route.get() == store::Route::Edit,
                        views::edit::screen,
                    ))
                    .child(when(
                        move || route.get() == store::Route::Emoji,
                        views::emoji::screen,
                    ))
                    .child(when(
                        move || route.get() == store::Route::Transfer,
                        || dynamic(views::transfer::screen),
                    )),
            )
            .child(dynamic(views::main::overlays_root))
    };
    let mut bar = TitleBarOptions::default();
    bar.style = TitleBarStyle::Hidden;
    bar.height = Some(px(44.0));
    bar.controls = nsh_core::desktop::TitleBarControls::App;
    let mut attributes = WindowAttributes::default();
    attributes.title_bar = Some(bar);
    attributes.close_on_press = Some(false);
    app_window()
        .id("main")
        .title("Clippi")
        .attributes(attributes)
        .content(content)
}

fn main_ready() -> bool {
    store::read(|rt| {
        rt.route == store::Route::Main
            && rt.confirm.is_none()
            && rt.preview_id.is_none()
            && rt.tag_picker.is_none()
            && rt.note_edit.is_none()
            && rt.hotkey_record.is_none()
            && !rt.tag_panel_open
            && rt.tag_edit.is_none()
            && !rt.type_config_open
    })
}

fn bind_keys() {
    on_key("up", |_| {
        if store::read(|rt| rt.route) == store::Route::Emoji {
            store::emoji_move_vertical(false);
        } else if main_ready() {
            store::focus_next(-1);
        }
    });
    on_key("down", |_| {
        if store::read(|rt| rt.route) == store::Route::Emoji {
            store::emoji_move_vertical(true);
        } else if main_ready() {
            store::focus_next(1);
        }
    });
    on_key("left", |_| {
        if store::read(|rt| rt.route) == store::Route::Emoji
            && store::read(|rt| rt.emoji_keyboard_nav)
        {
            store::emoji_move_horizontal(-1);
        }
    });
    on_key("right", |_| {
        if store::read(|rt| rt.route) == store::Route::Emoji
            && store::read(|rt| rt.emoji_keyboard_nav)
        {
            store::emoji_move_horizontal(1);
        }
    });
    on_key("enter", |_| {
        if store::read(|rt| rt.settings_hotkey_record.is_some()) {
            if store::read(|rt| {
                rt.settings_hotkey_record
                    .as_ref()
                    .is_some_and(|record| record.pending_single.is_some())
            }) {
                store::confirm_settings_pending_single();
            } else {
                store::cancel_settings_hotkey_record();
            }
            return;
        }
        if store::read(|rt| rt.hotkey_record.is_some()) {
            if store::read(|rt| {
                rt.hotkey_record
                    .as_ref()
                    .is_some_and(|record| record.pending_single.is_some())
            }) {
                store::confirm_pending_single_hotkey();
            } else {
                store::cancel_hotkey_recording();
            }
            return;
        }
        if store::read(|rt| rt.route) == store::Route::Emoji {
            store::emoji_paste_selected();
            return;
        }
        if main_ready() {
            store::paste_selected_default();
        }
    });
    on_key("space", |_| {
        if main_ready() {
            store::open_selected_smart();
        }
    });
    on_key("shift+enter", |_| {
        if main_ready() {
            store::paste_selected_plain();
        }
    });
    on_key("mod+enter", |_| {
        if main_ready() {
            store::paste_selected_bitmap_or_default();
        }
    });
    on_key("mod+shift+enter", |_| {
        if main_ready() {
            store::clean_paste_selected_last();
        }
    });
    on_key_with(
        "escape",
        KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..KeyOptions::default()
        },
        |_| match store::read(|rt| rt.route) {
            store::Route::Main => {
                let has_confirm = store::read(|rt| rt.confirm.is_some());
                let has_tag_edit = store::read(|rt| rt.tag_edit.is_some());
                let has_tag_panel = store::read(|rt| rt.tag_panel_open);
                let has_type_config = store::read(|rt| rt.type_config_open);
                let has_hotkey = store::read(|rt| rt.hotkey_record.is_some());
                let has_note = store::read(|rt| rt.note_edit.is_some());
                let has_tag_picker = store::read(|rt| rt.tag_picker.is_some());
                let has_preview = store::read(|rt| rt.preview_id.is_some());
                if has_confirm {
                    store::confirm_cancel();
                } else if has_tag_edit {
                    store::cancel_tag_edit();
                } else if has_tag_panel {
                    store::close_tag_panel();
                } else if has_type_config {
                    store::close_type_config_panel();
                } else if has_hotkey {
                    store::cancel_hotkey_recording();
                } else if has_note {
                    store::cancel_note_edit();
                } else if has_tag_picker {
                    store::close_tag_picker();
                } else if has_preview {
                    store::close_preview();
                } else if !store::read(|rt| rt.search.is_empty()) {
                    store::set_search(String::new());
                } else if store::read(|rt| !rt.selected.is_empty()) {
                    store::select_none();
                } else {
                    crate::runtime::hide_main();
                }
            }
            store::Route::Edit => {
                if store::read(|rt| rt.editor_find_open) {
                    store::editor_close_find();
                } else if store::with_settings(|settings| settings.edit_auto_save) {
                    store::editor_save();
                } else {
                    store::editor_cancel();
                }
            }
            store::Route::Transfer => store::close_transfer(),
            store::Route::Settings => {
                let has_confirm = store::read(|rt| rt.confirm.is_some());
                let has_config_sync = store::read(|rt| {
                    rt.config_sync_upload_confirm.is_some()
                        || rt.config_sync_pending_snapshot.is_some()
                });
                let has_data_dialog = store::read(|rt| rt.data_dialog.is_some());
                let has_recording = store::read(|rt| rt.settings_hotkey_record.is_some());
                let has_backend_editor = store::read(|rt| rt.backend_editor.is_some());
                let has_font_picker = store::read(|rt| rt.font_picker_open);
                let has_privacy = store::read(|rt| rt.privacy_dialog_open);
                let has_blacklist = store::read(|rt| rt.app_list_dialog.is_some());
                if has_confirm {
                    store::confirm_cancel();
                } else if has_config_sync {
                    store::config_sync_cancel_dialogs();
                } else if has_data_dialog {
                    store::close_data_dialog();
                } else if has_recording {
                    store::cancel_settings_hotkey_record();
                } else if has_backend_editor {
                    store::close_backend_editor();
                } else if has_font_picker {
                    store::close_font_picker();
                } else if has_privacy {
                    store::close_privacy_dialog();
                } else if has_blacklist {
                    store::close_blacklist_dialog();
                } else {
                    store::set_route(store::Route::Main);
                }
            }
            store::Route::Emoji => store::set_route(store::Route::Main),
        },
    );
    on_key("delete", |_| {
        if main_ready() {
            store::request_delete_selected();
        }
    });
    on_key("backspace", |_| {
        if main_ready() {
            store::request_delete_selected();
        }
    });
    on_key("f2", |_| {
        if main_ready()
            && let Some(id) = store::read(|rt| rt.selected_id)
        {
            store::start_note_edit(id);
        }
    });
    on_key("mod+n", |_| store::open_new_item());
    on_key("mod+a", |_| {
        if main_ready() {
            store::select_all();
        }
    });
    on_key("mod+c", |_| {
        if main_ready() {
            store::copy_item_selected();
        }
    });
    on_key("mod+d", |_| {
        if main_ready() {
            store::toggle_favorite_selected();
        }
    });
    on_key("mod+e", |_| {
        if main_ready() {
            store::edit_selected();
        }
    });
    on_key("mod+t", |_| {
        if main_ready() {
            store::open_tag_picker_for_selection();
        }
    });
    on_key("mod+f", |_| match store::read(|rt| rt.route) {
        store::Route::Main => store::focus_search(),
        store::Route::Edit => store::editor_toggle_find(),
        _ => {}
    });
    on_key("mod+p", |_| {
        if main_ready() {
            store::open_selected_preview();
        }
    });
    for index in 0..9usize {
        let key = format!("alt+{}", index + 1);
        on_key(&key, move |_| {
            if !store::with_settings(|settings| settings.alt_shortcuts_enabled)
                || store::read(|rt| rt.route) != store::Route::Main
            {
                return;
            }
            let keys = store::visible_type_keys();
            if let Some(key) = keys.get(index) {
                store::toggle_type_filter(key);
            }
        });
    }
    on_key("alt+d", |_| {
        if store::with_settings(|settings| settings.alt_shortcuts_enabled)
            && store::read(|rt| rt.route) == store::Route::Main
        {
            store::toggle_favorites_filter();
        }
    });
    on_key("alt+h", |_| {
        if store::with_settings(|settings| settings.alt_shortcuts_enabled)
            && store::read(|rt| rt.route) == store::Route::Main
            && store::has_hotkey_items()
        {
            store::toggle_hotkeys_filter();
        }
    });
    on_key("alt+e", |_| {
        if !store::with_settings(|settings| settings.alt_shortcuts_enabled) {
            return;
        }
        if store::read(|rt| rt.route) == store::Route::Emoji {
            store::set_route(store::Route::Main);
        } else if store::read(|rt| rt.route) == store::Route::Main {
            store::set_route(store::Route::Emoji);
        }
    });
    on_key("alt+t", |_| {
        if !store::with_settings(|settings| settings.alt_shortcuts_enabled) {
            return;
        }
        match store::read(|rt| rt.route) {
            store::Route::Transfer => store::close_transfer(),
            store::Route::Main => store::open_transfer(),
            _ => {}
        }
    });
}

fn start_ui_ticker() {
    set_interval(Duration::from_millis(250), || {
        let pending_hold = store::read(|rt| {
            rt.confirm
                .as_ref()
                .is_some_and(|confirm| !confirm.ready && confirm.hold_until.is_some())
        });
        if pending_hold {
            let remaining = store::read(|rt| {
                rt.confirm
                    .as_ref()
                    .and_then(|confirm| confirm.hold_until)
                    .map(|until| {
                        until
                            .saturating_duration_since(std::time::Instant::now())
                            .as_millis()
                    })
                    .unwrap_or(0)
            });
            if remaining == 0 {
                store::force_confirm_ready();
            }
            store::notify();
        }
    });
}
