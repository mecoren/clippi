//! clippi-rune 桌面壳入口：进程准备（便携模式、旧数据迁移、日志）与窗口装配。
//!
//! 视图、状态、主题都在库（`clippi_rune::*`）里；这里只把窗口开起来。

#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

use clippi_core::core::{channel, paths};
use clippi_rune::{TITLEBAR_HEIGHT, WINDOW_MAX_SIZE, desktop_spec};
use rune::{App, ColorScheme, Titlebar, WindowOptions};

fn main() {
    prepare_process();
    let mut app = App::new(desktop_spec());
    let handle = app.handle();
    app = app
        // 状态初始化时把应用句柄放进 State：后台解码缩略图等任务用 `AppHandle::update` 回填。
        .init(move || {
            let mut state = clippi_rune::state::init();
            state.handle = Some(handle.clone());
            state
        })
        // 自绘标题栏（没有系统标题钮：与 gpui 壳一致，标题栏右侧是应用自己的圆钮）。
        .titlebar(Titlebar::new(TITLEBAR_HEIGHT).controls(false))
        .color_scheme(ColorScheme::System)
        .window_options(WindowOptions::default().max_size(WINDOW_MAX_SIZE));
    app.run();
}

/// 便携模式判定必须先于读取任何设置 / 写日志（与 gpui 壳的启动顺序一致）。
fn prepare_process() {
    paths::init_portable_mode();
    paths::migrate_legacy_files();
    paths::migrate_portable_data();
    init_logging();
    log::info!(
        "startup: clippi-rune {} channel={} build={} built={} started={} exe={}",
        env!("CLIPPI_APP_VERSION"),
        channel::name(),
        option_env!("CLIPPI_RUNE_BUILD_ID").unwrap_or("unknown"),
        build_time_local(),
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f %:z"),
        std::env::current_exe()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|_| "unknown".to_owned()),
    );
}

/// 与 gpui 壳相同的日志：追加写 `clippi.log`，超过 1 MB 轮转为 `clippi.log.old`。
fn init_logging() {
    let log_path = paths::log_path();
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(meta) = std::fs::metadata(&log_path)
        && meta.len() > 1_000_000
    {
        let old = log_path.with_extension("log.old");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(&log_path, &old);
    }
    if let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
    {
        let mut config = simplelog::ConfigBuilder::new();
        let _ = config.set_time_offset_to_local();
        let _ = simplelog::WriteLogger::init(simplelog::LevelFilter::Info, config.build(), file);
    }
}

/// 构建时刻（本地时间），来自 `build.rs` 嵌入的 `CLIPPI_RUNE_BUILD_EPOCH`。
fn build_time_local() -> String {
    option_env!("CLIPPI_RUNE_BUILD_EPOCH")
        .and_then(|epoch| epoch.parse::<i64>().ok())
        .and_then(|epoch| chrono::DateTime::from_timestamp(epoch, 0))
        .map(|built| {
            built
                .with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S %:z")
                .to_string()
        })
        .unwrap_or_else(|| "unknown".to_owned())
}
