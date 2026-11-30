# 功能现状盘点 · Clippi v0.6.0（features-current）

> **基线**：`wait` @ `7cdd108`（`wait: 发布 0.6.0`，`Cargo.toml` = 0.6.0）
> **盘点日期**：2026-11-28
> **方法**：只读源码取证（`src/**`）+ 版本日志（`RELEASES.md`）+ README。未启动 GUI、未修改任何代码/配置/数据。
> **证据等级**：沿用 [`00-scope-and-method.md`](../00-scope-and-method.md) §3.2 的 A/B/C/D 口径；本文件绝大部分为 **B（源码可核验）**，运行时观感类结论标 **D（推断）**，未经本机执行的一律标「未验证」。
> **平台说明**：按 `AGENTS.md` §6.6，macOS 专属代码在本仓库约定为「未实测」；本文件涉及 macOS 行为的条目均标注代码存在但未运行验证。

---

## 0. 一句话结论

Clippi v0.6.0 是一个**功能面已经相当完整、但扩展面为零**的原生剪贴板管理器：捕获/检索/粘贴/OCR·QR/多后端同步/中转站/备份这条主链齐备且细节很多（大量边界条件已被 0.6.0 的修复批次覆盖），Windows 侧能力接近「全家桶」，macOS 侧缺拖出与若干 Windows 专属集成；对第三方**没有**插件、脚本、CLI、URI 协议或 HTTP API 任何形式的接入点。评分：核心能力 4 / 扩展性 2 / 易用性 4 / 平台覆盖 3（1–5）。

---

## 1. 功能清单

图例：● 完整 · ◐ 部分/有前提 · ○ 无

### 1.1 捕获（Capture）

| 能力 | 现状 | 证据 |
|---|---|---|
| 剪贴板监听 | ● Windows 走剪贴板格式探测（原生 PNG 格式优先、DIB 回退）+ 序列号变化检测；macOS 走 `NSPasteboard`。检测优先级写死在文件头注释：文件 > 图片（图片+富文本共存时按文本）> 链接 > 路径 > 颜色 > 邮件/电话 > 富文本 > Markdown > 纯文本 | `src/platform/clipboard.rs:1-5`、`:48-67`、`:220-258` |
| 内容类型模型 | ● 存储层 4 类：`PlainText`/`RichText`/`Image`/`File`；另有 `meta_type` 子类（email/phone/link/path/color/secret/transfer）与 11 种展示类型 `DisplayKind` | `src/core/types.rs:12-20`、`:58-72`、`:302-330` |
| 富文本 | ● 同时保存 HTML（CF_HTML）与 RTF，列表卡片按可见文本预览；含 `>` 的 CF_HTML body 属性崩溃已在 0.6.0 修复 | `src/core/html_text.rs`、`src/core/rtf_text.rs`、`RELEASES.md:14` |
| 图片捕获 | ● 原生 PNG 优先，DIB/DIBV5 解码回退；上限 128 MP / 单边 100 000 px / 解码 512 MiB；异步缩略图（最多 2 个持久化任务） | `src/platform/clipboard.rs:40-47`、`:569-620` |
| 文件捕获 | ● Windows CF_HDROP / macOS NSFilenames；多文件、单目录、单非图片文件均归为 `File` | `src/platform/clipboard.rs:259-399` |
| 颜色识别 | ● HEX（#RGB/#RRGGBB/#RRGGBBAA/裸 RRGGBB）与 RGB 识别 | `src/core/color.rs:1-10` |
| 链接/路径/邮件/电话识别 | ● 启发式判定（`is_url`/`is_path`/`is_email`/`is_phone`/`is_markdown_like`） | `src/core/types.rs`（判定函数区）、`src/core/links.rs` |
| 去重 | ● `content_hash` 唯一（v14 迁移建唯一索引并合并历史重复行）；重复复制 = `ON CONFLICT` 刷新 `updated_at` + 内容字段 → 顶到最近，保留收藏/备注/标签 | `src/core/migration.rs:143-150`、`src/core/db.rs:538-594` |
| 自身写入不采集 | ● 内部写通道（粘贴/拖出/表情面板写入）不触发监听器回采 | `src/platform/drag_out.rs:22-24` 注释、`src/services/clipboard_ops.rs` |
| 采集闸门 | ● 启动宽限期 `startup_done` + 应用黑名单（按进程名，大小写不敏感，未知来源 fail-open） | `src/core/settings.rs:1712-1746`、`:1737` |
| 记录开关 | ● 「记录图片条目」「记录文件条目」默认开 | `src/core/settings.rs:243-246` |
| 容量上限 | ◐ `max_items`（0=不限，默认 0）；裁剪只删「未被用户固化」的条目 | `src/core/db.rs:103-110`、`:2001-2043` |
| 时限清理 | ◐ `retention_days`（0=永久，默认 0）；同样受保护谓词约束 | `src/core/db.rs:2043-2130`、`src/core/settings.rs:237-238` |
| 缓存清理 | ● 孤儿图片/缩略图、无引用图标、编辑器镜像（7 天）、同步墓碑（30 天）、过期条目、失效条目；频率每天/每周/从不（默认每天）+「立即清理」 | `src/core/cache_cleanup.rs:1-70`、`src/core/settings.rs:300-309` |
| 失效文件检测 | ● 四态 `PathStatus`（Present / DefinitelyMissing / Unknown / Protected）+ 30 秒 TTL 缓存、4 并发探针，仅把 `DefinitelyMissing` 判为失效 | `src/core/types.rs:215-281`、`src/services/file_status.rs:1-40` |
| 隐私脱敏 | ◐ 仅隐藏**预览**中的敏感内容（密钥/令牌、电话、邮箱、链接凭据 4 类，默认全开入选），复制与粘贴保留原文；不阻止入库 | `src/core/i18n_keys.rs:103-109`、`src/core/secret.rs:1-15`、`src/core/settings.rs:2743-2748` |

### 1.2 组织与检索

| 能力 | 现状 | 证据 |
|---|---|---|
| 关键词搜索 | ● 多关键词空格分隔、AND 语义、去重；搜索字段覆盖：`full_text`、HTML 可见文本、RTF、OCR 文本、二维码文本、网页标题、备注、标签名 | `src/core/search.rs:34-101`、`src/state/app.rs:365-434` |
| 中文全拼 / 首字母 | ● `pinyin` crate 编码，ASCII 词才尝试拼音匹配（非 ASCII 词直接跳过，避免假阳性）；带偏移回映做高亮 | `src/core/search.rs:1-30`、`:178-226` |
| 搜索范围上限 | ◐ 关键词候选扫描 1 000–10 000 行（`KEYWORD_SEARCH_*`），大历史靠分页 128 行/页推进 | `src/state/app.rs:29-37`、`:107-115` |
| 类型筛选 | ● 8 个内置键：文本/富文本/图片/文件/链接/路径/颜色/信息（email+phone+secret）；可自定义显隐与顺序，配置存 `type_filter_config` | `src/core/filters.rs:6-20`、`:219-264` |
| 来源应用筛选 | ◐ 需先开「显示来源应用」+「来源应用筛选」；来源栏按条目数排序、可设「呼出时重置筛选」 | `src/ui/settings/clipboard.rs:132-200`、`src/core/i18n_keys.rs:9-16` |
| 收藏 / 带快捷键筛选 | ● 收藏仅显示、带自定义热键仅显示 | `src/core/filters.rs:189-197` |
| 标签筛选 | ● OR（任一标签）/ AND（全部标签）双模式；标签面板可拖动排序、可置顶到侧栏 | `src/core/filters.rs:199-217`、`:155-178`、`src/ui/tag_filter.rs` |
| 标签管理 | ● 新建/改名/调色/删除（删除带确认与级联清理）；标签有稳定 `uid` 参与同步合并 | `src/core/db.rs:1060-1100`、`src/core/i18n_keys.rs:588-590` |
| 备注 | ● 卡片可加备注；搜索覆盖备注；有备注时悬停可显示原文（可选开关） | `src/core/settings.rs:179-180`、`src/state/app.rs:405-406` |
| 收藏 / 置顶 | ● 收藏标记；置顶（`pinned`）恒排列表最前，**且清空历史永不删置顶**（谓词硬编码 `pinned = 0`） | `src/core/db.rs:138-150`、`:890-913` |
| 批量操作 | ● 批量粘贴、合并条目、批量标签、批量收藏、批量置顶、批量删除（含两步确认路径） | `src/ui/hover_toolbar.rs:542-547`、`src/ui/context_menu.rs` |
| 编辑 | ● 内容 + 备注编辑；URL 解码 / Base64 解码 / JSON 格式化 / 文本修剪 / 查找替换；「编辑自动保存」默认关；可交给外部编辑器打开并回写（有冲突提示 toast） | `src/ui/edit_panel.rs`、`src/core/find_replace.rs`、`src/core/i18n_keys.rs:557-587`、`:547-549` |
| 排序 | ● 按创建时间 or 按更新时间（默认更新时间）；置顶优先、搜索可选收藏优先 | `src/core/settings.rs:130-133`、`src/core/db.rs:456-459` |
| 虚拟滚动 | ● `gpui_kit::component::v_virtual_list` 变高虚拟列表 + 增量分页；「自动滚动到最新」只在重新唤起/筛选变化/本来在顶部时归位 | `src/ui/clipboard_list.rs:1-20`、`:684-705` |
| 匹配高亮 | ● 与筛选共用同一匹配原语，避免「筛选命中但高亮不到」 | `src/ui/search_highlight.rs`、`src/core/search.rs:133-226` |
| 预览 | ● 悬停浮窗（300/500/1000 ms，默认 500）固定停靠主窗口侧边；独立预览窗口支持缩放/复制/展开 | `src/core/settings.rs:181-186`、`src/ui/preview/*`、`src/platform/preview_flyout_*.rs` |
| 标题栏计数 / 快速入口 | ● 显示历史条目总数、带热键项、收藏项三个入口 | `src/ui/titlebar.rs:300-420`、`src/core/db.rs:132-136` |
| 侧栏标签独立窗口 | ● Windows/macOS 标签贴附主窗口外侧、随窗口移动（独立 `tag_window` 实现） | `src/platform/tag_window.rs`、`src/ui/sidebar*.rs`、`src/ui/sidebar_window.rs` |

