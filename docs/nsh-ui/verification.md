# NSH 壳验证记录（2026-12-24）

## 工具链与门禁

| 项 | 结果 |
|---|---|
| NSH CLI | `nsh 0.11.0 (b57d470 nightly 2026-12-23)`（官方 nightly 最新；已从旧 `a6ab419` 升级） |
| Cargo 依赖 | `nsh-core` / `nsh-base` / `nsh-platform-windows` / `nsh-testing` 锁 `=0.11.0`（crates.io 最新） |
| `apps/desktop-nsh`: `cargo fmt --all -- --check` | 通过 |
| `apps/desktop-nsh`: `cargo clippy --all-targets -- -D warnings` | 通过（0 告警） |
| `apps/desktop-nsh`: `cargo test` | 通过：29 条 Headless 流程 + 24 条单测（见下） |
| 根 workspace `cargo test i18n`（新增 key 后） | 通过（3/3） |
| `nsh package --target windows` | 通过，产出 `Clippi NSH/`、`Clippi NSH.zip`、`Clippi NSH-setup.exe` |

无头流程（真实 NSH 引擎 + 临时数据目录 + `CLIPPI_NSH_HEADLESS=1`，合成文本）：

1. `main_window_renders_shell_and_empty_state` — 首屏标题、新建按钮与空态。
2. `creates_an_item_from_the_new_entry_panel` — 新建面板输入 → 保存 → 列表出现。
3. `search_filters_items_and_keeps_typing_working` — 连续输入搜索不被刷新打断，列表过滤正确。
4. `edits_an_existing_item_and_saves_it` — 选中卡片 → 编辑 → 追加文本 → 保存。
5. `settings_route_opens_and_returns` — 设置页进入与返回。
6. `language_switch_refreshes_the_whole_ui_immediately` — 切 English 后设置与主界面即时刷新。
7. `clear_data_dialog_opens_and_cancel_keeps_items` — 清空数据弹窗第 1 步出现、显示包含选项、取消后数据保留。
8. `preview_overlay_opens_and_closes` — 选中卡片打开预览浮层并关闭。
9. `inline_note_edit_saves_from_the_card` — F2 打开内联备注、输入并回车保存。
10. `tag_picker_creates_and_assigns_a_tag` — Ctrl+T 打开标签选择器，新建并分配标签。
11. `tag_filter_panel_creates_toggles_and_edits_tags` — 标签筛选面板创建、筛选、编辑名称、删除确认与取消、Esc 关闭。
12. `tag_panel_drag_reorders_tags` — 标签面板拖拽调整顺序并持久化到 `tag_order`。
13. `type_config_panel_toggles_and_reorders_types` — 类型配置面板显隐切换与拖拽排序。
14. `edit_panel_replaces_all_and_previews_markdown` — 编辑页查找替换全部替换、提示计数、Esc 先关查找栏、Markdown 分屏预览。
15. `edit_panel_html_roundtrip_keeps_text_edits` — HTML→纯文本提取、文本修改后切回 HTML 回填原文标签。
16. `settings_general_shows_window_and_startup_controls` — 设置页通用/快捷键标签展示开机自启、主题色、窗口位置、任务栏与快捷窗口同步筛选控件。
17. `settings_dialogs_open_and_close` — 字体选择（搜索 Segoe UI、应用、恢复系统默认）、隐私类型、剪贴板/快捷键黑名单浮层开关与 Esc 关闭。
18. `settings_hotkey_recording_controls_render` — 快捷键页三处录制控件与最近十项列表渲染，无头环境点击录制给出监听不可用提示。
19. `sync_backend_crud_test_and_actions` — 同步后端新增（本地文件夹测试/保存）、编辑改名、启停、立即同步、WebDAV URL 校验与取消、删除。
20. `data_tab_backup_dialog_and_cleanup_now` — 数据页展示备份/恢复/立即清理/更改，备份内容对话框开关与取消，立即清理空库提示。
21. `version_tab_shows_update_card_and_changelog` — 版本页展示检查更新、已是最新状态、自动检查、当前更新说明与更新日志。
22. `preview_markdown_switches_between_rendered_and_source` — Markdown 预览渲染/原文双标签切换。
23. `emoji_panel_categories_tabs_and_search` — Emoji 分类条（最近使用空态、分类切换）、颜文字标签切换、输入框内方向键与搜索跨分类结果。
24. `sync_tab_transfer_station_toggle_and_transfer_view` — 同步页无启用后端时开启中转站提示、添加本地后端后开启中转站、自动过期选项、当前中转后端标记、返回主界面打开传输站视图并返回。
25. `sync_tab_config_sync_controls_and_upload_dialog` — 同步页配置同步无后端提示、后端选择标签、上传确认弹窗（取消/关闭/Esc/确认关闭）。
26. `preview_overlay_expands_into_a_standalone_window` — 桌面无头环境（`start_desktop`，Windows 桌面 idiom）下预览浮层「放大查看」打开独立 `preview` 窗口、展示条目内容、点击窗口关闭钮收起。
27. `quick_window_opens_from_settings_and_hides_again` — 桌面无头环境下设置页「打开快速窗口」打开独立 `quick` 窗口、展示条目与底部提示、点击类型筛选、再次点击隐藏（键盘钩子/粘贴路径不在无头环境触发，需真实桌面复核）。
28. `search_debounces_before_filtering` — 主搜索输入后 60ms 内列表仍保留未命中条目，时钟推进到 150ms 后过滤生效（验证 150ms 尾部防抖）。
29. `tag_sidebar_lists_pinned_tags_and_toggles_pin` — 标签面板新建标签并固定后左侧出现标签侧栏，点击侧栏标签切换筛选，取消固定并取消筛选后侧栏收起。

