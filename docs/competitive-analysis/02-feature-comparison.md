# 02 · 功能对比：核心能力、扩展性、易用性

> 对比对象与证据等级见 [00 · 范围与方法](00-scope-and-method.md)。竞品事实来自官方仓库 / 官方帮助 / 官方 Release（2026-11-28 访问），本产品事实来自 v0.6.0 源码与 `docs/competitive-analysis/drafts/features-current.md`。符号：● 完整支持，◐ 部分支持/有前提，○ 无/官方未见，? 未验证。

---

## 1. 先给结论

1. **Clippi 的功能面已经进入「第一梯队」，但强在「组织 + 增强」，不强在「格式 + 扩展」。** 它是本次 9 个对象里**唯一同时具备标签、收藏、置顶、备注四项组织能力**的产品；同时把 OCR、二维码、多后端同步、文件中转站这些「增强能力」做进了主路径。这套组合在开源与闭源竞品里都没有直接对手。
2. **扩展性是 0 分项，而且短期不该硬补成插件平台。** 没有插件、脚本、宏、CLI、URI、HTTP API、条目导出格式；对比 CopyQ（命令/脚本/CLI/插件）、ClipboardFusion（宏/触发器）、Raycast（扩展 Store）差距是结构性的。合理的追赶是「CLI/URI + 导入导出 + 同步后端可配置」，而不是做运行时插件沙箱。
3. **数据与隐私是当前最大的功能性风险。** 同步 payload、备份 ZIP、WebDAV 密码全部明文；「隐私保护类型」只脱敏预览，条目仍入库、可搜、可同步。对比 CopyQ（系统密钥库 + 采集阶段跳过密码管理器）和 EcoPaste（采集跳过 + 备份加密），Clippi 的隐私水位低于用户预期。
4. **macOS 仍是二等公民。** 拖出缺失、Win+V/管理员模式/鼠标热键等仅 Windows，且没有 macOS 实测数据；但 macOS 用户是 Clippi 与 Windows 用户并列的目标人群。
5. **功能域得分 70.5/100，在 9 个对象中排第 4**（低于 CopyQ、ClipboardFusion、Paste，高于 Raycast、EcoPaste、Ditto、Maccy、Win+V）。若只看「跨 Windows + macOS 双平台」，Clippi 的功能完整度是 9 个对象中最高的。

---

## 2. 能力矩阵

为避免一张 9 列大表难以阅读，按「开源组 / 闭源组」拆成两组，每组都带 Clippi 列；两组行定义完全一致，可直接横向拼接。

### 2.1 开源组