### 1.3 粘贴与调用

| 能力 | 现状 | 证据 |
|---|---|---|
| 全局主热键 | ● 默认 `Alt+V`，可录制组合键/修饰键双击（Windows）/鼠标 M3–M5（Windows） | `src/core/settings.rs:348-350`、`src/platform/hotkey.rs:25-58`、`src/platform/hotkey_input.rs` |
| 快速粘贴窗口 | ● 独立热键（默认 `Alt+C`，默认关闭），独立小窗、独立搜索、可共享筛选 | `src/core/settings.rs:110-119`、`:464-466` |
| 免聚焦快速窗口 | ◐ Windows：`WS_EX_NOACTIVATE` + `WH_KEYBOARD_LL` 钩子，从不夺焦点、不接管输入法；macOS：`CGEventTap` + 非激活 NSWindow，**代码注释明确「macOS 无法对每个前台应用给出同等保证」** | `src/platform/quick_window.rs:1-15`、`src/platform/keyboard_hook.rs:1-25`、`:547+` |
| 快速窗口键盘模型 | ● 上下/翻页、数字键直选、Enter 粘贴、Shift+Enter 纯文本、Ctrl/Cmd+Enter 高级粘贴、Esc 关闭、Alt+数字切类型筛选 | `src/ui/quick_paste.rs`、`src/core/i18n_keys.rs:850-858` |
| 高级粘贴（按类型） | ● 图片：位图 / 图片路径 / OCR 文本（`image_alt_mode` 默认 bitmap）；颜色：RGB / HEX；文件：文件路径；文本：纯文本 | `src/core/settings.rs:312-313`、`src/ui/quick_paste.rs:233-270`、`src/core/i18n_keys.rs:532-538` |
| 粘贴方式 | ● 单击/双击/中键各自可设「无动作 / 仅复制 / 粘贴」；默认（升级兼容）双击粘贴、单击无动作、中键无动作 | `src/core/click_action.rs:52-85`、`src/core/settings.rs:314-326` |
| 纯文本粘贴 | ● 卡片 Shift+单击 / Shift+Enter、工具条按钮、右键「粘贴纯文本」；另有「复制为纯文本」设置（入库存纯文本） | `src/core/settings.rs:177-178`、`src/core/i18n_keys.rs:519-520` |
| 清理后粘贴 | ● 5 种变换：去换行 / 每行去空白去空行 / 去首尾空白（默认记忆）/ 转大写 / 转小写；只作用于本次粘贴 | `src/core/text_transform.rs`、`src/core/settings.rs:331-335`、`src/core/i18n_keys.rs:521-527` |
| 合并 / 批量粘贴 | ● 分隔符可配：换行（默认）/ 空格 / 逗号 / 无 | `src/core/merge_text.rs`、`src/core/settings.rs:327-330` |
| 模拟粘贴 | ◐ Windows：优先按应用配置的粘贴快捷键 → 控制台/终端判定 `Shift+Insert` → 默认 `Ctrl+V`；`SendInput` 批量注入并临时清物理修饰键；UIPI 限制下无法粘贴到更高完整性级别程序（需管理员模式）。macOS：Cmd+V 路径（代码存在，未实测） | `src/platform/paste.rs:1-15`、`:155-195`、`:510-560`、`:648-943` |
| 焦点恢复 | ● Windows：粘贴后恢复目标输入框焦点（UIAutomation 辅助）；macOS 有对应实现分支 | `src/platform/focus_restore.rs`、`src/platform/focus.rs`、`src/platform/paste.rs:510` |
| 拖出到外部应用 | ◐ **仅 Windows**（DoDragDrop 走窗口子类过程避免 GPUI 重入）；macOS 显式未实现，`is_supported()` 返回 false 且调用方静默 | `src/platform/drag_out.rs:1-80` |
| 条目自定义热键 | ● 右键「设置/更改/删除热键」，热键格式可选：默认/纯文本/位图/图片路径/OCR/文件路径/RGB/HEX；冲突有提示 | `src/core/settings.rs:93-98`、`src/core/i18n_keys.rs:754-770`、`src/core/types.rs:163-173` |
| 最近十项快捷键 | ● 10 个槽位，可绑不同粘贴格式 | `src/core/settings.rs:441-448`、`src/ui/settings/hotkey.rs:428-640` |
| Alt 快捷切换 | ● 按住 Alt 浮出按键提示，Alt+D 切收藏、Alt+1~9 切类型、Alt+E 表情、Alt+T 中转站；默认开启 | `src/core/settings.rs:338-341`、`src/ui/root.rs:1668-1730` |
| 快捷粘贴纯文本热键 | ● 全局热键，默认空=不注册；触发时读系统剪贴板转纯文本再写回并粘贴 | `src/core/settings.rs:120-123`、`src/platform/hotkey.rs:25-38` |
| 粘贴栈 / 顺序粘贴 | ○ 未见实现（无相关模块、设置项或 i18n key） | 全仓检索结论 |
| 自动隐藏与自动粘贴 | ● `auto_hide`（失焦隐藏，默认开）配合指针/键盘动作完成「选完即粘」 | `src/core/settings.rs:126-127` |

### 1.4 识别与增强

| 能力 | 现状 | 证据 |
|---|---|---|
| 图片 OCR（自动） | ● 默认**关**；入库后异步 worker 识别，结果写 `rich_data.ocr_text`；Windows 用 `Windows.Media.Ocr`（按用户配置语言优先，并清理 CJK 之间的空格），macOS 用 Apple Vision（`ocr_helper.m`） | `src/core/ocr.rs:1-10`、`:58-130`、`:132-215`、`src/platform/ocr_helper.m` |
| OCR 使用点 | ● 右键「粘贴 OCR 文本」、高级粘贴模式 `ocr`、热键格式 `OCR Text`；无结果 toast | `src/core/i18n_keys.rs:535`、`:610`、`:765` |
| 二维码识别 | ● 默认**开**；`rqrr` 解码 + 反向（白码黑底）兜底，结果写 `rich_data.qr_text`；可「识别二维码」并复制内容 | `src/core/qr.rs:1-35`、`src/core/i18n_keys.rs:536`、`:609-611` |
| 网页标题抓取 | ● 默认**开**；后台抓 URL 标题写 `rich_data.page_title`，按网页声明编码解析（修 GBK/GB2312 乱码），带凭据/一次性令牌的 URL 跳过 | `src/services/url_title.rs:1-40`、`src/services/url_assets.rs:180-200` |
| 站点图标 | ● 按域名抓 favicon（Google favicon 服务）落盘缓存，原子发布 | `src/services/favicon.rs:1-30` |
| 提取链接 | ● 可选「自动识别文本内链接」（默认关）+ 编辑窗口「提取链接」按钮：一行一个纯链接，每个生成独立条目并保留来源；可选「提取后删除原条目」（默认关） | `src/core/settings.rs:259-262`、`src/core/i18n_keys.rs:251-258`、`src/ui/edit_panel.rs` |
| 表情 / 颜文字 / 符号面板 | ● 默认**关**（`emoji_panel_enabled`）；离线数据：Emoji 3 953 条、颜文字 1 678 条/24 类、符号 4 764 条/13 类；中英文 + 码位搜索；最近使用各 32 项 | `assets/emoji/*.json`（计数实测）、`src/core/kaomoji.rs:52`、`src/core/symbols.rs`、`src/core/settings.rs:219-231` |
| 文件中转站 | ● 默认**关**；基于同步后端的 `clippi_files.json` 清单 + `files/` blob；支持上传/下载/删除/固定/过期自动清理（0/1/3/7/30 天，默认 3）；单文件上限 512 MiB；协议版本 3 | `src/services/transfer_station.rs:1-30`、`src/core/transfer_types.rs:10-20`、`src/core/migration.rs:32` |
| 图片压缩（同步用） | ● 可选开启；PNG 优化为主，不透明且足够大的图可能转 JPEG（更小才采用） | `src/services/image_compressor.rs:1-30`、`src/core/settings.rs:214-216` |

