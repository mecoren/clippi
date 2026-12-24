//! 阶段二性能夹具：1k / 10k / 50k 历史下的启动、滚动与搜索耗时。
//! 使用：`cargo test --test perf -- --ignored --nocapture --test-threads=1`。

use clippi_core::core::db::Database;
use clippi_core::core::paths;
use clippi_core::core::types::{ClipboardItem, ContentType};
use nsh_core::prelude::px;
use nsh_engine::{EngineConfig, Root};
use nsh_testing::Headless;
use std::time::{Duration, Instant};

fn seed(dir: &std::path::Path, count: usize) -> Duration {
    let start = Instant::now();
    let db_path = dir.join("clippi.db");
    let db = Database::open(&db_path.to_string_lossy()).unwrap();
    for index in 0..count {
        let text = format!("fixture item {index:05} payload used for scroll and search benchmark");
        let item =
            ClipboardItem::new_text(index as i64 + 1, &text, ContentType::PlainText, None, None);
        db.upsert(&item).unwrap();
    }
    start.elapsed()
}

fn run_fixture(count: usize) {
    let dir = tempfile::tempdir().expect("temp dir");
    paths::set_data_dir_override(Some(dir.path().to_path_buf()));
    std::fs::write(dir.path().join("clippi.toml"), "language = \"zh_CN\"\n").unwrap();
    let seeded = seed(dir.path(), count);
    let mut config = EngineConfig::new(Root::of::<clippi_nsh::App>());
    config.clock = nsh_core::time::Clock::manual(std::time::UNIX_EPOCH).with_frames();
    config.environment.os = nsh_core::platform::Os::Windows;
    config.environment.idiom = nsh_core::platform::Idiom::Desktop;
    let started = Instant::now();
    let mut app = Headless::start(config).unwrap();
    app.wait_for("Clippi").unwrap();
    let startup = started.elapsed();
    let mut scroll_samples = Vec::new();
    for _ in 0..12 {
        let started = Instant::now();
        app.scroll("id:clipboard-list", px(600.0)).unwrap();
        app.settle();
        scroll_samples.push(started.elapsed());
    }
    scroll_samples.sort();
    let scroll_median = scroll_samples[scroll_samples.len() / 2];
    let scroll_p95 =
        scroll_samples[(scroll_samples.len() * 95 / 100).min(scroll_samples.len() - 1)];
    app.type_text("text:搜索剪贴板...", "fixture item 0004")
        .unwrap();
    let search_started = Instant::now();
    app.run_for(Duration::from_millis(160)).unwrap();
    let search = search_started.elapsed();
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    app.press("快捷键").unwrap();
    app.wait_for("id:quick-window-open").unwrap();
    let mut quick_samples = Vec::new();
    for _ in 0..5 {
        let started = Instant::now();
        app.press("id:quick-window-open").unwrap();
        app.wait_for("id:quick-window").unwrap();
        quick_samples.push(started.elapsed());
        app.press("id:quick-window-open").unwrap();
        app.wait_for_gone("id:quick-window", Duration::from_secs(3))
            .unwrap();
    }
    quick_samples.sort();
    let quick_median = quick_samples[quick_samples.len() / 2];
    eprintln!(
        "PERF count={count} seed={seeded:?} startup={startup:?} scroll_median={scroll_median:?} scroll_p95={scroll_p95:?} search_commit={search:?} quick_open_median={quick_median:?}"
    );
}

#[test]
#[ignore = "performance fixture"]
fn fixture_1k() {
    run_fixture(1_000);
}

#[test]
#[ignore = "performance fixture"]
fn fixture_10k() {
    run_fixture(10_000);
}

#[test]
#[ignore = "performance fixture"]
fn fixture_50k() {
    run_fixture(50_000);
}

#[test]
#[ignore = "performance fixture"]
fn dpi_matrix_startup() {
    for ratio in [1.0_f32, 1.25, 1.5, 2.0] {
        let dir = tempfile::tempdir().expect("temp dir");
        paths::set_data_dir_override(Some(dir.path().to_path_buf()));
        std::fs::write(dir.path().join("clippi.toml"), "language = \"zh_CN\"\n").unwrap();
        let mut config = EngineConfig::new(Root::of::<clippi_nsh::App>());
        config.clock = nsh_core::time::Clock::manual(std::time::UNIX_EPOCH).with_frames();
        config.environment.os = nsh_core::platform::Os::Windows;
        config.environment.idiom = nsh_core::platform::Idiom::Desktop;
        config.environment.pixel_ratio = ratio;
        let started = Instant::now();
        let mut app = Headless::start(config).unwrap();
        app.wait_for("Clippi").unwrap();
        let startup = started.elapsed();
        let id_rendered = app.screen().shows("Clippi");
        eprintln!("DPI ratio={ratio} startup={startup:?} rendered={id_rendered}");
    }
}

#[test]
#[ignore = "performance fixture"]
fn memory_release_after_hide() {
    let dir = tempfile::tempdir().expect("temp dir");
    paths::set_data_dir_override(Some(dir.path().to_path_buf()));
    std::fs::write(dir.path().join("clippi.toml"), "language = \"zh_CN\"\n").unwrap();
    let _seeded = seed(dir.path(), 10_000);
    let mut config = EngineConfig::new(Root::of::<clippi_nsh::App>());
    config.clock = nsh_core::time::Clock::manual(std::time::UNIX_EPOCH).with_frames();
    config.environment.os = nsh_core::platform::Os::Windows;
    config.environment.idiom = nsh_core::platform::Idiom::Desktop;
    let mut app = Headless::start(config).unwrap();
    app.wait_for("Clippi").unwrap();
    let newest = "fixture item 09999 payload used for scroll and search benchmark";
    app.wait_for(newest).unwrap();
    app.settle();
    let before = clippi_core::platform::util::process_working_set_bytes().unwrap_or(0);
    // 主界面无浮层/搜索/选择时按 Esc 隐藏窗口并触发资源释放与工作集修剪。
    app.press_key("escape").unwrap();
    app.settle();
    let hidden = !app.screen().shows(newest);
    let after = clippi_core::platform::util::process_working_set_bytes().unwrap_or(0);
    eprintln!(
        "MEMORY before={before} after={after} delta={} hidden={hidden}",
        after as i64 - before as i64
    );
}
