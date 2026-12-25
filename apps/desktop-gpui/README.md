# apps/desktop-gpui — Clippi 的 GPUI 壳

Clippi 的主桌面界面（包名 `clippi`，发布渠道的构建目标）。目录结构参考 orbit 的
`apps/desktop-gpui`：本目录是**独立 Cargo workspace**（自带 `Cargo.lock` 与
`rust-toolchain.toml`），不在仓库根 workspace 里；仓库根只管理 `crates/clippi-core`
（UI 无关的共享逻辑），`assets/` 与 `RELEASES.md` 留在仓库根由各壳共用。

## 目录

```
apps/desktop-gpui/
├── Cargo.toml / Cargo.lock        # 独立 workspace；包名 clippi，版本号唯一真值
├── rust-toolchain.toml            # 1.100.0（macOS 的 gpui-pre 需要 ≥1.98）
├── build.rs                       # Windows 图标资源、构建身份（CLIPPI_BUILD_ID/EPOCH）
├── installer.nsi                  # Windows NSIS 安装包脚本（版本由 -DVERSION 传入）
└── src/
    ├── main.rs                    # 入口、窗口引导
    └── ui/                        # 设计令牌（design/）、控件（components/）、窗口与页面
```

构建期路径约定：

- `crates/clippi-core/build.rs` 与 `apps/desktop-rune/build.rs` 解析本目录
  `Cargo.toml` 的 `[package] version` 作为应用版本（`CLIPPI_APP_VERSION`）。
- 主题令牌与图标通过相对路径引用仓库根 `assets/`（`theme.json`、`LOGO_notext.*`）。
- 发布产物：cargo-dist 由仓库根 `dist-workspace.toml`（`members = ["cargo:apps/desktop-gpui"]`）
  编排，归档落在仓库根 `target/distrib/`；Windows/macOS 安装包步骤读取本目录
  `target/<triple>/dist/clippi[.exe]`。

## 构建与验证

在本目录下执行（`rust-toolchain.toml` 自动选择 1.100.0）：

```sh
cargo check
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
cargo run --release                # 本地构建走 dev 渠道：cn.wait.clippi.dev / 端口 19877
```

本机是定制版 cargo（始终使用自己的目标目录），换工具链验证时用工具链自带的 stock cargo，
并设置项目内 `TMP`/`TEMP`（Windows 下测试进程写系统临时目录可能被拒绝）。