### 1.5 数据与同步

| 能力 | 现状 | 证据 |
|---|---|---|
| 本地数据库 | ● SQLite（WAL、`mmap_size` 256 MiB、`cache_size` -2000、`foreign_keys=ON`）；表：`clipboard_items`、`tags`、`item_tags`、`deleted_items`、`deleted_tags`、`unfavorited_items`、`stale_item_observations`；索引：hash/updated/created/content_type/source_app/可删除谓词 | `src/core/db.rs:268-290`、`:436-524` |
| Schema 版本 | ● 14 个迁移（`DB_VERSION` = 迁移条数），从 v1 墓碑唯一索引到 v14 去重唯一约束；迁移注册表 + `PRAGMA user_version` | `src/core/migration.rs:26-32`、`:45-150` |
| 同步协议 | ● 协议版本 5；单文件 JSON `clippi_sync.json`；按 `content_hash` 跨设备合并 | `src/core/migration.rs:29`、`src/core/sync.rs:1-6`、`:219-260` |
| 多后端 | ● 可加多个后端，每个独立开关、独立同步间隔（30s/1m/10m/30m，默认取全局 60s）、独立在线状态与最近同步统计 | `src/core/settings.rs:39-76`、`src/ui/settings/sync.rs:600-640` |
| 后端类型 | ● 本地文件夹（OneDrive/iCloud/Dropbox 等云盘目录）+ WebDAV（NAS/Nextcloud 等） | `src/services/backends/local_folder.rs:1-25`、`src/services/backends/webdav.rs:1-20`、`src/core/i18n_keys.rs:433-440` |
| 同步内容范围 | ◐ `File` 类型**永不参与**同步；图片默认不同步（需显式开「包含图片」）；可选「仅同步收藏」（默认**是**） | `src/core/db.rs:1393-1421`、`src/core/settings.rs:211-216` |
| 冲突处理 | ● 物品/标签/取消收藏三类墓碑 + 时间戳 LWW；远端墓碑更新则删本地、本地更新则忽略；标签 uid 稳定合并、同名/改名自动合并；删除结果可同步 | `src/core/sync.rs:563-800`、`RELEASES.md:9-11` |
| 传输层并发保护 | ● WebDAV：`If-Match`/`If-None-Match: *` 条件写，服务器不给 ETag 时**拒绝盲覆盖**；本地文件夹：临时文件 + 原子 rename，云盘冲突副本（`clippi_sync-*.json`）5 秒稳定后合并；拉取有界重试 | `src/services/backends/webdav.rs:38-60`、`:427-460`、`src/services/backends/local_folder.rs:151-260`、`src/core/sync.rs:141-211` |
| 图片 blob 同步 | ● `images/{hash}.{ext}` 按需上传/下载；`sync_pending` 标记等待 blob 的条目 | `src/core/sync.rs:44-58`、`src/core/migration.rs:105` |
| 配置同步 | ● 手动「上传配置 / 应用配置」，独立 `clippi_settings.json`（与剪贴板同步无关），schema v1，白名单字段，上限 1 MiB；应用后重启，快捷键/窗口位置/数据路径/同步后端/黑名单不变 | `src/core/config_sync.rs:1-30`、`:34-50`、`src/core/i18n_keys.rs:796-815` |
| 本地备份 / 恢复 | ● ZIP（manifest + 逐文件 SHA256），可选「设置 / 剪贴板数据」；`prepare_restore` 先解到新目录再切换；**仅同平台可恢复**（manifest 带 platform）；恢复走两步确认 + 重启 | `src/core/backup.rs:1-45`、`:93`、`:187`、`src/core/settings.rs:1-4` |
| 存储位置迁移 | ● 「更改」选任意 `clippi.db` 路径 → checkpoint → 迁移数据库 + 图片/文件缓存 + 重写绝对路径 → 重启；「重置」在便携（exe 目录）与系统目录间切换 | `src/ui/settings/data.rs:600-810`、`src/core/settings.rs:1557+`、`src/core/paths.rs:214-300` |
| 便携模式 | ● exe 目录存在 `clippi.toml` 即判定便携；日志/图标/图片/中转缓存一并落在 exe 目录；便携迁移补齐 WAL/SHM | `src/core/paths.rs:145-215`、`RELEASES.md:12` |
| 旧数据迁移 | ● `LEGACY_APP_DIR_NAMES = ["Clippi"]` 一次性搬迁，不覆盖；历史 CWD/exe 相对路径的文件也迁移 | `src/core/paths.rs:17`、`:466-520` |
| 导入 / 导出（历史） | ○ 只有整库 ZIP 备份；**没有** CSV/JSON/纯文本历史导出，也没有「导入其他剪贴板工具数据」 | 全仓检索（无 export 实现） |
| 加密 | ○ 同步 payload、备份 ZIP、`clippi.toml` 内的 WebDAV 密码**均为明文**；无密钥链/无口令保护 | `src/core/settings.rs:56-65`、`src/core/backup.rs`、`src/core/sync.rs:213-217` |

### 1.6 定制与平台

| 能力 | 现状 | 证据 |
|---|---|---|
| 外观 | ● 明/暗/跟随系统（默认 system）；主题色默认或跟随系统强调色 | `src/core/settings.rs:102-105`、`:475-476`、`src/core/i18n_keys.rs:192-196`、`src/platform/accent.rs` |
| 字体 / 字号 | ● 字体族可选（系统字体列表，Windows 侧有 DirectWrite 注册校验与回退）；字号单倍率滑块缩放全部文本角色，保留层级 | `src/core/settings.rs:147-161`、`src/ui/font.rs`、`src/platform/system_font.rs` |
| 动画 | ● 界面动画、窗口过渡动画两开关，默认跟随系统「动画效果」；关闭即瞬时 | `src/core/settings.rs:162-170`、`src/ui/motion_pref.rs` |
| i18n | ● 中/英双语；`define_i18n!` 表实测 **716** 个 key（按定义行计数；任务描述提到 744，可能含未合并的后续改动或计数口径不同，此处以源码为准）；单测强制两栏非空、无首尾空白、英文栏不得含中文、占位符一致 | `src/core/i18n_keys.rs:1-92`、`:907-968` |
| 语言 | ● 跟随系统 / 中文 / English，默认空=跟随系统；有系统语言探测 | `src/core/settings.rs:249-250`、`:931-965` |
| 快捷键重映射 | ● 主热键、快速窗口热键、快捷粘贴纯文本热键均可录制；Windows 额外支持修饰键独立双击、鼠标中键/侧键；单键受保护（禁止无修饰单键）、占用自动回退并 toast | `src/core/i18n_keys.rs:670-674`、`src/ui/settings/hotkey.rs:658-700` |
| 按应用粘贴快捷键 | ● 可为单个应用覆盖默认粘贴快捷键（Windows 用于终端/冲突场景），有增删确认 | `src/core/i18n_keys.rs:745-752`、`src/core/settings.rs:87-92` |
| 快捷键黑名单 | ● 指定应用激活时不响应 Clippi 热键；空态提示与计数 | `src/core/settings.rs:240`、`src/core/i18n_keys.rs:392`、`:744` |
| 应用黑名单（不记录） | ● 指定应用复制的剪贴板内容不记录；可从底栏「当前应用」一键加入，带确认 | `src/core/settings.rs:241-242`、`src/core/i18n_keys.rs:394-413`、`src/ui/bottom_bar.rs` |
| Win+V 接管 | ◐ **仅 Windows**；改写 `HKCU\...\Explorer\Advanced\DisabledHotkeys` 释放 Win+V，需注销/重启，且会同时禁用 Win+Ctrl/Shift/Alt+V；0.5.9 起 Win+V 是独立绑定不占用主热键；含状态检测（已接管/仍被占用/注册表错误/需更新）与手动设置说明 | `src/core/i18n_keys.rs:771-786`、`src/ui/settings/hotkey.rs:693-796`、`src/ui/window_manager.rs:1284+`、`:4019+` |
| 管理员模式 | ◐ **仅 Windows**：给 exe 加 `RUNASADMIN` 兼容层标记实现「下次启动提权」，用于向管理员程序粘贴；与自启方式联动（提权时用登录计划任务） | `src/core/settings.rs:1000-1160`、`:1356-1460`、`src/core/i18n_keys.rs:141-181` |
| 开机自启 | ● Windows 注册表 Run 或计划任务；macOS LaunchAgent plist；可检测方式变化并迁移 | `src/core/settings.rs:1045-1056`、`:1356-1530`、`:1462-1516` |
| 托盘 | ● 菜单：版本号（禁用项）/ 检查更新 / 显示窗口 / 设置 / 重启 / 退出；可隐藏任务栏（Win）或 Dock 图标（mac） | `src/platform/tray.rs:9-70`、`src/core/i18n_keys.rs:94-100` |
| 单实例 | ● TCP 端口占用做单实例锁，release 19876 / dev 19877 | `src/main.rs:46-74` |
| 构建渠道隔离 | ● 数据目录 `cn.wait.clippi` vs `.dev`、端口成对；标题与托盘提示带 `(dev)` | `src/core/channel.rs`、`README.md:52` |
| 自动更新 | ◐ 自动检查（默认开，24h 间隔）→ 下载 → SHA256 校验 → 安装：Windows NSIS 静默 + `runas`，macOS DMG 路径；**本 fork 关闭了上游 OSS 镜像**（`OSS_MIRROR_ENABLED = false`），实际只查 GitHub Releases | `src/services/update.rs:15-30`、`:695`、`:828`、`src/services/install.rs:1-60`、`src/services/updater.rs` |
| 窗口行为 | ● 弹出位置居中/跟随鼠标/记住位置；窗口宽度高度记忆；屏蔽系统窗口行为（Win：禁双击最大化与贴边）；标签侧栏跟随窗口 | `src/core/settings.rs:134-139`、`:266-268`、`src/platform/window_frame*.rs` |
| 固定窗口 | ● 标题栏图钉，窗口不自动隐藏 | `src/core/i18n_keys.rs:723-725` |
| 危险操作保护 | ● 清空数据、备份恢复、存储重置均为**两步确认 + 每步 5 秒冷静期**；清空数据可勾选「包含收藏/标签/备注」并提示同步后果 | `src/ui/components/confirm_dialog.rs:65`、`src/core/i18n_keys.rs:485-515` |

