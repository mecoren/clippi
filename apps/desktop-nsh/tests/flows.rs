//! NSH 无头流程测试：真实引擎渲染根组件并操作界面；数据目录重定向到临时目录。

use clippi_core::core::paths;
use nsh_core::prelude::{point, px};
use nsh_engine::{EngineConfig, Root};
use nsh_testing::{DragOptions, Headless};
use std::sync::Mutex;

static TEST_LOCK: Mutex<()> = Mutex::new(());

/// 固定界面语言，避免测试断言依赖宿主机系统语言（CI 常为 en-US）。
fn seed_chinese_config(dir: &std::path::Path) {
    std::fs::write(dir.join("clippi.toml"), "language = \"zh_CN\"\n").expect("write test config");
}

fn start() -> (
    Headless,
    tempfile::TempDir,
    std::sync::MutexGuard<'static, ()>,
) {
    let guard = TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = tempfile::tempdir().expect("temp data dir");
    paths::set_data_dir_override(Some(dir.path().to_path_buf()));
    seed_chinese_config(dir.path());
    // SAFETY: 测试进程串行执行，避免启动真实托盘/剪贴板服务。
    unsafe {
        std::env::set_var("CLIPPI_NSH_HEADLESS", "1");
    }
    let mut config = EngineConfig::new(Root::of::<clippi_nsh::App>());
    config.clock = nsh_core::time::Clock::manual(std::time::UNIX_EPOCH).with_frames();
    let app = Headless::start(config).unwrap();
    (app, dir, guard)
}

fn start_desktop() -> (
    Headless,
    tempfile::TempDir,
    std::sync::MutexGuard<'static, ()>,
) {
    let guard = TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = tempfile::tempdir().expect("temp data dir");
    paths::set_data_dir_override(Some(dir.path().to_path_buf()));
    seed_chinese_config(dir.path());
    // SAFETY: 测试进程串行执行，避免启动真实托盘/剪贴板服务。
    unsafe {
        std::env::set_var("CLIPPI_NSH_HEADLESS", "1");
    }
    let mut config = EngineConfig::new(Root::of::<clippi_nsh::App>());
    config.clock = nsh_core::time::Clock::manual(std::time::UNIX_EPOCH).with_frames();
    config.environment.os = nsh_core::platform::Os::Windows;
    config.environment.idiom = nsh_core::platform::Idiom::Desktop;
    let app = Headless::start(config).unwrap();
    (app, dir, guard)
}

#[test]
fn main_window_renders_shell_and_empty_state() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    assert!(app.screen().shows("Clippi"));
    assert!(app.screen().shows("暂无条目") || app.screen().shows("No items yet"));
    assert!(app.screen().shows("＋ 新建条目") || app.screen().shows("+ New entry"));
}

#[test]
fn creates_an_item_from_the_new_entry_panel() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("＋ 新建条目").unwrap();
    app.wait_for("新建条目").unwrap();
    app.type_text("text:内容...", "hello from nsh flow")
        .unwrap();
    app.press("保存").unwrap();
    app.wait_for("hello from nsh flow").unwrap();
    assert!(app.screen().shows("hello from nsh flow"));
}

fn create_item(app: &mut Headless, text: &str) {
    app.press("＋ 新建条目").unwrap();
    app.wait_for("新建条目").unwrap();
    app.type_text("text:内容...", text).unwrap();
    app.press("保存").unwrap();
    app.wait_for(text).unwrap();
}

#[test]
fn search_filters_items_and_keeps_typing_working() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    create_item(&mut app, "alpha item");
    create_item(&mut app, "beta item");
    app.type_text("text:搜索剪贴板...", "alpha").unwrap();
    app.wait_for_gone("beta item", std::time::Duration::from_secs(3))
        .unwrap();
    assert!(app.screen().shows("alpha item"));
}