| # | 能力 | **Clippi** | CopyQ | Ditto | Maccy | EcoPaste |
|---|---|---|---|---|---|---|
| 1 | 捕获类型 | ● 文本/HTML/RTF/图片/文件/颜色/链接/路径 | ● 任意 MIME | ● 文本/HTML/任意格式 | ● 文本/图片/文件（富文本 ?） | ● 文本/HTML/RTF/图片/文件/文件夹 |
| 2 | 历史容量 | ● 上限可配（0=不限）+ 保留期 + 置顶豁免 | ● 每标签默认 200，可配 | ◐ 数据库存储，默认上限 ? | ● 1–999 | ● 大小 + 保留策略 |
| 3 | 搜索 / 筛选 | ● 关键词 + 全拼/首字母 + 7 维筛选 | ● 过滤 + 来源/忽略 | ● 搜索 + 通配符 + starred | ● 多种搜索模式 | ● FTS5 + 来源/类型 |
| 4 | 标签 / 收藏 / 置顶 / 备注 | ● **四项齐全** | ● 标签树 / 置顶 / 备注 / 收藏 | ◐ 分组 / starred / 属性 | ◐ 仅置顶 | ◐ 分组 / 收藏 / 置顶 / 备注（无标签字段） |
| 5 | 批量 / 合并 | ● 多选 + 合并 + 批量粘贴分隔符 | ● 多选拼文本 | ● 多选 + 多图 | ○ | ? |
| 6 | 编辑 | ● 面板编辑 + 自动保存 | ● 内置/Vim/外部 | ● 内置 + 外部 | ◐ 仅置顶项预览内编辑 | ? |
| 7 | 全局快捷键 / 快速面板 | ● 免聚焦快窗 + 主快捷键 + 纯文本键 + Win+V 接管 | ◐ 全局键但**抢焦点** | ◐ 全局键，焦点行为未说明 | ● 浮动面板 + `⇧⌘C` | ● 原生快捷键 + 托盘 |
| 8 | 纯文本 / 格式转换 | ◐ 清理后粘贴 / 纯文本复制；**无 paste as rich/RTF/HTML** | ● 纯文本 + 脚本转换 | ● 纯文本 + Special Paste | ● 去格式粘贴 | ● 复制为纯文本 |
| 9 | 拖出到外部应用 | ◐ **仅 Windows** | ? | ? | ○ | ● |
| 10 | OCR / QR | ● OCR（Win/mac）+ QR（Win/mac） | ○ 官方未见 | ◐ QR 生成，无 OCR | ◐ OCR（入口未验证） | ◐ 敏感识别；OCR/QR ? |
| 11 | 同步 / 多设备 | ● 本地文件夹（OneDrive/iCloud）+ WebDAV + 多后端；**文件类型不同步** | ● 插件：目录/Dropbox | ○ 明确无云 | ○ | ○ local-first |
| 12 | 加密 / 隐私 | ◐ **仅预览脱敏**；无加密 | ● 内置加密 + 系统密钥库 + **采集跳过** | ● 数据库加密 + 忽略格式 | ◐ 忽略 concealed/密码管理器类型 | ◐ 采集跳过 + 备份加密 |
| 13 | 备份 / 导入导出 | ◐ 整库 ZIP 备份（**同平台**）；无条目导出/竞品导入 | ● Export/Import（含配置/命令） | ● Backup/Restore | ○ | ● `.ecopastebak`（可加密） |
| 14 | 主题 / i18n | ● 明暗/强调色/字体/字号 + 中英 | ● 主题/QSS/多语言 | ● 多主题/多语言 | ● 外观 + 约 43 语言 | ◐ 密度/排序；i18n ? |
| 15 | 插件/脚本/CLI/API | ○ | ● 命令/脚本/CLI/插件 | ◐ Addins | ○ | ? |
| 16 | 平台 / 架构 | ● Win10/11 x64 + macOS Intel/Apple Silicon；无 Linux | ● Win/mac/Linux | ○ Windows x86/x64/ARM64 | ○ macOS 14+ | ● Win/macOS（Linux ?） |
| 17 | 自动更新 | ● GitHub + OSS 镜像，SHA-256 | ? | ◐ 安装器/nightly | ● Sparkle/App Store | ● Tauri updater 双通道 |
| 18 | 价格 | ● MIT 免费 | ● GPL 免费 | ● GPL 免费 | ● MIT 免费 | ● Apache-2.0 免费 |

### 2.2 闭源 / 系统内置组