单测（24 条）：条目动作上下文分类（富文本/链接/颜色/文件中转）、热键粘贴格式随类型推导、热键格式解析兼容 JSON 与裸名；Emoji 分类键覆盖三种标签、最近使用与 Unicode 分组拆分、搜索跨分类与符号「常用」排序、上下导航按最近使用行落位；传输站多选哈希切换；配置同步错误映射到已登记 i18n 文案；快速窗口高级模式随条目类型与默认模式、选中/翻页窗口钳制；拖出 10px 手势阈值；悬停预览面板停靠与连接线锚点（常规/顶部/窄窗口）；HTML 往返缓存与文本段回填、无缓存切入 HTML 保留缓冲、Markdown 预览行解析、HTML 可见文本预览；窗口定位（居中/跟随鼠标/记住位置/副屏负坐标/边缘钳制/快速窗口光标定位翻转与钳制）。

根 workspace 另增：`platform::system_font` 系统字体枚举单测（Segoe UI 存在、无竖排 `@` 字体），`cargo test i18n` 通过（新增 `FontPickerSearch`、`HotkeyListenerUnavailable`、`ConfirmMoveDb*`、`PreviewRendered`）；`cargo test --lib backup` 8 条通过（备份/恢复归档校验、选择性恢复、平台校验）；`cargo test --lib services::update::` 29 条通过（渠道选择/OSS 清单/资产校验/定时检查）；`core::emoji::tests` 6 条通过（含共享 `vertical_selection` 上下导航 2 条，gpui 与 NSH 共用同一实现）；`cargo test --lib services::config_sync::` 6 条通过（上传/下载/缺失/超限/无效快照/错误透传）；`cargo test --lib cache_cleanup` 26 条通过（含共享清理到期判定 3 条：周清理/保留期/传输站过期，gpui 与 NSH 共用）。

核心 i18n 新增 `ConfirmDeleteTagStep2Title`（删除标签第二步标题）、`TransferUploading`、`TransferSelectAll`、`TransferSelectNone`、`QuickOpenNow`，`cargo test i18n` 通过。

## 真实窗口冒烟

- dev 构建（`/c/wt/debug/clippi-nsh.exe`）：无 panic 启动；自绘标题栏与自绘窗口按钮正常；用合成文本验证
  200ms 轮询可采集剪贴板并按时间倒序入列；卡片悬停/选中工具栏、本地时区时间正常（截图仅存 `.out/`，不入库）。
- 打包产物（`nsh package --target windows`，`Clippi NSH.exe`）：启动成功，窗口标题 `Clippi`、响应正常；
  隔离数据目录（`CLIPPI_NSH_DATA_DIR`）下成功建库并渲染主窗口。
- 二次启动打包产物：4 秒内退出，原实例保持 1 个（端口 19877 通知显示主窗口，单实例生效）。
- 2026-12-25 重新打包（`nsh package --target windows`，EXIT:0：crate 20.5s / runner 11m30s / setup 13.9s）：用隔离数据目录直接启动新 `Clippi NSH.exe`，窗口标题 `Clippi` 且响应正常，生成 `clippi.db`/`clippi.toml`/`images/`；再次启动 3 秒后进程数仍为 1（单实例生效），随后清理进程。
- 会话处于锁屏时托盘创建可能 `Access denied`：`TrayManager::new` 由 `catch_unwind` 捕获并降级为无托盘；
  此时关闭按钮直接退出应用（`runtime::tray_available()`），避免隐藏后无法唤回。
- 2026-12-25 正常会话复测（debug 构建 `build=00fab78`，隔离数据目录）：窗口标题 `Clippi` 响应正常，`clippi.log` 无 `tray manager unavailable` / `hotkey listener unavailable` 告警，托盘与全局热键监听创建成功；托盘菜单逐项点击交互尚未自动化。
- 启动日志：`cargo run` 由 `boot::init_logging` 写入 `clippi.log`；打包 runner 已由 NSH 设置全局 logger，
  本壳的 `log` 调用交给宿主 logger（`clippi.log` 文件为空不代表未启动，数据库/窗口/单实例均已验证）。