#[test]
fn settings_route_opens_and_returns() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    assert!(app.screen().shows("外观"));
    app.press("←").unwrap();
    app.wait_for("＋ 新建条目").unwrap();
    assert!(app.screen().shows("＋ 新建条目"));
}

#[test]
fn language_switch_refreshes_the_whole_ui_immediately() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    app.press("English").unwrap();
    app.wait_for("Appearance").unwrap();
    assert!(app.screen().shows("Appearance"));
    app.press("←").unwrap();
    app.wait_for("＋ New entry").unwrap();
    assert!(app.screen().shows("＋ New entry"));
}

#[test]
fn edits_an_existing_item_and_saves_it() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    create_item(&mut app, "draft text");
    app.press("draft text").unwrap();
    app.press("✎").unwrap();
    app.wait_for("编辑").unwrap();
    app.type_text("text:draft text", " updated").unwrap();
    app.press("保存").unwrap();
    app.wait_for("draft text updated").unwrap();
    assert!(app.screen().shows("draft text updated"));
}

#[test]
fn edit_panel_replaces_all_and_previews_markdown() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    create_item(&mut app, "alpha beta alpha");
    app.press("alpha beta alpha").unwrap();
    app.press("✎").unwrap();
    app.wait_for("编辑").unwrap();
    assert!(app.screen().shows("打开文本"));
    app.press("id:edit-find-toggle").unwrap();
    app.wait_for("id:edit-find-query").unwrap();
    app.type_text("id:edit-find-query", "alpha").unwrap();
    app.type_text("id:edit-replace-query", "gamma").unwrap();
    app.press("id:edit-replace-all").unwrap();
    app.wait_for("已替换 2 处").unwrap();
    app.settle();
    assert_eq!(
        app.screen().input_text("id:edit-content").unwrap(),
        Some("gamma beta gamma")
    );
    app.press_key("escape").unwrap();
    app.wait_for_gone("id:edit-find-query", std::time::Duration::from_secs(3))
        .unwrap();
    assert!(app.screen().shows("保存"));
    app.press("id:edit-type-markdown").unwrap();
    app.type_text(
        "id:edit-content",
        "
# Heading
- bullet",
    )
    .unwrap();
    app.wait_for("Heading").unwrap();
    app.wait_for("bullet").unwrap();
    app.press("id:edit-type-plain_text").unwrap();
    app.wait_for_gone("Heading", std::time::Duration::from_secs(3))
        .unwrap();
}

#[test]
fn edit_panel_html_roundtrip_keeps_text_edits() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("＋ 新建条目").unwrap();
    app.wait_for("新建条目").unwrap();
    app.press("id:edit-type-html").unwrap();
    app.type_text("id:edit-content", "<p>hello</p><p>world</p>")
        .unwrap();
    app.press("id:edit-type-plain_text").unwrap();
    app.settle();
    assert_eq!(
        app.screen().input_text("id:edit-content").unwrap(),
        Some(
            "hello
world"
        )
    );
    app.type_text("id:edit-content", " again").unwrap();
    app.press("id:edit-type-html").unwrap();
    app.settle();
    assert_eq!(
        app.screen().input_text("id:edit-content").unwrap(),
        Some("<p>hello</p><p>world again</p>")
    );
    app.wait_for("world again").unwrap();
}

#[test]
fn settings_general_shows_window_and_startup_controls() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    for text in [
        "开机自启",
        "主题色",
        "跟随系统",
        "弹出位置",
        "居中",
        "跟随鼠标",
        "记住位置",
        "自动隐藏",
        "隐藏任务栏图标",
        "屏蔽系统窗口行为",
    ] {
        assert!(app.screen().shows(text), "missing settings text: {text}");
    }
    if cfg!(target_os = "windows") {
        assert!(app.screen().shows("管理员模式"));
    }
    app.press("快捷键").unwrap();
    app.wait_for("全局快捷键").unwrap();
    assert!(app.screen().shows("快速粘贴窗口"));
    assert!(app.screen().shows("同步筛选状态"));
}

