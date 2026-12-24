//! 进程级准备：便携/迁移、日志、按渠道的单实例端口。
//! 既被 `main.rs`（`cargo run`）调用，也被 NSH 打包 runner 的 `App` 调用（幂等）。

use clippi_core::core::{channel, paths};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static PREPARED: Once = Once::new();
static DUPLICATE: AtomicBool = AtomicBool::new(false);

/// 返回 `false` 表示已有实例持有端口（已请求它显示窗口），当前进程应退出。
pub fn prepare_process() -> bool {
    PREPARED.call_once(|| {
        if std::env::var_os("CLIPPI_NSH_HEADLESS").is_some() {
            return;
        }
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
        let restart = std::env::args().any(|arg| arg == "--restart");
        if !ensure_single_instance(restart) {
            DUPLICATE.store(true, Ordering::SeqCst);
        }
    });
    !DUPLICATE.load(Ordering::SeqCst)
}

fn single_instance_port() -> u16 {
    if channel::is_release() { 19876 } else { 19877 }
}

fn ensure_single_instance(restart: bool) -> bool {
    let port = single_instance_port();
    match std::net::TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => {
            spawn_accept_loop(listener);
            true
        }
        Err(_) => {
            let _ = std::net::TcpStream::connect(("127.0.0.1", port))
                .and_then(|mut stream| std::io::Write::write_all(&mut stream, b"show"));
            if restart {
                // 旧进程退出后端口才释放：后台重试接管监听，避免重启后失去单实例保护。
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        std::thread::sleep(Duration::from_millis(100));
                        if let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", port)) {
                            spawn_accept_loop(listener);
                            break;
                        }
                    }
                });
                true
            } else {
                false
            }
        }
    }
}

fn spawn_accept_loop(listener: std::net::TcpListener) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0u8; 32];
            let _ = std::io::Read::read(&mut stream, &mut buf);
            crate::runtime::request_show();
        }
    });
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