| # | 能力 | **Clippi** | Win+V | Paste | ClipboardFusion | Raycast |
|---|---|---|---|---|---|---|
| 1 | 捕获类型 | ● 4 类存储（文本/富文本/图片/文件）+ 链接/路径/颜色/信息子类 | ◐ 文本/HTML/位图 | ● 文本/链接/图片/文件/颜色 | ● 文本/富文本/图片/文件 | ● 文本/图片/文件/链接/邮箱/颜色 |
| 2 | 历史容量 | ● 可配 + 保留期 | ○ **硬顶 25 条 / 4 MB** | ● 无限 | ◐ 可配；在线 75 | ◐ 免费 3 个月 / Pro 无限 |
| 3 | 搜索 / 筛选 | ● 关键词 + 拼音 + 7 维 | ○ 无 | ● 全文 + 类型/应用/设备/日期 + 图内文字 | ◐ 仅子串 | ◐ 搜索 + 类型 |
| 4 | 标签 / 收藏 / 置顶 / 备注 | ● **四项齐全** | ◐ 仅置顶 | ◐ Pinboard/置顶/改名 | ◐ 置顶/改名 | ◐ 置顶/重命名 |
| 5 | 批量 / 合并 | ● | ○ | ◐ 多选 + Stack | ○ 仅整表清空 | ◐ 时间窗批量删 |
| 6 | 编辑 | ● | ○ | ● | ● | ◐ |
| 7 | 全局快捷键 / 快速面板 | ● 免聚焦快窗 | ◐ 仅 Win+V | ● + ⌘1–9 + Stack | ● + 0–9×3 套 | ● 动作面板 |
| 8 | 纯文本 / 格式转换 | ◐ 清理后粘贴 | ○ | ◐ Plain text | ● Scrub/Trigger/宏 | ● **Paste as rich/plain/RTF/HTML/PNG** |
| 9 | 拖出到外部应用 | ◐ 仅 Windows | ○ | ● | ◐（changelog 反推） | ? |
| 10 | OCR / QR | ● | ○ | ● OCR + 文档扫描 | ○ | ● OCR + QR |
| 11 | 同步 / 多设备 | ● 文件夹/WebDAV | ◐ 文本 + MS 账户 | ● iCloud + 共享 Pinboard | ● 账户同步 | ◐ Cloud Sync（Pro） |
| 12 | 加密 / 隐私 | ◐ 仅预览脱敏 | ? | ◐ 不上厂商服务器 + 屏享隐藏 | ◐ 同步 256-bit | ● 本地加密 + 默认排除密码管理器 |
| 13 | 备份 / 导入导出 | ◐ 整库 ZIP（同平台） | ○ | ○ 官方未见 | ◐ `.REG` + `.cfmacro` | ● 加密 `.rayconfig` + 定时备份 |
| 14 | 主题 / i18n | ● | ○ 随系统 | ◐ 16 语言/Liquid Glass | ● 明暗 + 28 语言 | ◐ 主题（Pro 自定义） |
| 15 | 插件/脚本/CLI/API | ○ | ○ | ◐ MCP + Shortcuts | ● 宏/触发器 + 注册表策略 | ● 扩展 API/Store/MCP/AI |
| 16 | 平台 / 架构 | ● Win + macOS | ○ Windows | ○ Apple 原生，最低 26.0，158 MB | ○ Windows/.NET 10/WebView2，30.79 MB | ● macOS + Windows，~151 MiB |
| 17 | 自动更新 | ● | ● 随系统 | ? | ● | ? |
| 18 | 价格 | ● 免费 MIT | ● 免费 | ◐ $3.99/月、$29.99/年 | ◐ Free + 终身 Pro | ◐ Free（3 月）/ Pro |

> 矩阵说明：竞品的「安装体积」指官方最新安装包；Clippi 的 35.4 MB 是安装后单文件 exe（NSIS 压缩包约 8.8 MB，0.6.0 安装包未公开）。两者不可直接比，详见 [03 性能对比](03-performance-comparison.md)。
> 平台说明：Raycast 已推出 Windows 版，但其**剪贴板历史在 Windows 上的可用性本次未验证**；矩阵第 16 行按 Raycast 产品整体标注，不代表剪贴板功能已跨平台。Paste 为 Apple 平台（macOS/iOS/iPadOS），Ditto/ClipboardFusion/Win+V 为 Windows-only。

---

## 3. 核心能力分析

### 3.1 Clippi 的独有组合：组织 + 增强

把矩阵按「组织」和「增强」两轴重排，会看到一个非常清晰的空位：

| 能力组合 | Clippi | CopyQ | Ditto | Maccy | EcoPaste | Paste | ClipboardFusion | Raycast | Win+V |
|---|:---:|:---:|:---:|:---:|:---:|:---:|:---:|:---:|:---:|
| 标签 + 收藏 + 置顶 + 备注（四项全） | **●** | ● | ◐ | ◐ | ◐ | ◐ | ◐ | ◐ | ◐ |
| OCR / QR | **●** | ○ | ◐ | ◐ | ◐ | ● | ○ | ● | ○ |
| 多后端同步 | **●** | ● | ○ | ○ | ○ | ● | ● | ◐ | ◐ |
| 免聚焦快速面板 | **●** | ○ | ◐ | ● | ● | ● | ● | ● | ◐ |
| Windows + macOS | **●** | ● | ○ | ○ | ● | ○ | ○ | ● | ○ |
| 免费开源 | **●** | ● | ● | ● | ● | ○ | ◐ | ◐ | ● |