#[test]
fn settings_dialogs_open_and_close() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    app.press("id:font-picker-open").unwrap();
    app.wait_for("id:font-picker").unwrap();
    assert!(app.screen().shows("系统默认"));
    app.type_text("id:font-picker-search", "Segoe").unwrap();
    app.wait_for("Segoe UI").unwrap();
    app.press("Segoe UI").unwrap();
    app.wait_for_gone("id:font-picker", std::time::Duration::from_secs(3))
        .unwrap();
    assert!(app.screen().shows("Segoe UI"));
    app.press("id:font-picker-open").unwrap();
    app.wait_for("id:font-picker").unwrap();
    app.press("id:font-option-system").unwrap();
    app.wait_for_gone("id:font-picker", std::time::Duration::from_secs(3))
        .unwrap();

    app.press("剪贴板").unwrap();
    app.wait_for("隐私保护类型").unwrap();
    app.press("id:privacy-types-open").unwrap();
    app.wait_for("id:privacy-dialog").unwrap();
    app.press("id:privacy-type-email").unwrap();
    app.press("id:privacy-close").unwrap();
    app.wait_for_gone("id:privacy-dialog", std::time::Duration::from_secs(3))
        .unwrap();
    app.press("id:clipboard-blacklist-open").unwrap();
    app.wait_for("id:blacklist-dialog").unwrap();
    app.press("id:blacklist-close").unwrap();
    app.wait_for_gone("id:blacklist-dialog", std::time::Duration::from_secs(3))
        .unwrap();

    app.press("快捷键").unwrap();
    app.wait_for("快捷键黑名单").unwrap();
    app.press("id:hotkey-blacklist-open").unwrap();
    app.wait_for("id:blacklist-dialog").unwrap();
    app.press_key("escape").unwrap();
    app.wait_for_gone("id:blacklist-dialog", std::time::Duration::from_secs(3))
        .unwrap();
    app.press_key("escape").unwrap();
    app.wait_for("＋ 新建条目").unwrap();
}

#[test]
fn settings_hotkey_recording_controls_render() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    app.press("快捷键").unwrap();
    app.wait_for("全局快捷键").unwrap();
    let texts = app.screen().texts();
    assert!(texts.iter().any(|text| text.contains("最近十项快捷键")));
    assert_eq!(
        texts.iter().filter(|text| **text == "点击开始录制").count(),
        3
    );
    assert_eq!(texts.iter().filter(|text| **text == "点击录制").count(), 10);
    app.press("id:hotkey-record-main").unwrap();
    app.wait_for("无法访问全局热键监听").unwrap();
    app.press("id:latest-hotkey-record-0").unwrap();
    app.wait_for("无法访问全局热键监听").unwrap();
}