**平台能力矩阵（● 两端 / Win-only / mac-only / ○ 无）**

| 能力 | Windows | macOS | 证据 |
|---|---|---|---|
| 剪贴板监听 + 类型识别 | ● | ● | `src/platform/clipboard.rs` |
| OCR / 二维码 | ●（Windows.Media.Ocr） | ●（Vision，未实测） | `src/core/ocr.rs:132-215`、`ocr_helper.m` |
| 拖出到外部应用 | ● | ○ | `src/platform/drag_out.rs:23-27` |
| 免聚焦快速窗口 | ●（LL 键盘钩子，输入法安全） | ◐（CGEventTap，注释承认无法对每个应用保证） | `src/platform/keyboard_hook.rs:1-25`、`:547+` |
| Win+V 接管 | ● | — | `src/ui/window_manager.rs:4019+` |
| 修饰键双击 / 鼠标键热键 | ● | ○ | `src/platform/hotkey.rs:7-13`、`hotkey_input.rs`（`cfg(windows)`） |
| 管理员模式 | ● | — | `src/core/settings.rs:1000-1160` |
| 隐藏任务栏图标 / 隐藏 Dock 图标 | ● | ● | `src/ui/settings/general.rs:265-312` |
| 屏蔽系统窗口行为 | ● | ○ | `src/ui/settings/general.rs:313-337` |
| 焦点恢复 | ● | ●（分支存在，未实测） | `src/platform/focus_restore.rs`、`paste.rs:510` |
| 字体枚举与校验 | ●（DirectWrite 校验） | ◐（系统族回退） | `src/platform/system_font.rs`、`src/ui/font.rs:88-108` |
| 开机自启 | ●（Run/计划任务） | ●（LaunchAgent） | `src/core/settings.rs:1356-1530` |
| Linux | ○ 仅 stub（OCR/热键占位），README 与构建只声明 Win/macOS | `src/core/ocr.rs:184-198`、`src/platform/hotkey.rs:2171+` |

### 1.7 扩展性（详见 §3）

● 配置项深度（`AppSettings` 约 80 个字段 + 5 个子结构）；● 同步后端 trait 抽象（代码级）；○ 插件 / 脚本 / 宏 / CLI 子命令 / URI 协议 / 本地 HTTP API / 导出格式，**均未实现**。`argv` 只有内部 `--restart` 一个用途。

---

## 2. 设置项清单

设置窗口 6 个标签页（`TabGeneral` 通用 / `TabClipboard` 剪贴板 / `TabHotkey` 快捷键 / `TabData` 数据 / `TabSync` 同步 / `TabVersion` 版本），单列分组卡片，改动即时落盘（无「保存」按钮），见 `src/ui/settings/mod.rs:179-184`。

> 「默认」列取自 `AppSettings::default()`（`src/core/settings.rs:472-574`）与各 `default_*` 函数（`:344-471`）。

### 2.1 通用（General）

| 分组 | 项 | 控件 | 默认 |
|---|---|---|---|
| 启动 | 开机自启 | 开关 | 关 |
| | 静默启动 | 开关 | **开** |
| | 管理员模式（仅 Windows） | 开关 | 关（提及重启生效/需授权） |
| 功能入口 | 启用表情面板 | 开关 | 关 |
| 窗口行为 | 自动隐藏 | 开关 | **开** |
| | 呼出窗口时回到首页 | 开关 | 关 |
| | 隐藏任务栏图标（Win）/ 隐藏程序坞图标（mac） | 开关 | 关 |
| | 屏蔽系统窗口行为（仅 Windows） | 开关 | 关 |
| 快速粘贴窗口 | 快速粘贴窗口 | 开关 | 关 |
| | 同步筛选状态（开窗后才出现） | 开关 | 开 |
| | 快速窗口快捷键（录制，开窗后出现） | 录制 | `Alt+C` |
| 外观 | 外观 | 三选一 | 跟随系统（深/浅/系统） |
| | 主题色 | 二选一 | 默认（或跟随系统） |
| | 字体 | 字体选择器 | 系统默认 |
| | 字号 | 滑块（倍率） | 无覆盖（`font_size_level = standard`） |
| 动画 | 窗口过渡动画 | 三态（跟随系统/开/关） | 跟随系统 |
| | 界面动画 | 三态 | 跟随系统 |
| 语言与区域 | 语言 | 三选一 | 跟随系统（`zh_CN`/`en`） |
| 窗口位置 | 弹出位置 | 三选一 | 居中（居中/跟随鼠标/记住位置） |

证据：`src/ui/settings/general.rs:205/225/392-396/537/585/627/663`、`src/core/i18n_keys.rs:138-288`。

### 2.2 剪贴板（Clipboard）

| 分组 | 项 | 控件 | 默认 |
|---|---|---|---|
| 剪贴板（捕获） | 记录图片条目 | 开关 | **开** |
| | 记录文件条目 | 开关 | **开** |
| 编辑 | 编辑自动保存 | 开关 | 关 |
| 来源应用 | 显示来源应用 | 开关 | 关 |
| | 来源应用筛选 | 开关 | 关 |
| | 呼出时重置筛选 | 开关 | 关 |
| 列表与显示 | 按创建时间排序 | 开关 | 关（=按更新时间） |
| | 搜索时收藏优先 | 开关 | 关 |
| | 定位最新条目 | 开关 | 关 |
| | 自动聚焦搜索框 | 开关 | 关 |
| | 删除时确认 | 开关 | **开** |
| | 打开窗口时清空搜索框 | 开关 | 关 |
| 卡片布局 | 卡片高度 | 四选一 | 自动（高/中/低/自动） |
| | 纯文本内容预览 | 开关 | 关 |
| 合并与批量粘贴 | 分隔符 | 四选一 | 换行（换行/空格/逗号/无） |
| 预览 | 悬停预览 | 开关 | **开** |
| | 悬停延迟 | 三选一 | 500 毫秒（300/500/1000） |
| 指针动作 | 左键单击 | 三选一 | 无动作（无动作/仅复制/粘贴） |
| | 左键双击 | 三选一 | **粘贴** |
| | 中键 | 三选一 | 无动作 |
| 复制与粘贴 | 复制为纯文本 | 开关 | 关 |
| | 悬停显示原文 | 开关 | 关 |
| 内容识别 | 自动识别文本内链接 | 开关 | 关 |
| | 自动图片 OCR | 开关 | 关 |
| | 自动二维码识别 | 开关 | **开** |
| | 自动解析 URL | 开关 | **开** |
| | 提取后删除原条目 | 开关 | 关 |
| 提示音 | 复制音效 | 开关 | **开** |
| | 音效文件 | 六选一 | `copy_penclick.wav` |
| 过滤与排除 | 隐私保护类型 | 弹层多选（4 类） | 全选（secret/phone/email/link） |
| | 跨平台路径过滤 | 开关 | 关 |
| | 应用黑名单 | 弹层列表 | 空 |

证据：`src/ui/settings/clipboard.rs:109/127/200/314/377/405/473/503/551/644/808/873`、`src/core/settings.rs:236-274`、`:534`。

### 2.3 快捷键（Hotkey）