**结论：没有第二个对象同时满足「四项组织能力 + OCR/QR + 跨平台 + 免费」；这是 Clippi 最值得放大的叙事。** 尤其要注意：组织能力是全场空位——9 个对象里只有 CopyQ 与 Clippi 四项齐全，而 CopyQ 的 UI/焦点模型与 Clippi 相反、且体积/门槛高得多。

反过来，Clippi 的增强能力里有两项是「竞品普遍没有、用户一旦用过就回不去」的：

- **文件中转站**：把文件先放进中转站，再在另一台设备取。9 个对象里没有等价物（Paste/ClipboardFusion 的同步是条目级，不是文件投递）；
- **中文友好**：全拼 + 首字母 + IME 安全 + 中英文案强制校验。CopyQ/EcoPaste 有中文界面，但没有针对中文输入法的粘贴路径设计。

### 3.2 明显的能力缺口（按用户可感知排序）

| 缺口 | Clippi | 竞品锚点 | 影响 | 归因 |
|---|---|---|---|---|
| **格式保真与按需转换** | 只有「清理后粘贴」单向转换 | Raycast `Paste as rich/plain/RTF/HTML/PNG`；ClipboardFusion 宏；Paste 可保留原格式 | 复制富文本/表格/代码后，用户无法在粘贴时选择保留或降级；开发者体感最强 | 实现质量（有 rich_data，但没做粘贴格式选择） |
| **历史导出与迁移** | 只有整库 ZIP，且同平台才能恢复 | CopyQ Export/Import；Raycast 加密 `.rayconfig`；EcoPaste 加密备份 | 换平台/换工具=历史归零；对「数据交给你」的信任是硬伤 | 实现质量 |
| **加密与采集阶段隐私** | 同步/备份/凭据明文；隐私类型只脱敏预览 | CopyQ 系统密钥库 + 采集跳过；EcoPaste 采集跳过 + 备份加密；Raycast 本地加密 + 默认排除密码管理器 | 剪贴板天然含密码/令牌；预览脱敏会给用户「已保护」的错觉 | 安全设计缺口 |
| **粘贴栈 / 顺序粘贴** | 无 | Paste Stack（拖拽调序、全栈粘贴、Undo）；ClipboardFusion 0–9 直贴 | 连续填表/连续粘贴是高频工作流；与 Clippi 的「合并」不冲突，是互补 | 能力缺失 |
| **高级搜索语法** | 关键词 + 拼音 + 筛选；无短语/正则/字段/日期 | CopyQ 过滤；Paste Power Search；Raycast 类型过滤 | 重度用户的检索效率上限；大历史下扫描上限 10 000 行也会漏 | 实现质量 |
| **文件条目跨设备** | 文件类型不进同步；中转站单文件 512 MiB、默认关 | Paste 文件同步；ClipboardFusion 同步 | 「复制文件→另一台粘贴」主路径实际不通 | 能力缺失（可解释为设计取舍，但需说明） |
| **首启引导与内置帮助** | 无 onboarding，帮助只外链官网 | EcoPaste Onboarding；Maccy/Paste 有引导或空态引导 | 首次打开只有一个列表；深度功能（清理后粘贴、Alt 快捷键、中转站）发现成本高 | 易用性 |
| **macOS 对等** | 拖出缺失、热键深度弱、未实测 | Maccy/Paste 为 macOS 原生 | 双平台承诺的兑现度；macOS 用户是目标人群 | 平台投入 |

### 3.3 数据与隐私：最需要重新定级的维度

竞品的隐私水位已经从「预览脱敏」上移到「采集阶段就不入库」：

- **CopyQ**：按平台剪贴板格式识别密码管理器/私密浏览/RDP 内容，默认不入库，可脚本覆盖；
- **EcoPaste**：采集阶段跳过敏感内容 + 备份加密；
- **Raycast**：默认排除密码管理器 + 本地加密 + 加密导出；
- **Maccy**：默认忽略系统 `concealed`/`transient` 类型与主流密码管理器类型。