#[test]
fn sync_backend_crud_test_and_actions() {
    let (mut app, dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    app.press("同步").unwrap();
    app.wait_for("同步设置").unwrap();
    app.press("id:backend-add").unwrap();
    app.wait_for("id:backend-editor").unwrap();
    app.press("id:backend-type-local").unwrap();
    app.wait_for("id:backend-name-input").unwrap();
    app.type_text("id:backend-name-input", "local sync")
        .unwrap();
    let folder = dir.path().join("nsh-sync-folder");
    app.type_text("id:backend-folder-input", &folder.to_string_lossy())
        .unwrap();
    app.press("id:backend-test").unwrap();
    app.wait_for("连接成功").unwrap();
    app.press("id:backend-save").unwrap();
    app.wait_for_gone("id:backend-editor", std::time::Duration::from_secs(3))
        .unwrap();
    app.wait_for("local sync").unwrap();
    app.press("id:backend-edit-0").unwrap();
    app.wait_for("id:backend-editor").unwrap();
    app.type_text("id:backend-name-input", " edited").unwrap();
    app.press("id:backend-save").unwrap();
    app.wait_for("local sync edited").unwrap();
    app.press("id:backend-toggle-0").unwrap();
    app.press("id:backend-sync-0").unwrap();
    app.press("id:backend-add").unwrap();
    app.wait_for("id:backend-editor").unwrap();
    app.press("id:backend-type-webdav").unwrap();
    app.wait_for("id:backend-url-input").unwrap();
    app.type_text("id:backend-name-input", "dav").unwrap();
    app.press("id:backend-save").unwrap();
    app.wait_for("请输入服务器地址").unwrap();
    app.press("id:backend-cancel").unwrap();
    app.wait_for_gone("id:backend-editor", std::time::Duration::from_secs(3))
        .unwrap();
    app.press("id:backend-delete-0").unwrap();
    app.wait_for_gone("local sync edited", std::time::Duration::from_secs(3))
        .unwrap();
}

#[test]
fn data_tab_backup_dialog_and_cleanup_now() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    app.press("数据").unwrap();
    app.wait_for("存储位置").unwrap();
    for text in ["本地备份与恢复", "立即清理", "更改"] {
        assert!(app.screen().shows(text), "missing data text: {text}");
    }
    app.press("id:backup-open").unwrap();
    app.wait_for("id:data-dialog").unwrap();
    assert!(app.screen().shows("选择备份内容"));
    app.press("id:backup-data").unwrap();
    app.press("id:data-dialog-cancel").unwrap();
    app.wait_for_gone("id:data-dialog", std::time::Duration::from_secs(3))
        .unwrap();
    app.press("id:cleanup-now").unwrap();
    app.settle();
    assert!(
        app.screen().shows("没有需要清理的数据") || app.screen().shows("清理完成"),
        "cleanup should report empty or completed"
    );
    app.press("id:cleanup-now").unwrap();
    app.wait_for("没有需要清理的数据").unwrap();
}

#[test]
fn version_tab_shows_update_card_and_changelog() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    app.press("版本").unwrap();
    app.wait_for("检查更新").unwrap();
    for text in [
        "✓ 已是最新版本",
        "自动检查更新",
        "当前版本更新内容",
        "更新日志",
    ] {
        assert!(app.screen().shows(text), "missing version text: {text}");
    }
}

#[test]
fn preview_markdown_switches_between_rendered_and_source() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("＋ 新建条目").unwrap();
    app.wait_for("新建条目").unwrap();
    app.press("id:edit-type-markdown").unwrap();
    app.type_text(
        "id:edit-content",
        "# Title
- bullet",
    )
    .unwrap();
    app.press("保存").unwrap();
    app.wait_for("MD").unwrap();
    app.press("id:card-1").unwrap();
    app.press("⤢").unwrap();
    app.wait_for("id:preview-overlay").unwrap();
    app.wait_for("Title").unwrap();
    assert!(app.screen().shows("渲染"));
    assert!(app.screen().shows("原文"));
    app.press("id:preview-md-source").unwrap();
    app.settle();
    assert!(
        app.screen()
            .texts()
            .iter()
            .any(|text| text.contains("# Title") && text.contains("- bullet"))
    );
    app.press("id:preview-md-rendered").unwrap();
    app.wait_for("Title").unwrap();
}

#[test]
fn clear_data_dialog_opens_and_cancel_keeps_items() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    create_item(&mut app, "clear me please");
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    app.press("数据").unwrap();
    app.wait_for("危险操作").unwrap();
    app.press("text:清空数据 >> nth=1").unwrap();
    app.wait_for("清空剪贴板数据？（第 1 步 / 共 2 步）")
        .unwrap();
    assert!(app.screen().shows("包含收藏项"));
    assert!(app.screen().shows("包含标签项"));
    app.press("取消").unwrap();
    app.wait_for("危险操作").unwrap();
    app.press("←").unwrap();
    app.wait_for("clear me please").unwrap();
    assert!(app.screen().shows("clear me please"));
}

