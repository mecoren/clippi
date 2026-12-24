//! Clippi NSH 桌面壳入口：`cargo run` 直接启动 Win32 原生窗口。
//! NSH 打包 runner 通过 `lib.rs::App` 走同一份 `boot::prepare_process`。

#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

use nsh_platform_windows as platform;

fn main() -> impl std::process::Termination {
    if !clippi_nsh::boot::prepare_process() {
        return std::process::ExitCode::SUCCESS;
    }
    let code = platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<clippi_nsh::App>()),
        platform::AppOptions {
            title: "Clippi".to_owned(),
            app_id: "cn.wait.clippi.nsh".to_owned(),
            size: (480, 720),
            ..Default::default()
        },
    );
    clippi_core::services::usage_touch::flush();
    code
}