而 Clippi 的 `privacy_protection_types` 只影响预览文本（`clipboard_card.rs:1144-1166`、`:2077-2114`），条目仍会完整入库、参与搜索、参与同步。这不是「实现得不够好」，而是**隐私边界的产品定义需要重做**：要么在采集阶段跳过，要么在设置里明确写「仅预览脱敏，内容仍会保存」，并在同步/备份前提供加密选项。

---

## 4. 扩展性分析

### 4.1 内部架构：有抽象，但没有对外接口

Clippi 内部并不缺扩展点：`SyncBackend` / `ConfigSnapshotBackend` trait 支撑了本地文件夹与 WebDAV 两套后端，同步协议已经到 v5，数据库 schema v14，配置有 ~80 个字段与 716 个 i18n key。问题在于**这些扩展点都朝内**：

- 没有插件/脚本/宏/触发器；
- 没有 CLI、URI 协议、本地 HTTP API（`argv` 只有内部 `--restart`）；
- 没有条目导出格式（CSV/JSON/Markdown），也没有竞品导入器；
- 同步后端不能由用户/第三方新增（只能选内置类型）。

### 4.2 与竞品的扩展模型对照

| 产品 | 扩展模型 | 用户能做什么 | 代价 |
|---|---|---|---|
| **CopyQ** | 命令 + 脚本 API + CLI + 插件 | 用脚本改条目、加菜单、做自动化；CLI 可被外部程序调用 | 学习曲线陡；Qt 体积；抢焦点 |
| **ClipboardFusion** | 宏（C#/VB）+ 触发器 + 注册表策略 | 监听剪贴板事件、跑脚本、改文本、调外部程序 | Windows-only；.NET/WebView2 依赖；观感旧 |
| **Raycast** | Extension API + Store + MCP + AI | 写扩展命令、把剪贴板接进 AI/工作流 | 平台绑定；剪贴板只是其中一个 command |
| **Paste** | MCP + Shortcuts/Siri | 让 AI/快捷指令搜索历史、建 Pinboard | 无插件市场；订阅制 |
| **Ditto** | Addins 目录 | 有限扩展 | 生态弱、无 CLI |
| **EcoPaste** | 无 | — | — |
| **Maccy** | 无（仅 App Intents ?） | — | — |
| **Clippi** | **无对外扩展** | 只能改配置 | — |

**判断：Clippi 不该做「插件运行时」。** 它的核心用户是「想要一个可靠、好看、中文友好的剪贴板管理器」的人，而不是「想用脚本重写剪贴板管线」的工程师。真正高性价比的扩展面是：

1. **CLI / URI 协议**（`clippi://paste?…`、`clippi --search`）：让启动器、快捷指令、脚本能把 Clippi 接进工作流；
2. **条目导出 + 竞品导入**：解决迁移与「数据可带走」，比插件更能建立信任；
3. **同步后端可扩展**：把 `SyncBackend` 的注册机制开放给配置文件（如 S3/坚果云），而不是编译期硬编码。

这三项都属于「低成本、高感知」，且不会把产品拖进插件沙箱的复杂度。

### 4.3 扩展性评分：2/5

理由：内部抽象是加分项，但**用户侧扩展面为零**；对比 CopyQ/ClipboardFusion/Raycast 是代差，对比 Maccy/EcoPaste 也只是持平（它们同样没有扩展）。考虑到 Clippi 的功能深度，2 分比 1 分更准确：它有「可扩展的架构」，只是没有「可用的扩展」。

---

## 5. 易用性分析

### 5.1 做得好的部分