#[test]
fn preview_overlay_opens_and_closes() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    create_item(&mut app, "previewable text");
    app.press("previewable text").unwrap();
    app.press("⤢").unwrap();
    app.wait_for("预览").unwrap();
    assert!(app.screen().shows("previewable text"));
    app.press("id:关闭").unwrap();
    app.wait_for_gone("id:关闭", std::time::Duration::from_secs(3))
        .unwrap();
    assert!(!app.screen().shows("id:关闭"));
}

#[test]
fn inline_note_edit_saves_from_the_card() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    create_item(&mut app, "item with note");
    app.press("item with note").unwrap();
    app.press_key("f2").unwrap();
    app.wait_for("备注").unwrap();
    app.type_text("text:备注", "important").unwrap();
    app.press_key("enter").unwrap();
    app.wait_for("✎ important").unwrap();
    assert!(app.screen().shows("✎ important"));
}

#[test]
fn tag_filter_panel_creates_toggles_and_edits_tags() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    create_item(&mut app, "tag filter item");
    app.press("id:tag-filter-toggle").unwrap();
    app.wait_for("标签筛选").unwrap();
    app.type_text("text:搜索或创建标签", "work").unwrap();
    app.press_key("enter").unwrap();
    app.wait_for("#work").unwrap();
    app.press("id:tag-filter-cell-1").unwrap();
    app.wait_for_gone("tag filter item", std::time::Duration::from_secs(3))
        .unwrap();
    app.press("id:tag-filter-cell-1").unwrap();
    app.wait_for("tag filter item").unwrap();
    app.press("id:tag-filter-edit-1").unwrap();
    app.wait_for("编辑标签").unwrap();
    app.type_text("id:tag-edit-name", " home").unwrap();
    app.press("id:tag-edit-save").unwrap();
    app.wait_for("#work home").unwrap();
    app.press("id:tag-filter-delete-1").unwrap();
    app.wait_for("确认删除标签").unwrap();
    app.press("取消").unwrap();
    app.wait_for_gone("确认删除标签", std::time::Duration::from_secs(3))
        .unwrap();
    app.press_key("escape").unwrap();
    app.wait_for_gone("标签筛选", std::time::Duration::from_secs(3))
        .unwrap();
}

#[test]
fn tag_panel_drag_reorders_tags() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("id:tag-filter-toggle").unwrap();
    app.wait_for("标签筛选").unwrap();
    for name in ["alpha", "beta"] {
        app.type_text("text:搜索或创建标签", name).unwrap();
        app.press_key("enter").unwrap();
    }
    app.wait_for("#alpha").unwrap();
    app.wait_for("#beta").unwrap();
    app.settle();
    let texts = app.screen().texts();
    let alpha = texts.iter().position(|text| *text == "#alpha").unwrap();
    let beta = texts.iter().position(|text| *text == "#beta").unwrap();
    assert!(beta < alpha);
    let source_rect = app
        .screen()
        .layout("id:tag-filter-cell-1")
        .unwrap()
        .unwrap();
    let target_rect = app
        .screen()
        .layout("id:tag-filter-cell-2")
        .unwrap()
        .unwrap();
    let dx = target_rect.bounds.origin.x.0 + 6.0
        - (source_rect.bounds.origin.x.0 + source_rect.bounds.size.width.0 / 2.0);
    let dy = target_rect.bounds.origin.y.0 + 4.0
        - (source_rect.bounds.origin.y.0 + source_rect.bounds.size.height.0 / 2.0);
    app.drag(
        "id:tag-filter-cell-1",
        point(px(dx), px(dy)),
        DragOptions::default().hold(std::time::Duration::from_millis(600)),
    )
    .unwrap();
    let texts = app.screen().texts();
    let alpha = texts.iter().position(|text| *text == "#alpha").unwrap();
    let beta = texts.iter().position(|text| *text == "#beta").unwrap();
    assert!(alpha < beta, "alpha should move before beta: {texts:?}");
}

