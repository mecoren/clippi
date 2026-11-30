# 开源剪贴板管理器竞品取证：CopyQ / Ditto / Maccy / EcoPaste

> 调研对象：Clippi v0.6.0（Rust + GPUI，Windows/macOS，MIT）
> 取证日期：**2026-11-28**（下文所有 URL 均为该日访问；未在当日核实的条目已显式标注）
> 状态：draft（供 competitive-analysis 汇总使用）

---

## 0. 方法与取证局限（先读这一节）

**取证口径**

- 元数据（stars / forks / license / 最后 push / open issues）来自 GitHub REST API `GET /repos/{owner}/{repo}`。
- 最新版本、发布日期、**发布物体积**（精确字节数，下文换算为 MB = 10^6 字节与 MiB）来自 `GET /repos/{owner}/{repo}/releases/latest`；预发布/夜间版本来自 `GET /repos/{owner}/{repo}/releases`。
- **GitHub 累计下载量**来自 shields.io 的 `github/downloads/{owner}/{repo}/total` 徽章接口（只统计 GitHub Releases 资产下载，不含包管理器/应用商店/官网直链）。
- 功能与 UI 只认官方 README、官方文档站、官方仓库源码/目录结构、官方站点截图。官方截图在本地实际打开查看（CopyQ ×2、Maccy ×1），描述限于可验证的布局与信息架构，不推断像素级细节。
- 性能数字只写官方或 Release Notes 中可核实的项；取不到就写「未获取」，不以体感代填。

**本次取证的硬限制（务必随结论一起引用）**

| 限制 | 影响 |
|---|---|
| `https://ecopaste.cn`（EcoPaste 官网）在取证环境**不可达**（fetch failed ×2） | EcoPaste 的官方截图、官网功能页缺失；其 UI 形态只能用「仓库页面/组件结构 + README 描述」还原，标注为「未获取官方截图」 |
| Ditto 官网 `ditto-cp.sourceforge.io` 与 `/beta/` 返回**空 HTML（仅统计脚本）** | Ditto 无官网文案可引；改用 GitHub ReadMe、仓库内 `ditto.gif`、GitHub Wiki、Releases Notes、仓库目录/PR 记录 |
| Ditto 的 GitHub 仓库创建于 2020-11-13，但项目实际历史更早（官网仍在 SourceForge 域名下）；SourceForge/Chocolatey/winget/Store 渠道下载量**不入 GitHub 统计** | Ditto 的 2.7M 是**下限**，真实装机量显著更高 |
| Clippi 侧只读了仓库 README（v0.6.0 功能面），未做任何代码级对标 | 「对 Clippi 的启示」以 README 已公布能力为基准，不假设未公布能力 |
| 未做任何**实测**（本机未安装这四个软件） | 启动耗时、常驻内存、搜索延迟一律「未获取」 |

**计量单位说明**：本文 `MB` 指十进制 10^6 字节（与 GitHub 资产页显示一致），`MiB` 为 2^20。

---

## 1. 速查表

| 项目 | 许可证 | 技术栈 | 平台 | 最新稳定版（日期） | Stars / 累计下载（GitHub） | 最新安装包体积 | 一句话定位 |
|---|---|---|---|---|---|---|---|
| **CopyQ** | GPL-3.0 | C++ / Qt | Linux / Windows / macOS 13+ | **v17.0.0**（2026-10-06） | 12,718 / 1.4M | Windows setup **19.21 MB** | 功能最全、可脚本化的「工程师剪贴板」 |
| **Ditto** | GPL-3.0 | C / C++（Win32 + SQLite） | Windows | **3.25.113.0**（2025-09-27）；nightly 3.25.146.0（2026-10-01） | 7,539 / 2.7M | setup **5.77 MB** | 老牌轻量 Win32 剪贴板扩展，本地优先 |
| **Maccy** | MIT | Swift（SwiftUI + AppKit） | macOS 14+ | **2.8.0**（2026-10-26） | 22,505 / 3.0M | `.app.zip` **5.29 MB** | 极简键盘优先的原生弹窗 |
| **EcoPaste** | Apache-2.0 | Tauri v2 + Rust + React 19 | Windows / macOS | **v1.1.0**（2026-07-22） | 7,622 / 1.3M | x64 setup **6.92 MB** | Rust 内核 + Web 前端的现代跨平台 |

> 数据来源见 §7 证据清单 E1–E16。Stars/下载量均为 **2026-11-28** 快照。

---

## 2. CopyQ

### 2.1 基本信息与活跃度