| 分组 | 项 | 控件 | 默认 |
|---|---|---|---|
| 全局快捷键 | 主快捷键 | 录制 | `Alt+V` |
| | 快速窗口快捷键（仅快速窗口开启后） | 录制 | `Alt+C` |
| | 快捷粘贴纯文本 | 录制（可清除） | 空 = 禁用 |
| | Alt 快捷切换 | 开关 | **开** |
| 系统快捷键接管（仅 Windows） | 接管系统剪贴板快捷键 + 状态/重新检测/手动说明 | 开关 | 关 |
| 列表与排除 | 最近十项快捷键 | 10 槽录制 + 格式选择 | 10 个空槽 |
| | 快捷键黑名单 | 弹层列表 | 空 |
| | 快速粘贴快捷键（按应用） | 弹层列表 | 空 |

证据：`src/ui/settings/hotkey.rs:797-1030`、`src/core/settings.rs:106-123`、`:338-341`、`:441-448`。

### 2.4 数据（Data）

| 分组 | 项 | 控件 | 默认 |
|---|---|---|---|
| 存储位置 | 数据库路径（悬停显示全路径） | 显示 + 更改 + 重置 | 系统数据目录 |
| 本地备份与恢复 | 备份 / 恢复 | 按钮（选择备份内容弹窗） | — |
| 数据保留 | 保留条目数 | 数字输入 | 0 = 不限制 |
| | 保留时限 | 数字输入（天） | 0 = 永久 |
| | （提示）收藏、标签、备注、带快捷键条目始终保留 | 说明 | — |
| 缓存清理 | 缓存清理 | 三选一 + 立即清理 | 每天（每天/每周/从不） |
| | 清理已失效条目 | 开关 | 关 |
| 危险操作 | 清空数据 | 两步确认按钮 | — |

证据：`src/ui/settings/data.rs:809/837/1075/1301/1371`、`src/core/settings.rs:235-238`、`:300-310`、`:377-389`。

### 2.5 同步（Sync）

| 分组 | 项 | 控件 | 默认 |
|---|---|---|---|
| 同步设置 | 同步（总开关） | 开关 | 关 |
| | 仅同步收藏（开启后出现） | 开关 | **开** |
| 同步内容（开启后出现） | 包含图片 | 开关 | 关 |
| | 压缩图片（包含图片后出现） | 开关 | 关 |
| 中转站 | 文件中转站 | 开关 | 关 |
| | 自动过期（开启后出现） | 五选一 | 3 天（永久/1/3/7/30 天） |
| 配置同步 | 后端选择 / 上传配置 / 应用配置 | 下拉 + 两按钮 | — |
| 同步后端 | 添加后端 + 每个后端卡片：启用开关、在线状态、条目/标签计数、最后同步时间、同步间隔（30s/1m/10m/30m）、测试连接、编辑、删除、设为中转后端、立即同步 | 卡片 | 无后端 |

证据：`src/ui/settings/sync.rs:65-191`、`:196-215`、`:500-640`、`:757`、`src/ui/add_backend.rs`、`src/core/i18n_keys.rs:415-467`。

### 2.6 版本（About）

| 分组 | 项 | 控件 | 默认 |
|---|---|---|---|
| 版本信息 | 当前版本（`CARGO_PKG_VERSION`）+ GitHub 入口 | 展示 | 0.6.0 |
| 更新 | 自动检查更新 | 开关 | **开** |
| | 检查更新 / 下载 / 校验 / 安装 / 重启 状态机 + 更新内容 markdown | 按钮 + 进度 | — |
| 更新日志 | 更新日志（版本列表 → 单版本详情） | 点击进入 | — |

证据：`src/ui/settings/version.rs:132-272`、`src/core/changelog.rs`、`src/core/settings.rs:421-423`、`:550`。

### 2.7 未暴露 / 内部配置项（同一 `clippi.toml`，无 UI）

| 字段 | 说明 | 默认 |
|---|---|---|
| `update_channel` | `auto`/`oss`/`github`，代码注释明确「不在设置 UI 暴露」，且本 fork 关闭 OSS | `auto` |
| `sync_data_dir` / `sync_device_name` / `sync_last_at` | 旧版单后端同步字段，已废弃，仅为兼容保留 | 空 |
| `left_click_single/double` / `middle_click` / `last_clean_paste` / `recent_*` | 交互记忆类字段，不通过设置页填写 | 见 §2.2 |
| `cleanup_last_date` / `retention_cleanup_last_date` / `transfer_cleanup_last_date` / `update_last_check_at` | 调度时间戳 | 空 |
| `window_geometry_version` / `saved_window_width/height/x/y` | 窗口几何记忆 | 0/-1 |

证据：`src/core/settings.rs:281-335`、`:194-202`。

---

## 3. 扩展性评估

| 维度 | 结论 | 证据 |
|---|---|---|
| 同步后端抽象 | ● **清晰的 trait 分层**：`SyncBackend`（状态、pull/push、blob、文件清单、流式上传下载、条件写清理）与 `ConfigSnapshotBackend`（配置快照上传/下载）两个独立 trait；`create_config_snapshot_backend` 按 `backend_type` 工厂；新增后端只需实现 trait + 在工厂加一支 + 在 `add_backend` UI 加一种类型 | `src/core/sync.rs:27-106`、`src/services/backends/mod.rs:1-37` |
| 数据格式 | ● 四套独立版本化协议：DB schema 14（迁移注册表式）、同步协议 5（自带 payload 迁移）、中转协议 3、配置快照 v1；JSON 未知字段容忍、破坏性变更需显式迁移函数 | `src/core/migration.rs:1-32`、`src/core/config_sync.rs:7-24` |
| 配置系统 | ◐ TOML + serde 逐字段 default，缺字段不整份重置（0.6.0 修复）；无 profile/多套配置/环境变量覆盖；配置同步另有白名单 | `src/core/settings.rs:576-670`、`:801-850`、`src/core/config_sync.rs:440-530` |
| 插件 / 脚本 / 宏 | ○ 无插件目录、无脚本解释器、无触发器/宏体系（`ClipboardFusion` 那一类能力的对照面） | 全仓检索 |
| CLI | ○ 只有内部 `--restart` 标志，无 `clippi` 子命令（无 `--add`/`--list`/`--paste`） | `src/main.rs:42-44` |
| URI / 协议注册 | ○ 无自定义 scheme、无 `register_uri`、无 IPC socket/命名管道（单实例只用 TCP bind 占位，不监听语义） | `src/main.rs:62-74` |
| 本地 API / Webhook | ○ 无 | 全仓检索 |
| 导出格式 | ○ 只有整库 ZIP 备份（同平台），无 CSV/JSON/Markdown/剪贴板工具互导 | `src/core/backup.rs` |
| 平台扩展点 | ◐ 平台差异集中在 `src/platform/`（`*_windows.rs`/`*_macos.rs`），但 `src/core/settings.rs`、`src/ui/window_manager.rs` 内仍有大量 `cfg(target_os)`（分别 48 和 143 处），未完全下沉 | 全仓 `cfg(target_os)` 统计：570 处，`window_manager.rs` 143、`paste.rs` 39、`clipboard.rs` 54、`focus.rs` 57 |
| 可观测性 | ◐ 结构化启动耗时日志 + 关键路径 warn；无遥测、无导出诊断包 | `src/main.rs:22-40`、`src/platform/clipboard.rs:47` |

**判断**：扩展性是 Clippi 最薄的一维。代码层面有正统的 trait 抽象与版本化协议（说明作者想清楚了「内部可扩展」），但对**用户/第三方**完全封闭：没有插件、脚本、CLI、URI、API，也没有可交换的历史导出。这一维在竞品对比中会对 `ClipboardFusion`（宏/脚本/触发器）、`CopyQ`（命令/脚本/自定义命令）明显落后。

---

## 4. 易用性评估

