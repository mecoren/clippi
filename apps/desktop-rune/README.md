# apps/desktop-rune — Clippi 的 Rune 壳

用 [Rune](https://github.com/anomalyco/rune)（GPU 渲染的 Rust 原生 UI 框架）+ Rune Kit 实现的 Clippi
桌面界面。它是**独立 workspace**（自带 `Cargo.lock` 与 `rust-toolchain.toml`），与 `apps/desktop-gpui`
的 gpui 壳（包名 `clippi`，仍是发布渠道）共用同一份 `crates/clippi-core`：设置、数据库、剪贴板 / 热键 / 托盘
等平台能力、后台服务与 `AppState` 都在共享 crate 里，本壳只做界面与窗口编排。

- 实施计划与设计语言映射：`docs/rune-ui/implementation-plan.md`
- 功能映射表（gpui → rune，逐项核对）：`docs/rune-ui/feature-parity.md`

## 目录

```
apps/desktop-rune/
├── Cargo.toml / Cargo.lock        # 独立 workspace；rune 与 rune-kit 锁同一 rev
├── rust-toolchain.toml            # 1.99.1（Rune dev 同档）
├── build.rs / clippi-rune.manifest# 应用版本、构建身份、Windows 清单（comctl32 v6 + PerMonitorV2）
└── src/
    ├── main.rs                    # 进程准备（便携模式/迁移/日志）+ 窗口装配
    ├── lib.rs                     # 模块导出、窗口常量、desktop_spec()、无头测试
    ├── state.rs                   # 根状态：AppState(clippi-core) + 界面状态 + 主题解析
    ├── theme/                     # 设计令牌：调色板（亮/暗）、字阶、圆角/间距、动效
    └── views/                     # 页面层（当前为设计令牌预览页，阶段 2 起为主界面壳）
```

## 构建与验证

在本目录下执行（工具链由 `rust-toolchain.toml` 自动选择 1.99.1）：

```sh
cargo check
cargo test                      # 无头 Runtime 测试；测试数据目录由 paths::set_data_dir_override 重定向到临时目录
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
cargo run                       # 开窗口（dev 渠道：数据目录 cn.wait.clippi.dev，单实例端口 19877）
```

本机是定制版 cargo（始终使用自己的目标目录），换工具链验证时用工具链自带的 stock cargo：

```sh
RUSTUP_TOOLCHAIN=1.99.1-x86_64-pc-windows-msvc \
  ~/.rustup/toolchains/1.99.1-x86_64-pc-windows-msvc/bin/cargo.exe test
```

### 无头工具（截图 / 元素树 / 输入脚本）

debug 构建自带 Rune 的无头 CLI（release 需 `--features tooling`）：

```sh
cargo run -- --list-scenes
cargo run -- --snap out.png --scene dark
cargo run -- --tree tree.json --scene light
cargo run -- --script script.json --video demo.mp4
```

`.out/` 已被仓库忽略，本地截图放那里，不要提交（AGENTS.md §6.7）。

## Rune 版本锁定与升版

- 当前锁定：`https://github.com/anomalyco/rune` 的 `dev` 分支 rev
  `0b4d08db69b4fe984872eba04c5dc13279b3f828`（2026-12-20 取到的最新提交；上游没有稳定版，crates.io 上的
  `rune` 是同名脚本语言，`rune-kit` 不存在）。
- `rune` 与 `rune-kit` 必须**同一 rev**；升版时把 `Cargo.toml` 里两处 `rev` 一起改，然后 `cargo check`
  （会自动重写 `Cargo.lock`）、跑 `cargo test` 与 `--snap` 快照对照，再更新本节记录的 rev。
- 本机离线开发可建 `.cargo/local.toml`（已 gitignore，不入库）把 git 依赖指到 `refproj/rune` 的本地
  checkout：

  ```toml
  [patch."https://github.com/anomalyco/rune"]
  rune = { path = "C:/Develop/project/00_AI/refproj/rune/crates/rune" }
  rune-kit = { path = "C:/Develop/project/00_AI/refproj/rune/crates/rune-kit" }
  ```

  构建时加 `--config .cargo/local.toml` 即可；不创建它就走上游 git 依赖。

## 设计语言

色彩 / 字体 / 圆角 / 排版按 Apple DESIGN.md（iOS 26 Liquid Glass）的角色落地，密度按本项目 324–1164px
的紧凑面板校准；完整的角色映射表见 `docs/rune-ui/implementation-plan.md` §4。要点：

- 底色 `air`（带 ice / silver / mint 微网格），内容面 `surface`（近透明白卡，rim light），文字只有
  `ink` / `titanium` / `titanium-2` 三阶；正数据 `jade`，破坏性 `ember`，收藏 `fav`、传输固定 `pin` 沿用。
- 主操作与分段选中态用规范要求的**墨色玻璃**；`theme_color`（默认 / 跟随系统）只决定选中高亮、焦点环、
  链接与热键胶囊的强调色（文字 / 图标色与 ≤35% 淡底）。
- 圆角同心：卡片 14、分组 20、内嵌 = 外 − 内边距、胶囊 999。
- 动效两档 167ms / 250ms；系统「减少动态效果」由 Rune 的减少动效门控接管。
- 令牌纪律：页面层不写颜色字面量、圆角只取 `theme::radius` 刻度；`theme` 的单测会扫描 `src/views` 与
  `src/ui` 兜底。

## 启动与渠道

- 渠道由 `clippi_core::core::channel` 判定（`crates/clippi-core/build.rs` 注入 `CLIPPI_CHANNEL`）：dev 用
  `cn.wait.clippi.dev` 数据目录与单实例端口 19877，release 用 `cn.wait.clippi` 与 19876。**不要**用
  `cfg!(debug_assertions)` 判断渠道。
- 应用版本以仓库根 `Cargo.toml` 的 `[package] version` 为唯一真值，本壳 `build.rs` 构建期解析并经
  `env!("CLIPPI_APP_VERSION")` 注入；`Cargo.toml` 里的 `version = "0.0.0"` 不参与任何逻辑。
- 启动日志（`clippi.log`，与 gpui 壳同一个日志文件）第一行：
  `startup: clippi-rune <版本> channel=<dev|release> build=<sha> built=<时间> started=<时间> exe=<路径>`。

## 当前状态（阶段 0–8 已落）

- 主窗口：标题栏（Logo / 名称 / 计数 / 6 按钮）、搜索框 + 新建条目、类型 / 来源筛选条、标签内嵌条、虚拟化卡片列表、
  底栏、Toast、右键菜单 / 批量工具栏 / 标签选择器 / 标签面板 / 类型配置 / 确认弹窗、内联备注（F2）。
- 二级视图：编辑面板（10 类型、工具条、查找替换、分屏预览）、Emoji / 颜文字 / 符号面板、传输站视图、快速模式视图。
- 预览浮层（Ctrl+P / 右键 / 卡片菜单）：文本 / RTF / HTML / 图片缩放 / 文件列表。
- 设置页 6 标签（通用 / 剪贴板 / 快捷键 / 数据 / 同步 / 版本）+ 更新日志子页；清空数据 / 恢复备份两步 5s 确认。
- 运行时（`src/runtime.rs`）：200ms 轮询（剪贴板采集 / 同步 / 传输站 / 更新 / 热键 / 托盘 / 自动隐藏）、全局热键、
  托盘菜单、单实例、更新检查 / 下载 / 安装、语言与系统外观实时刷新。
- 共享逻辑都在 `crates/clippi-core`（与 gpui 壳同一份实现）；未完成的细节与缺口逐项记录在
  `docs/rune-ui/feature-parity.md`（🟡 行）。

