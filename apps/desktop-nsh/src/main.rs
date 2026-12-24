//! Clippi NSH 桌面壳入口：进程准备（便携/迁移/日志）与 NSH 窗口装配。

#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

use clippi_core::core::{channel, paths};
use nsh_platform_windows as platform;

fn main() -> impl std::process::Termination {
    prepare_process();
    if !std::env::args().any(|arg| arg == "--restart") && !ensure_single_instance() {
        log::info!(
            "startup: another clippi-nsh instance already holds port {}",
            single_instance_port()
        );
        return std::process::ExitCode::SUCCESS;
    }
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<clippi_nsh::App>()),
        platform::AppOptions {
            title: "Clippi".to_owned(),
            app_id: "cn.wait.clippi.nsh".to_owned(),
            size: (480, 720),
            ..Default::default()
        },
    )
}

fn single_instance_port() -> u16 {
    if channel::is_release() { 19876 } else { 19877 }
}

fn ensure_single_instance() -> bool {
    let port = single_instance_port();
    match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => {
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mut stream = stream;
                    let mut buf = [0u8; 32];
                    let _ = std::io::Read::read(&mut stream, &mut buf);
                    clippi_nsh::runtime::request_show();
                }
            });
            true
        }
        Err(_) => {
            let _ = std::net::TcpStream::connect(("127.0.0.1", port))
                .and_then(|mut stream| std::io::Write::write_all(&mut stream, b"show"));
            false
        }
    }
}

fn prepare_process() {
    if let Ok(dir) = std::env::var("CLIPPI_NSH_DATA_DIR")
        && !dir.trim().is_empty()
    {
        paths::set_data_dir_override(Some(std::path::PathBuf::from(dir)));
    }
    paths::init_portable_mode();
    paths::migrate_legacy_files();
    paths::migrate_portable_data();
    init_logging();
    log::info!(
        "startup: clippi-nsh {} channel={} build={} built={} started={} exe={}",
        env!("CLIPPI_APP_VERSION"),
        channel::name(),
        option_env!("CLIPPI_NSH_BUILD_ID").unwrap_or("unknown"),
        option_env!("CLIPPI_NSH_BUILD_EPOCH").unwrap_or("unknown"),
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f %:z"),
        std::env::current_exe()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|_| "unknown".to_owned()),
    );
}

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