## 性能抽样（空库，锁屏会话，非正式基准）

| 场景 | 进程可见耗时 | 工作集 | 5 秒空闲 CPU |
|---|---|---|---|
| dev 构建 `cargo build`（debug + opt-level 2） | 3184 ms | 73.9 → 82.7 MB | 1.56% |
| 打包产物 `nsh package --target windows` | 430 ms | 67.6 MB | 0.94% |

说明：以上为受限会话下空库实测（历史数据，2026-12-24）。优化已落：路由/输入细粒度信号、卡片悬停局部信号、
Toast 3 秒自动清除、空闲时不因轮询强制重绘。

## 阶段二/三夹具读数（2026-12-25）

运行方式：`cd apps/desktop-nsh && cargo test --test perf -- --ignored --nocapture --test-threads=1`。
环境：Windows 桌面无头（`Headless` + 模拟 Windows 桌面 idiom）、debug profile（本 crate `opt-level = 2`、依赖 `opt-level = 3`）、
`ApproxTextEngine` 文本测量、手工时钟；每个夹具先向独立临时数据库写入 N 条合成文本（种子耗时不计入读数）。
滚动读数：12 次 600pt 滚动并 `settle` 的中位/P95 墙钟耗时；搜索提交：输入 `fixture item 0004` 后推进 160ms 逻辑时钟触发 150ms 防抖并完成过滤/重绘的墙钟耗时；快速窗口：设置页打开 → `id:quick-window` 可见的 5 次中位耗时。

| 夹具 | 启动 | 滚动中位 | 滚动 P95 | 搜索提交 | 快速窗口打开 |
|---|---|---|---|---|---|
| 1k（独立重跑） | 91.8 ms | 3.78 ms | 14.2 ms | 21.5 ms | 5.27 ms |
| 10k | 87.1 ms | 4.38 ms | 23.9 ms | 35.3 ms | 6.39 ms |
| 50k | 2.02 s | 92.8 ms | 889.5 ms | 94.8 ms | 69.2 ms |

- 1k 在整批连跑中曾出现 25.3 ms / P95 405.6 ms 的噪声读数，独立重跑为表中 3.78 ms / 14.2 ms；以独立重跑为准。
- 50k 档启动、搜索、快速窗口与滚动明显抬升，P95 尖峰来自接近底部触发的增量分页重载（500→1000→… 页宽翻倍），属于当前已知的性能余量项，后续阶段三优化可优先处理。
- DPI 矩阵（`dpi_matrix_startup`，空库）：pixel_ratio 1.0 / 1.25 / 1.5 / 2.0 启动分别为 205.6 / 172.2 / 199.0 / 128.8 ms，均正常渲染主界面。该矩阵为无头渲染缩放验证，真实系统 DPI 切换仍需实机复核。
- 隐藏资源释放（`memory_release_after_hide`，10k 夹具）：隐藏前工作集 35,602,432 B（约 34.0 MiB）→ Esc 隐藏后 6,963,200 B（约 6.6 MiB），回落 28,639,232 B（约 27.3 MiB），隐藏后列表条目不再出现在屏幕。release 构建的绝对值需实机/打包产物复核。

## 未完成项与外部复核

- 全部功能映射项（A–F）已无 ⬜/🟡，逐项见 [`feature-parity.md`](feature-parity.md)。
- 真实桌面复核项（受限/无头会话无法覆盖）：托盘在正常解锁桌面的创建与交互；快速粘贴窗口的低层键盘钩子与粘贴路径；悬停预览的真实鼠标悬停；卡片拖出到资源管理器/浏览器；Aero Snap/双击最大化拦截；系统文件/目录对话框与致命错误框；Win+V 注册需注销重启；开机自启实际效果；真实网络更新下载/安装。
- macOS 平台实测未进行（当前仅 Windows 验证环境）；相关 `*_macos.rs` / OCR helper 沿用核心既有实现，未在本机编译运行。
- 远端 CI：`gh` 未登录，使用公开 REST API 查询。代码提交 `00fab78` 的运行 [51685345221](https://github.com/mecoren/clippi/actions/runs/51685345221) 三个 job（`check` / `gpui` / `nsh`）全部 success；此前 `d88a349` 的 `nsh` job 失败定位为 CI runner 为 en-US 系统语言导致中文断言失败，已通过测试启动时写入 `language = "zh_CN"` 配置修复；`d88a349` 的 `gpui` job 失败由未使用的 `chrono::Datelike` 导入引起，已修复。