| 维度 | 评价 | 证据 |
|---|---|---|
| 默认值合理性 | **强**。装完即用：主热键 `Alt+V`、失焦自动隐藏、静默启动进托盘、复制音效、二维码识别、URL 标题、悬停预览、删除确认、Alt 快捷提示全部默认开；高成本/隐私/网络类能力（OCR、表情面板、中转站、同步、图片同步、清理失效条目）默认关 | `src/core/settings.rs:472-574` |
| 上手路径 | **中**。README 提供官网/文档链接与双平台安装注意（macOS 未签名需放行 + 辅助功能授权；Windows 粘贴管理员程序需管理员模式），但**应用内没有首启向导/引导层**，新用户要靠托盘图标与 `Alt+V` 自发现 | `README.md:35-41`、全仓无 onboarding 模块 |
| 空态 | **强**。列表空态「暂无条目 / 复制的内容将显示在这里」；加载失败给原因 + 重试；标签/黑名单/最近热键/表情搜索各有空态文案；预览有「无内容/过大/图片缺失/路径失效/仅显示前 N 项」分型 | `src/core/i18n_keys.rs:877-883`、`:820`、`:855-876` |
| 错误处理 | **强**。统一 Toast + 分类错误（更新 9 种错误码、同步 13 种错误码、注册表/plist 错误、数据操作失败）；数据库打不开改为原生弹窗并给出路径与原因；配置读取失败重试 + 优先备份 + 本次会话禁写；关键 I/O 失败不吞（日志 + 用户可见） | `src/core/i18n_keys.rs:595-668`、`src/core/settings.rs:576-600`、`RELEASES.md:13-15` |
| 危险操作护栏 | **很强**（超同类平均）：清空数据/备份恢复/存储重置两步确认 + 每步 5 秒冷静期（Enter 也不放行）；恢复前先解包校验再切换；清空数据可选包含收藏/标签/备注并提示同步后果 | `src/ui/components/confirm_dialog.rs:18-70`、`src/core/i18n_keys.rs:485-515` |
| 快捷键可发现性 | **强**。按住 Alt 全屏浮出按键提示（类型 1~9、收藏 D、表情 E、中转站 T），悬浮工具条有 tooltip，快速窗口底部常驻提示（Enter 粘贴 / Shift 纯文本 / 高级功能） | `src/core/i18n_keys.rs:850-858`、`src/ui/root.rs:1668-1730`、`src/ui/hover_toolbar.rs:527-556` |
| 快捷键冲突处理 | **中上**。注册失败自动回退并 toast 告知（`HotkeyFallbackToast`）；禁止无修饰单键；可录制新键覆盖；有黑名单规避应用内冲突；**但没有全局冲突检测/占用原因排查视图** | `src/core/i18n_keys.rs:670-674`、`src/ui/settings/hotkey.rs` |
| 可访问性 | **中**。标题栏按钮有 `aria_label` 且与 tooltip 同名，动效跟随「减少动态效果」系统设置；但未发现完整焦点环/屏幕阅读器遍历的系统性验证（**未验证**） | `src/ui/titlebar.rs:17-19`、`src/core/settings.rs:162-170` |
| i18n 完整度 | **强**。716 key 双语强制非空 + 英文栏禁中文 + 占位符一致性单测；曾有「快速窗口/表情面板中英混排」修复 | `src/core/i18n_keys.rs:907-968`、`RELEASES.md:16` |
| 文档 | **中（外部依赖）**。应用内只有更新日志页；使用文档完全指向官网 `/docs`（外链，本次未访问，**未验证**内容完整度）；仓库内 `docs/` 是审计与设计文档，不是用户手册 | `README.md:10-12`、`:37` |
| 设置页信息架构 | **中上**。6 页分组清晰、分组标题加粗、依赖项按开关显隐（避免无效项）；但「剪贴板」页 12 个分组，条目识别/预览/指针/提示音/过滤分散，首次寻找某个开关的成本偏高 | `src/ui/settings/clipboard.rs:71-873` |
| 一致性 | **强（0.6.0 批次专门修过）**。置顶/收藏/批量按钮的激活态、卡片三点菜单收敛、滚轮穿透、tooltip 遮挡等一批交互 bug 已修；开关统一 `WaitToggleSwitch`（AGENTS 硬约束） | `RELEASES.md:3-6`、`:19-28`、`AGENTS.md §6.8` |

---

## 5. 限制与缺口

### 5.1 明确的平台限制（已核实，非推测）

| # | 限制 | 证据 | 影响 |
|---|---|---|---|
| L1 | **拖出到外部应用仅 Windows**；macOS 显式返回不支持，调用方保持静默（无提示） | `src/platform/drag_out.rs:23-27`、`:60-72` | macOS 用户失去 README 宣传的一项能力，且没有「本平台不支持」的说明性提示 |
| L2 | Win+V 接管仅 Windows，且需注销/重启生效，并会一并禁用 Win+Ctrl/Shift/Alt+V | `src/core/i18n_keys.rs:771-786` | 影响面已写入确认文案，属已披露取舍 |
| L3 | 修饰键独立双击、鼠标 M3–M5 热键仅 Windows | `src/platform/hotkey.rs:7-13`、`hotkey_input.rs` | macOS 热键表达能力弱于 Windows |
| L4 | 免聚焦快速窗口在 macOS 上「无法对每个前台应用保证不抢输入法按键」 | `src/platform/keyboard_hook.rs:1-25` | macOS 中文输入场景存在边角风险（未实测） |
| L5 | 管理员模式、屏蔽系统窗口行为仅 Windows | `src/core/settings.rs:1000-1160`、`general.rs:313` | macOS 无对应概念，属合理差异 |
| L6 | 无 Linux 支持（OCR/hotkey 只有 stub） | `src/core/ocr.rs:184-198`、`src/platform/hotkey.rs:2171+` | 与 README 定位一致，非缺陷 |
| L7 | 自动更新在本 fork 只查 GitHub Releases（上游 OSS 镜像被关闭），且最新公开 Release 落后于代码版本（v0.5.6 vs 0.6.0） | `src/services/update.rs:15-30`、`drafts/lead-measurements.md:43-52` | 国内网络下更新可用性 **未验证**；发版链路未跟上会导致「检查更新无新版本」 |

### 5.2 未实现 / 半实现（源码可证）

| # | 项 | 说明 | 证据 |
|---|---|---|---|
| G1 | 历史导出 | 只有整库 ZIP 备份，无 CSV/JSON/文本导出，也无第三方剪贴板工具互导 | `src/core/backup.rs`（唯一导出路径） |
| G2 | 跨平台恢复 | 备份 ZIP 带 `platform` 字段，非同一系统拒绝恢复 | `src/core/backup.rs:13`、`src/core/i18n_keys.rs:91` |
| G3 | 文件条目跨设备 | `File` 类型永不进入同步 payload（`content_type NOT IN ('file')` 硬编码） | `src/core/db.rs:1393-1421` |
| G4 | 加密 | 同步 payload / 备份 / WebDAV 凭据全部明文；无钥匙串、无口令 | `src/core/sync.rs:213-217`、`src/core/settings.rs:56-65` |
| G5 | 粘贴栈 / 顺序粘贴 | 无实现、无设置项、无文案 | 全仓检索 |
| G6 | 插件 / 脚本 / 宏 / 触发器 | 无任何扩展机制 | 全仓检索 |
| G7 | CLI / URI / 本地 API | 仅内部 `--restart` | `src/main.rs:42-44` |
| G8 | 中转站多文件 | 文案明确「目前仅支持单个文件」；单文件上限 512 MiB | `src/core/i18n_keys.rs:700`、`src/core/transfer_types.rs:12` |
| G9 | 隐私保护不止于预览 | 敏感内容只脱敏预览，仍完整入库、可被搜索、可被同步（是否期望行为需产品确认） | `src/core/i18n_keys.rs:105` |
| G10 | 应用黑名单粒度 | 仅按进程名精确匹配（大小写不敏感），无路径、通配符或正则 | `src/core/settings.rs:1712-1746` |
| G11 | 搜索语法 | 无引号短语、正则、类型前缀（`type:image`）、日期范围等高级语法；拼音只覆盖全拼与首字母（模糊音/多音字策略 **未验证**） | `src/core/search.rs` |
| G12 | OCR 语言控制 | 无语言选择 UI：Windows 按用户配置语言优先（失败回退英文/其他），macOS Vision 具体语言列表 **未验证** | `src/core/ocr.rs:58-130` |
| G13 | 标签层级 | 标签扁平，无分组/层级/父子 | `src/core/db.rs:463-475` |
| G14 | 引导 / 帮助 | 无首启向导、无内置使用手册（仅外链官网） | `README.md:37`、无 onboarding 模块 |
| G15 | 同步范围可配 | 只能「仅收藏 / 包含图片 / 压缩图片」，不能按标签或类型精细选择 | `src/ui/settings/sync.rs:64-128` |

### 5.3 TODO / 注释里明确写下的限制（全仓扫描结果）

全仓 `TODO/FIXME/unimplemented!` 极少，仅 3 处有效信息：

| 位置 | 内容 |
|---|---|
| `src/platform/clipboard.rs:1941` | `// TODO: Linux - use gtk::Clipboard or arboard crate`（Linux 监听器未实现） |
| `src/platform/drag_out.rs:25` | 「macOS 目前没有实现（返回 false，调用方保持静默）：`NSDraggingSession` 需要真实鼠标事件与视图句柄，未在本机验证过，先不写不可测的代码」 |
| `src/core/ocr.rs:192` | `Err("OCR not supported on this platform")`（非 Win/mac 平台 stub） |

### 5.4 值得注意的实现约束（影响产品能力上限）