| 项 | 证据 |
|---|---|
| 默认值合理 | 主快捷键 `Alt+V`、搜索防抖 150 ms、快速窗口默认共享筛选、删除确认默认开启、保留期默认永久但可配 |
| 危险操作有护栏 | 清空数据/备份恢复/存储迁移走两步确认 + 每步 5 秒冷静期（`components/confirm_dialog.rs`） |
| 空态与错误可恢复 | 列表加载失败保留旧内容 + 空态给出原因与重试；DB 打不开弹原生提示；配置读失败禁写 + `.bak` 兜底 |
| 键盘路径完整 | 主快捷键、快速窗口不抢焦点、方向键/Enter/Esc、Alt+D 收藏、Alt+1–9 类型、Ctrl+Shift+Enter 清理后粘贴 |
| 中文体验 | 全拼/首字母搜索、IME 安全、中英文案 716 key 双栏校验 |
| 设置分组 | 6 页按「通用/剪贴板/快捷键/数据/同步/版本」拆分，~80 字段，依赖关系显隐 |

### 5.2 做得不够的部分

1. **没有首启引导。** 第一次打开就是空列表 + 托盘图标；「Alt+V」「快速窗口」「拖出」「清理后粘贴」这些差异化能力没有发现路径。对比 EcoPaste 有 Onboarding、Maccy 有极简空态引导。
2. **设置项密度偏高。** ~80 个字段、6 个页面；剪贴板页尤其长。EcoPaste 用 record / organize / reuse / workflow / data 的任务分组更贴近「我要做什么」，值得借鉴。
3. **热键冲突只能事后回退。** 注册失败才 toast 回退，没有「谁占用了这个键」的排查视图；多设备/多输入法场景排障成本高。
4. **快速窗口搜索没有防抖。** 这是性能问题，也是易用性问题：每敲一个字符同步查库，`max_items` 大时会明显发飘（详见 03）。
5. **没有内置帮助。** 官网文档是唯一入口，且外链可用性未验证；离线/国内网络下帮助可能不可达。

### 5.3 易用性评分：4/5

默认值、护栏、键盘路径、中文体验都在线；扣分主要在「首次发现」和「深度设置的导航」，不是主路径缺陷。

---

## 6. 功能评分

### 6.1 F1–F5 评分与功能域总分

| 产品 | F1 捕获与历史 | F2 检索与组织 | F3 粘贴与工作流 | F4 同步/数据/隐私 | F5 扩展与集成 | 加权总分（/100） |
|---|---:|---:|---:|---:|---:|---:|
| **Clippi** | 4 | 4 | 4 | 3 | 2 | **70.5** |
| CopyQ | 5 | 4 | 4 | 5 | 5 | **91.5** |
| Ditto | 4 | 3 | 4 | 2.5 | 3 | **67.3** |
| Maccy | 3 | 3 | 3 | 2 | 1 | **50.5** |
| EcoPaste | 4 | 4 | 3 | 3.5 | 2 | **68.3** |
| Windows 剪贴板 | 2 | 1 | 2 | 2 | 1 | **32.5** |
| Paste | 4 | 4 | 4 | 3.5 | 2 | **72.3** |
| ClipboardFusion | 4 | 3 | 4 | 3 | 5 | **75.0** |
| Raycast | 3 | 3 | 4 | 3.5 | 4 | **68.8** |

计算口径：`Σ(权重 × 分) / 2`，权重 F1=10 / F2=9 / F3=8 / F4=7 / F5=6；满分 100。分数是证据约束下的判断，±0.5 属正常分歧。

### 6.2 排名解读

- **CopyQ 的功能分最高（91.5）**，但它用「抢焦点 + 19.2 MB + 陡峭学习曲线」换来的；功能全不等于综合体验好。
- **ClipboardFusion（75）与 Paste（72.3）** 代表两条闭源路线：宏/触发器 vs 设计/生态；Clippi（70.5）介于二者之间，胜在组织能力与跨平台，输在格式转换、加密、扩展。
- **Ditto（67.3）/ EcoPaste（68.3）/ Raycast（68.8）** 与 Clippi 的差距不大，但各自有明显短板（无同步 / 无扩展 / 无标签备注）。
- **Maccy（50.5）与 Win+V（32.5）** 是「克制」的代价：它们不试图做资料库，不能拿来否定 Clippi 的组织能力，但它们是 Clippi 必须跨过的「默认选项」基线。

---

## 7. 差距清单（输入给 04/05）

