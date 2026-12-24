# apps/desktop-nsh — Clippi 的 Native Shell（NSH）桌面壳

用 [Native Shell](https://github.com/longbridge/nsh)（Rust 原生 UI 框架）实现的 Clippi 桌面界面。
它是独立 workspace，与 `apps/desktop-gpui`、`crates/clippi-core` 的分层一致：业务逻辑全部来自
`crates/clippi-core`，本壳只负责窗口、页面、交互与后台服务接线。

## 版本基线

- NSH CLI：`nsh 0.11.0 (b57d470 nightly 2026-12-23)`（官方 `nightly` 通道最新构建）
- Cargo 依赖：`nsh-core` / `nsh-base` / `nsh-platform-windows` / `nsh-testing` 均锁 `=0.11.0`
  （crates.io 最新发布版本；不是 crates.io 上同名的脚本 shell `nsh 0.4.2`）
- Rust：1.100.0（`rust-toolchain.toml`），满足 NSH 的 `rust-version = "1.97"`

升级时同时更新 `nsh --version` 对应的 CLI、`Cargo.toml` 的版本与 `Cargo.lock`，并回归无头用例。

## 构建与验证

```sh
cd apps/desktop-nsh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo check
cargo test                      # 单元测试 + tests/flows.rs 的真实引擎无头 UI 用例
nsh check .                     # NSH 清单与 crate 校验（需要匹配版本的 nsh CLI）
cargo run                       # 直接启动 Win32 原生窗口（dev 渠道）
```

本机自动选择的是定制版 `cargo`，若它不可用可用工具链自带的 stock cargo：

```sh
RUSTUP_TOOLCHAIN=1.100.0-x86_64-pc-windows-msvc \
  ~/.rustup/toolchains/1.100.0-x86_64-pc-windows-msvc/bin/cargo.exe test
```

## 结构

```text
apps/desktop-nsh/
├── nsh.json                 # 应用清单：名称 / id / 版本 / 窗口默认尺寸 / 能力
├── Cargo.toml / Cargo.lock  # 独立 workspace
├── build.rs                 # 版本读取（唯一真值 apps/desktop-gpui/Cargo.toml）、构建身份
├── src/
│   ├── main.rs              # 进程准备、日志、单实例端口、run_app
│   ├── lib.rs               # App 根：窗口、路由切换（细粒度 route 信号）、快捷键
│   ├── runtime.rs           # 200ms 轮询：剪贴板采集、同步、传输站、热键、托盘、外观
│   ├── store/mod.rs         # AppState 持有者 + UI 状态 + 动作分派
│   ├── theme/mod.rs         # 从 gpui 设计角色移植的调色板 / 圆角 / 间距 / 字阶比例
│   ├── ui/mod.rs            # 无业务控件原语（图标钮、胶囊、按钮、开关芯片、分组卡片）
│   └── views/               # main / edit / emoji / transfer / preview / settings
├── tests/flows.rs           # Headless 流程测试（临时数据目录、合成数据）
└── assets/icon.png          # 来自仓库 assets/LOGO_notext.png
```

## 运行约定

- 渠道判定只用 `clippi_core::core::channel::is_release()`：dev 数据目录 `cn.wait.clippi.dev`、单实例端口
  `19877`；release 为 `cn.wait.clippi`、`19876`。本地 `cargo run` 均为 dev。
- `nsh.json` 的 `version` 与 `apps/desktop-gpui/Cargo.toml`（唯一真值）保持一致；界面上的版本从
  `CLIPPI_APP_VERSION` 读取，不在代码里另写。
- 主窗口使用自绘标题栏与自绘最小化 / 最大化 / 关闭按钮；关闭按钮隐藏窗口，托盘「显示窗口」或全局主热键 /
  再次启动进程（单实例端口会通知已运行实例）可重新显示。
- 关闭按钮旁的系统 Alt+F4 由 NSH 窗口处理；`application.quitMode = "explicit"` 让进程在窗口隐藏/关闭后保持
  托盘与热键常驻，退出走托盘「退出应用」。
- 进程准备（便携/迁移/日志/单实例端口）集中在 `src/boot.rs`：`src/main.rs`（`cargo run`）与 NSH 打包
  runner 的 `App` 根都会调用，打包版同样具备单实例保护。托盘不可用（如受限会话）时关闭按钮直接退出，
  避免窗口隐藏后无法唤回。
- 测试通过 `paths::set_data_dir_override` 与 `CLIPPI_NSH_HEADLESS=1` 使用临时数据库，不触碰真实剪贴板历史，
  也不启动托盘/热键监听。`CLIPPI_NSH_DATA_DIR` 仅用于本地调试隔离数据目录。

## 功能状态

逐项对照见 [`docs/nsh-ui/feature-parity.md`](../../docs/nsh-ui/feature-parity.md)。主链路（浏览 / 搜索 / 筛选 /
卡片 / 编辑 / 收藏 / 置顶 / 删除 / 批量 / 预览浮层 / Emoji / 传输站 / 设置 / 托盘 / 热键 / 剪贴板轮询 / 单实例）
已经可用；尚未对齐的细项（右键菜单、标签面板、独立快速窗口、悬停预览浮窗、部分设置与对话框）在映射表中逐行标注，
按阶段一节点继续补齐。
