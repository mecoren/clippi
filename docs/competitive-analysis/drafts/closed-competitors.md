# 闭源 / 系统内置剪贴板竞品取证：Win+V、Paste、ClipboardFusion、Raycast

> **调研对象**（4 个，均为闭源或系统内置，无一开源）
> 1. Windows 11 剪贴板历史（Win+V，系统默认基线）
> 2. Paste for macOS / iOS / iPadOS（pasteapp.io，付费设计标杆）
> 3. ClipboardFusion（Binary Fortress，Windows，高级用户 / 宏）
> 4. Raycast Clipboard History（macOS + Windows，启动器集成 / 键盘优先）
>
> **对照基线**：Clippi v0.6.0（Rust + GPUI 原生，Windows / macOS，MIT）。本文所有「对 Clippi 的启示」都以 `README.md` 里已声明的能力集为参照，不假设尚未实现的功能。
>
> **取证日期**：2026-11-28（下文所有 URL 均在该日访问）。
>
> **取证方法**：直接抓取厂商官网 / 官方帮助文档 / 官方更新日志 / 官方下载页 HTML，官方截图逐张目视核对；App Store 版本、体积、语言取自 Apple 官方 iTunes Lookup 元数据接口；下载体积用 HTTP HEAD 读取官方下载链路。
>
> **本轮限制（必须知道）**：web 搜索通道在本会话不可用（provider 返回余额错误），因此**没有纳入任何第三方评测、论坛口碑或二手转述**；所有事实来自厂商自有页面或平台方（Apple / Microsoft）官方元数据。这也意味着**四个产品都没有可引用的第三方性能基准**，见第 10 节。

---

## 0. 可信度分级与读法

| 标记 | 含义 |
|---|---|
| **高** | 官方页面直接陈述、官方元数据字段、官方截图上可见 |
| **中** | 官方页面上的结构化数据（如 JSON-LD）、或需一步推断才成立 |
| **低** | 官方营销文案中的主观表述（「极快」「资源占用极小」等） |
| **未验证** | 官方渠道未提供，或本轮无法从官方页面确认；**本文不填数字** |

三条硬规则：

1. **不编数字**。四家的「内存占用 / 启动耗时」官方均无公开值，本文一律写「未验证」，不用「约」「大概」去补。
2. **价格要带上下文**。Paste 为 USD 且正处于黑五促销；ClipboardFusion 站点按访问 IP 显示 **CNY** 且同样在促销，不能当美元价引用。
3. **截图有时效**。ClipboardFusion 官方截图页当前挂的是 **6.2.0** 的图，而稳定版已是 6.3，UI 细节可能有出入。

---

## 1. 结论速览

| 产品 | 定位 | 价格锚点（2026-11-28） | 对 Clippi 的关系 |
|---|---|---|---|
| Windows 11 Win+V | 系统内置的「够用就好」层 | 随系统免费 | 定义了**用户的心理基线**：25 条、无搜索、重启即清。Clippi 的差异化必须建立在「可检索 / 可组织」之上 |
| Paste | macOS 设计标杆 + 订阅制 | $3.99/月、$29.99/年、买断约 $89.99（中） | 视觉与「筛选即搜索」的交互范式最值得抄；Pinboard / Stack 与 Clippi 的标签 / 合并有直接映射 |
| ClipboardFusion | Windows 老牌高级工具 + 终身授权 | Free 永久免费版；Pro 终身 ¥85.69 起（促销价，地区化） | 功能面（宏 / 触发器 / 窗口形态可配）最全，但**观感与工程栈明显落后**；是「能力全但不好看」的反面教材 |
| Raycast Clipboard History | 平台型：剪贴板只是启动器的一个 command | 免费（历史 3 个月）；Pro 解锁无限历史 + 云同步 | 工程与商业节奏最强（约每周一版），但剪贴板被当付费墙抓手；其「格式保真 + 加密导出 + 默认排除密码管理器」值得逐条对照 |

**三个最关键差异（横向看）**

1. **能力分层方式不同**：系统用「容量」分层（25 条硬顶），Paste 用「订阅 vs 买断」分层，Raycast 用「保留时长」当付费墙（免费 3 个月 / Pro 无限），ClipboardFusion 用「同步与高级触发器」分层，本体功能一次性给足。Clippi 是 MIT 开源免费，这四家的付费墙位置正好标出了「用户愿意为什么付钱」：**同步、保留时长、AI、协作**，而不是「能不能复制第二条」。
2. **UI 范式分成两派**：**列表派**（Win+V、ClipboardFusion、Raycast 命令面板）与**卡片派**（Paste 的彩色卡片 + 玻璃拟态 + 搜索框内筛选 token）。列表派胜在密度与键盘效率，卡片派胜在「一眼认出」。Clippi 目前是列表 + 侧栏标签，**缺的是 Paste 那种「筛选条件变成可见 token」的即时反馈**。
3. **「格式保真」被 Raycast 做成了硬能力**：它保存复制时的**每一种**原始格式，粘贴时可切换 rich / plain / RTF / HTML。Paste 与 ClipboardFusion 也都保留富文本与图片原格式。**Clippi 的「纯文本粘贴」是单向的**（清理后粘贴），这是最容易补、也最容易被开发者用户体感到的差距。

---

## 2. Windows 11 剪贴板历史（Win+V）

### 2.1 厂商 / 价格 / 许可模式