| 项 | 事实 | 来源 |
|---|---|---|
| 仓库 | `hluk/CopyQ`，创建于 2009-10-21 | [API](https://api.github.com/repos/hluk/CopyQ) |
| 许可证 | GPL-3.0 | 同上 |
| 语言/技术栈 | C++，Qt（构建依赖 Qt5/Qt6、CMake） | [README](https://raw.githubusercontent.com/hluk/CopyQ/master/README.md) |
| 平台 | Linux、Windows、macOS **13+** | [README](https://raw.githubusercontent.com/hluk/CopyQ/master/README.md)、[官网](https://hluk.github.io/CopyQ/) |
| Stars / Forks | 12,718 / 652 | [API](https://api.github.com/repos/hluk/CopyQ) |
| Open issues | 419 | 同上 |
| 最后 push | 2026-11-27（活跃） | 同上 |
| 累计下载（GitHub） | 1.4M | [shields](https://img.shields.io/github/downloads/hluk/CopyQ/total.json) |
| 最新稳定版 | **v17.0.0**，发布于 2026-10-06 | [release](https://api.github.com/repos/hluk/CopyQ/releases/latest) |
| 更新节奏 | 大版本号（v17）节奏发布，两次发布之间功能持续进 master（上一稳定版的发布日期本次未逐一核对） | 同上 + push 时间 |

### 2.2 发布物体积（v17.0.0，精确字节）

| 资产 | 字节 | 换算 | 该 Release 资产下载数 |
|---|---|---|---|
| `copyq-17.0.0-setup.exe`（Windows 安装器） | 19,207,133 | **19.21 MB / 18.32 MiB** | 23,242 |
| `copyq-17.0.0.zip`（Windows 便携） | 25,129,743 | 25.13 MB / 23.96 MiB | 5,442 |
| `CopyQ-17.0.0-x86_64.AppImage`（Linux） | 46,053,880 | 46.05 MB / 43.92 MiB | 3,890 |
| `CopyQ-17.0.0-macos-13-m1.dmg`（Apple Silicon） | 36,751,161 | 36.75 MB / 35.05 MiB | 3,272 |
| `CopyQ-17.0.0-macos-13.dmg`（Intel） | 36,470,248 | 36.47 MB / 34.78 MiB | 1,451 |
| `CopyQ-17.0.0.tar.gz`（源码） | 3,733,401 | 3.73 MB | 715 |

> 来源：[releases/latest](https://api.github.com/repos/hluk/CopyQ/releases/latest)（2026-11-28）。注意 Qt 运行时体积使 Windows 安装包逼近 20 MB，是四个竞品里最大的。

### 2.3 UI 形态（基于官方截图实看）

官方截图：<https://hluk.github.io/CopyQ/images/application.png>、<https://hluk.github.io/CopyQ/images/screenshot-items.png>（另见 editor/tabs/tree/action/browser 五张，见 [官网 Screenshots 段](https://hluk.github.io/CopyQ/)）。

- **主窗口 = 传统 Qt 桌面三栏**
  - 顶部：菜单栏 `File / Edit / Item / Tabs / Commands / Help`。
  - 左侧：**标签树**（截图里是 `clipboard 1000`、`TODO > url 3`、`Screenshots 6`、`Images 4`，每项带条数）。文档确认「Tab Tree」选项可把 `Job/Tasks/1` 这类命名组织成层级树（[tabs-and-items](https://copyq.readthedocs.io/en/latest/tabs-and-items.html)）。
  - 中央：**纵向条目列表，每条以完整内容渲染**——第二张截图里连续三条分别是纯文本一行、两个大标题 HTML、一张 PNG 图片原样铺开。不是紧凑行式列表，而是「所见即所得卡片流」。
  - 右侧：竖向图标工具条（信息、删除、编辑、标签等）。
- **交互语言**：全程键盘可覆盖。`F2` 编辑、`Delete` 删除、`Ctrl+Shift+S/R` 排序、`Ctrl+C` 复制回剪贴板、`Enter` 粘贴到上一个窗口、`F6` 命令对话框、`F4` 查看条目全部格式、`Ctrl+P` 首选项、`Ctrl+T` 新建标签（[官网 Using the App](https://hluk.github.io/CopyQ/)、[FAQ](https://copyq.readthedocs.io/en/latest/faq.html)）。
- **设置信息架构**：`Preferences`（`Ctrl+P`）是**多标签模态对话框**，文档中出现的页签至少有 General / History / Items / Tray / Appearance / Notifications / Layout / Shortcuts（散见 tabs-and-items、FAQ、pin-items、synchronize 各页）。
- **视觉风格**：原生控件、无浮夸装饰，可完全换肤（[Theme 文档](https://copyq.readthedocs.io/en/latest/theme.html)支持色彩配置与 QSS 样式表；FAQ 里有「改样式表隐藏菜单栏」的示例）。
- **一个必须记住的负面事实**：官方 Known Issues 里有 **"CopyQ steals keyboard focus when showing window or menu"**（[known-issues](https://copyq.readthedocs.io/en/latest/known-issues.html)）。这与 Clippi「快速窗口不获取系统焦点」是直接对立的取舍。

### 2.4 功能矩阵（逐维度）

| 维度 | 事实 | 来源 |
|---|---|---|
| 捕获类型 | 文本、HTML、图片、**任意自定义格式** | [README](https://raw.githubusercontent.com/hluk/CopyQ/master/README.md) |
| 历史容量与清理 | 每标签最大条数**默认 200**（History → Maximum number of items in history）；单 MIME 体积上限**默认 100 MiB**，可用 `COPYQ_CLIPBOARD_MIME_SIZE_LIMIT` 正则化按类型设限（含 `image/*:0` 直接丢弃图片）；标签可配「闲置后卸载」 | [FAQ](https://copyq.readthedocs.io/en/latest/faq.html)、[pin-items](https://copyq.readthedocs.io/en/latest/pin-items.html) |
| 搜索 / 筛选 | 列表内过滤（browse and filter）；可按来源窗口标题、包含文本忽略 | [README](https://raw.githubusercontent.com/hluk/CopyQ/master/README.md) |
| 标签 / 收藏 / 置顶 / 备注 | 标签（Tags 文档）、**笔记（notes）**、**置顶（Pin）**：置顶项右侧灰条、位于固定行、不会被「超量淘汰」删除，且禁止删除需先取消置顶 | [tags](https://copyq.readthedocs.io/en/latest/tags.html)、[pin-items](https://copyq.readthedocs.io/en/latest/pin-items.html) |
| 批量 / 合并 | 多选后 `Enter` = 把选中项**文本拼接**进剪贴板（官方说明：目前只拼文本，未来才考虑 HTML/图片）；`Ctrl+Shift+R` 反序；文档有「Join Selected Items」示例命令 | [FAQ](https://copyq.readthedocs.io/en/latest/faq.html)、[command-examples](https://copyq.readthedocs.io/en/latest/command-examples.html) |
| 编辑 | `F2` 内置编辑器、**Vim 风格编辑器**（FakeVim，17.0.0 更新）、可挂外部编辑器（`code --wait` 等） | [README](https://raw.githubusercontent.com/hluk/CopyQ/master/README.md)、[17.0.0 release](https://api.github.com/repos/hluk/CopyQ/releases/latest) |
| 全局快捷键 / 快速面板 | 全局快捷键由「命令」承载（`F6` 新建，可绑 Global Shortcut），支持 toggle 主窗口、弹托盘菜单；**没有**「不抢焦点」的快速面板 | [FAQ](https://copyq.readthedocs.io/en/latest/faq.html) |
| 纯文本与转换 | 预置命令「Paste as plain text」「Paste clipboard as plain text」；可存纯文本（关掉 Web/HTML 保存）；案例命令含大小写转换、Linkify、高亮、渲染 HTML/Math | [FAQ](https://copyq.readthedocs.io/en/latest/faq.html)、[command-examples](https://copyq.readthedocs.io/en/latest/command-examples.html) |
| 拖出 | 文档只写「标签/条目间拖拽（drag'n'drop items in tabs）」；**拖到外部应用未见官方说明 → 未验证** | [README](https://raw.githubusercontent.com/hluk/CopyQ/master/README.md) |
| OCR / QR / 识别 | README、文档目录、FAQ 均未见 OCR 或二维码；**未验证（倾向无内置）** | [docs index](https://copyq.readthedocs.io/en/latest/) |
| 同步 / 多设备 | 插件式「Synchronize with Documents」：把某标签与磁盘目录（含 Dropbox 文件夹）双向同步，支持扩展文件后缀映射 | [synchronize](https://copyq.readthedocs.io/en/latest/synchronize.html) |
| 加密 / 隐私 | **内置加密**（启动时输入口令，可选「外部密钥库」存 Windows Credential Store / macOS Keychain / GNOME Keyring / KWallet），另有 gpg2 旧插件；默认**明文**落盘 | [password-protection](https://copyq.readthedocs.io/en/latest/password-protection.html)、[security](https://copyq.readthedocs.io/en/latest/security.html) |
| 敏感剪贴板识别 | **按平台剪贴板格式静默跳过**：Linux `x-kde-passwordManagerHint=secret`；macOS `application/x-nspasteboard-concealed-type`；Windows `Clipboard Viewer Ignore` / `ExcludeClipboardContentFromMonitorProcessing` / `CanIncludeInClipboardHistory=0` / `CanUploadToCloudClipboard=0`。命中后加 `application/x-copyq-secret` 并走 `onSecretClipboardChanged()`，默认整条丢弃 | [security](https://copyq.readthedocs.io/en/latest/security.html) |
| 备份 / 导入导出 | `File → Export/Import`，可选标签、配置、命令；支持退出时自动全量备份 | [FAQ](https://copyq.readthedocs.io/en/latest/faq.html)、[backup](https://copyq.readthedocs.io/en/latest/backup.html) |
| 主题 / i18n | 主题可换（含 QSS 级定制）；翻译走 Weblate（具体语种数未核实） | [theme](https://copyq.readthedocs.io/en/latest/theme.html)、[README](https://raw.githubusercontent.com/hluk/CopyQ/master/README.md) |
| 插件 / 脚本 / CLI / API | **最强项**：内置命令系统（脚本化，可挂钩 clipboard change）、完整 CLI（`copyq add/read/copy/write/clipboard/...`）、完整 [Scripting API](https://copyq.readthedocs.io/en/latest/scripting-api.html)、插件（Images / Sync / Pinned Items 等） | [README](https://raw.githubusercontent.com/hluk/CopyQ/master/README.md) |
| 平台 / 架构 | Win（x64 installer/便携 zip/Scoop/Choco）、Linux（AppImage/Flatpak/发行版包）、macOS（DMG Intel + M1）；**未提供 ARM64 Windows/Linux ARM 资产** | [README](https://raw.githubusercontent.com/hluk/CopyQ/master/README.md)、[releases](https://api.github.com/repos/hluk/CopyQ/releases/latest) |
| 自动更新 | 未见内置自动更新（官方渠道为包管理器/手动下载）→ **未验证** | — |
| 价格 | 免费，GPL-3.0，Liberapay 捐赠 | [官网](https://hluk.github.io/CopyQ/) |

### 2.5 性能事实

- **内存**：官方给出可操作口径——`copyq stats | copyq copy -` 可拿 `MODEL`（标签在内存中的数据量）、`DATA_DIR`（条目数据目录）、`TABS: total/loaded`、`MEMORY: rss`；>1 KiB（`item_data_threshold` 默认 1024）的条目数据存独立文件、按需加载。官方还明确「标签加载后常驻内存直到卸载」。（[FAQ](https://copyq.readthedocs.io/en/latest/faq.html)）
- **历史规模**：默认每标签 200 条；官方建议降上限、开「闲置卸载」、关掉不用的条目插件来降内存。（同上）
- **已知性能缺陷修复**：17.0.0 修「标签很多时标签图标查找慢」（#3721）与「旧标签残留在配置里」（#3722）；另修音频引擎常年占少量 CPU（#3684）。（[17.0.0 release](https://api.github.com/repos/hluk/CopyQ/releases/latest)）
- **启动时间 / 搜索耗时 / 常驻内存绝对值**：**未获取**（官方未公布，本机未实测）。

### 2.6 优势 / 短板

**优势**
1. 功能完备度最高：任意 MIME、标签树、笔记、置顶、加密、同步插件、CLI + 脚本 API 全都有，且都是「一等公民」。
2. 安全模型最细：按平台剪贴板格式识别密码管理器/私密浏览/RDP 内容并**默认不入库**，可脚本覆盖判定。
3. 可编程性构成生态（[copyq-commands 仓库](https://github.com/hluk/copyq-commands)），用户能把功能自己拼出来。

**短板**
1. **抢占键盘焦点**（官方 Known Issue），快速呼出体验与「不打断当前输入」的目标冲突。
2. Qt 体积大（Windows 19.21 MB、Linux AppImage 46 MB），启动与资源占用背着 Qt 运行时包袱。
3. UI 是 2009 年代桌面三栏 + 模态设置对话框，视觉与首次使用门槛明显落后于 Maccy/EcoPaste。
4. 17.0.0 把数据/状态目录迁到 XDG/`%LOCALAPPDATA%`/`~/Library/Application Support`，Release Notes 明写 **backwards incompatible，旧版本会看不到这些文件、相当于丢全部条目**（[release](https://api.github.com/repos/hluk/CopyQ/releases/latest)）——升级迁移必须谨慎。

### 2.7 对 Clippi 的借鉴 / 警惕

- **借鉴（安全默认）**：把 CopyQ 的 secret 格式清单直接变成 Clippi 的「不采集」判定表——用户在密码管理器/私密浏览里复制的内容，仅仅「预览脱敏」不够，**根本不该入库**。Windows 上这四种格式有微软官方文档背书，属低成本高收益。
- **借鉴（容量语义）**：CopyQ 把「上限 + 超额淘汰」定义得很干净：置顶项永不淘汰、全置顶且满则拒收新条目。Clippi 已有「置顶不被自动清理」的语义，可再补「全置顶时的新条目策略」明确定义。
- **警惕（焦点）**：CopyQ 的焦点抢占是被记录在案的老问题。Clippi 的「快速窗口不获取系统焦点」是差异化资产，任何为省事复用主窗口的改动都会把它丢掉。
- **警惕（破坏性迁移）**：17.0.0 换目录导致旧版本「丢数据」。Clippi 已有 `LEGACY_APP_DIR_NAMES` 迁移清单，新增目录名时保持「只追加」，并默认做一次性复制而非移动。

---

## 3. Ditto

### 3.1 基本信息与活跃度

| 项 | 事实 | 来源 |
|---|---|---|
| 仓库 | `sabrogden/Ditto`，GitHub 仓库创建于 2020-11-13；项目本体更早，官网仍挂在 SourceForge 域名 | [API](https://api.github.com/repos/sabrogden/Ditto) |
| 许可证 | GPL-3.0 | 同上 |
| 语言/技术栈 | C / C++，原生 Win32；数据库为 SQLite（PR #666 起换用 SQLite3MultipleCiphers 以支持加密） | [API](https://api.github.com/repos/sabrogden/Ditto) + [3.25.73.0 release body](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5) |
| 平台 | **仅 Windows** | [ReadMe](https://raw.githubusercontent.com/sabrogden/Ditto/master/ReadMe.md) |
| Stars / Forks | 7,539 / 497 | [API](https://api.github.com/repos/sabrogden/Ditto) |
| Open issues | 803（四者最高，含大量陈年 issue） | 同上 |
| 最后 push | 2026-10-01 | 同上 |
| 累计下载（GitHub） | 2.7M（不含 SourceForge/Choco/winget/Store） | [shields](https://img.shields.io/github/downloads/sabrogden/Ditto/total.json) |
| 最新**稳定**版 | **3.25.113.0**，发布于 **2025-09-27**（距 2026-11-28 已 14 个月无稳定版） | [releases/latest](https://api.github.com/repos/sabrogden/Ditto/releases/latest) |
| 最新**夜间**版 | `nightly` 标签下 **3.25.146.0**，资产更新于 **2026-10-01** | [releases list](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5) |
| 活跃度判断 | 代码在动（2026-10-01 push + nightly 构建），但**稳定版发布严重滞后**，用户要新功能只能装 nightly | 同上 |

### 3.2 发布物体积

**稳定版 3.25.113.0**（[releases/latest](https://api.github.com/repos/sabrogden/Ditto/releases/latest)）

| 资产 | 字节 | 换算 | 该版下载数 |
|---|---|---|---|
| `DittoSetup_3_25_113_0.exe` | 5,773,896 | **5.77 MB / 5.51 MiB** | 342,929 |
| `DittoPortable_3_25_113_0.zip` | 5,116,571 | 5.12 MB / 4.88 MiB | 123,164 |
| `DittoDebug_3_25_113_0.7z` | 11,846,453 | 11.85 MB | 2,593 |

**夜间版 3.25.146.0**（[releases list](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5)）

| 资产 | 字节 | 换算 |
|---|---|---|
| `DittoSetup_3_25_146_0.exe` | 6,179,320 | **6.18 MB / 5.89 MiB** |
| `DittoPortable_3_25_146_0.zip` | 5,283,330 | 5.28 MB |
| `Ditto_3_25_146_0.appx` | 5,431,812 | 5.43 MB |

> 结论：**四个竞品里体积最小**（5.77 MB 安装包），原生 Win32 + SQLite 的收益直接体现在这里。

### 3.3 UI 形态

> 取证限制：官网 HTML 为空（只有统计脚本），无法抓静态截图；仓库内 `ditto.gif` 是动图未逐帧分析。以下仅列可核实信息，不做视觉臆测。

- **形态**：常驻托盘 → 全局热键（默认 **`Ctrl + \``**）弹出「剪贴板窗口」→ 双击/`Enter` 把选中项粘贴回上一个窗口。（[ReadMe](https://raw.githubusercontent.com/sabrogden/Ditto/master/ReadMe.md)、[Wiki Home](https://raw.githubusercontent.com/wiki/sabrogden/Ditto/Home.md)）
- **多窗口分工**（完整键位表见 Wiki）：
  - 主剪贴板窗口：列表 + 搜索框 + 分组浏览。
  - `F3` 描述窗口：查看选中项完整文本/图片/HTML（官方称 "Description window"，可最大化、右键菜单可翻译）。
  - `Alt+Enter` 剪贴板属性对话框（Clip Properties）。
  - `Ctrl+G` 用树视图看分组层级；`F7` 用当前选中项新建分组；`Ctrl+X/C/V` 在分组间移动条目（**不经过系统剪贴板**）。
  - `Esc` 关窗、`Ctrl+Space` 窗口置顶、`n/p/↑/↓` 在描述窗口内前后切换条目。（[Wiki Home](https://raw.githubusercontent.com/wiki/sabrogden/Ditto/Home.md)）
- **设置**：`Options` 下含 `Keyboard Shortcuts`、`Quick Paste Keyboard`（Wiki 明写「These can be customized in Options - Keyboard Shortcuts and Quick Paste Keyboard」）。（同上）
- **视觉语言**：Win32 原生控件，深浅两套主题可切换（3.25.73.0/113.0 的 Notes 里有 "darker ditto theme"、Nord/Terminal 主题、现代滚动条）。（[releases](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5)）
- **首次使用**：ReadMe 就是四步（运行→复制→热键打开→双击粘贴），无引导页。

### 3.4 功能矩阵（逐维度）

| 维度 | 事实 | 来源 |
|---|---|---|
| 捕获类型 | 文本、图片、HTML、**任意自定义剪贴板格式**（"save any type of information that can be put on the clipboard"） | [ReadMe](https://raw.githubusercontent.com/sabrogden/Ditto/master/ReadMe.md) |
| 历史容量与清理 | 条目落 SQLite 数据库；可按条目/整条数据删除（3.25.113.0 新增 "delete clip data" 窗口）；删除后不再自动 VACUUM。**条数上限/保留策略的默认值未获取** | [releases](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5) |
| 搜索 / 筛选 | 主窗口搜索框；支持通配符（3.24.246.0 修 wildcard search）；有 starred 过滤；修过 IME 输入丢字符（#1137） | [releases](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5) |
| 标签 / 收藏 / 置顶 / 备注 | **分组（Groups）**是主要组织方式（树视图、F7/Ctrl+G）；**收藏 = Starred**（#1098 过滤器、#1107 快捷键）；条目有 Properties 对话框（Alt+Enter）。独立「标签/备注」字段未验证 | [Wiki Home](https://raw.githubusercontent.com/wiki/sabrogden/Ditto/Home.md) + [releases](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5) |
| 批量 / 合并 | 多选后 `Enter` 批量粘贴；「special paste」含多图一起贴（3.24.246.0）；剪贴板缓冲区数量提升到 **5**（#728） | [Wiki Home](https://raw.githubusercontent.com/wiki/sabrogden/Ditto/Home.md) + [releases](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5) |
| 编辑 | 内置编辑器在 3.25.x 被移除又**加回**（#757 移除 → #952 "Bring back the internal editor"）；另可交外部编辑器 | [releases](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5) |
| 全局快捷键 / 快速面板 | 默认 `Ctrl+\`` 全局热键；`Options → Keyboard Shortcuts / Quick Paste Keyboard` 可自定义 | [Wiki Home](https://raw.githubusercontent.com/wiki/sabrogden/Ditto/Home.md) |
| 纯文本与转换 | `Shift+Enter` = 只贴 `CF_TEXT`（纯文本）；Special Paste 菜单：新 GUID、POSIX 化路径、粘贴为图片、仅 ASCII(1–127) 过滤、导出到 Web 搜索（默认 Google） | [Wiki Home](https://raw.githubusercontent.com/wiki/sabrogden/Ditto/Home.md) + [releases](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5) |
| 拖出 | 未见官方说明 → **未验证** | — |
| OCR / QR / 识别 | **无 OCR 证据**；QR 是**生成**能力（#925 "local qrcode generation"，之前还移除过内联查看器 #758） | [releases](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5) |
| 同步 / 多设备 | **无**。ReadMe 明写 "Local First: No login / No cloud / No telemetry" | [ReadMe](https://raw.githubusercontent.com/sabrogden/Ditto/master/ReadMe.md) |
| 加密 / 隐私 | 数据库加密：PR #666 引入 **SQLite3MultipleCiphers** 以加密 Ditto 数据库；可忽略指定剪贴板格式（#1011 支持 `ExcludeClipboardContentFromMonitorProcessing`、#1044 可选强制/不强制忽略） | [releases](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5) |
| 备份 / 导入导出 | 有 **Backup / Restore Database**（菜单，翻译修复里出现 "Backup/Restore Database"）；导出到 Web 搜索 | 同上 |
| 主题 / i18n | 主题可换（浅/深、Nord、Terminal，#636/#930/#932）；本地化 XML 语种多（汉/法/德/西/韩/日/土/巴西葡/俄/乌/斯洛伐克/意…） | 同上 |
| 插件 / 脚本 / CLI / API | 仓库有 `Addins` 插件目录；**CLI / 脚本 API 未见官方文档 → 未验证** | [repo 目录](https://api.github.com/repos/sabrogden/Ditto/contents/) |
| 平台 / 架构 | Windows x86/x64/ARM64 安装器（#961）、便携版、`.appx`（Store）；另有 Chocolatey / winget / Microsoft Store | [ReadMe](https://raw.githubusercontent.com/sabrogden/Ditto/master/ReadMe.md) + [releases](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5) |
| 自动更新 | 依赖 Store/安装器，未见内置更新器；beta/nightly 通道（官网 `/beta/` + `nightly` tag） | [ReadMe](https://raw.githubusercontent.com/sabrogden/Ditto/master/ReadMe.md) |
| 价格 | 免费，GPL-3.0，PayPal 捐赠 | 同上 |

> 补充（可核实）：Windows 二进制由 SignPath.io 免费代码签名、证书由 SignPath Foundation 提供（ReadMe 原文）——对小项目是可行路径。

### 3.5 性能事实

- 有**开启即卡死**级别的问题并被修：nightly 里 "Fix silent startup deadlock on Windows 11 due to premature FreeLibrary"（#1155）。（[releases](https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5)）
- 有针对缩略图的性能优化：`Feat/faster thumbnail`（#585）、默认缩略图插值改 **bicubic**（#586）。（同上）
- 也有明确为交互体感的选项：剪贴板复制后恢复延迟可调（#569）、窗口在光标/插入符下居中（#753）。（同上）
- **启动耗时 / 常驻内存 / 万级历史搜索耗时**：**未获取**（官方无公布，本机未实测）。

### 3.6 优势 / 短板

**优势**
1. **体积与资源效率最好**：5.77 MB 安装包、无云无遥测无登录，与「老 Windows 工具」的心智一致。
2. 分组 + 收藏 + 属性 + 多种 special paste，覆盖了重度复制粘贴办公场景；键位体系完整可背。
3. 分发渠道最广（Installer / Portable / Store / Choco / winget），并支持 x86/x64/ARM64。

**短板**
1. **稳定版 14 个月未发**（3.25.113.0 → 2026-11 仍是最新稳定版），新能力堆在 `nightly`；这对「版本可信度」是硬伤。
2. UI 停留在 Win32 传统风格，高 DPI/滚动条/主题都是近年才补（#960 DPI、#1013 现代滚动条、#1012 主题预览）。
3. 803 个 open issue，且只有单维护者为中心在推进；无 CLI/脚本 API，扩展只能走 Addins。
4. 无同步、无 OCR、无内置更新器——功能面在四个里最窄（但这也是它「轻」的原因）。

### 3.7 对 Clippi 的借鉴 / 警惕

- **借鉴（忽略格式的「强制/不强制」二选一）**：#1011/#1044 的做法值得抄思路——识别到「不该记录的剪贴板格式」时，给用户一个显式覆盖开关，而不是二选一死板。Clippi 的敏感脱敏可配一个「仍然记录」的高级选项。
- **借鉴（体积/分发）**：Ditto 5.77 MB 的安装包与 Portable 版本对 Windows 用户是强卖点。Clippi 已有 NSIS 安装器，可考虑平行提供便携 zip；同时 Ditto 的 SignPath 免费签名值得在 README 里研究。
- **警惕（发布纪律）**：14 个月只发 nightly，等于把新功能锁在「敢装夜间版」的少数用户手里。Clippi 若引入夜间/预发布通道，**稳定版节奏必须独立守住**。
- **警惕（单维护者瓶颈）**：803 open issues + 单人主推是长期风险信号，别把「历史更久」当成「更可靠」。

---

## 4. Maccy

### 4.1 基本信息与活跃度

| 项 | 事实 | 来源 |
|---|---|---|
| 仓库 | `p0deje/Maccy`，创建于 2018-01-31 | [API](https://api.github.com/repos/p0deje/Maccy) |
| 许可证 | **MIT**（四者中唯一与 Clippi 同协议） | 同上 |
| 语言/技术栈 | Swift；2.8.0 起 **Swift 6**；UI 用 SwiftUI + AppKit 原生控件 | [API](https://api.github.com/repos/p0deje/Maccy)、[2.8.0 release](https://api.github.com/repos/p0deje/Maccy/releases/latest) |
| 平台 | **macOS 14+（Sonoma）** | [README](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md) |
| Stars / Forks | **22,505（四者最高）** / 1,316 | [API](https://api.github.com/repos/p0deje/Maccy) |
| Open issues | 239（四者最低） | 同上 |
| 最后 push | 2026-11-22（活跃） | 同上 |
| 累计下载（GitHub） | 3.0M（四者最高；另有 App Store 渠道不计入） | [shields](https://img.shields.io/github/downloads/p0deje/Maccy/total.json) |
| 最新稳定版 | **2.8.0**，发布于 2026-10-26 | [releases/latest](https://api.github.com/repos/p0deje/Maccy/releases/latest) |
| 分发 | GitHub Release（`.app.zip`）、Homebrew（`brew install maccy`）、**Mac App Store**（id1527619437） | [README](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md)、[官网](https://maccy.app/) |
| 官网提示 | 官网置顶警告：`maccyapp.net` / `maccyapp.com` 是**假冒站（分发恶意软件）**，只有 `maccy.app` 是官方 | [官网](https://maccy.app/) |

### 4.2 发布物体积（2.8.0）

| 资产 | 字节 | 换算 | 该版下载数 |
|---|---|---|---|
| `Maccy.app.zip`（唯一资产，整包 .app） | 5,288,775 | **5.29 MB / 5.04 MiB** | 236,574 |

> 来源：[releases/latest](https://api.github.com/repos/p0deje/Maccy/releases/latest)（2026-11-28）。注意这是 `.app` 压缩包总量，其中也含 40+ 语言的本地化资源，体积仍只有 5 MB 级——Swift 原生 + 无运行时依赖的收益。

### 4.3 UI 形态（基于官方宣传图实看）

官方图：<https://maccy.app/img/maccy/Instructions.png>（2026-11-28 本地查看）。

- **一个面板，没有主窗口**：从菜单栏图标或 `⇧⌘C` 弹出**无标题浮动面板**；面板顶部一行是「Maccy」+ 搜索框（placeholder `type to search...`），下面是**单行条目列表**（右对齐 `⌘X / ⌘1 / ⌘2 / ⌥⇧3 / ⌥4 / ⌘5` 这类按键提示），再下面是分隔线与**页脚动作区**：`Clear`、`Preferences…`、`About`、`Quit`。
- **置顶标识**：置顶项在行首有一个实心圆点，并与普通项混排在列表顶部（README 说置顶项会被移到顶部并分到一个「随机但永久」的快捷键）。
- **视觉语言**：黑白灰、无边框、原生 macOS 控件与字号；官网自述 "Native UI / minimalistic / don't get distracted by a sophisticated design"。（[官网 Why 段](https://maccy.app/)）
- **设置信息架构**（源码目录可枚举）：`General` / `Appearance` / `Storage` / `Ignore` / `Advanced` 五个 pane（`Maccy/Settings/*SettingsPane.swift`）。其中：
  - **General**：开机启动、自动检查更新 + 立即检查、`Open`/`Pin`/`Delete`/`ShowPreview` 快捷键录制、搜索模式选择、Behavior 区（`PasteAutomatically`、`PasteWithoutFormatting` 及修饰键说明文本）、通知设置跳转。（[GeneralSettingsPane.swift](https://raw.githubusercontent.com/p0deje/Maccy/master/Maccy/Settings/GeneralSettingsPane.swift)）
  - **Storage**：`Save` 区三个开关（Files / Images / Text）、`Size` 区（1–999 的条数上限 + 步进器 + 当前占用）、`SortBy`。（[StorageSettingsPane.swift](https://raw.githubusercontent.com/p0deje/Maccy/master/Maccy/Settings/StorageSettingsPane.swift)）
  - 2.8.0 起 **Pins 设置页被移除**，置顶项改为在预览里直接编辑。（[2.8.0 release](https://api.github.com/repos/p0deje/Maccy/releases/latest)）
- **交互语言**：极强的「先搜后选」——打开即输入，`Enter` 复制、`⌥Enter` 粘贴、`⌥⇧Enter` 去格式粘贴、`⌥P` 置顶、`⌥⌫` 删除、`⌥⌘⌫` 清空（再加 `⇧` 连置顶一起清）。（[README Usage](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md)）

### 4.4 功能矩阵（逐维度）

| 维度 | 事实 | 来源 |
|---|---|---|
| 捕获类型 | 文本、图片、文件（Storage 面板可分别开关存储）；2.8.0 移除 Safari WebArchive 与未选中的 pasteboard 类型存储。**富文本是否原样保留未验证** | [StorageSettingsPane.swift](https://raw.githubusercontent.com/p0deje/Maccy/master/Maccy/Settings/StorageSettingsPane.swift) + [2.8.0](https://api.github.com/repos/p0deje/Maccy/releases/latest) |
| 历史容量与清理 | `Size` 可在 **1–999** 条之间调（源码 `NumberFormatter.minimum=1 / maximum=999`），并显示当前占用；另有「清空未置顶 / 连置顶一起清空」两级 | [StorageSettingsPane.swift](https://raw.githubusercontent.com/p0deje/Maccy/master/Maccy/Settings/StorageSettingsPane.swift)、[README](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md) |
| 搜索 / 筛选 | 输入即搜（`Search.Mode` 可选模式）；忽略规则可按**应用**（2.8.0 支持忽略 `/Applications` 之外的应用）与按 **pasteboard 类型**过滤 | [GeneralSettingsPane.swift](https://raw.githubusercontent.com/p0deje/Maccy/master/Maccy/Settings/GeneralSettingsPane.swift)、[README](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md) |
| 标签 / 收藏 / 置顶 / 备注 | **只有置顶（Pins）**：`⌥P` 置顶/取消，置顶项可拖拽重排、可在预览内编辑、可分到随机永久快捷键、2.8.0 支持把 `[ ] ; ' . / - = \` 这类特殊符号也用作 pin key。**无标签、无备注**（未见文档） | [README](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md)、[2.8.0](https://api.github.com/repos/p0deje/Maccy/releases/latest) |
| 批量 / 合并 | **无**（键盘优先的单条流）→ 未验证不存在 | [README](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md) |
| 编辑 | 2.8.0 新增「在预览中编辑置顶项」；非置顶项的通用编辑未见 → 未验证 | [2.8.0](https://api.github.com/repos/p0deje/Maccy/releases/latest) |
| 全局快捷键 / 快速面板 | 默认 `⇧⌘C` 弹出浮动面板；`Open` 快捷键可录制；面板位置、显示预览快捷键、页脚显隐均可配 | [README](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md)、[GeneralSettingsPane.swift](https://raw.githubusercontent.com/p0deje/Maccy/master/Maccy/Settings/GeneralSettingsPane.swift) |
| 纯文本与转换 | `⌥⇧Enter`/`⌥⇧点击` = 去格式粘贴；`Behavior` 可设「默认去格式粘贴」 | [README](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md) |
| 拖出 | 只见「置顶项拖拽重排」；**拖到外部应用未见** → 未验证 | [2.8.0](https://api.github.com/repos/p0deje/Maccy/releases/latest) |
| OCR / QR / 识别 | 2.8.0 明确写了 "Improved OCR accuracy with automatic language detection (#1586)"；但 README 未描述 OCR 的入口与用途 → **能力存在、形态未验证** | [2.8.0](https://api.github.com/repos/p0deje/Maccy/releases/latest) |
| 同步 / 多设备 | **无**（纯本地；Universal Clipboard 反而被建议**忽略**：加 `com.apple.is-remote-clipboard` 到忽略类型） | [README FAQ](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md) |
| 加密 / 隐私 | 无库加密（未验证有）；隐私策略是「**信任源应用**」：密码管理器清掉剪贴板，Maccy 也跟着清；默认忽略 `org.nspasteboard.TransientType / ConcealedType / AutoGeneratedType` 及 1Password、KeeWeb 等类型，可自定义追加 | [README Advanced](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md)、[官网 Why](https://maccy.app/) |
| 备份 / 导入导出 | 未见导出/备份功能 → 未验证 | — |
| 主题 / i18n | `Appearance` pane（页脚、图标、主题跟随）；**约 43 个 `.lproj` 语言目录**（GitHub master 目录枚举），翻译托管在 Weblate | [repo 目录](https://api.github.com/repos/p0deje/Maccy/contents/Maccy)、[README Translations](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md) |
| 插件 / 脚本 / CLI / API | 无插件、无 CLI；仓库有 `Intents/` 目录（App Intents，可用于快捷指令/系统集成）→ 具体暴露面未验证 | [repo 目录](https://api.github.com/repos/p0deje/Maccy/contents/Maccy) |
| 平台 / 架构 | 仅 macOS；单一 `.app.zip` 资产，另有 App Store 构建 | [releases](https://api.github.com/repos/p0deje/Maccy/releases/latest) |
| 自动更新 | **Sparkle**（`SoftwareUpdater.swift` 里 `SPUStandardUpdaterController`），General 页有「自动检查更新 / 立即检查」 | [SoftwareUpdater.swift](https://raw.githubusercontent.com/p0deje/Maccy/master/Maccy/SoftwareUpdater.swift) |
| 价格 | 免费 MIT；官网有 App Store 与 Gumroad 打赏式下载入口 | [官网](https://maccy.app/) |

### 4.5 性能事实

- **轮询间隔**：默认 **500 ms**，README 给出 `defaults write org.p0deje.Maccy clipboardCheckInterval 0.1` 可降到 100 ms——即官方承认「检查时效」与「开销」是可调权衡。（[README](https://raw.githubusercontent.com/p0deje/Maccy/master/README.md)）
- **已修的性能缺陷（可核实）**：
  - "Fixed memory leak of every history item (#1552)" —— **每个历史条目都泄漏内存**。
  - "Fixed slow menu bar title rendering with large history (#1551)" —— 历史很大时菜单栏标题渲染慢。
  - "Fixed orphaned history item content not being cleaned up (#1509)"、修 macOS 26 上 U+FFFC 导致挂死（#1524）。（[2.8.0](https://api.github.com/repos/p0deje/Maccy/releases/latest)）
- **启动耗时 / 常驻内存 / 搜索耗时绝对值**：**未获取**（官网只定性地写 "in just a fraction of a second"，不构成可核对数字）。

### 4.6 优势 / 短板

**优势**
1. **产品克制力最强**：一个面板、一套键盘流，官网把「No fluff / Keyboard-first / Native」写成三条硬主张，20k+ stars 说明市场认可。
2. **隐私默认值设计成熟**：默认忽略系统 concealed/transient 类型 + 主流密码管理器类型，且「源应用清剪贴板我也清」，把隐私责任交给源应用并明说。
3. 40+ 语言 + App Store 上架 + Sparkle 自动更新 + MIT，工程与分发成熟度在四个里最高。

**短板**
1. 功能面窄：无标签/备注、无批量、无导入导出、无同步、无脚本——一旦用户想要「整理」就出局。
2. **仅 macOS**，且要求 macOS 14+，老系统用户直接排除。
3. 2.8.0 一次性修了内存泄漏与「大历史菜单栏渲染慢」，说明**大历史场景长期是薄弱点**；它对历史规模的假设明显小于 CopyQ/EcoPaste。
4. 无备份/导出意味着历史是「随时可弃」的定位，不适合当资料库。

### 4.7 对 Clippi 的借鉴 / 警惕

- **借鉴（面板结构）**：Maccy 面板 = **搜索框在顶部 + 单行紧凑列表 + 右侧快捷键提示 + 分隔线 + 页脚动作区**。Clippi 已有快速窗口，可借用「页脚放 Clear/Settings/About/Quit」与「每条右侧显示可用切换键」这两个低成本高感知细节。
- **借鉴（隐私话术与默认值）**：把「源应用清掉剪贴板，我们也不留」写成一句话，并把 macOS `org.nspasteboard.ConcealedType` 等默认忽略类型做成可见列表（而非隐藏硬编码）。这比「预览脱敏」更让用户安心。
- **借鉴（自动更新）**：Maccy 用 Sparkle 的「自动检查 + 立即检查」两件套放在 General 顶部；Clippi 已是自研更新器，建议把「检查间隔 / 手动立即检查」做成同级可见项。
- **警惕（大历史 + 内存泄漏）**：`#1552` 是「每个条目都泄漏」级别的 bug，且恰好契合长驻应用。Clippi 应把「长历史下的内存曲线」当作明确验收项，而不是只测空库启动。
- **警惕（极限瘦身）**：Maccy 的克制是产品选择，但它必须在「整理/迁移/自动化」上全部缺席。Clippi 若要保留标签、收藏、同步、OCR，就不能照抄它的界面信息密度——否则功能会被藏进不可发现的角落。

---

## 5. EcoPaste

### 5.1 基本信息与活跃度

| 项 | 事实 | 来源 |
|---|---|---|
| 仓库 | `EcoPasteHub/EcoPaste`，创建于 2024-05-31（四个里最年轻） | [API](https://api.github.com/repos/EcoPasteHub/EcoPaste) |
| 许可证 | **Apache-2.0** | 同上 |
| 语言/技术栈 | **Rust**（`language` 字段）+ Tauri v2 + React 19 + TypeScript；README 自述 "Rust-first Tauri architecture：持久化与系统能力在 Rust，React 只负责界面" | [API](https://api.github.com/repos/EcoPasteHub/EcoPaste)、[README](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/master/README.md) |
| 平台 | **Windows / macOS**（README 与发布资产一致）。警告：GitHub topics 里含 `linux`，但 README 与资产均无 Linux → **Linux 支持未验证/倾向无** | [README](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/master/README.md)、[API](https://api.github.com/repos/EcoPasteHub/EcoPaste) |
| Stars / Forks | 7,622 / 417 | [API](https://api.github.com/repos/EcoPasteHub/EcoPaste) |
| Open issues | 155 | 同上 |
| 最后 push | 2026-11-27（活跃） | 同上 |
| 累计下载（GitHub） | 1.3M | [shields](https://img.shields.io/github/downloads/EcoPasteHub/EcoPaste/total.json) |
| 最新稳定版 | **v1.1.0**，发布于 2026-07-22 | [releases/latest](https://api.github.com/repos/EcoPasteHub/EcoPaste/releases/latest) |
| 最新夜间版 | `v1.1.1-nightly.20260813.1`，发布于 2026-08-13 | [releases list](https://api.github.com/repos/EcoPasteHub/EcoPaste/releases?per_page=8) |
| 活跃度判断 | 代码持续提交（2026-11-27 push），但**稳定版已 4 个月未发**，新增量落在 nightly 通道 | 同上 |
| 官网 | `https://ecopaste.cn`（**本次取证不可达**） | — |

### 5.2 发布物体积（v1.1.0）

| 资产 | 字节 | 换算 | 该版下载数 |
|---|---|---|---|
| `EcoPaste_1.1.0_x64-setup.exe`（Win x64 NSIS） | 6,924,826 | **6.92 MB / 6.60 MiB** | 9,844 |
| `EcoPaste_1.1.0_arm64-setup.exe`（Win ARM64） | 6,095,004 | 6.10 MB / 5.81 MiB | 1,949 |
| `EcoPaste_1.1.0_x64.dmg`（macOS Intel） | 10,776,237 | 10.78 MB | 735 |
| `EcoPaste_1.1.0_aarch64.dmg`（Apple Silicon） | 10,406,934 | 10.41 MB | 1,387 |
| `EcoPaste_1.1.0_x64.app.tar.gz`（更新器包） | 10,851,897 | 10.85 MB | 646 |
| `latest.json`（Tauri 更新清单） | 8,829 | 8.8 KB | 15,504 |

> 来源：[releases/latest](https://api.github.com/repos/EcoPasteHub/EcoPaste/releases/latest)（2026-11-28）。Windows 端 6.9 MB，比 CopyQ 的 19.2 MB 小得多，但比 Ditto 的 5.8 MB 略大；macOS 端 dmg 10.4–10.8 MB，明显大于 Maccy 的 5.29 MB。

### 5.3 UI 形态（信息架构可核实，视觉未获取）

> **取证限制**：官网 `ecopaste.cn` 在本次环境不可达，仓库 README 也未嵌界面截图 → **未获取官方截图，不做视觉臆测**。以下为「页面/组件结构 + README 功能描述」可确证的部分。

- **多窗口/多页面结构**（`src/pages/` 目录枚举，2026-11-28 master）：
  - `Clipboard` —— 主剪贴板面板；
  - `Preview` —— **独立预览窗口**（README 明确「在独立预览窗口中查看文本、图片和文件记录」）；
  - `Preference` —— 设置窗口；
  - `ContextMenu` —— 右键菜单作为**独立窗口**渲染（Tauri 常见做法）；
  - `Onboarding` —— 首次启动引导；
  - `Update` —— 更新页面。
  （[src/pages 目录](https://api.github.com/repos/EcoPasteHub/EcoPaste/contents/src/pages)）
- **设置信息架构 = 7 个页签**（`Preference/constants.ts` 的 `PreferenceTabId` + 图标）：
  `about`(info) / `data`(database) / `organize`(history) / `record`(clipboard-plus) / `reuse`(mouse-pointer-click) / `shortcuts`(keyboard) / `workflow`(panel-top)。
  这是四个竞品里**信息架构最「产品化」的设置分组**：把「记录什么（record）」「怎么整理（organize）」「怎么复用（reuse）」「工作流/窗口（workflow）」「数据（data）」分开，而不是传统的 General/Appearance/Advanced。
  （[Preference/constants.ts](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/master/src/pages/Preference/constants.ts)）
- **可配置项**（README 列举）：采集顺序、大小限制、保留策略、**展示密度**、列表排序、窗口行为。（[README](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/master/README.md)）
- **技术形态带来的 UI 特征**：Tauri WebView 渲染（React 19 + UnoCSS，见 `uno.config.ts`），因此 UI 由 Web 技术栈决定，与三个原生竞品的控件体系不同 —— 这既是「易改版」的优势，也是「内存/启动」的代价来源（代价本身未量化，见 5.5）。

### 5.4 功能矩阵（逐维度）

> 以下除特别标注外，均出自 v1.1.0 与 master **同一份 README**（已核对 v1.1.0 tag 与 master 内容一致），即这些能力在 2026-07-22 的稳定版已存在。

| 维度 | 事实 | 来源 |
|---|---|---|
| 捕获类型 | 纯文本、HTML、**RTF**、图片、文件、**文件夹** | [README](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/v1.1.0/README.md) |
| 历史容量与清理 | 可调「大小限制」「保留策略」「采集顺序」；设置页有存储告警阈值（源码 `STORAGE_WARNING_BYTES = 1 GiB`、`STORAGE_ERROR_BYTES = 2 GiB`）。具体默认条数未获取 | [README](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/v1.1.0/README.md)、[constants.ts](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/master/src/pages/Preference/constants.ts) |
| 搜索 / 筛选 | **SQLite FTS5** 全文搜索（正文 + 备注）；可按**来源应用**和**内容类型**过滤 | [README](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/v1.1.0/README.md) |
| 标签 / 收藏 / 置顶 / 备注 | 收藏（favorites）、置顶（pinned）、**备注（notes）**、**自定义分组（custom groups）** | 同上 |
| 批量 / 合并 | 未见（README 未提）→ **未验证** | — |
| 编辑 | 未见条目编辑（README 只列了「添加备注」）→ **未验证** | — |
| 全局快捷键 / 快速面板 | 原生快捷键 + 托盘；「窗口行为」可配。**面板是否抢焦点未在文档说明 → 未验证** | [README](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/v1.1.0/README.md) |
| 纯文本与转换 | 「复制为纯文本」（copy as plain text）与粘贴；未见更多转换 | 同上 |
| 拖出 | **支持**：「drag items out to other apps」 | 同上 |
| OCR / QR / 识别 | 未见 OCR/二维码；有的是**敏感内容识别**（私钥、服务 Token、AWS Key、JWT）。OCR/QR **未验证** | 同上 |
| 同步 / 多设备 | **无**（README：数据/资源/设置均保存在本机，local-first） | 同上 |
| 加密 / 隐私 | **备份可加密**（`.ecopastebak` 备份包含加密容器）；**采集时跳过**高置信敏感内容。历史库本身是否加密 **未验证** | 同上 |
| 备份 / 导入导出 | 导出/导入 `.ecopastebak`，支持加密备份容器；nightly 修过「备份合并导入时保留敏感标记」（#1404）、「旧版数据导入时区偏移」（#1338） | [README](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/v1.1.0/README.md)、[nightly release](https://api.github.com/repos/EcoPasteHub/EcoPaste/releases/369600356) |
| 主题 / i18n | 展示密度、排序、窗口行为可配；README 中英双语，**界面语言覆盖未验证** | [README](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/v1.1.0/README.md) |
| 插件 / 脚本 / CLI / API | 未见 → **未验证**（Tauri 侧有 IPC command 层，但无对外 API 文档） | — |
| 平台 / 架构 | Windows x64 + ARM64、macOS Intel + Apple Silicon（README 只说 macOS/Windows） | [README](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/v1.1.0/README.md)、[releases](https://api.github.com/repos/EcoPasteHub/EcoPaste/releases/latest) |
| 自动更新 | Tauri updater（发布 `latest.json` + `.sig` 签名）；**双通道**：稳定 + nightly（#1350），设置里有 beta 偏好 | [releases](https://api.github.com/repos/EcoPasteHub/EcoPaste/releases/latest)、[v1.1.0 notes](https://api.github.com/repos/EcoPasteHub/EcoPaste/releases/357757194) |
| 价格 | 免费，Apache-2.0 | [README](https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/v1.1.0/README.md) |

### 5.5 性能事实

- 稳定版 v1.1.0 把「**防止应用卡死导致历史记录丢失**」列为修复项（#1342）——说明此前有过「卡死 → 丢历史」的事故，是数据安全而非纯性能问题。（[v1.1.0 notes](https://api.github.com/repos/EcoPasteHub/EcoPaste/releases/357757194)）
- nightly 修「**短词搜索回退到 LIKE**」（#1407）——FTS5 对短 token 的召回问题被显式处理，说明搜索链路已做过一轮真实用户反馈打磨。（[nightly notes](https://api.github.com/repos/EcoPasteHub/EcoPaste/releases/369600356)）
- 另有 Windows 特有的采集健壮性修复：截图采集时**重试读取 Windows 剪贴板**（#1367）、去除重复开机启动项（#1355）、开机启动路径加引号（#1369）。（[v1.1.0 notes](https://api.github.com/repos/EcoPasteHub/EcoPaste/releases/357757194)）
- **启动耗时 / 常驻内存 / 万级历史搜索耗时**：**未获取**（官方未公布，本机未实测）。技术形态上 Tauri + WebView 的常驻内存通常高于纯原生，但**本次无数据，不作结论**。

### 5.6 优势 / 短板

**优势**
1. **技术栈与 Clippi 最接近**（Rust 承担系统侧），且是四个里唯一把「结构化搜索（FTS5）+ 备注 + 分组 + 来源应用过滤」做成基础能力的项目。
2. **设置信息架构最现代**：record / organize / reuse / workflow / data 五段式，比 General/Advanced 更贴近用户任务；且页面拆分（Preview / ContextMenu / Onboarding / Update 各自成窗）边界清晰。
3. 隐私两手都有：**采集时跳过敏感内容**（防止密钥进库）+ **备份加密**（防止导出泄漏）；并且有稳定/nightly 双更新通道。
4. Windows + macOS 双平台、x64 + ARM64 全架构、安装包仅 6.9 MB。

**短板**
1. **稳定版节奏慢**：v1.1.0（2026-07-22）之后 4 个月只有 nightly；官网在本次环境不可达，也侧面说明其线上资产/文档可用性需要复核。
2. 功能缺口明显：无同步、无 OCR/QR、无批量/合并、条目编辑未见、无 CLI/脚本/插件，扩展性弱于 CopyQ。
3. Tauri/WebView 形态带来的启动与常驻内存成本**未被任何公开数据澄清**——对「轻量」定位是潜在信任缺口。
4. 曾有「卡死导致历史丢失」的缺陷历史，数据写入路径的健壮性需要持续验证。

### 5.7 对 Clippi 的借鉴 / 警惕

- **借鉴（设置信息架构）**：EcoPaste 的 `record / organize / reuse / workflow / data` 分组法可直接搬思路。Clippi 设置项已不少（同步、OCR、主题、敏感脱敏、备份），按「记录什么 / 怎么整理 / 怎么复用 / 工作流 / 数据」重组，比继续堆在「通用/外观/高级」里更可发现。
- **借鉴（搜索能力）**：FTS5 + 短词 LIKE 回退的组合；Clippi 有中文全拼/首字母搜索（更难的场景），EcoPaste 的「短 token 召回失败就回退」提醒我们：**索引命中失败必须有兜底路径**，否则用户会认为「搜不到 = 没记录」。
- **借鉴（备份加密）**：`.ecopastebak` 支持加密容器——Clippi 已有本地备份，加密容器是低成本的差异化项；同时注意 nightly #1404 的教训：**备份合并导入时必须保留敏感标记**。
- **警惕（卡死丢历史）**：#1342 这类缺陷是剪贴板管理器最致命的一类。Clippi 的写盘/事务路径应显式做「进程被杀后历史完整性」验收。
- **警惕（WebView 成本）**：EcoPaste 用 Tauri 换来开发效率，但「轻量」主张需要数据支撑。Clippi 用 GPUI 原生渲染本身就是差异化，应主动公布冷启动与常驻内存数字（竞品全都没给，这是空位）。

---

## 6. 统一功能矩阵

> 图例：✅ = 官方文档/源码明确支持；⚠️ = 存在但形态受限或未完全核实；❌ = 官方明确没有；? = 未验证（本次取证未找到可靠依据）。

| 维度 | CopyQ | Ditto | Maccy | EcoPaste |
|---|---|---|---|---|
| 捕获：文本 / 富文本 | ✅ 文本 + HTML + 任意 MIME | ✅ 文本 + HTML + 任意格式 | ✅ 文本；富文本 ? | ✅ 文本 + HTML + RTF |
| 捕获：图片 / 文件 | ✅ / ✅（任意格式） | ✅ / ✅ | ✅ / ✅（可分别开关） | ✅ / ✅（含文件夹） |
| 历史容量控制 | ✅ 每标签默认 200 条；MIME 上限默认 100 MiB，可按类型设限 | ⚠️ 数据库存储，可删条目；上限默认值 ? | ✅ 1–999 条可调 | ✅ 大小限制 + 保留策略可调 |
| 搜索 / 筛选 | ✅ 列表过滤 + 来源窗口/文本忽略 | ✅ 搜索框 + 通配符 + starred 过滤 | ✅ 输入即搜（多种搜索模式） | ✅ SQLite FTS5 + 来源应用/类型过滤 |
| 标签 | ✅ | ❌（用分组） | ❌ | ⚠️ 自定义分组（非标签字段） |
| 收藏 / 置顶 | ✅ 置顶（Pin，含淘汰保护） | ✅ Starred | ✅ Pins（含拖拽排序） | ✅ 收藏 + 置顶 |
| 备注 | ✅ notes | ⚠️ Properties 对话框（非自由备注） | ❌ | ✅ notes（且纳入搜索） |
| 批量 / 合并 | ✅ 多选拼文本 | ✅ 多选粘贴 + 多图粘贴 | ❌ | ? |
| 条目编辑 | ✅ 内置 / Vim / 外部编辑器 | ✅ 内置编辑器 + 外部 | ⚠️ 仅置顶项可在预览内编辑 | ? |
| 全局快捷键 / 快速面板 | ✅ 全局快捷键（命令承载）；❌ 不抢焦点的面板 | ✅ 默认 `Ctrl+\`` 全局热键 | ✅ 默认 `⇧⌘C` 浮动面板 | ✅ 原生快捷键 + 托盘 |
| 纯文本与转换 | ✅ 纯文本粘贴 + 脚本化转换 | ✅ Shift+Enter 纯文本 + Special Paste（GUID/路径/ASCII/Web 搜索） | ✅ 去格式粘贴（可设默认） | ✅ 复制为纯文本 |
| 拖出到外部应用 | ? | ? | ❌（仅内部重排） | ✅ |
| OCR / QR / 识别 | ?（倾向无） | ⚠️ QR **生成**；无 OCR | ⚠️ 有 OCR（#1586），入口未验证 | ⚠️ 敏感内容识别；OCR/QR ? |
| 同步 / 多设备 | ✅ 插件：标签 ↔ 磁盘/Dropbox 目录 | ❌ 明确 No cloud | ❌ | ❌ local-first |
| 加密 / 隐私 | ✅ 内置加密 + 系统密钥库；**按格式跳过密码管理器内容** | ✅ 数据库加密（SQLite3MultipleCiphers）；可忽略指定格式 | ⚠️ 无库加密；默认忽略 concealed/transient + 密码管理器类型 | ⚠️ 备份加密 + 采集跳过敏感内容；库加密 ? |
| 备份 / 导入导出 | ✅ Export/Import（含配置与命令） | ✅ Backup/Restore Database | ? | ✅ `.ecopastebak`（可加密） |
| 主题 / i18n | ✅ 主题 + QSS；Weblate（语种数 ?） | ✅ 多主题；多语言 XML | ✅ 外观设置；**约 43 个 lproj** | ⚠️ 展示密度/排序；界面语言 ? |
| 插件 / 脚本 / CLI / API | ✅ **命令 + 脚本 API + CLI + 插件** | ⚠️ `Addins` 目录；CLI ? | ❌（仅 App Intents 目录 ?） | ? |
| 平台 | Linux / Win / macOS 13+ | 仅 Windows | 仅 macOS 14+ | Win / macOS（Linux ?） |
| 架构覆盖 | x64（Win/Linux）、Intel + Apple Silicon（macOS） | x86 / x64 / ARM64 | 单一 macOS 包 | x64 + ARM64（双平台） |
| 自动更新 | ?（未见内置） | ?（Store/安装器 + nightly 通道） | ✅ Sparkle + App Store | ✅ Tauri updater，稳定/nightly 双通道 |
| 价格 | 免费 GPL-3.0 | 免费 GPL-3.0 | 免费 MIT | 免费 Apache-2.0 |
| 安装包体积（最新稳定版） | **19.21 MB**（Win setup） | **5.77 MB**（Win setup） | **5.29 MB**（.app.zip） | **6.92 MB**（Win x64 setup） |
| Stars / GitHub 累计下载 | 12,718 / 1.4M | 7,539 / 2.7M | 22,505 / 3.0M | 7,622 / 1.3M |

**矩阵中最关键的三个差异**（对 Clippi 的定位直接相关）

1. **「记录而不打断」是唯一的形态分水岭**：Maccy（浮动面板、输入即搜）与 Clippi 的「快速窗口不获取系统焦点」站一边；CopyQ 明确记录着自己**抢焦点**，Ditto/EcoPaste 的焦点行为文档未说明。Clippi 在这一维度上已是第一梯队，且比 Maccy 多走一步（不抢焦点 + 中文全拼搜索）。
2. **「能整理」与「够轻」在四个竞品里互斥**：CopyQ 有标签树/笔记/脚本/加密/同步但 19.2 MB 且抢焦点；Maccy 5.29 MB 且体验极简但完全没有标签/备注/批量/导出。EcoPaste 是唯一试图两边都要的（FTS5 + 备注 + 分组，6.92 MB），代价是稳定版节奏与未量化的 WebView 成本。**Clippi 的机会点正是这个空隙**：保留标签/收藏/备注/同步/OCR，同时维持原生体积与不抢焦点。
3. **隐私默认值正在成为分水岭**：CopyQ 与 EcoPaste 已经做到「**采集阶段就跳过**密码管理器/高置信密钥内容」，Maccy 靠 pasteboard 类型白名单 + 信任源应用，Ditto 可忽略指定格式。四者没有一个把「库加密」作为默认。Clippi 目前是「预览脱敏」——**低于 CopyQ/EcoPaste 的隐私水位**，是明确的可追赶差距。

---

## 7. 证据清单（全部于 2026-11-28 访问）

### 7.1 GitHub API 元数据（stars / license / push / issues）

| ID | URL | 用途 |
|---|---|---|
| E1 | https://api.github.com/repos/hluk/CopyQ | CopyQ 元数据 |
| E2 | https://api.github.com/repos/sabrogden/Ditto | Ditto 元数据 |
| E3 | https://api.github.com/repos/p0deje/Maccy | Maccy 元数据 |
| E4 | https://api.github.com/repos/EcoPasteHub/EcoPaste | EcoPaste 元数据 |

### 7.2 最新 Release / 资产体积

| ID | URL | 用途 |
|---|---|---|
| E5 | https://api.github.com/repos/hluk/CopyQ/releases/latest | v17.0.0 资产字节数 + Release Notes |
| E6 | https://api.github.com/repos/sabrogden/Ditto/releases/latest | 3.25.113.0 资产字节数 + Notes |
| E7 | https://api.github.com/repos/sabrogden/Ditto/releases?per_page=5 | nightly 3.25.146.0、3.25.73.0、3.24.246.0 的 Notes（加密/主题/QR/分组等） |
| E8 | https://api.github.com/repos/p0deje/Maccy/releases/latest | 2.8.0 资产字节数 + Notes（OCR/内存泄漏/慢渲染等） |
| E9 | https://api.github.com/repos/EcoPasteHub/EcoPaste/releases/latest | v1.1.0 资产字节数 + Notes |
| E10 | https://api.github.com/repos/EcoPasteHub/EcoPaste/releases?per_page=8 | nightly 通道与 v1.1.0 之前版本 |
| E11 | https://api.github.com/repos/EcoPasteHub/EcoPaste/releases/369600356 | v1.1.1-nightly.20260813.1（FTS5 短词回退、备份敏感标记） |
| E12 | https://api.github.com/repos/EcoPasteHub/EcoPaste/releases/357757194 | v1.1.0（卡死丢历史、Windows 剪贴板重试等） |

### 7.3 累计下载量（shields.io，仅 GitHub Releases）

| ID | URL |
|---|---|
| E13 | https://img.shields.io/github/downloads/hluk/CopyQ/total.json → 1.4M |
| E14 | https://img.shields.io/github/downloads/sabrogden/Ditto/total.json → 2.7M |
| E15 | https://img.shields.io/github/downloads/p0deje/Maccy/total.json → 3M |
| E16 | https://img.shields.io/github/downloads/EcoPasteHub/EcoPaste/total.json → 1.3M |

### 7.4 官方 README / 文档 / 官网

| ID | URL | 用途 |
|---|---|---|
| E17 | https://raw.githubusercontent.com/hluk/CopyQ/master/README.md | CopyQ 功能清单、平台、CLI、编辑器 |
| E18 | https://hluk.github.io/CopyQ/ | CopyQ 官网（截图索引、快捷操作） |
| E19 | https://copyq.readthedocs.io/en/latest/ | CopyQ 文档目录（功能边界取证：哪些能力官方文档根本没有） |
| E20 | https://copyq.readthedocs.io/en/latest/faq.html | 默认 200 条、100 MiB 上限、`stats()`、多选粘贴、导出导入、加密提示 |
| E21 | https://copyq.readthedocs.io/en/latest/security.html | 三平台 secret 剪贴板格式、明文存储默认 |
| E22 | https://copyq.readthedocs.io/en/latest/tabs-and-items.html | 标签树、标签组织 |
| E23 | https://copyq.readthedocs.io/en/latest/pin-items.html | 置顶语义（淘汰保护、禁止删除） |
| E24 | https://copyq.readthedocs.io/en/latest/synchronize.html | 目录/Dropbox 同步插件 |
| E25 | https://copyq.readthedocs.io/en/latest/known-issues.html | 「抢焦点」官方 Known Issue |
| E26 | https://raw.githubusercontent.com/sabrogden/Ditto/master/ReadMe.md | Ditto 定位、Local First、分发渠道、SignPath 签名 |
| E27 | https://raw.githubusercontent.com/wiki/sabrogden/Ditto/Home.md | Ditto 键位表（F3/Alt+Enter/Ctrl+G/F7/Ctrl-XCV/Shift+Enter） |
| E28 | https://ditto-cp.sourceforge.io/ | Ditto 官网（**返回空 HTML**，作为「不可用」证据） |
| E29 | https://raw.githubusercontent.com/p0deje/Maccy/master/README.md | Maccy 功能、500ms 轮询、忽略类型、快捷键、macOS 14+ |
| E30 | https://maccy.app/ | Maccy 官网主张 + 假冒站警告 + App Store 入口 |
| E31 | https://maccy.app/img/maccy/Instructions.png | Maccy 官方宣传图（本地查看，用于 UI 形态） |
| E32 | https://raw.githubusercontent.com/p0deje/Maccy/master/Maccy/Settings/GeneralSettingsPane.swift | Maccy General 设置页构成 |
| E33 | https://raw.githubusercontent.com/p0deje/Maccy/master/Maccy/Settings/StorageSettingsPane.swift | Maccy Size 1–999、Save Files/Images/Text、SortBy |
| E34 | https://raw.githubusercontent.com/p0deje/Maccy/master/Maccy/SoftwareUpdater.swift | Maccy 用 Sparkle 自动更新 |
| E35 | https://api.github.com/repos/p0deje/Maccy/contents/Maccy | Maccy 源码目录（43 个 lproj、Intents、Settings 等） |
| E36 | https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/v1.1.0/README.md | EcoPaste **v1.1.0 稳定版**功能清单（与 master 一致） |
| E37 | https://raw.githubusercontent.com/EcoPasteHub/EcoPaste/master/src/pages/Preference/constants.ts | EcoPaste 设置 7 页签 + 1/2 GiB 存储阈值 |
| E38 | https://api.github.com/repos/EcoPasteHub/EcoPaste/contents/src/pages | EcoPaste 页面结构（Clipboard/Preview/Preference/ContextMenu/Onboarding/Update） |
| E39 | https://ecopaste.cn | EcoPaste 官网（**本次不可达**，作为「未获取截图」证据） |

### 7.5 官方截图（本地实际查看）

| 图 | URL | 看到什么 |
|---|---|---|
| CopyQ 主窗口 | https://hluk.github.io/CopyQ/images/application.png | 菜单栏 + 左侧标签树（clipboard 1000 / TODO > url 3 / Screenshots 6 / Images 4）+ 中央内容预览 + 右侧图标工具条 |
| CopyQ 条目列表 | https://hluk.github.io/CopyQ/images/screenshot-items.png | 顶部 clipboard/Notes/Urls 页签；纵向条目各自以完整内容渲染（纯文本 / HTML 大字 / PNG 图片） |
| Maccy 面板 | https://maccy.app/img/maccy/Instructions.png | 无标题浮动面板：顶部 `Maccy` + 搜索框；单行条目 + 右对齐键位提示；置顶项行首圆点；页脚 `Clear / Preferences… / About / Quit` |

---

## 8. 待补证（下一轮）

1. **Ditto**：条数上限默认值、保留策略、`Options` 页签全貌、Addins 实际能力、是否存在内置更新器 → 需要读 `res/English.xml` 资源字符串或装一次实测。
2. **EcoPaste**：官方界面截图、界面语言覆盖、是否支持批量/编辑、Linux 是否真支持（topics 与 README 冲突）→ 待官网恢复可达或取 `docs/` 站点镜像。
3. **Maccy**：富文本是否原样保存、OCR 的交互入口、是否有导出 → 待读 `Clipboard.swift`/`Search.swift` 或实测。
4. **四者共同的空白**：冷启动耗时、常驻内存、10k 条历史下的搜索延迟 —— 全部「未获取」，若要写进正式结论必须自测或引用可核实的第三方基准。
5. **CopyQ** 拖出到外部应用、是否内置更新 → 未验证。