| ID | 差距 | 严重度 | 类型 | 建议方向 |
|---|---|---|---|---|
| F-G1 | 同步/备份/凭据明文；隐私仅预览脱敏 | **P0** | 安全设计 | 采集阶段跳过 + 可选加密 + 系统钥匙串 |
| F-G2 | 无历史导出/竞品导入；备份限同平台 | **P0** | 数据可迁移性 | CSV/JSON/Markdown 导出 + CopyQ/Ditto/Maccy 导入 |
| F-G3 | 无 paste as rich/plain/RTF/HTML | P1 | 实现质量 | 粘贴格式选择（复用已有 rich_data） |
| F-G4 | 无粘贴栈/顺序粘贴 | P1 | 能力缺失 | 与「合并」并列的可选工作流 |
| F-G5 | 扩展面为零（CLI/URI/API/插件） | P1 | 定位取舍 + 能力缺失 | 先做 CLI/URI 与导出，不做插件运行时 |
| F-G6 | macOS 拖出缺失、热键深度弱、未实测 | P1 | 平台投入 | 补齐拖出 + 实测 |
| F-G7 | 文件条目不同步；中转站单文件/默认关 | P1 | 能力缺失 | 说明取舍或做多文件/文件夹 |
| F-G8 | 无首启引导/内置帮助 | P1 | 易用性 | Onboarding + 内嵌快捷键帮助 |
| F-G9 | 搜索无高级语法；扫描上限 10 000 行 | P2 | 实现质量 | 短语/字段/日期；扫描上限与 max_items 解耦 |
| F-G10 | 标签无层级；无按应用自动规则 | P2 | 能力缺失 | 标签层级/规则引擎（远期） |
| F-G11 | 热键冲突无排查视图 | P2 | 易用性 | 冲突检测面板 |
| F-G12 | 社区/生态规模小（466 stars vs 7.5k–22.5k） | P2 | 成熟度 | 文档、示例、发布节奏、可复现 benchmark |

---

## 8. 证据索引

### 8.1 本产品

- 功能盘点与逐项证据：`docs/competitive-analysis/drafts/features-current.md`（716 i18n key、schema v14、sync v5、~80 配置字段）
- 关键源码：`src/core/settings.rs`、`src/core/db.rs`、`src/core/sync.rs`、`src/core/search.rs`、`src/core/backup.rs`、`src/core/secret.rs`、`src/platform/drag_out.rs`、`src/services/backends/*`、`src/ui/settings/*`
- 产品说明：`README.md`、`RELEASES.md`（v0.6.0）

### 8.2 竞品（官方来源，2026-11-28 访问）

| 对象 | 主要来源 |
|---|---|
| CopyQ | <https://github.com/hluk/CopyQ>、<https://copyq.readthedocs.io/>、<https://hluk.github.io/CopyQ/> |
| Ditto | <https://github.com/sabrogden/Ditto>、<https://github.com/sabrogden/Ditto/wiki> |
| Maccy | <https://github.com/p0deje/Maccy>、<https://maccy.app/> |
| EcoPaste | <https://github.com/EcoPasteHub/EcoPaste>、官方 Releases |
| Windows 剪贴板 | <https://support.microsoft.com/en-us/windows/using-the-clipboard-in-windows-c436501e-985d-1c8d-97ea-fe46ddf338c6> |
| Paste | <https://pasteapp.io/>、<https://pasteapp.io/pricing>、<https://pasteapp.io/updates> |
| ClipboardFusion | <https://www.clipboardfusion.com/>、<https://www.clipboardfusion.com/Help/>、<https://www.clipboardfusion.com/ChangeLog/> |
| Raycast | <https://manual.raycast.com/clipboard-history>、<https://manual.raycast.com/themes> |

完整矩阵与逐项 URL 见 `drafts/oss-competitors.md` §6/§7 与 `drafts/closed-competitors.md` §6/§8。

### 8.3 本产品元数据

- GitHub API：466 stars / 20 forks / 6 open issues / MIT（2026-11-28 快照，`Ruszero01/clippi`）
- 发布节奏：2026-10-12 至 2026-11-26 共 10 个版本（0.5.0 → 0.6.0），`src/core/changelog.rs` 的 `RELEASE_DATES`