- 厂商：Microsoft，随 Windows 提供，**无独立定价、无独立许可**（系统组件）。
- 官方帮助页同时覆盖 Windows 11 与 Windows 10，并注明 **Windows 10 支持已于 2025-10-14 结束**——即该能力的新增投入只发生在 Windows 11 侧。可信度：**高**（[support.microsoft.com 剪贴板帮助](https://support.microsoft.com/en-us/windows/using-the-clipboard-in-windows-c436501e-985d-1c8d-97ea-fe46ddf338c6)）。

### 2.2 平台与版本节奏

- 平台：Windows 11 / Windows 10（后者已 EOL）。
- 版本：**无独立版本号**，随系统更新发布；具体 build 号官方帮助页未给（**未验证**）。
- 更新节奏：跟随 Windows 功能更新，**没有可追踪的产品级 changelog**（对竞品监测而言等于不可观测）。

### 2.3 UI 形态

- **呼出方式**：`Win + V`。首次使用需在面板里点「打开 / Turn on」启用。可信度：**高**（同上帮助页）。
- **面板布局**：帮助页只描述了两处结构——顶部有 **「全部清除 / Clear all」**、单条目右侧有 **「…」→「删除 / Delete」**。其余布局（弹出位置、条数排布、是否分组）官方文档未描述，**未验证**，本文不臆测。
- **信息架构**：两层——「剪贴板历史（最近 25 条）」+「已固定项（pinned）」。固定项独立于历史，不被「全部清除」和重启清掉。可信度：**高**（帮助页明确「除固定项外，重启后历史清空」「清除全部——固定项除外」）。
- **交互模型**：点选条目即粘贴；`…` 单条删除；顶部清空全部；固定项常驻。无搜索框、无标签、无批量、无编辑（帮助页未列出这些能力，按「官方未见即无」处理，可信度：**中**）。
- **视觉语言**：跟随系统 Fluent 与主题（Windows 11 圆角、Mica 系），语言随系统。细节无官方截图可引，**未验证**。

### 2.4 能力清单（18 维）

| 维度 | 结论 | 依据 |
|---|---|---|
| 捕获类型 | 文本 / HTML / 位图（Bitmap）三种格式 | 帮助页「Text, HTML, and Bitmap file formats are supported」，**高** |
| 历史容量 | **25 条**（固定项不计入淘汰） | 帮助页「limited to 25 copied entries」，**高**；单条上限 **4 MB**，**高** |
| 搜索 / 筛选 | 官方未见 | 中（官方文档未列出） |
| 标签 / 收藏 / 置顶 / 备注 | 仅「固定（pin）」，无标签 / 备注 | 高（固定项语义明确）；标签与备注官方未见 |
| 批量 / 合并 | 无（仅「全部清除」） | 中 |
| 编辑 | 无 | 中 |
| 快捷键 / 快速面板 | 单一 `Win+V` 呼出，无条目级快捷键 | 高（面板无其他快捷键说明） |
| 纯文本与转换 | 无「粘贴为纯文本」 | 中（官方未见） |
| 拖出 | 无 | 中 |
| OCR / QR / 识别 | 无 | 中 |
| 同步 / 多设备 | 需 Microsoft 账户或工作账户；可「自动同步我复制的文本」或「手动同步」；**仅文本** | 高（帮助页两种模式均列出） |
| 加密 / 隐私 | 官方未说明本地或云端加密方式 | **未验证** |
| 备份 / 导入导出 | 无 | 中 |
| 主题 / i18n | 无主题选项；界面随系统语言 | 中 |
| 扩展 / 脚本 / CLI / API | 无用户侧扩展（开发者可用 WinRT Clipboard API，但不是用户扩展） | 中 |
| 平台 / 架构 | Windows 11（Win10 已 EOL） | 高 |
| 自动更新 | 随 Windows Update | 高 |
| 价格 | 免费（系统内置） | 高 |

### 2.5 性能与限制

- 安装体积：系统组件，无独立安装包，**不适用/未验证**。
- 内存 / 启动：官方无数据，**未验证**。
- 硬限制（这才是真信息）：**25 条**、**4 MB/条**、**重启即清（固定项除外）**。可信度：**高**（帮助页三处直接陈述）。

### 2.6 优势 / 短板

**优势**
- 零安装、零学习成本、零配置，`Win+V` 已成为 Windows 用户肌肉记忆。
- 与系统深度集成：账户级云同步只需一个开关。
- 「重启清空」在隐私上是默认安全姿态（固定项除外）。

**短板**
- 25 条 + 4 MB 的上限，对开发者（日志、代码片段、大图）几乎是不可用级。
- 无搜索、无标签、无编辑、无批量、无导出——**只能「往前翻」，不能「找回来」**。
- 无 OCR、无格式选择、无跨平台（Windows 生态内）。

### 2.7 对 Clippi 的启示

1. **别在 Win+V 的地盘上竞争，要接管它的溢出需求**：用户的「最近 3 条」需求已被系统满足，Clippi 的价值必须在第 26 条之后——即**检索、组织、找回**。Clippi 现有「搜索 + 标签 + 收藏 + 备注 + OCR」正好对应这个缺口，产品叙事应显式对标「Win+V 装不下的那些」。
2. **快捷键共存**：Clippi 用 `Alt+V` 而非 `Win+V`，这是对的；文档里可以一句话解释「为什么不抢 Win+V」，减少用户困惑。
3. **「重启清空」是个可抄的隐私默认**：Clippi 有本地备份与敏感内容脱敏，但没有「历史默认不跨重启」这类开关。系统用默认值教育了用户，Clippi 可以在设置里提供「保留 N 天 / 只保留固定与收藏」的保留策略（Raycast 也是同一思路，见 §5）。
4. **上限必须是设置项而不是硬顶**：Win+V 的 25 条是它最大的口碑痛点，任何「条数硬上限」都会被直接对比。

---

## 3. Paste（macOS / iOS / iPadOS）

### 3.1 厂商 / 价格 / 许可模式

- 厂商：**Paste Team ApS**（官网版权署名）。
- 许可：**订阅 + 买断并行**，一套授权覆盖 Mac / iPhone / iPad（同一 Apple 账户）。
- 价格（2026-11-28 抓取，USD，不含税；页面正在黑五促销，故以**常规标价**为准）：
  - 月付 **$3.99 / 月**；年付 **$29.99 / 年**（页面按 **$2.49/月**折算，标注「省 37%」）。可信度：**高**（[pasteapp.io/pricing](https://pasteapp.io/pricing) 正文 + 页面 JSON-LD `UnitPriceSpecification`）。
  - Lifetime 买断：定价页结构化数据中存在一个独立 Offer **$89.99**，与页面的「Lifetime / 一次买断、含未来更新」选项对应。可信度：**中**（价格来自官方 JSON-LD，正文未直接印出数字）。
  - 另有 **Setapp 订阅内含**、**Family 方案（仅 App Store，最多 6 人）**、**Team 方案（仅官网）**；学生 / 教育首年 7 折。可信度：**高**（同页 FAQ）；Team 具体单价**未验证**。
  - 试用：**7 天全功能试用**（含同步与全部设备），到期不自动扣费（官网购买路径）。
- 商业姿态：**所有方案功能一致**（App Store / 官网 / Setapp 三处购买功能相同，仅计费方式不同）——没有功能阉割版。

### 3.2 平台与版本节奏

- 平台：macOS、iOS、iPadOS（一个通用购买）。
- 最新版本：**7.1.0，2026-11-16**；最低系统 **26.0**；包体 **158 MB**；支持 **16 种语言**（CS, DA, NL, EN, FR, DE, HE, IT, JA, KO, PL, PT, RU, ES, ZH×2）；App Store 评分 4.2（1365 个评分）。可信度：**高**（Apple iTunes Lookup 官方元数据，`id967805235`）。
- 更新节奏：**无逐版本 changelog**，但官网「Updates」是一条带日期的功能时间线：2026-11-17（Paste Stack 改版）、2026-10-23、2026-09-28（Intelligent Clipboard）、2026-06-02（Paste MCP）、2026-04-29、2026-03-24、2025-12-09（Power Search）、2025-11-04、2025-10-14、2025-09-15（Paste 6 / Liquid Glass）。**约每 4–8 周一个可感知更新**。可信度：**高**（[pasteapp.io/updates](https://pasteapp.io/updates)）。

### 3.3 UI 形态

- **呼出方式**：全局快捷键呼出浮层（默认 `⇧⌘V`，用户可改；官方帮助与更新页多处以此为主入口），菜单栏常驻图标可单击唤起。
- **面板布局（基于官方截图，见 [pasteapp.io/paste-5](https://pasteapp.io/paste-5)）**：
  - 屏幕底部横向悬浮的**宽托盘**，玻璃拟态 / 半透明材质，大圆角；不占满全屏，背景透出桌面。
  - **顶部一行是「搜索 + 分段」**：左侧搜索图标，中间是 Pinboard 切换胶囊（`Clipboard` / `Useful Links` / `Important Notes` / `Email Templates` / `Code Snippets`，每个胶囊带颜色圆点），右侧 `+` 新建 Pinboard、`…` 溢出菜单。
  - **内容区是横向排列的卡片流**：每张卡片顶部有**按类型着色的色带**（Link 绿/蓝、Text 黄、Image 红），色带左侧写类型名、下方写相对时间（`Just now` / `5 minutes ago`），右侧贴**来源 App 图标**；卡片中部是内容预览（链接缩略图、富文本、图片、URL），底部是元数据（字符数 / 尺寸 / 域名）。
  - **Power Search 态（官方博客截图）**：搜索框内直接出现**筛选 token**（如 `Last 7 Days`），结果为更大的卡片网格，图片内命中的文字**用黄色高亮标出**，右上角有列表/网格切换。
- **信息架构**：三层——`Clipboard（历史流）` → `Pinboards（命名的集合）` → `条目`。搜索是全局的，且可被 Pinboard 过滤（2026-03-24 Pinboard Filters）；`Jump to History`（2026-04-29）支持从搜索结果跳到条目在历史流中的原位置。
- **交互模型**：⌘1–9 直贴最近条目；条目 `Space` 预览、预览内可改名 / 固定 / 分享 / 编辑；`⌘N` 新建文本或链接条目；Paste Stack 面板内可**拖拽调序、双击越序粘贴、Paste All（⌃⌥⌘V）、Undo**；`⇧⌘C` 把选中条目组入栈。
- **视觉语言**：Paste 6（2025-09-15）整体重建为 **Liquid Glass**，强调原生材质、大圆角、强类型配色、克制的阴影；不靠边框分隔而靠**色带 + 留白 + 图标**建立层级。可信度：**高**（官方截图目视 + 官方描述）。

### 3.4 能力清单（18 维）

| 维度 | 结论 | 依据 |
|---|---|---|
| 捕获类型 | 文本、链接、图片、文件、颜色；保留富文本 | **高**（MAS 官方描述 + 更新页「color picker」「images as files」） |
| 历史容量 | **无限**（官方描述原文「Unlimited clipboard history across all your devices」） | **高** |
| 搜索 / 筛选 | Power Search：全文搜索、模糊匹配、按**内容类型 / 应用 / 设备 / 日期**筛选、搜索框内联筛选建议、Pinboard 过滤、图片内文字可搜 | **高**（[Power Search 博客](https://pasteapp.io/blog/paste-power-search)） |
| 标签 / 收藏 / 置顶 / 备注 | Pinboard（命名集合，可共享）+ 固定（pin）+ 重命名；**无标签体系、无逐条备注** | **高**（无标签/备注的表述为「官方未见」，中） |
| 批量 / 合并 | 多选批量（iOS 端标题改造提及 multi-select）；**合并**没有「多合一条」，但 Paste Stack 提供**顺序逐条粘贴** | 中（Mac 端多选细节未在官方页明示） |
| 编辑 | 预览内编辑文本 / 链接 / 颜色、改图片方向、`⌘N` 新建条目；富文本可格式化 | **高**（2024-07-24 更新） |
| 快捷键 / 快速面板 | 全局呼出键、`⌘1–9` 直贴、`⇧⌘C` 入栈、`⌃⌥⌘V` 全栈粘贴；快速面板即主面板 | **高** |
| 纯文本与转换 | 「Paste as plain text」；清理后粘贴非其强项（官方未见换行/大小写类转换） | **高**（纯文本模式）；转换类官方未见 |
| 拖出 | 支持把条目拖到其他 App（官方截图与 iPhone Duo 场景均展示拖拽）；图片可按**文件**拖出 | **高** |
| OCR / QR / 识别 | 图片文字识别（Power Search 内可搜、结果内高亮）；iPhone 文档扫描入库；Apple Intelligence 写作工具、Intelligent Clipboard 本地模型**预测下一条** | **高**（更新页 2025-12-09 / 2024-07-24 / 2025-11-04 / 2026-09-28）；QR 识别官方未见（未验证） |
| 同步 / 多设备 | iCloud 同步（Mac / iPhone / iPad）；**共享 Pinboard 协作**（可设查看/编辑权限，2025-05-26） | **高** |
| 加密 / 隐私 | 数据只存设备与**私人 iCloud**、不上厂商服务器；「屏幕共享时隐藏」开关；暂停捕获；跳过密码等敏感内容的规则 | **高**（隐私与屏幕共享控制 2025-10-14；本地库是否加密 **未验证**） |
| 备份 / 导入导出 | 官方未见用户可操作的导出/备份 | **未验证**（倾向无） |
| 主题 / i18n | Liquid Glass 设计、明暗（细节未验证）；**16 种语言** | 语言 **高**（Apple 元数据）；主题细节中 |
| 扩展 / 脚本 / CLI / API | **Paste MCP**（本地 MCP server，供 Claude / Codex 等调用，可搜索历史、创建 Pinboard）；Apple Shortcuts / Siri / iOS 键盘 / 分享扩展；**无 CLI、无插件市场** | **高**（[pasteapp.io/mcp](https://pasteapp.io/mcp)、2026-06-02 更新） |
| 平台 / 架构 | Apple 原生（Apple Silicon 原生支持自 2021-10-16）；最低系统 26.0 | **高**（官方更新页 + Apple 元数据） |
| 自动更新 | App Store 渠道由系统更新；官网下载版更新方式**未验证** | 未验证 |
| 价格 | 订阅 $3.99/月、$29.99/年；买断约 $89.99（中）；7 天试用；Setapp 内含；Family / Team / 教育折扣 | 见 §3.1 |

### 3.5 性能与限制

- **安装体积 158 MB**（Apple 官方元数据，可信度 **高**）。这是四个对象里最大的，与其内置 OCR / 本地模型 / 富媒体渲染相符。
- 内存 / 启动耗时：官方无数据，**未验证**。
- 已知限制（官方口径）：最低系统 **26.0**（老系统直接不可用）；Paste Stack 的撤销只覆盖最近一次入栈/移除；Power Search 的图片文字识别是异步索引，官方未给规模上限（**未验证**）。

### 3.6 优势 / 短板

**优势**
- **交互范式的天花板**：搜索框内联筛选 token、类型色带、来源 App 角标——把「筛」和「搜」合成一个动作，且**状态永远可见**。
- **Pinboard 是「集合」而不是「标签」**：一个条目可进多个板、板可共享协作，商业上直接支撑 Team 方案。
- **产品叙事完整**：从「别丢复制」到「找回来」到「组织」到「给 AI 用」（MCP），四步都在官网有落点。
- 免费试用即全功能，转化路径干净；Setapp 分发降低了获客成本。

**短板**
- **轻量性差**：158 MB + 最低系统 26.0，把「轻」这个卖点让给了别人。
- **转换能力弱**：没有 Clippi 那种「去换行 / 逐行去空白 / 大小写」类清理动作，面向开发者的文本处理不如 ClipboardFusion。
- **无导出 / 备份**：用户数据锁在 iCloud + 应用内，可迁移性差（官方未见导出）。
- 订阅 + 买断 + Setapp + Family + Team **五种购买路径**，理解成本高（官网 FAQ 自身需要 7 条问答解释差异）。
- 部分能力绑定 Apple 生态（Apple Intelligence / iCloud / Universal Clipboard），跨平台为零。

### 3.7 对 Clippi 的启示

1. **抄「筛选 token」，不抄「卡片流」**（P1）。Paste 最有价值的不是玻璃材质，而是**搜索框内把筛选条件渲染成可点的 chip**、且结果里高亮命中。Clippi 已有搜索 + 标签 + 类型 + 时间信息，把 `标签:`、`类型:`、`时间:`、`来源应用:` 做成同样的 token，是**低成本、高感知**的改造。
2. **类型色带 + 来源角标**（P1）。Paste 用颜色 + App 图标让用户「不读字就认出」。Clippi 列表若要提升扫读效率，最省的做法是给条目加**类型色点 + 来源应用角标**，而不是重做布局。
3. **Paste Stack → Clippi 的「合并」应升级为「顺序粘贴队列」**（P2）。Clippi 现有「合并条目」是一次性多合一条，Paste Stack 则是**按序一条一条贴**（尤其适合表单、多字段）、可拖拽调序、可全栈粘贴、可撤销。两者可并存：合并解决「拼成一段」，队列解决「分次填多个框」。
4. **写给 AI 的接口值得优先做**（P2）。Paste MCP 的定位很聪明：把剪贴板历史变成 AI 的「记忆层」，本地运行、用户可控授权。Clippi 是本地优先的开源工具，做 MCP server 的**信任成本比商业竞品更低**，且能形成「Claude / Codex 记得你刚复制过什么」的差异化。
5. **警惕五条购买路径的教训**（P1）：Clippi 免费开源，反而要避免「设置项爆炸」。Paste 用 FAQ 解释自己的定价结构，说明复杂度本身就是成本。

---

## 4. ClipboardFusion（Windows，Binary Fortress）

### 4.1 厂商 / 价格 / 许可模式

- 厂商：**Binary Fortress Software**（官网版权 2007–2026；同厂产品 DisplayFusion / FileSeek / TrayStatus 等）。
- 许可：**Free 版永久免费**（基础功能，个人计算机）+ **30 天 Pro 试用**；Pro 为**终身授权**（官方明示「valid for all future versions (3.x, 4.x, 5.x… etc)」），四档：Standard（按机器）/ Personal（个人不限台数）/ Site / Enterprise。
- 价格（2026-11-28，**站点按访问地区显示 CNY，且正处于黑五促销**，故同时列原价与促销价；不可当作美元价）：Standard 原 ¥127.89 → 促销 **¥85.69/机**；Personal 原 ¥195.20 → **¥130.79**；Site 原 ¥1,339.50 → **¥1,138.57**；Enterprise 原 ¥6,051.30 → **¥5,143.60**。可信度：**高**（[Purchase 页](https://www.clipboardfusion.com/Purchase/) 原文数字），但**币种随地区变化**，报价前必须复核。
- 免费 vs Pro 的切分线（官方口径）：**剪贴板同步**与**更高级的 Trigger 动作**需 Pro；本地历史、置顶、宏、预览浮窗、多数 Trigger 在 Free 版可用。可信度：**高**（[首页](https://www.clipboardfusion.com/) 与 [Compare 页](https://www.clipboardfusion.com/Compare/)）。

### 4.2 平台与版本节奏

- 平台：**Windows 11 / 10（1607+）、Windows Server 2016/2019/2022**，**x86 / x64 / ARM64**。依赖 **.NET 10 Desktop Runtime** 与 **WebView2**（缺失时自动安装）；提供 WinGet 安装。可信度：**高**（[Download 页](https://www.clipboardfusion.com/Download/)）。
- 稳定版：**v6.3，2025-12-20**；安装包 **30.79 MB**（ZIP 33.7 MB / MSI 30.32 MB）。可信度：**高**（同页）。
- 节奏：**稳定版约一年一个功能版本**（6.0 2023-04-12 → 6.1 2023-09-05 → 6.2 2024-12-10 → 6.3 2025-12-20），**beta 线高频**（6.4 从 Beta 7 → Beta 12 集中在 2026-09-17 至 2026-11-19，约 2–4 周一个）。6.4 的主题是 **升级到 .NET 10 + 性能与稳定性**。可信度：**高**（[ChangeLog](https://www.clipboardfusion.com/ChangeLog/)、[首页新闻流](https://www.clipboardfusion.com/)）。
- 版本兼容：6.1 是最后一个支持 Win7/8 的版本；6.0 起要求 Win10 1607+；6.0 曾**重建历史数据库**，降级会丢本地历史与置顶（官方明确警告）。可信度：**高**。

### 4.3 UI 形态

- **呼出方式**：系统托盘常驻 + **全局热键**呼出 Clipboard Manager；托盘右键菜单可直达 History / Pinned / 预览浮窗 / 暂停监听 / 清空。还有「Quick Clipboard History Select」热键：**修饰键 + 0–9 直贴前 10 条**（历史 / 本地置顶 / 在线置顶各一套）。可信度：**高**（[Help](https://www.clipboardfusion.com/Help/)）。
- **面板布局（基于官方 6.2.0 截图目视，[截图页](https://www.clipboardfusion.com/Screenshots/)）**：
  - **窄长竖窗**（官方图为 318×610 量级），标题栏写 `ClipboardFusion Main • ClipboardFusion Pro 6.0`。
  - 顶部一排**图标式分页**：时钟（History）/ 图钉（Pinned）/ 云（Online）/ 扳手（Macros）等，无文字标签。
  - 列表**行首直接印 1–10 序号**（与 0–9 直贴热键对应），条目左侧是类型图标（文本行 / 图片缩略图），右侧是**单行截断**的预览文本；图片条目带 `Image • Microsoft Edge [时间]` 元信息。
  - 底部一条工具行：**过滤输入框 + 垃圾桶（清空当前列表）+ 齿轮（设置）**。
- **窗口形态可配（少见的能力）**：可设为**像右键菜单**（在光标处弹出、选完即关）或**常驻 widget**（固定位置浮在其他窗口上），还能**吸附显示器边缘**；可选是否在任务栏显示（影响 Alt+Tab）。可信度：**高**（[Features/Manager](https://www.clipboardfusion.com/Features/Manager/)）。
- **信息架构**：五个并列列表——`History` / `Local Pinned` / `Online Recent` / `Online Pinned` / `Macros`，各自可单独启用或隐藏（「No lists are enabled」为空态提示）。
- **交互模型**：`F2` 编辑、`Delete` 删除、`App 键 / Shift+F10` 上下文菜单、`Tab` 在列表与过滤框之间移动；条目右键菜单含 Pin/Unpin、Edit、**Edit Name**、Copy to Clipboard、**Save Image to File**、**Type Text（向活动窗口打字）**、Run Macro、Run Triggers、Sync、Remove、**Move Up/Down（手动排序）**、Open in Browser。
- **视觉语言**：**Win32 原生控件风**——系统字体、平直灰底、几乎无圆角与阴影、无动效；信息密度极高，观感接近「系统管理工具」而非现代消费级应用。可信度：**高**（截图目视）。

### 4.4 能力清单（18 维）

| 维度 | 结论 | 依据 |
|---|---|---|
| 捕获类型 | 文本 / 富文本（HTML）/ 图片 / 文件；**Full Unicode**；图片本地存储 | **高**（Compare 页能力项） |
| 历史容量 | **可配置**「Maximum number of items in Clipboard History」（官方未给默认值与上限）；本地置顶条数同样可配；在线 Recent / Pinned 各**最多 75 条** | 容量可配 **高**；默认值与上限 **未验证**；75 条 **高**（Help） |
| 搜索 / 筛选 | Manager 底部**过滤框**（子串过滤）；无结构化筛选（类型/日期/应用） | **高**（Help + 截图）；结构化筛选官方未见 |
| 标签 / 收藏 / 置顶 / 备注 | **置顶（Local Pinned / Online Pinned）+ 改名**；**无标签、无收藏、无备注** | **高**（右键菜单项清单） |
| 批量 / 合并 | 单条 Move Up/Down；各列表可整表清空（可开启确认）；**无多选、无合并** | **高**（Help「Clear the focused list」；多选官方未见） |
| 编辑 | 条目编辑（Edit）、改名（Edit Name）、图片**另存为文件** | **高** |
| 快捷键 / 快速面板 | 全局热键 + **0–9 直选前 10 条**（三套列表各自可配修饰键）+ 宏热键 + Trigger 热键；窗口可为「光标处右键菜单式」 | **高** |
| 纯文本与转换 | **最强项**：Scrub（去格式、去首尾空白、去 HTML 标签、文本匹配替换）+ **Triggers** 管线（等待、通知、播声音、去非文本格式、设置输出文本、按单次/双击复制触发…）+ **C# / VB.NET 宏** | **高**（首页、Compare、Help 的 Code Editor 章节） |
| 拖出 | 可拖动条目（含图片拖到图像编辑器，见 changelog 修复项） | 中（由 changelog 修复项反推，非功能页明示） |
| OCR / QR / 识别 | **无** | 中（官方未见） |
| 同步 / 多设备 | Binary Fortress 账户；在线列表与**宏**同步；移动端 App（Android / iOS / Windows UWP）；传输 **256-bit 加密** | **高**（[Features/Syncing](https://www.clipboardfusion.com/Features/Syncing/)） |
| 加密 / 隐私 | 同步链路 256-bit 加密（官方明示）；**本地历史数据库是否加密：未验证**；Ignore Programs / Application Exceptions（按应用、按格式不进历史）；托盘图标显示「已暂停」；清空需确认 | 同步加密 **高**；本地加密 **未验证** |
| 备份 / 导入导出 | **Export Settings → .REG / Restore Settings**；宏可导出为 `.cfmacro` 并在其他机器导入；历史数据库位置可改（不参与同步） | **高**（Help） |
| 主题 / i18n | **深/浅色主题**（6.0 起）；**28 种语言**（含简体与繁体中文） | **高**（ChangeLog、[Languages](https://www.clipboardfusion.com/Languages/)） |
| 扩展 / 脚本 / CLI / API | **C#/VB.NET 宏 + Triggers + 社区宏库**；企业可用**注册表策略禁用宏**（`MacrosEnabled`）；**无 CLI、无外部 API** | **高**（Help / ChangeLog） |
| 平台 / 架构 | Windows x86/x64/ARM64 + Server；**.NET 10 + WebView2** 依赖 | **高** |
| 自动更新 | 可自动检查更新；**一键安装 / 退出时安装仅 Pro**，Free 版仅提示并跳下载页 | **高**（Help 的 Update 章节） |
| 价格 | Free 永久免费；Pro 终身 ¥85.69 起（促销价/地区化）；30 天试用 | 见 §4.1 |

### 4.5 性能与限制

- **安装包 30.79 MB**（官方，**高**）——但这是**安装器**体积，实际占用还要叠加 **.NET 10 Desktop Runtime + WebView2**（两者缺失时自动安装），真实磁盘占用显著大于 30 MB（具体数值 **未验证**）。
- 内存 / 启动：官方无公开数字，**未验证**。但 ChangeLog 提供了一个**间接信号（可信度：中）**：5.9.1「更频繁地强制 GC 以改善内存占用」、6.0「历史数据库改为每月 vacuum 而非每次启动」、Help 的 Troubleshooting 里保留「Force Memory Cleanup」「Enable Memory Profiling」入口——说明**内存与数据库维护长期是它的负担项**。
- 硬限制：在线列表各 75 条（官方）；本地条数上限取决于设置值（未验证）。

### 4.6 优势 / 短板

**优势**
- **能力面最宽**：宏（真代码）+ 触发器管线 + 三套快捷键直选 + 窗口形态可配 + 移动端同步，几乎覆盖「高级 Windows 用户」的全部想象。
- **终身授权**，一次性付费心智明确，企业可 Site/Enterprise 授权、可注册表策略管控。
- **本地可控**：历史库可迁到任意目录、可导出 `.REG` 备份、可暂停监听、可按应用排除。
- **28 种语言**，本地化投入在该品类里罕见。

**短板**
- **观感止损**：Win32 原生控件、无圆角无动效、图标式分页无标签，和 Windows 11 的 Fluent 语言明显脱节；窄长竖窗信息密度过高。
- **重依赖**：.NET + WebView2，安装器 30 MB 只是门槛，运行时要另装；对「轻量」敏感的用户直接劝退。
- **无搜索的结构化能力**：只有子串过滤，没有类型/应用/日期筛选；**无标签、无备注、无多选、无合并**——在「组织」维度上明显弱于 Paste。
- **无 OCR / QR**：截图内容仍是死数据。
- **稳定版一年一更**：新能力要等 beta 线，普通用户拿不到。

### 4.7 对 Clippi 的启示

1. **「0–9 直贴前 N 条」是低成本高价值功能**（P0）。它把「找第 7 条」从「呼出 + 移动 + 回车」压成一次组合键，且实现成本极低（Clippi 已有列表序与快捷键框架）。这是 ClipboardFusion 最该被抄的一条。
2. **窗口形态参数化**（P2）：右键菜单式（光标处弹出、选完即关）/ 常驻 widget / 边缘吸附。Clippi 已有「快速窗口不抢焦点」，再加「不抢焦点 + 光标处弹出」的轻量模式，能覆盖「连续粘贴」场景，且不必新写一套 UI。
3. **设置备份/迁移是信任功能**（P1）：ClipboardFusion 用 `.REG` + `.cfmacro` 解决「换机/重装」，Clippi 已有本地备份恢复，但**宏/脚本类资产无导出**（目前也未做宏）——如果未来做「清理规则/正则替换」，规则必须可导出。
4. **把「转换」做成可命名、可复用的管线，而不是一堆按钮**（P2）：ClipboardFusion 的 Scrub + Triggers 说明用户愿意为「自动处理」付钱；Clippi 现有「清理后粘贴（去换行/去空白/大小写）」是单次动作，可演进为「保存为一条规则，按应用或按扩展名自动应用」。
5. **警惕两条红线**（P0/P1）：**绝不要 .NET/WebView2 式的重依赖**（Clippi 用 Rust + 原生 GPUI 正是它的相对优势，宣传上应明确体积对比）；**不要把「稳定版一年一更」当节奏**，Clip 类工具的用户对更新感知极强。
6. **反面教材：功能可配 ≠ 好用**。ClipboardFusion 五个列表 + 三套快捷键 + 十几个设置页，学习曲线陡；Clippi 若增加能力，应坚持「默认路径只有一条，进阶能力藏在设置里」。

---

## 5. Raycast Clipboard History

### 5.1 厂商 / 价格 / 许可模式

- 厂商：Raycast（官网未在抓取页面明确法人全称，**未验证**）。
- 许可：**个人免费 + Pro 订阅 + Teams / Enterprise**。
  - **免费**：所有内置功能（含剪贴板历史）可用，但**剪贴板历史保留 3 个月**。
  - **Pro**：**无限剪贴板历史**、**Cloud Sync**、自定义主题、AI（含每月 credits）、听写、翻译等。
  - **Teams**：含「Clipboard History Control」等管理策略（可集中管控剪贴板历史）、共享命令/片段。
  - Pro 具体金额：抓取到的定价页正文未直接给出数字（页面以能力表为主），**未验证**；学生可申请 5 折。
  - 可信度：**高**（[pricing 页能力表](https://www.raycast.com/pricing)：`Clipboard History Size` 行 Free=3 months / Pro=Unlimited）；价格数字 **未验证**。

### 5.2 平台与版本节奏

- 平台：**macOS + Windows**（+ iOS App）。Windows 版官网标注 **v2.14.1.0、Windows 10+、可通过 WinGet 安装**，且**与 macOS 版本号对齐**（[raycast.com/windows](https://www.raycast.com/windows)）。
- 最新版本：**macOS v2.14（2026-11-27）**。
- 节奏：**约每周一个小版本**——官方 changelog 可见 2026-09-28 `v2.5` → 10-05 `2.6` → 10-09 `2.7` → 10-16 `2.8` → 10-22 `2.9` → 10-28 `2.10` → 11-04 `2.11` → 11-13 `2.12` → 11-18 `2.13` → 11-27 `2.14`。可信度：**高**（[changelog](https://www.raycast.com/changelog)）。
- 下载包体：**158,652,241 字节 ≈ 151 MiB**（2026-11-28 对 `raycast.com/download` 发 HEAD，返回 `Content-Length`）。可信度：**高**；该链接是否按架构分发（universal vs arm64）**未验证**。

### 5.3 UI 形态

- **呼出方式**：**命令面板（Root Search）**——全局热键打开浮层命令面板，输入即过滤；`Clipboard History` 是其中一个 command，可为其设置**别名（alias）或独立热键**直达。可信度：**高**（[manual](https://manual.raycast.com/clipboard-history)）。
- **面板布局（官方手册描述，无官方截图可引）**：顶部**搜索栏**；左侧**结果列表**（可输入过滤）；右侧**详情视图**（完整内容 + 元数据）；`⌘K` 唤起 **Action Panel**（动作列表）。这是 Raycast 全产品统一的「搜索栏 + 列表 + 详情 + 动作面板」四区结构，剪贴板不例外。**具体视觉细节（材质、圆角、配色）未验证**——它随 Raycast 主题系统与 Pro 自定义主题变化。
- **信息架构**：**扁平**——一条历史流 + 类型过滤（`⌘P`：Text / Images / Files / Links / Emails / Colors）+ 置顶条目（置顶不参与删除）。**没有 collection / Pinboard 概念**（对照 Paste 的三层结构，Raycast 只有一层）。
- **交互模型**（官方手册完整列出，**高**）：`↵` 粘贴 / 复制；`⌘K` 动作面板；`⌘⇧P`（页面另一处写作 `⌘.`）置顶；`⌘P` 类型过滤；`⌃X` 删除单条；`⌃⇧X` 删除全部；`⌘O` 打开链接；`⌘E` 重命名；动作面板内含 **Paste as Plain Text / Paste as PNG / Copy to Clipboard / Share… / Copy Text from Image / Copy Text from QR Code / Send to AI Chat / Edit Content / Save as Snippet / Delete Entries…（按 5/15/30 分钟、1/24 小时时间窗批量删）**。
- **视觉语言**：深浅色 + 可自定义主题（Pro 的 Theme Studio：背景/渐变色、主色、辅助色，实时预览，可复制为 URL 分享）。可信度：**高**（[Themes 手册](https://manual.raycast.com/themes)）。

### 5.4 能力清单（18 维）

| 维度 | 结论 | 依据 |
|---|---|---|
| 捕获类型 | 文本、图片、文件、链接、邮箱、**颜色**；**保存复制时的每一种原始格式** | **高**（手册「Raycast saves every original format you copied」） |
| 历史容量 | 按**保留时长**而非条数：免费 **3 个月**；Pro 可选 6 月 / 1 年 / **无限**（且 Pro 需手动把设置切到 Unlimited，不自动生效） | **高**（手册 + pricing） |
| 搜索 / 筛选 | 按名称搜索 + `⌘P` 按**类型**过滤（Text/Images/Files/Links/Emails/Colors）；**无按应用/日期筛选**（对照 Paste 明显更弱） | **高** |
| 标签 / 收藏 / 置顶 / 备注 | **置顶 + 重命名**；无标签、无收藏、无备注 | **高**（动作清单） |
| 批量 / 合并 | **按时间窗批量删除**（5/15/30 分钟、1/24 小时）+ 全删；**多文件同时复制会合并为一条**（非用户主动合并）；**无多选、无合并成一条** | **高** |
| 编辑 | `Edit Content`（文本/链接/颜色快速编辑）；`Save as Snippet` 转为片段 | **高** |
| 快捷键 / 快速面板 | 全局热键/别名直达命令；`↵` 粘贴（可选「Paste to Active App」或「Copy to Clipboard」作为主动作）；**Paste Sequentially**（顺序粘贴，含 30s/1min/3min 超时与「粘贴后加换行」） | **高** |
| 纯文本与转换 | `Paste as Plain Text`、`Prefer pasting as plain text`（全局默认）、`Paste as…`（rich/plain/RTF/HTML）、`Paste as PNG` | **高** |
| 拖出 | 官方手册未列「拖出」动作 | **未验证**（倾向无） |
| OCR / QR / 识别 | **自动 OCR 可选**（开启后自动识别图片文字使其可被搜索；**Fast / Accurate 两档**，明确标注 CPU 取舍）；**Copy Text from QR Code**；Universal Clipboard 条目可入库 | **高** |
| 同步 / 多设备 | **Cloud Sync 仅 Pro**；Universal Clipboard（同 Apple 账户跨设备复制）；「立即保存来自 iPhone/iPad 的条目」需手动开 | **高** |
| 加密 / 隐私 | **本地硬盘加密存储**（官方明示「encrypted on your local hard drive」「can only be read by you」）；**默认忽略密码管理器与临时数据**；**Disabled Applications** 列表（默认含 Passwords、Keychain Access）；有企业侧「Clipboard History Control」 | **高** |
| 备份 / 导入导出 | **Export Settings & Data → 单个 `.rayconfig`**，含 **11 类数据（含 Clipboard History）**，**口令加密（≥8 字符）**；Pro 可**定时导出**（每日/每周） | **高**（[Import & Export 手册](https://manual.raycast.com/import-export)） |
| 主题 / i18n | 明/暗分别设主题 + Theme Studio 自定义（Pro）；**界面多语言支持未验证**（有 Region 设置，主要用于计算器/格式本地化） | 主题 **高**；i18n **未验证** |
| 扩展 / 脚本 / CLI / API | **TypeScript 扩展 API + Store**（数千扩展）、**Script Commands**、深链、**Raycast MCP Server**、**Ask Clipboard**（AI 扩展，可自然语言检索/修改历史）；官方有 CLI 用于扩展开发（对外 CLI 能力未验证） | **高**（manual 导航与 MCP 相关条目） |
| 平台 / 架构 | macOS + Windows（Win10+，WinGet）；包体约 **151 MiB**；原生 vs Electron **未验证** | 平台/体积 **高** |
| 自动更新 | 内置更新（官方页面未见细节） | **未验证** |
| 价格 | 免费（3 个月历史）；Pro 解锁无限历史 + 云同步 + AI（金额未验证）；Teams/Enterprise | 见 §5.1 |

### 5.5 性能与限制

- **下载包体 158,652,241 B ≈ 151 MiB**（官方下载链路 HEAD，**高**）。这是「启动器 + 全功能」的体量，剪贴板只是其中一小块。
- 内存 / 启动：官方无数据，**未验证**。官方产品页的「optimized / minimal impact on system resources」属营销表述，**低**。
- 已知限制（官方口径）：免费版历史仅 **3 个月**；OCR 的 Accurate 模式**明确更高 CPU**；`Prefer pasting as plain text` 是全局开关而非按次选择。

### 5.6 优势 / 短板

**优势**
- **工程与节奏**：约每周一版、macOS/Windows 版本号对齐，说明其发布管线和跨平台抽象成熟。
- **格式保真做得最彻底**：保存所有原始格式 + `Paste as…` 切换，开发者/设计师体感最强的一条。
- **隐私默认值到位**：本地加密、默认排除密码管理器/钥匙串、可加禁用应用清单。
- **可迁移性强**：加密的 `.rayconfig` 单文件导出（含剪贴板历史）+ Pro 定时备份，极少见。
- **生态杠杆**：剪贴板历史可被 Script Commands / 扩展 / MCP / AI 复用，天然获得「自动化」延展。

**短板**
- **剪贴板被当付费墙抓手**：历史保留时长是最基础的诉求，却被切成 3 个月门槛。
- **组织能力弱**：无标签、无 collection、无应用/日期筛选、无多选——比 Paste 少一整层结构。
- **无独立形态**：必须打开命令面板，没有「常驻列表窗口」；对「鼠标浏览型」用户不友好。
- **重**：151 MiB 的启动器，只为剪贴板装它不划算。
- **强绑定自身生态**：不用 Raycast 的人不会为它的剪贴板历史迁移。

### 5.7 对 Clippi 的启示

1. **「格式保真 + Paste as…」应作为 P0 补齐**（P0）。Raycast 的 `Paste as Plain Text` / `Paste as…（rich/plain/RTF/HTML）` / `Paste as PNG` 是开发者最高频的诉求；Clippi 目前只有「清理后粘贴」，没有「保留原格式但按需降级」。GPUI 侧需要保留多格式 representation，这是数据结构层的改动，越晚做越贵。
2. **「默认排除密码管理器」是隐私底线，不是加分项**（P0）。Raycast 默认禁用 Passwords / Keychain Access 并允许加更多；Clippi 有「敏感内容预览脱敏」，但**采集侧**是否默认跳过密码管理器需要明确（见 Clippi 设置页现状）。建议默认列表 + 白名单两项都做。
3. **加密的可迁移导出**（P1）：`.rayconfig`（口令加密、含全部数据）比 Clippi 现在的本地备份更「敢给用户」。Clippi 是开源工具，做「可加密、可校验、可跨平台恢复」的导出，是差异化而非跟随。
4. **OCR 的两档策略值得抄**（P1）：Raycast 把 OCR 明确定义为 **Fast（低 CPU）/ Accurate（高 CPU）** 并让用户选，还允许完全关闭。Clippi 已有 OCR，缺的是**成本可见的开关**（对轻量工具尤其重要）。
5. **「顺序粘贴」是 Raycast 与 Paste 的共识**（P2）：两家都独立做了顺序粘贴队列，说明这是真实高频需求；Clippi 的「合并 + 分隔符」解决静态拼接，还缺「逐条流式粘贴」。
6. **不要学它的付费墙位置，但要学它的诚实标注**（P1）：Raycast 在手册里明写「Pro 需手动把保留期切到 Unlimited，不会自动生效」「Accurate 模式 CPU 更高」——**把取舍写进文档**，比藏在设置里更建立信任。

---

## 6. 统一功能矩阵

> ● 完整支持 ｜ ◐ 部分支持或需变通 ｜ ○ 无（官方未提供） ｜ ? 未验证
> 数据均来自 2026-11-28 的官方页面，逐项依据见上文各产品的「能力清单」。

| # | 能力维度 | Win+V | Paste | ClipboardFusion | Raycast |
|---|---|---|---|---|---|
| 1 | 捕获类型 | ◐ 文本/HTML/位图 | ● 文本/链接/图片/文件/颜色 | ● 文本/富文本/图片/文件 | ● 文本/图片/文件/链接/邮箱/颜色 |
| 2 | 历史容量 | ○ **硬顶 25 条 / 4 MB** | ● 无限 | ◐ 条数可配；在线各 75 | ◐ 免费 3 个月；Pro 无限 |
| 3 | 搜索 / 筛选 | ○ 无 | ● 全文 + 类型/应用/设备/日期 + 图片内文字 | ◐ 仅子串过滤 | ◐ 搜索 + 类型过滤 |
| 4 | 标签 / 收藏 / 置顶 / 备注 | ◐ 仅置顶 | ◐ Pinboard + 置顶 + 改名 | ◐ 置顶 + 改名 | ◐ 置顶 + 重命名 |
| 5 | 批量 / 合并 | ○ | ◐ 多选 + Stack 顺序粘贴 | ○ 仅整表清空 | ◐ 时间窗批量删；多文件自动合一条 |
| 6 | 编辑 | ○ | ● 文本/链接/颜色/图片 | ● 条目编辑 + 改名 | ◐ 文本/链接/颜色 |
| 7 | 快捷键 / 快速面板 | ◐ 仅 `Win+V` | ● 全局键 + ⌘1–9 + Stack | ● 全局键 + 0–9 ×3 套 + 窗口形态可配 | ● 全局键/别名 + 动作面板 |
| 8 | 纯文本与转换 | ○ | ◐ Plain text | ● Scrub + Triggers + C#/VB 宏 | ● Paste as rich/plain/RTF/HTML/PNG |
| 9 | 拖出 | ○ | ● | ◐（changelog 反推） | ? |
| 10 | OCR / QR / 识别 | ○ | ● OCR（可搜）+ 文档扫描 + 本地预测 | ○ | ● OCR（快/准两档）+ QR |
| 11 | 同步 / 多设备 | ◐ 仅文本，需 MS 账户 | ● iCloud + 共享 Pinboard | ● 账户同步 + 移动 App | ◐ Cloud Sync（Pro） |
| 12 | 加密 / 隐私 | ? | ◐ 不上厂商服务器 + 屏幕共享隐藏；本地加密 ? | ◐ 同步 256-bit；本地加密 ? | ● 本地加密 + 默认排除密码管理器 |
| 13 | 备份 / 导入导出 | ○ | ○（官方未见） | ● `.REG` 设置备份 + `.cfmacro` | ● 加密 `.rayconfig` + 定时备份（Pro） |
| 14 | 主题 / i18n | ○ 随系统 | ○ 16 语言 / Liquid Glass | ● 明暗 + **28 语言** | ◐ 主题强（Pro 可自定义）/ i18n ? |
| 15 | 扩展 / 脚本 / CLI / API | ○ | ◐ MCP + Shortcuts（无 CLI） | ● 宏/触发器 + 注册表策略（无 CLI） | ● 扩展 API + Store + MCP + AI |
| 16 | 平台 / 架构 | ○ Windows（Win10 EOL） | ○ Apple 原生，最低 26.0，158 MB | ○ Windows + .NET 10/WebView2，30.79 MB | ● macOS + Windows，~151 MiB |
| 17 | 自动更新 | ● 随系统 | ? | ●（一键装仅 Pro） | ? |
| 18 | 价格 | ● 免费 | ◐ $3.99/月、$29.99/年、约 $89.99 买断 | ◐ Free + 终身 Pro（¥85.69 起，地区化） | ◐ Free（3 个月历史）/ Pro 付费 |

**读矩阵的三条结论**

1. **「组织」是全场空位**：四家在「标签 / 收藏 / 备注」上全部只有 ◐ 甚至 ○——最强也只是 Pinboard（Paste）或置顶（其余三家）。Clippi 已同时具备**标签 + 收藏 + 置顶 + 备注**，这是它在功能矩阵上**唯一全面领先的一行**，应作为对外叙事的一等公民。
2. **「格式保真 + 转换」两极分化**：ClipboardFusion（宏/管线）与 Raycast（Paste as…）都很强，Paste 只做纯文本，Win+V 完全没有。Clippi 的「清理后粘贴」已覆盖一半，缺「按需保留原格式」的另一半。
3. **「备份 / 导出」被低估**：只有 ClipboardFusion 与 Raycast 做，且 Raycast 做成**加密单文件**。这一行是「用户敢不敢把数据交给你」的直接体现，对开源工具尤其加分。

---

## 7. 对 Clippi 的行动清单（按优先级）

> 只列能从本次取证直接推导的项，且都以 Clippi 现有架构（`src/core` / `src/services` / `src/platform` / `src/ui`）为前提。

**P0（差距最痛、竞品已证明是刚需）**

1. **多格式保留 + 「粘贴为…」**：条目保存原始 formats（rich / plain / RTF / HTML / PNG），粘贴时可选择降级。依据：Raycast §5.6、Paste 保留富文本、ClipboardFusion 保留 HTML。数据结构层改动，越早越便宜。
2. **0–9 直贴前 N 条**：列表序号 + 「修饰键 + 数字」直贴，历史 / 置顶两套。依据：ClipboardFusion §4.3/4.7。
3. **采集侧默认排除密码管理器 / 密码框**：默认清单 + 用户可加。依据：Raycast §5.4「Disabled Applications 默认含 Passwords、Keychain」；Clippi 目前只做「预览脱敏」，采集侧缺口。
4. **保留策略可配**（按天数 / 只留固定与收藏 / 永不清理）。依据：Win+V 的「重启清空」被当默认安全姿态，Raycast 把保留时长做成产品线。

**P1（体验与信任的差异化）**

5. **搜索框内联筛选 token**（`标签:` / `类型:` / `时间:` / `来源应用:` + 结果高亮命中）。依据：Paste Power Search §3.3。
6. **条目类型色点 + 来源应用角标**。依据：Paste 卡片色带 + App 图标。
7. **加密的可迁移导出**（单文件、口令保护、含设置与历史，可校验）。依据：Raycast `.rayconfig` §5.4；对照 ClipboardFusion 的 `.REG`。
8. **OCR 成本档位**（关闭 / 快速 / 精确）+ 明确标注 CPU 取舍。依据：Raycast §5.4。
9. **窗口形态参数化**：不抢焦点快速窗口（已有）+ 光标处轻量模式 + 边缘吸附。依据：ClipboardFusion §4.3。

**P2（下一步差异化）**

10. **顺序粘贴队列**（拖拽调序、逐条粘贴、全队列粘贴、撤销）。依据：Paste Stack §3.3、Raycast Paste Sequentially §5.4。
11. **顺序/规则化文本处理**：把「去换行 / 去空白 / 大小写」从单次动作升级为**可命名、可导出的规则**，并可绑定应用。依据：ClipboardFusion Scrub + Triggers §4.4。
12. **本地 MCP server**（让 AI 工具检索剪贴板历史，用户可控授权）。依据：Paste MCP §3.4；开源 + 本地优先在信任上更有优势。
13. **智能推荐下一条**（可选、本地模型、默认关闭）。依据：Paste Intelligent Clipboard §3.4；注意其前提是 Apple Intelligence，Windows 侧需另找模型，成本高，故列 P2。

**明确「不要做」的三件事**

- **不要在默认界面堆功能**：ClipboardFusion 五个列表 + 三套快捷键 + 十几个设置页是最直接的反面样本。
- **不要把基础能力做成付费墙**（Clippi 本身免费，但不要在设置里埋「高级功能」的伪门槛）：Raycast 用保留时长做墙，用户口碑上是有代价的。
- **不要引入重运行时**：.NET + WebView2 让 ClipboardFusion 的 30 MB 安装器实际不轻；Clippi 的 Rust + GPUI 是明确的相对优势，宣传上应当量化（对比 §3.5 的 158 MB、§5.5 的 151 MiB）。

---

## 8. 证据 URL 清单（全部 2026-11-28 访问）

### Windows 11 剪贴板历史

| # | URL | 用途 |
|---|---|---|
| 1 | https://support.microsoft.com/en-us/windows/using-the-clipboard-in-windows-c436501e-985d-1c8d-97ea-fe46ddf338c6 | 25 条上限、4 MB、文本/HTML/Bitmap、重启清空（固定项除外）、同步两种模式、清除路径、Win+V 启用、Win10 已于 2025-10-14 EOL |

### Paste

| # | URL | 用途 |
|---|---|---|
| 2 | https://pasteapp.io/pricing | 订阅/买断/试用/Setapp/Family/Team、JSON-LD 价格（3.99/月、29.99/年、89.99 Offer） |
| 3 | https://pasteapp.io/updates | 功能时间线与节奏（Power Search、Paste Stack、MCP、Intelligent Clipboard、Liquid Glass…） |
| 4 | https://pasteapp.io/blog/paste-power-search | Power Search 的筛选维度、图片内文字检索与高亮 |
| 5 | https://pasteapp.io/mcp | 本地 MCP server 的定位与授权模型 |
| 6 | https://pasteapp.io/paste-5 | 共享 Pinboard、协作、5.0 发布 |
| 7 | https://pasteapp.io/teams | Team 方案（价格未取到） |
| 8 | https://itunes.apple.com/lookup?id=967805235&country=us | 版本 7.1.0 / 2026-11-16 / 158 MB / minOS 26.0 / 16 语言 / 评分 / 官方功能描述 |
| 9 | https://pasteapp.io/ | 官方主视觉截图（底部托盘、Pinboard 胶囊、卡片流） |

### ClipboardFusion

| # | URL | 用途 |
|---|---|---|
| 10 | https://www.clipboardfusion.com/ | 免费/Pro 切分、宏/触发器/同步/256-bit 加密、新闻流（6.4 Beta 12，2026-11-19） |
| 11 | https://www.clipboardfusion.com/Compare/ | Free vs Pro 能力表 |
| 12 | https://www.clipboardfusion.com/Purchase/ | 四档授权与促销价（CNY）、终身授权定义 |
| 13 | https://www.clipboardfusion.com/Download/ | v6.3 / 2025-12-20 / 30.79 MB / Win 版本与架构 / .NET 10 + WebView2 / WinGet |
| 14 | https://www.clipboardfusion.com/ChangeLog/ | 版本节奏、.NET 8→10、数据库/GC/内存相关改动、6.1 为最后支持 Win7/8 |
| 15 | https://www.clipboardfusion.com/Help/ | 设置项全量（历史条数、置顶条数、数据库位置、0–9 热键、导出/恢复 .REG、自动更新 Pro 限定） |
| 16 | https://www.clipboardfusion.com/Features/Manager/ | 窗口三种形态（右键菜单式 / widget / 边缘吸附）、键盘导航、右键菜单动作 |
| 17 | https://www.clipboardfusion.com/Features/Syncing/ | 同步、256-bit、移动端 App、在线列表 75 条上限 |
| 18 | https://www.clipboardfusion.com/Languages/ | 28 种语言 |
| 19 | https://www.clipboardfusion.com/Screenshots/ | 官方截图（6.2.0），UI 形态与视觉语言判断依据 |
| 20 | https://images.binaryfortress.com/ClipboardFusion/Screenshots/6.2.0/clipboardmanager-history.jpg | Clipboard Manager 主窗口截图（窄长竖窗、1–10 序号、底栏过滤） |

### Raycast

| # | URL | 用途 |
|---|---|---|
| 21 | https://www.raycast.com/core-features/clipboard-history | 捕获类型、置顶、按键、本地加密、3 个月保留、Universal Clipboard |
| 22 | https://manual.raycast.com/clipboard-history | 完整动作清单、设置项、保留期档位、OCR 两档、Disabled Applications、Paste Sequentially、Ask Clipboard |
| 23 | https://www.raycast.com/changelog | v2.14（2026-11-27）与近 10 个版本的日期（约每周一版） |
| 24 | https://www.raycast.com/changelog/windows | Windows 线 changelog 入口（版本对齐） |
| 25 | https://www.raycast.com/pricing | 能力表：Clipboard History Size 3 months / Unlimited，Cloud Sync 属 Pro |
| 26 | https://manual.raycast.com/import-export | `.rayconfig` 11 类数据、口令加密、定时导出（Pro） |
| 27 | https://manual.raycast.com/themes | Theme Studio、明/暗分别设主题 |
| 28 | https://www.raycast.com/windows | Windows 版 v2.14.1.0 / Windows 10+ / WinGet |
| 29 | https://www.raycast.com/download | HTTP HEAD 读到 `Content-Length: 158652241`（约 151 MiB） |

### 平台元数据

| # | URL | 用途 |
|---|---|---|
| 30 | https://itunes.apple.com/ | Apple 官方 Lookup 元数据接口（Paste 版本/体积/语言/最低系统） |

---

## 9. 未验证与存疑清单（写报告/对外引用时请保留这些标注）

1. **四家的内存占用与启动耗时**：官方均无公开数字，本轮也无第三方基准可引（web 搜索不可用）。**任何「轻/重」的量化对比都不能引用具体 MB 数**。
2. **Win+V 的面板视觉与布局细节**：Microsoft 帮助页只描述了「顶部全部清除」与「条目 …→删除」两处结构，弹出位置、卡片形态、是否分组均未描述；本轮未能取得官方截图（帮助页图片路径 404）。
3. **ClipboardFusion 本地历史是否加密**：官方只明示「同步链路 256-bit 加密」；本地数据库加密**未见说明**。同一处存的还有「历史条数默认值与上限」「本地置顶条数上限」。
4. **ClipboardFusion 的拖出能力**：由 changelog 的两条修复项（「图片拖动到图像编辑器窗口」「图片拖拽」）反推，非功能页明示。
5. **Paste 的 Lifetime 价格 $89.99**：来自定价页 JSON-LD 的独立 Offer，正文未直接印出；**可信度中**。Team 方案单价、官网下载版自动更新方式亦未验证。
6. **Paste 的本地库加密 / 导出能力**：官方口径是「数据只在设备与私人 iCloud」，未提本地加密与用户导出；按「官方未见」处理，不等于「确认没有」。
7. **Paste 的 Mac 端多选批量细节**：官方更新页只在 iOS 语境提 multi-select，Mac 端未明示。
8. **Raycast Pro 的具体金额**：定价页正文以能力表为主，抓取文本中未见数字；学生 5 折、无「不含 AI 的 Pro」等政策来自 FAQ，可信度高但价格缺失。
9. **Raycast 的拖出、i18n、自动更新、原生/Electron 架构**：官方手册与页面均未明示。
10. **Raycast Windows 版的 Clipboard History 完整度**：Windows 产品页与 changelog 存在，但**未单独核实** Windows 上的剪贴板历史是否具备 macOS 等价的全部设置项（OCR、Universal Clipboard 等平台专属项必然不同）。
11. **ClipboardFusion 截图时效**：官方截图页仍是 6.2.0，稳定版已 6.3（6.4 在 beta）；UI 判断以 6.2.0 为准。
12. **Paste 的促销与价格波动**：抓取时页面正处于黑五 5 折，本文引用的是页面显示的**常规标价**与 JSON-LD 值；实际结算价可能因地区/促销而变。

---

*文档范围：仅本文件。调研过程中的原始抓取结果保存在系统临时目录（`%TEMP%\clipcomp\`），未写入仓库；文中未引用任何剪贴板真实内容，也无用户数据。*