#[test]
fn type_config_panel_toggles_and_reorders_types() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("id:type-config-toggle").unwrap();
    app.wait_for("筛选类型").unwrap();
    app.press("id:type-config-image").unwrap();
    app.wait_for("○").unwrap();
    app.press("id:type-config-image").unwrap();
    app.wait_for_gone("○", std::time::Duration::from_secs(3))
        .unwrap();
    let texts = app.screen().texts();
    let plain = texts.iter().position(|text| *text == "文本").unwrap();
    let rich = texts.iter().position(|text| *text == "富文本").unwrap();
    assert!(plain < rich);
    let source_rect = app
        .screen()
        .layout("id:type-config-rich_text")
        .unwrap()
        .unwrap();
    let target_rect = app
        .screen()
        .layout("id:type-config-plain_text")
        .unwrap()
        .unwrap();
    let dx = target_rect.bounds.origin.x.0 + 6.0
        - (source_rect.bounds.origin.x.0 + source_rect.bounds.size.width.0 / 2.0);
    let dy = target_rect.bounds.origin.y.0 + 4.0
        - (source_rect.bounds.origin.y.0 + source_rect.bounds.size.height.0 / 2.0);
    app.drag(
        "id:type-config-rich_text",
        point(px(dx), px(dy)),
        DragOptions::default().hold(std::time::Duration::from_millis(600)),
    )
    .unwrap();
    let texts = app.screen().texts();
    let plain = texts.iter().position(|text| *text == "文本").unwrap();
    let rich = texts.iter().position(|text| *text == "富文本").unwrap();
    assert!(
        rich < plain,
        "rich_text should move before plain_text: {texts:?}"
    );
    app.press_key("escape").unwrap();
    app.wait_for_gone("id:type-config-panel", std::time::Duration::from_secs(3))
        .unwrap();
}

#[test]
fn tag_picker_creates_and_assigns_a_tag() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    create_item(&mut app, "taggable item");
    app.press("taggable item").unwrap();
    app.press_key("mod+t").unwrap();
    app.wait_for("暂无标签，请在标签筛选面板中创建").unwrap();
    app.type_text("text:搜索或创建标签", "work").unwrap();
    app.press_key("enter").unwrap();
    app.wait_for("#work").unwrap();
    assert!(app.screen().shows("#work"));
    app.press_key("escape").unwrap();
    app.wait_for_gone("搜索或创建标签", std::time::Duration::from_secs(3))
        .unwrap();
}

#[test]
fn emoji_panel_categories_tabs_and_search() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press_key("alt+e").unwrap();
    app.wait_for("id:emoji-cat-0").unwrap();
    assert!(app.screen().shows("笑脸与情感"));
    app.press("id:emoji-cat-0").unwrap();
    app.wait_for("还没有最近使用").unwrap();
    app.press("id:emoji-kind-1").unwrap();
    app.wait_for("id:emoji-cat-1").unwrap();
    assert!(app.screen().shows("可爱"));
    app.press_key("down").unwrap();
    app.press_key("right").unwrap();
    app.type_text("text:搜索颜文字…", "笑").unwrap();
    app.settle();
    let texts = app.screen().texts();
    assert!(
        texts.iter().any(|text| text.starts_with("搜索结果")),
        "missing search results title: {texts:?}"
    );
    app.press_key("down").unwrap();
    app.press_key("up").unwrap();
    app.press_key("escape").unwrap();
    app.wait_for("＋ 新建条目").unwrap();
}

