//! Clippi · Native Shell（NSH）原生桌面壳。
//!
//! 业务逻辑全部复用 `clippi-core`；本 crate 只负责 NSH 窗口、页面与交互。

pub mod boot;
pub mod runtime;
pub mod store;
mod theme;
pub mod ui;
mod views;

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

fn bind_keys() {
    on_key("up", |_| {
        if store::read(|rt| rt.route) == store::Route::Main
            && store::read(|rt| rt.confirm.is_none())
        {
            store::focus_next(-1);
        }
    });
    on_key("down", |_| {
        if store::read(|rt| rt.route) == store::Route::Main
            && store::read(|rt| rt.confirm.is_none())
        {
            store::focus_next(1);
        }
    });
    on_key("escape", |_| match store::read(|rt| rt.route) {
        store::Route::Main => {
            let has_confirm = store::read(|rt| rt.confirm.is_some());
            let has_preview = store::read(|rt| rt.preview_id.is_some());
            if has_confirm {
                store::confirm_cancel();
            } else if has_preview {
                store::close_preview();
            } else if !store::read(|rt| rt.search.is_empty()) {
                store::set_search(String::new());
            } else if store::read(|rt| !rt.selected.is_empty()) {
                store::select_none();
            }
        }
        store::Route::Edit => {
            if store::with_settings(|settings| settings.edit_auto_save) {
                store::editor_save();
            } else {
                store::editor_cancel();
            }
        }
        store::Route::Transfer => store::close_transfer(),
        store::Route::Settings | store::Route::Emoji => store::set_route(store::Route::Main),
    });
    on_key("delete", |_| {
        if store::read(|rt| {
            rt.route == store::Route::Main && rt.confirm.is_none() && rt.preview_id.is_none()
        }) {
            store::request_delete_selected();
        }
    });
    on_key("f2", |_| {
        if store::read(|rt| rt.route) == store::Route::Main {
            let selected = store::read(|rt| rt.selected_id);
            if let Some(id) = selected {
                store::open_edit(id);
            }
        }
    });
    on_key("mod+n", |_| store::open_new_item());
    on_key("mod+p", |_| {
        if store::read(|rt| rt.route) == store::Route::Main {
            let selected = store::read(|rt| rt.selected_id);
            if let Some(id) = selected {
                store::open_preview(id);
            }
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