1. **同步是「快照式全量合并」**：每次 pull 整个 `clippi_sync.json` 再 merge，靠墓碑窗口（30 天）保持正确性；历史条目量大时单文件会持续增大（性能结论见性能章节，本文件不评）。
2. **删除可传播但编辑不可「撤销式传播」**：0.6.0 为「编辑后旧内容复活」补了旧版本删除标记（`RELEASES.md:9`），属补丁式方案而非版本化条目模型。
3. **指纹式去重**：以 `content_hash` 为身份，**相同内容的不同复制意图会被合并成一条**（例如同一段文本从不同应用复制两次，来源应用与时间会被覆盖为最后一次）；收藏/备注/标签/热键保留。
4. **同步强依赖时钟**：物品/标签冲突用 RFC3339 时间戳 LWW，中转清单另用 Lamport 逻辑时钟（作者已在注释中说明时钟偏斜问题并只在中转侧解决）。
5. **图片同步是可选且成本高**：默认关；开启后按 blob 上传 + 可选压缩，说明作者对流量敏感。

---

## 6. 评分表

口径：任务要求的四维 1–5 分（与 `00-scope-and-method.md` §3.1 对齐），另给 F1–F5 细项便于与竞品矩阵拼接。证据等级：B（源码可核验），运行时/观感标 D。

| 维度 | 分 | 依据（证据） | 等级 |
|---|---:|---|---|
| **核心能力（F1+F2+F3）** | **4** | ● 类型覆盖 4 大类 + 8 类筛选（文本/富文本/图片/文件/链接/路径/颜色/信息）；● 去重/置顶/收藏/标签/备注/批量/编辑/虚拟滚动齐备；● 粘贴路径含纯文本、清理后粘贴、合并分隔符、按类型高级粘贴、逐条热键、批量粘贴；● OCR/QR/链接标题/文件中转站等增强在同价位少见。扣分：无粘贴栈、无历史导出、标签无层级、同步不含文件条目 | B |
| **扩展性（F5）** | **2** | ● 内部有正统 `SyncBackend`/`ConfigSnapshotBackend` trait 与四套版本化协议；○ 但用户/第三方侧零扩展：无插件、脚本、宏、CLI、URI、API、导出格式。仅「配置项深」一个可算的用户侧扩展面 | B |
| **易用性** | **4** | ● 默认值好、空态/错误/危险操作护栏强（两步确认 + 5 秒冷静期）、Alt 提示与 tooltip 到位、i18n 716 key 双语强制校验、6 页分组按依赖显隐；◐ 不足：无首启引导、无内置帮助、无全局热键冲突排查视图、剪贴板页分组偏多 | B（观感 D） |
| **平台覆盖** | **3** | ● Windows 侧接近完整（含 Win+V 接管、管理员模式、鼠标/修饰键热键、拖出、焦点恢复）；◐ macOS 侧缺拖出、无 Win+V/管理员模式/鼠标热键/屏蔽系统窗口行为，免聚焦与 OCR 代码存在但未实测；○ Linux 无。与「Windows/macOS 双平台」的承诺相比，macOS 是二等公民 | B |
| **综合（功能域折算）** | **70.5 / 100** | 按 00 文档权重（F1 10 / F2 9 / F3 8 / F4 7 / F5 6，满分 40）：F1=4、F2=4、F3=4、F4=3、F5=2 → 141/40 = 3.525/5 → 70.5。**仅代表功能域**，不含 UI（30）与性能（30）两域 | D（折算） |

细项拆分（供 `02-feature-comparison.md` 直接引用）：

| 细项 | 分 | 一句话理由 |
|---|---:|---|
| F1 捕获与历史管理 | 4 | 类型/去重/容量/清理/失效检测都做了，缺历史导出与「相同内容不同来源」保留 |
| F2 检索与组织 | 4 | 中文全拼+首字母、多词 AND、7 维筛选、标签 OR/AND、虚拟滚动；缺高级搜索语法 |
| F3 粘贴与工作流 | 4 | 免聚焦快速窗、高级粘贴、清理后粘贴、批量/合并、逐条热键；缺粘贴栈、macOS 拖出 |
| F4 同步、数据与隐私 | 3 | 多后端 + 墓碑合并 + 条件写 + 中转 + 配置同步 + 备份很扎实；但无加密、无跨平台恢复、文件不同步、无历史导出 |
| F5 扩展与集成 | 2 | 内部抽象好，外部接入为零 |

---

## 7. P0 / P1 / P2 候选缺口

> 口径：**P0 = 影响主路径或数据安全**；**P1 = 明显体验/能力差距，影响换用决策**；**P2 = 锦上添花或定位取舍**。仅列候选，是否实施由后续 04/05 章节决策。

### P0（数据安全 / 主路径）

| # | 缺口 | 为什么是 P0 | 建议方向（仅方向，不含实现） | 证据 |
|---|---|---|---|---|
| P0-1 | **同步/备份/凭据全明文** | 剪贴板内容天然含密码、令牌、私钥；`clippi_sync.json` 放在云盘、备份 ZIP 可随处复制、WebDAV 密码写在 `clippi.toml`。这是当前最大的数据暴露面 | 评估「同步载荷可选加密 + 备份可选口令 + 凭据进系统钥匙串」的可行性与兼容代价（改数据格式属 `AGENTS.md` §9 必须先问的范畴） | `src/core/sync.rs:213-217`、`src/core/backup.rs`、`src/core/settings.rs:56-65` |
| P0-2 | **历史无法带格式离开** | 只有整库 ZIP，且**只允许同平台恢复**；用户换平台/换工具等于历史归零。对备份承诺（README「本地备份与恢复」）而言是隐性缺口 | 评估只读导出（CSV/JSON/Markdown，含类型/标签/收藏/时间）；跨平台恢复至少允许文本类 | `src/core/backup.rs:13`、`src/core/i18n_keys.rs:91` |

### P1（明显能力差距）

| # | 缺口 | 说明 | 证据 |
|---|---|---|---|
| P1-1 | **macOS 拖出缺失** | README 把「条目可直接拖到外部应用」写成核心卖点并标注「仅 Windows」，但 macOS 侧静默无提示；同价位 macOS 竞品（Maccy 等）交互里拖出不是必需项，但 Clippi 自己的宣传口径需要对齐 | `src/platform/drag_out.rs:23-27`、`README.md:29` |
| P1-2 | **文件条目跨设备断链** | 同步硬编码排除 `file` 类型；文件被设计成走「中转站」，但中转站默认关、单文件、需手动上传，跨设备「复制文件→另一台粘贴」主路径实际不通 | `src/core/db.rs:1393-1421`、`src/core/i18n_keys.rs:700` |
| P1-3 | **无加密前提下的隐私边界不清** | 「隐私保护类型」只脱敏预览，条目仍入库、可搜、可同步；用户很容易误以为「已保护」。至少需要更明确的能力声明 | `src/core/i18n_keys.rs:105` |
| P1-4 | **搜索能力停在「够用」** | 无短语/正则/字段限定/日期范围；大历史下关键词扫描上限 10 000 行（超出即可能搜不到老条目），属能力边界而非 bug | `src/core/search.rs`、`src/state/app.rs:29-37` |
| P1-5 | **热键冲突只能事后回退** | 注册失败才 toast 回退，无「谁占用了」的排查视图；多设备/多应用场景下排障成本高 | `src/core/i18n_keys.rs:670-674` |
| P1-6 | **无首启引导与内置帮助** | 首次打开只有一个列表与托盘图标；官网文档是唯一帮助入口（外链，可用性未验证） | `README.md:37` |

### P2（锦上添花 / 定位取舍）

| # | 缺口 | 判断 |
|---|---|---|
| P2-1 | 粘贴栈 / 顺序粘贴 | 高级用户高频需求，与「简洁」定位不冲突，可作可选能力 |
| P2-2 | 插件 / 脚本 / 宏 / 触发器 | 与轻量定位冲突，建议明确「不做」，写进对外说明以免被拿去和 ClipboardFusion 对比 |
| P2-3 | CLI / URI / 本地 API | 集成向需求（快捷指令、脚本调用），可作为远期扩展点 |
| P2-4 | 中转站多文件 / 文件夹 / 断点续传 | 当前单文件 + 512 MiB 上限；多文件是自然下一步 |
| P2-5 | 标签层级 / 智能规则（按应用自动打标签） | 组织能力增强，非主路径 |
| P2-6 | OCR 语言/精度控制、识别结果可编辑 | OCR 默认关，主要风险是「识别错了没处改」 |
| P2-7 | 同步范围按标签/类型细化 | 当前只有收藏/图片两档 |
| P2-8 | 主题扩展（自定义配色、导入主题） | 现有明暗 + 强调色已够用 |

---

## 8. 证据索引

### 8.1 文档与元信息

| 文件 | 用途 |
|---|---|
| `README.md` / `README_EN.md` | 对外能力声明（核心功能 5 条、平台注意、渠道隔离） |
| `RELEASES.md`（0.1.0–0.6.0，45 个版本段） | 用户可见功能时间线；本次重点 0.5.2–0.6.0 |
| `AGENTS.md` | 项目硬约束：渠道隔离、i18n 清单、危险操作两次确认、开关组件、平台差异下沉 |
| `docs/competitive-analysis/00-scope-and-method.md` | 评分口径、证据等级、F1–F5 权重 |
| `docs/competitive-analysis/drafts/lead-measurements.md` | 同机体积/常驻采样、Release 落后情况 |