#[test]
fn sync_tab_transfer_station_toggle_and_transfer_view() {
    let (mut app, dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    app.press("同步").unwrap();
    app.wait_for("同步设置").unwrap();
    assert!(app.screen().shows("中转站"));
    app.press("id:transfer-station-toggle").unwrap();
    app.wait_for("请先配置并启用后端").unwrap();
    app.press("id:backend-add").unwrap();
    app.wait_for("id:backend-editor").unwrap();
    app.press("id:backend-type-local").unwrap();
    app.wait_for("id:backend-name-input").unwrap();
    app.type_text("id:backend-name-input", "transfer backend")
        .unwrap();
    let folder = dir.path().join("nsh-transfer-folder");
    app.type_text("id:backend-folder-input", &folder.to_string_lossy())
        .unwrap();
    app.press("id:backend-save").unwrap();
    app.wait_for_gone("id:backend-editor", std::time::Duration::from_secs(3))
        .unwrap();
    app.wait_for("transfer backend").unwrap();
    assert!(app.screen().shows("请先开启文件中转站"));
    app.press("id:transfer-station-toggle").unwrap();
    app.wait_for("自动过期").unwrap();
    app.wait_for("当前中转后端").unwrap();
    assert!(app.screen().shows("永久"));
    assert!(app.screen().shows("30天"));
    app.press("id:transfer-retention-7").unwrap();
    app.settle();
    app.press_key("escape").unwrap();
    app.wait_for("＋ 新建条目").unwrap();
    app.wait_for("id:Transfer").unwrap();
    app.press("id:Transfer").unwrap();
    app.wait_for("文件中转站").unwrap();
    assert!(
        app.screen().shows("在设备之间临时传输文件")
            || app.screen().shows("Move files between devices")
    );
    app.press("←").unwrap();
    app.wait_for("＋ 新建条目").unwrap();
}

#[test]
fn sync_tab_config_sync_controls_and_upload_dialog() {
    let (mut app, dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    app.press("同步").unwrap();
    app.wait_for("同步设置").unwrap();
    app.wait_for("配置同步").unwrap();
    assert!(app.screen().shows("请先添加同步后端"));
    app.press("id:backend-add").unwrap();
    app.wait_for("id:backend-editor").unwrap();
    app.press("id:backend-type-local").unwrap();
    app.wait_for("id:backend-name-input").unwrap();
    app.type_text("id:backend-name-input", "config backend")
        .unwrap();
    let folder = dir.path().join("nsh-config-folder");
    app.type_text("id:backend-folder-input", &folder.to_string_lossy())
        .unwrap();
    app.press("id:backend-save").unwrap();
    app.wait_for_gone("id:backend-editor", std::time::Duration::from_secs(3))
        .unwrap();
    app.wait_for("id:config-sync-backend-0").unwrap();
    app.press("id:config-sync-upload").unwrap();
    app.wait_for("id:config-sync-upload-dialog").unwrap();
    assert!(app.screen().shows("确认上传配置"));
    assert!(
        app.screen()
            .shows("将覆盖 config backend 上现有的云端配置。")
    );
    app.press("id:config-sync-upload-cancel").unwrap();
    app.wait_for_gone(
        "id:config-sync-upload-dialog",
        std::time::Duration::from_secs(3),
    )
    .unwrap();
    app.press("id:config-sync-upload").unwrap();
    app.wait_for("id:config-sync-upload-dialog").unwrap();
    app.press_key("escape").unwrap();
    app.wait_for_gone(
        "id:config-sync-upload-dialog",
        std::time::Duration::from_secs(3),
    )
    .unwrap();
    assert!(app.screen().shows("同步设置"));
    app.press("id:config-sync-upload").unwrap();
    app.wait_for("id:config-sync-upload-dialog").unwrap();
    app.press("id:config-sync-upload-confirm").unwrap();
    app.wait_for_gone(
        "id:config-sync-upload-dialog",
        std::time::Duration::from_secs(3),
    )
    .unwrap();
}

#[test]
fn preview_overlay_expands_into_a_standalone_window() {
    let (mut app, _dir, _guard) = start_desktop();
    app.wait_for("Clippi").unwrap();
    create_item(&mut app, "standalone preview text");
    app.press("standalone preview text").unwrap();
    app.press_key("mod+p").unwrap();
    app.wait_for("id:preview-overlay").unwrap();
    app.press("id:preview-expand").unwrap();
    app.settle();
    assert!(
        app.window_ids().unwrap().iter().any(|id| id == "preview"),
        "preview window should open: {:?}",
        app.window_ids().unwrap()
    );
    app.wait_for("id:preview-window").unwrap();
    assert!(app.screen().shows("standalone preview text"));
    app.press("id:preview-window-close").unwrap();
    app.settle();
    assert!(
        !app.window_ids().unwrap().iter().any(|id| id == "preview"),
        "preview window should close"
    );
}

#[test]
fn quick_window_opens_from_settings_and_hides_again() {
    let (mut app, _dir, _guard) = start_desktop();
    app.wait_for("Clippi").unwrap();
    create_item(&mut app, "quick window item");
    app.press("⚙").unwrap();
    app.wait_for("外观").unwrap();
    app.press("快捷键").unwrap();
    app.wait_for("id:quick-window-open").unwrap();
    app.press("id:quick-window-open").unwrap();
    app.settle();
    assert!(
        app.window_ids().unwrap().iter().any(|id| id == "quick"),
        "quick window should open: {:?}",
        app.window_ids().unwrap()
    );
    app.wait_for("id:quick-window").unwrap();
    assert!(app.screen().shows("quick window item"));
    assert!(app.screen().shows("Enter 粘贴"));
    app.press("id:quick-type-0").unwrap();
    app.press("id:quick-window-open").unwrap();
    app.wait_for_gone("id:quick-window", std::time::Duration::from_secs(3))
        .unwrap();
    assert!(app.screen().shows("同步筛选状态"));
}

#[test]
fn search_debounces_before_filtering() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    create_item(&mut app, "alpha debounce");
    create_item(&mut app, "beta debounce");
    app.type_text("text:搜索剪贴板...", "alpha").unwrap();
    assert!(app.screen().shows("beta debounce"));
    app.run_for(std::time::Duration::from_millis(60)).unwrap();
    assert!(app.screen().shows("beta debounce"));
    app.run_for(std::time::Duration::from_millis(120)).unwrap();
    app.wait_for_gone("beta debounce", std::time::Duration::from_secs(3))
        .unwrap();
    assert!(app.screen().shows("alpha debounce"));
}

#[test]
fn tag_sidebar_lists_pinned_tags_and_toggles_pin() {
    let (mut app, _dir, _guard) = start();
    app.wait_for("Clippi").unwrap();
    create_item(&mut app, "sidebar item");
    app.press("id:tag-filter-toggle").unwrap();
    app.wait_for("标签筛选").unwrap();
    app.type_text("text:搜索或创建标签", "sidebar").unwrap();
    app.press_key("enter").unwrap();
    app.wait_for("#sidebar").unwrap();
    app.press("id:tag-filter-pin-1").unwrap();
    app.settle();
    app.press_key("escape").unwrap();
    app.wait_for_gone("标签筛选", std::time::Duration::from_secs(3))
        .unwrap();
    app.wait_for("id:tag-sidebar").unwrap();
    assert!(app.screen().shows("sidebar"));
    app.press("id:sidebar-tag-1").unwrap();
    app.settle();
    app.press("id:tag-filter-toggle").unwrap();
    app.wait_for("标签筛选").unwrap();
    app.press("id:tag-filter-pin-1").unwrap();
    app.settle();
    app.press_key("escape").unwrap();
    app.wait_for("id:tag-sidebar").unwrap();
    app.press("id:sidebar-tag-1").unwrap();
    app.wait_for_gone("id:tag-sidebar", std::time::Duration::from_secs(3))
        .unwrap();
}