### 8.2 核心（`src/core/`）

| 文件 | 可证事实 |
|---|---|
| `settings.rs`（2546 行） | 全部配置字段与默认值（`:101-342`、`:344-471`、`:472-574`）；采集闸门与黑名单匹配（`:1712-1746`）；自启/管理员模式/提权（`:1000-1530`）；配置迁移与合并（`:668-800`、`:1634-1711`） |
| `types.rs`（1200 行） | 4 类内容 + `meta_type` + 11 种展示类型（`:12-72`）；四态路径状态机（`:215-281`）；`RichData` 字段含 ocr/qr/page_title（`:302-330`）；热键格式枚举（`:163-173`） |
| `db.rs`（5510 行） | schema 与索引（`:436-524`）；去重 upsert（`:538-594`）；保护谓词（`:100-150`）；同步快照排除 file（`:1393-1421`）；裁剪/过期清理/墓碑清理（`:2001-2160`）；清空历史（`:3031+`） |
| `migration.rs`（1140 行） | 四套协议版本（`:26-32`）；14 条 DB 迁移及描述（`:45-150`） |
| `sync.rs`（2313 行） | `SyncBackend` trait（`:27-106`）；payload 结构与墓碑（`:114-296`）；快照构建（`:318-474`）；四阶段合并与 LWW（`:563-800`） |
| `search.rs`（757 行） | 关键词切分、拼音/首字母匹配、匹配偏移与高亮分段（`:34-226`） |
| `filters.rs`（340 行） | 8 个筛选键（`:6-20`）；7 维筛选状态与 DB 谓词（`:35-52`、`:180-274`）；关键词在内存匹配（`:266-267`） |
| `secret.rs`（1185 行） | 密钥/令牌/私钥/URL 凭据识别与脱敏分段（`:1-60`） |
| `cache_cleanup.rs`（1797 行） | 六类清理任务与保护规则（`:1-70`） |
| `backup.rs`（818 行） | ZIP 备份/恢复、内容选择、同平台限制（`:1-45`、`:93`、`:187`） |
| `config_sync.rs`（1230 行） | 配置快照白名单、schema 版本、上限与校验（`:1-30`、`:34-50`、`:440-530`） |
| `transfer_types.rs`（308 行） | 中转清单/语义标签/512 MiB 上限/协议版本（`:10-20`） |
| `paths.rs`（845 行） | 便携模式判定、目录布局、旧目录迁移（`:145-215`、`:466-520`） |
| `i18n_keys.rs`（968 行，716 个 key） | 全部用户可见文案与双语单测（`:1-92`、`:907-968`） |
| `click_action.rs` / `text_transform.rs` / `merge_text.rs` / `color.rs` / `qr.rs` / `ocr.rs` / `emoji.rs` / `kaomoji.rs` / `symbols.rs` / `find_replace.rs` / `html_text.rs` / `rtf_text.rs` | 各自的纯逻辑能力与单测 |

### 8.3 服务（`src/services/`）

| 文件 | 可证事实 |
|---|---|
| `gpui_clipboard.rs`（576 行） | 捕获落库 + 分析 worker（链接/QR/OCR 三类任务队列，上限 64） |
| `backends/local_folder.rs`（1327 行） | 本地文件夹后端、原子写、冲突副本合并（`:151-260`）、Lamport 清单操作（`:18-50`） |
| `backends/webdav.rs`（1046 行） | WebDAV 后端、ETag 条件拉取/条件写、拒盲覆盖（`:38-60`、`:427-460`）、PROPFIND/MKCOL/blob |
| `transfer_station.rs`（2013 行） | 中转站运行时、摘要计算、清单重试、worker 线程模型（`:1-30`） |
| `update.rs`（1227 行）/ `updater.rs` / `install.rs` | 更新检查（GitHub，OSS 关闭）、下载校验、NSIS/DMG 安装（`install.rs:1-60`） |
| `image_compressor.rs` / `favicon.rs` / `url_title.rs` / `url_assets.rs` / `file_status.rs` / `copy_sound.rs` / `config_sync.rs` / `usage_touch.rs` / `data_operation.rs` | 图片压缩、站点图标、标题抓取、路径探测缓存、提示音、配置同步编排、用量写盘、维护互斥 |

### 8.4 平台（`src/platform/`）

| 文件 | 可证事实 |
|---|---|
| `clipboard.rs`（54 处 cfg） | 多格式监听、优先级、图片上限、PNG/DIB、异步缩略图、Linux TODO（`:1941`） |
| `paste.rs`（39 处 cfg） | Windows 粘贴快捷键解析、终端判定、SendInput 批量、UIPI 限制；macOS Cmd+V 分支（`:648-943`）；焦点恢复入口（`:510`） |
| `drag_out.rs` | 仅 Windows（`:23-27`）；DoDragDrop 重入问题说明（`:1-26`） |
| `hotkey.rs`（40 处 cfg）/ `hotkey_input.rs` / `windows_hotkeys.rs` | 热键事件模型、录制状态机、修饰键双击/鼠标键（Windows）、Win+V 判定（`:460`） |
| `keyboard_hook.rs` | 免聚焦快速窗的按键捕获：Windows LL 钩子（`:135+`）、macOS CGEventTap（`:547+`），并写下 macOS 输入法保证限制（`:1-25`） |
| `quick_window.rs` | Windows 快速窗口原生非激活策略（`WS_EX_NOACTIVATE`/DWM 圆角） |
| `focus.rs` / `focus_restore.rs` | 焦点记录/恢复（Windows UIAutomation） |
| `tray.rs` | 托盘菜单项与版本号展示 |
| `ocr_helper.m` | macOS Vision OCR 的 ObjC 桥 |
| `tag_window_windows.rs` / `tag_window_macos.rs` / `preview_flyout_*` / `preview_overlay_*` / `window_frame*` / `motion*` / `monitor.rs` / `system_font.rs` / `accent.rs` / `ime.rs` / `text_input.rs` / `window_manager.rs`（143 处 cfg） | 侧栏贴附、悬停预览、窗口材质/圆角、多显示器迁移、字体枚举、输入法、窗口生命周期 |

### 8.5 UI（`src/ui/`）

| 文件 | 可证事实 |
|---|---|
| `settings/mod.rs`（1316 行） | 6 个标签页与设置面板骨架（`:179-184`） |
| `settings/general.rs` / `clipboard.rs` / `hotkey.rs` / `data.rs` / `sync.rs` / `version.rs` | 各页分组与小节结构（行号见 §2） |
| `clipboard_list.rs`（5558 行） | 变高虚拟列表、增量分页、自动滚动策略、多选与指针/键盘路由（`:1-20`、`:684-705`、`:3823-3980`） |
| `clipboard_card.rs`（3074 行）/ `hover_toolbar.rs`（685 行）/ `context_menu.rs`（881 行） | 卡片渲染、悬停动作（`:527-556`）、右键菜单按类型分派（`:160-440`） |
| `quick_paste.rs`（2669 行） | 快速窗口高级粘贴模式计算（`:233-270`）、提示文案（`:2040-2085`） |
| `edit_panel.rs`（1477 行） | 编辑/备注、格式化工具、查找替换、自动保存 |
| `preview/*` / `rich_preview.rs` | 预览窗、连接线、内容渲染与降级提示 |
| `emoji_panel.rs`（597 行） | 三点分类面板、搜索、最近使用 |
| `filter_bar.rs` / `tag_filter.rs` / `tag_picker.rs` / `type_filter_config.rs` / `sidebar*.rs` | 类型/来源筛选、标签面板、标签选择、侧栏贴附 |
| `components/confirm_dialog.rs` | 两步确认 + 5 秒冷静期实现（`:18-70`） |
| `design/*` / `font.rs` / `transition.rs` / `motion_pref.rs` | 设计令牌、字号倍率、动效与减少动态效果 |

### 8.6 未验证清单（本文件未下结论的部分）

1. macOS 一切运行时行为（拖出以外，OCR/免聚焦/焦点恢复/开机自启/DMG 更新）——代码存在，未执行。
2. 官网 `clippi.rains-ailurus.cn` 与 `/docs` 内容完整度、可用性。
3. 官网/Release 资产与当前 0.6.0 版本一致性（`lead-measurements.md` 已记录最新 Release 仍为 v0.5.6）。
4. 拼音搜索的模糊音、多音字、繁体输入策略。
5. macOS Vision OCR 的语言集合与中文准确度。
6. WebDAV 在坚果云/Nextcloud 等具体服务上的兼容性（代码含 PROPFIND/MKCOL/PUT/GET/DELETE + ETag，未实测）。
7. Linux 下是否有任何可用性（代码只有 stub）。
8. 无障碍（屏幕阅读器遍历、焦点环）的系统性表现。
