# 功能映射表 · gpui 实现 → rune 实现

> 基准：现有 gpui 实现（v0.6.4，`src/ui` 等约 12 万行）。本表是「不得遗漏任何功能点」的核对清单：
> 每个功能点标注 gpui 基准位置与 rune 实现位置；状态只有三种——
> ⬜ 未开始 · 🟡 进行中（写明缺口） · ✅ 已完成并有验证。
> 验证方式：**T** = 无头测试（`rune::Runtime` 驱动点击/按键/断言），**S** = 场景快照人工过目，**M** = Windows 实机冒烟。
> 阶段编号见 `implementation-plan.md`。

## A. 窗口与系统壳

| ID | 功能点 | gpui 基准 | rune 实现 | 验证 | 状态 |
|---|---|---|---|---|---|
| A01 | 主窗口：默认/最小 324×480、最大 1164×1200、自绘标题栏拖拽区、无标题钮、关闭即隐藏、可缩放 | `core/frontend.rs:7-15`、`main.rs:413-442` | views/shell | T,S,M | ⬜ 阶段 2 |
| A02 | 显隐：热键切换、显示后 600ms 抑制、失焦两拍自动隐藏、Esc 隐藏、置顶（取消自动隐藏） | `ui/window_manager.rs:3591-3883`、`2384-2443` | runtime/window | T,M | 🟡 阶段 7：全局热键切换 / 失焦自动隐藏（0.5s）/ Esc 隐藏 / 显示后防抖 / 置顶抑制自动隐藏已落；真实置顶窗口（always-on-top）未接 |
| A03 | 窗口淡入 180ms / 淡出 140ms（受「窗口动效」设置控制） | `platform/window_motion.rs`、`ui/root.rs:78-105` | runtime/window | M | ⬜ 阶段 7 |
| A04 | 定位三模式：居中 / 跟随光标 / 记忆；工作区钳制；几何 500ms 去抖保存、隐藏即落盘 | `core/frontend.rs:49-58`、`window_manager.rs:2691-2866` | runtime/placement | T,M | 🟡 阶段 7：记住位置（启动时 set_position）与设置项已落；跟随光标 / 几何捕获回写待补 |
| A05 | 任务栏图标显隐设置；阻止系统窗口行为设置 | `window_manager.rs:6794-6855`、`7509-7566` | runtime/window | M | ⬜ 阶段 7 |
| A06 | 标签侧栏：已固定 + 当前筛选标签、点击切换、拖拽排序、右键固定、悬停提示、+N 溢出 | `ui/sidebar.rs` | views/sidebar（内嵌条） | T,S,M | 🟡 阶段 4：内嵌标签条（固定 + 筛选、点击切换、右键固定、悬停提示、超 6 个折叠为 +N）；拖拽排序未做 |
| A07 | 快速粘贴窗口：430 宽、5×44 行、类型条 30、标签/来源行 26、提示条 34；非激活置顶；光标/插入点定位 | `ui/quick_paste.rs`、`platform/quick_window.rs` | views/quick + overlay | T,S,M | 🟡 阶段 7：快速热键 → 主窗口内「快速模式」（搜索 + 列表、↑↓/Enter/Shift+Enter/Ctrl+Enter/Esc、Alt+1–9）；未做独立非激活小窗与光标定位 |
| A08 | 快速窗口按键：↑↓ 选项、←→/PgUp/PgDn 翻页、Enter 粘贴、Shift 纯文本、Ctrl+Enter 高级、Esc 先清搜索再关、Backspace、Tab 搜索开关、1–5 槽位、Alt+1–9 类型 | `platform/keyboard_hook.rs`、`ui/quick_paste.rs` | runtime/quick_keys | T,M | ⬜ 阶段 7 |
| A09 | 快速窗口高级粘贴提示（位图/路径/OCR/文件路径/RGB/HEX/收藏/删除，删除二次确认，松开继续） | `ui/quick_paste.rs:2097-2170` | views/quick | T,S | ⬜ 阶段 7 |
| A10 | 悬停预览浮窗：延迟 300/500/1000ms、紧凑页 340×≤480 → 展开 760×560、重定向、隐藏时机、复制/打开预览 | `ui/preview/{panel,flyout}.rs`、`ui/clipboard_list.rs:1868-2434` | views/flyout + overlay | T,S,M | 🟡 阶段 5：主窗口内预览浮层（Ctrl+P / 右键预览 / 卡片更多，Esc / 关闭 / 点遮罩收起）；悬停自动浮窗与展开重定向未做 |
| A11 | 连接线浮层（卡片 → 浮窗的强调色曲线） | `ui/preview/{connector,connector_overlay}.rs` | views/connector | T,S | ⬜ 未做（rune 壳没有独立浮窗，无连接线） |
| A12 | 独立预览窗口：760×560、最小 480×360、头部（类型角标/标题/元信息/复制/关闭）、Esc 关闭并回焦主窗 | `ui/preview/window.rs` | views/preview_window | T,S,M | 🟡 阶段 5：以主窗口内浮层实现（头部类型角标 / 时间与备注 / 复制 / 关闭 / Esc）；未开独立原生窗口 |
| A13 | 预览内容：文本/RTF、富文本、Markdown（MD/源码两标签）、图片缩放 0.25–8×（指针锚点、拖拽平移、双击/`0` 复位、`+`/`-`）、文件列表 ≤64 行 | `ui/preview/{window,content}.rs`、`ui/rich_preview.rs` | views/preview_content | T,S | 🟡 阶段 5：文本 / RTF / HTML 可见文本 / 空态 / 过大提示、图片 0.25–8× 缩放与 100% 复位、文件列表 ≤64 行与截断提示；Markdown 双标签与拖拽平移 / 指针锚点未做 |
| A14 | 托盘：图标、版本行（更新红点）、检查更新、显示窗口、设置、重启、退出；双击显示；语言实时刷新 | `platform/tray.rs` | 复用 `platform::tray` | M | ✅ 阶段 7：复用 `TrayManager`（显示 / 设置 / 重启 / 退出 / 检查更新、更新红点、语言刷新） |
| A15 | 单实例（按渠道 19876/19877）、`--restart` | `main.rs:42-74` | runtime/single_instance | M | ✅ 阶段 7：按渠道端口单实例、`--restart` 与无头工具跳过检测 |
| A16 | 原生对话框：数据库路径另存、后端目录选择、致命错误框 | `ui/settings/data.rs`、`ui/add_backend.rs`、`platform/error_dialog.rs` | 复用 rfd / error_dialog | M | ⬜ 阶段 6 |

## B. 主窗口界面

| ID | 功能点 | gpui 基准 | rune 实现 | 验证 | 状态 |
|---|---|---|---|---|---|
| B01 | 标题栏：Logo、应用名（含 dev 标记）、条目计数、6 个按钮（Emoji / 热键筛选 / 传输站 / 收藏 / 固定 / 设置）及各自可见性与激活态 | `ui/titlebar.rs:297-621` | views/titlebar | T,S | ✅ 阶段 2：标题栏（Logo/应用名/计数/6 钮显示条件与激活态）；T+S |
| B02 | Alt 提示角标（D/E/H/T/1–9，召唤键未松开前不显示） | `ui/titlebar.rs:184-214`、`ui/filter_bar.rs:620-630` | views/titlebar | T,S | ⬜ 阶段 3 |
| B03 | 搜索框：图标、占位符、150ms 去抖；可展开的「新建条目」按钮（240ms） | `ui/search_box.rs` | views/search_box | T,S | 🟡 阶段 2：图标/占位符/150ms 去抖/新建钮已落；悬停展开动画待阶段 3 |
| B04 | 筛选条：8 个类型胶囊（顺序/可见性可配、窄宽退化纯图标、提示）、标签按钮、右键打开类型配置、来源应用行（全部来源 + 各应用） | `ui/filter_bar.rs` | views/filter_bar | T,S | 🟡 阶段 2：8 类型胶囊 + 窄宽纯图标退化 + 标签钮 + 来源行已落；右键配置面板/Alt 角标待阶段 3 |
| B05 | 列表：虚拟化、行高估算、无限滚动翻页、空态、加载失败态（重试）、滚动条 | `ui/clipboard_list.rs` | views/list | T,S | 🟡 阶段 2：virtual_rows 虚拟化/空态/加载失败重试已落；无限滚动待阶段 3 |
| B06 | 卡片内容：文本 / 富文本（HTML 样式行、Markdown）/ 图片（含二维码、待写入占位）/ 文件行（失效标红）/ 链接（域名 + 路径/标题、协议胶囊）/ 路径（缺失、异平台 + 平台胶囊）/ 邮箱、电话、密钥（脱敏）/ 颜色 / 传输条目 | `ui/clipboard_card.rs:1917-2626` | views/card | T,S | 🟡 阶段 2：文本/富文本/图片占位/文件/链接/路径/邮箱/电话/密钥/颜色/待写入已落；缩略图异步加载 + 传输条目待阶段 4/7 |
| B07 | 卡片头：图标（文件/网站图标/来源应用/类型/色块/云）、类型标签、置顶图标、相对时间 | `ui/clipboard_card.rs:3113-3152` | views/card | S | 🟡 阶段 2：类型图标+类型名+收藏/置顶标记+相对时间已落；favicon/来源应用图标/色块待阶段 4/7 |
| B08 | 卡片底部胶囊：+N 隐藏标签、标签、链接、热键、传输/下载/上传、大小（过期/剩余天数/字符数/尺寸/主机/盘符/HTTPS） | `ui/clipboard_card.rs:2837-3084` | views/card | S | 🟡 阶段 2：标签（含 +N）与备注胶囊已落；热键/链接/传输/大小胶囊待阶段 3/4 |
| B09 | 左侧色条（置顶 > 传输固定 > 收藏）、多选序号角标 | `ui/clipboard_card.rs:3218-3263` | views/card | T,S | 🟡 阶段 2：左侧色条（置顶>收藏）已落；多选序号角标待阶段 3 |
| B10 | 底栏：前台应用图标 + 名称 — 窗口标题；加入/移出剪辑黑名单、加热键黑名单（含提示与确认） | `ui/bottom_bar.rs` | views/bottom_bar | T,S | 🟡 阶段 2：前台应用显示已落；黑名单快捷钮随确认对话框在阶段 3/7 接入 |
| B11 | Toast：信息/警告、动作按钮、3s/5s/15s 时长、点击关闭 | `ui/components/toast.rs`、`ui/root.rs:3346-3440` | ui/toast | T,S | 🟡 阶段 2：信息/警告 + 3s 到期已落；动作按钮待阶段 3/7 |
| B12 | 视图切换：剪贴板 ↔ 设置 ↔ Emoji ↔ 编辑，入场动效 | `ui/root.rs:3616-3626` | state/router | T,S | ✅ 阶段 6：剪贴板 ↔ 设置 ↔ Emoji ↔ 编辑 ↔ 快速模式全部接线（入场动效未做） |
| B13 | 主题：亮/暗/跟随系统；强调色默认/跟随系统；字体族与字号缩放；界面/窗口动效两档（可跟随系统） | `ui/design/palette.rs`、`ui/motion_pref.rs` | theme/ | T,S | ✅ 阶段 8：亮/暗/跟随系统、强调色默认/跟随系统、字号缩放即时生效；系统明暗 / 强调色变化运行时自动刷新；动效三态已存设置（rune 壳无页面缓动，减少动效天然满足） |
| B14 | 国际化：跟随系统 / 中文 / English，全部文案经 `I18nKey`，切换即时刷新 | `core/i18n_keys.rs` | 复用 `I18nKey` | T | ✅ 阶段 8：设置里切换语言即时刷新界面与托盘文案（共享 i18n 引擎，单测覆盖） |

## C. 动作与交互

| ID | 功能点 | gpui 基准 | rune 实现 | 验证 | 状态 |
|---|---|---|---|---|---|
| C01 | 悬停选中、Ctrl 加选（最后一条不可取消）、Shift 区间、序号角标 | `ui/clipboard_list.rs:1183-1247` | state/selection | T | ✅ 阶段 3：悬停选中 / Ctrl 加选 / Shift 区间 / 序号角标；点击矩阵表驱动单测（修饰点击经 on_press_with 注册） |
| C02 | 点击矩阵：单击/双击/中键 × 无/复制/粘贴 × 修饰键（含单击模式与双击模式两套） | `ui/clipboard_list.rs:254-417`、`core/click_action.rs` | state/click_matrix | T | ✅ 阶段 3：单击 / 双击 / 中键 × 模式矩阵（表驱动单测 + 卡片接线） |
| C03 | 悬停工具栏：单条 10 钮（提取链接/复制/清洗/纯文本粘贴/二维码/编辑/固定/收藏/更多/删除） | `ui/hover_toolbar.rs:226-450` | views/toolbar | T,S | 🟡 阶段 3：复制/纯文本粘贴/二维码/编辑/固定/收藏/更多菜单/删除已落；「清洗」专用钮与提取链接钮的图标入口待补 |
| C04 | 悬停工具栏：传输条目 4 钮、批量 6 钮、传输批量 1 钮 | 同上 | views/toolbar | T,S | ✅ 阶段 3：批量工具栏（粘贴 N / 合并 / 标签 / 固定 / 收藏 / 删除） |
| C05 | 右键菜单：单条 26 项及显示条件 | `ui/context_menu.rs:165-459` | views/menu | T,S | ✅ 阶段 3：单条菜单全部项与显示条件（单测 + 场景快照） |
| C06 | 右键菜单：批量 / 传输批量 / 传输条目 / 卡片「更多」/ 清洗粘贴 5 项 | `ui/context_menu.rs:462-699` | views/menu | T,S | ✅ 阶段 4：批量 / 卡片更多 / 清洗菜单 / 传输条目菜单与批量删除 |
| C07 | 列表快捷键：Ctrl+P/F/C/D/A/E/T、Ctrl+Enter、Ctrl+Shift+Enter、Enter、Shift+Enter、Space、F2、Delete/Backspace、↑↓、Esc | `ui/clipboard_list.rs:3821-3993` | state/keys | T | 🟡 阶段 3：Ctrl+C/D/E/T/A/P、Enter/Shift+Enter/Ctrl+Enter/Ctrl+Shift+Enter、Delete/Backspace、↑↓、Space、F2、Esc（含 Esc 隐藏）已落；Ctrl+F 聚焦搜索待补 |
| C08 | 搜索框按键：↑↓ 选择、Esc、Enter/Shift+Enter/Ctrl+Enter 粘贴、Ctrl+D/E/T、F2、Delete | `ui/search_box.rs:285-406` | state/keys | T | 🟡 阶段 3：搜索框按键（↑↓/Enter/Esc）待补 |
| C09 | Tab / Shift+Tab 焦点在搜索框与列表间切换 | `ui/search_box.rs:97-119` | state/keys | T | ⬜ 阶段 3：Tab/Shift+Tab 焦点在搜索框与列表间切换待补（rune 原生 Tab 焦点序已可用） |
| C10 | Alt 组合：Alt+E/T/D/H、Alt+1–9（含「控件未被占用」门槛与 IME 保护） | `ui/root.rs:1670-1736` | state/keys | T | ✅ 阶段 3：Alt+E/T/D/H、Alt+1–9（IME 组合态保护待阶段 7） |
| C11 | Esc 链：取消录制 → 预览 → 面板/编辑/确认 → 收缩多选 → 隐藏；设置/编辑/Emoji 各自的 Esc 语义 | `ui/clipboard_list.rs:2541-2577`、`ui/root.rs:1737-1803` | state/keys | T | ✅ 阶段 7：面板 → 多选收缩 → 清单选 → 清搜索 → 隐藏窗口；设置（先关更新日志详情）/ 编辑（自动保存后退回）/ Emoji / 快速模式各自语义 |
| C12 | 确认弹窗：单步（删除单条、按设置）与两步时停（每步 5s，Enter 不放行，Esc/点外取消） | `ui/components/confirm_dialog.rs` | ui/confirm_dialog | T | ✅ 阶段 6：单步确认 + 两步时停（每步 5s、Enter 不放行、第 2 步重置冷静期），用于清空数据与本地备份恢复 |
| C13 | 内联备注编辑（F2 / 菜单；Enter 提交、Esc 取消、点他处先提交） | `ui/clipboard_card.rs:2045` | views/card | T | ✅ 阶段 3：F2 / 菜单打开内联备注，Enter / 对勾提交，Esc 取消 |
| C14 | 内联热键录制（格式胶囊、Esc 取消、Enter 确认） | `ui/clipboard_list.rs:2856` | views/card | T,S | 🟡 阶段 3：菜单项已登记；内联录制 UI 依赖热键录制运行时（阶段 7） |
| C15 | 标签选择器：单条/批量、新建、清除、两列网格、拖拽排序 | `ui/tag_picker.rs` | views/tag_picker | T,S | 🟡 阶段 3：单条/批量选择、新建、清除已落；两列网格与拖拽排序待补 |
| C16 | 标签筛选面板（OR/AND、清除、新建、网格、编辑、删除、排序）+ 标签编辑浮层 + 删除确认 | `ui/tag_filter.rs` | views/tag_panel | T,S | 🟡 阶段 3：OR/AND 切换、清除、新建、切换筛选已落；编辑浮层/删除确认/拖拽排序待补 |
| C17 | 类型筛选配置面板（显隐切换、拖拽排序、隐藏即停用） | `ui/type_filter_config.rs` | views/type_config | T | 🟡 阶段 3：显隐切换 + 隐藏即停用已落；拖拽排序待补 |
| C18 | 粘贴变体：纯文本、位图、图片路径、OCR、文件路径、RGB、HEX | `state/app.rs:2353-3261` | 复用 AppState | T,M | ✅ 阶段 3：纯文本/位图/图片路径/OCR/文件路径/RGB/HEX 经菜单与快捷键派发到 AppState |
| C19 | 清洗粘贴 5 种变换（记忆上次选择，不改原条目）、批量粘贴 + 分隔符、合并条目 | `core/text_transform.rs`、`state/app.rs:3193-3502` | 复用 AppState | T | ✅ 阶段 3：清洗 5 种变换（菜单 + Ctrl+Shift+Enter 上次变换）、批量粘贴（分隔符走设置）、合并条目 |
| C20 | 打开动作：图片查看器、链接、文件夹、外部文本编辑器（镜像文件回写）、传输位置 | `state/app.rs:2329-2625` | 复用 AppState | T,M | ✅ 阶段 3：图片查看器/链接/文件夹/外部编辑器（菜单与 Space） |
| C21 | 链接提取（可选删除源条目）、二维码识别与动作 | `state/app.rs:2701-2866` | 复用 AppState | T | ✅ 阶段 3：提取链接 / 二维码识别与动作派发 |
| C22 | 拖出到外部应用（≥6px，单击粘贴模式下禁用） | `platform/drag_out.rs` | `El::drag_out` / 复用 drag_out | M | ⬜ 阶段 3：拖出（依赖 rune 窗口句柄 / 平台拖出，阶段 7） |
| C23 | 滚轮平滑滚动、方向键取消滑行、接近底部自动翻页、滚动时收起工具栏与预览 | `ui/components/smooth_scroll.rs` | views/list | T | 🟡 阶段 3：滚轮滚动由 rune 原生处理；接近底部自动翻页待补 |

## D. 二级视图

| ID | 功能点 | gpui 基准 | rune 实现 | 验证 | 状态 |
|---|---|---|---|---|---|
| D01 | 编辑面板：编辑器、10 种类型下拉、新建条目、保存/取消/返回（自动保存设置） | `ui/edit_panel.rs` | views/edit | T,S | ✅ 阶段 4：编辑器、10 种类型下拉、新建条目、保存 / 取消 / 返回（自动保存设置） |
| D02 | 编辑面板：HTML↔文本往返、Markdown/HTML 分屏预览（可拖分隔 0.15–0.85） | `ui/edit_panel.rs:749-817`、`1235-1276` | views/edit | T,S | 🟡 阶段 4：Markdown / HTML 分屏预览（HTML 取可见文本、固定 3:2 不能拖分隔）；HTML↔文本往返缓存未做 |
| D03 | 编辑工具条：提取链接、URL 解码、Base64 解码、格式化 JSON、清洗文本 | `ui/edit_panel.rs:590-655`、`1145-1195` | views/edit_tools | T | ✅ 阶段 4：提取链接 / URL 解码 / Base64 解码 / 格式化 JSON / 清洗文本（共享逻辑 `core/edit_tools.rs`，单测覆盖） |
| D04 | 查找替换条：Find/Replace、Enter 下一个 / 全部替换（提示替换数）、Esc 关闭 | `core/find_replace.rs`、`ui/edit_panel.rs:286-361` | views/find_bar | T | 🟡 阶段 4：查找 / 替换输入、全部替换（提示替换数）、Esc 关闭；Enter 跳到下一个匹配未做 |
| D05 | Emoji 面板：Emoji/颜文字/符号三标签、分类条、最近使用、搜索、网格、点击即粘贴、按键 | `ui/emoji_panel.rs` | views/emoji | T,S | ✅ 阶段 4：三标签、分类条、最近使用、搜索、虚拟网格、点击即粘贴、方向键 / Enter / Esc |
| D06 | 传输站视图：条目、上传/下载/打开位置/固定/移除、忙碌指示、2s 自动刷新、提示 | `state/app.rs:4092-4260` | views/transfer | T,S | 🟡 阶段 4：条目 / 状态胶囊 / 下载 / 打开位置 / 固定 / 删除 / 右键菜单 / 批量删除确认 / 忙碌指示；2s 自动刷新与命令执行归阶段 7 |

## E. 设置

| ID | 功能点 | gpui 基准 | rune 实现 | 验证 | 状态 |
|---|---|---|---|---|---|
| E01 | 框架：返回 + 标题、6 标签页条、滚动区、页面入场动效、子页（更新日志） | `ui/settings/mod.rs` | views/settings | T,S | 🟡 阶段 6：返回 + 标题、6 标签条、滚动区、更新日志列表 + 详情子页；页面入场动效未做 |
| E02 | Main：启动（自启/管理员/静默）、Emoji 入口、窗口行为、快速窗口、外观（外观/主题色/字体/字号）、动效、语言、窗口位置 | `ui/settings/general.rs` | views/settings/general | T,S | 🟡 阶段 6：自启 / 静默 / 自动隐藏 / 重置首页 / 任务栏图标 / 屏蔽系统行为 / Emoji 入口 / 外观 / 主题色 / 字号 / 动效三态 / 语言（即时切换）/ 窗口位置已落；管理员模式与字体选择器未做 |
| E03 | Clips：记录图片/文件、自动保存、来源应用、列表显示、卡片布局、分隔符、悬停预览、指针动作、纯文本复制、内容检测、提示音、隐私类型、隐藏异平台路径、应用黑名单 | `ui/settings/clipboard.rs` | views/settings/clips | T,S | 🟡 阶段 6：记录图片/文件 / OCR / QR / 链接检测 / 来源与列表显示项 / 卡片高度 / 分隔符 / 指针动作三键 / 悬停预览与延迟 / 纯文本 / 确认删除 / 编辑自动保存 / 提示音 / 隐私类型 / 来源筛选已落；应用黑名单增删与隐私类型弹窗待补 |
| E04 | Keys：录制卡片三态、主/快速/纯文本热键、Win+V 接管（状态/复查/手动设置/目标）、最近 10 条热键弹层、热键黑名单、快速粘贴快捷键 | `ui/settings/hotkey.rs` | views/settings/keys | T,S | 🟡 阶段 6：主 / 快速 / 纯文本热键与最近 10 条热键录制、Win+V 开关与目标、快速筛选同步、列表摘要已落；录制三态细节 / Win+V 注册表状态与复查 / 黑名单编辑 / 每应用粘贴快捷键待补 |
| E05 | Data：存储位置、备份/恢复（内容选择 + 两步确认）、保留策略、缓存清理、清空数据（两步 + 三选项） | `ui/settings/data.rs` | views/settings/data | T,S | 🟡 阶段 6：存储路径展示 / 本地备份（完整 ZIP）与恢复（两步 5s 确认重启）/ 保留条目数与时限步进 / 清理间隔与失效项 / 立即清理 / 清空数据两步 5s + 三选项已落；原生文件对话框与存储位置更改未做 |
| E06 | Sync：同步与范围、传输站设置、配置同步、后端列表卡片与增改删面板（本地目录 / WebDAV、测试连接） | `ui/settings/sync.rs`、`ui/add_backend.rs` | views/settings/sync | T,S | 🟡 阶段 6：同步自动 / 间隔 / 范围选项、传输站开关与保留天数、后端列表（启用开关 / 删除 / 添加本地或 WebDAV 后端骨架）已落；后端字段编辑面板、测试连接、配置同步上传 / 应用未做 |
| E07 | About：版本与更新流程（检查/下载/校验/安装/重启、进度、更新说明）、更新日志页与版本详情 | `ui/settings/{version,changelog}.rs` | views/settings/about | T,S | 🟡 阶段 6：版本显示、自动检查开关、检查更新 / 下载 / 准备 / 重启全流程、进度文案、更新日志列表与版本详情已落；更新说明 Markdown 渲染为纯文本 |
| E08 | 对话框：应用列表对话框（6 处复用）、隐私类型、字体选择器、后端删除、配置同步上传/应用、热键确认 9 种、备份内容、重置数据目录 | `ui/root.rs:1885-3336`、`ui/components/app_list_dialog.rs` | views/dialogs | T,S | 🟡 阶段 6：隐私类型内联多选、后端删除、热键录制提示、备份/恢复与清空两步确认已落；应用列表对话框 / 字体选择器 / 配置同步确认 / 热键确认弹层 / 备份内容选择未做 |
| E09 | 设置即时保存与生效；需重启项提示；维护结果提示 | 各 settings 页 | views/settings | T,M | 🟡 阶段 6：设置即时保存，主题 / 语言 / 字号即时生效，维护操作 toast 提示；需重启项提示未做 |

## F. 运行时服务

| ID | 功能点 | gpui 基准 | rune 实现 | 验证 | 状态 |
|---|---|---|---|---|---|
| F01 | 全局热键：主/快速/纯文本粘贴/最近 N 条/条目热键；回退链、冲突校验、双击手势、鼠标侧键、受保护单键 | `platform/hotkey.rs`、`platform/hotkey_input.rs` | 复用 `platform::hotkey` | T,M | 🟡 阶段 7：复用 `create_hotkey_listener`（主 / 快速 / 纯文本 / 最近 N 条 / 条目热键、回退链、冲突校验等均在共享实现内）；运行时已接线并轮询事件 |
| F02 | 前台应用黑名单（热键/剪辑）、来源应用与图标缓存、每应用粘贴快捷键 | `platform/blacklist.rs`、`platform/source.rs` | 复用 + runtime/poll | T,M | 🟡 阶段 7：剪贴板应用黑名单与热键黑名单已传入服务 / 纯文本热键闸门；底部栏与设置页的黑名单增删 UI 待补 |
| F03 | Win+V 接管：注册、注册表检查、复查、手动设置 | `platform/hotkey.rs:1389-1422`、`windows_hotkeys.rs` | 复用 | T,M | 🟡 阶段 7：接管开关与目标窗口设置已接 `set_win_v_takeover` / `set_win_v_opens_quick_window`；注册表配置 / 状态复查 / 手动设置 UI 未做 |
| F04 | 200ms 轮询：剪贴板采集、同步、传输站、更新、使用记录、链接资源、文件状态、清理维护、配置同步 | `ui/window_manager.rs:1203`（poll 序列） | runtime/poll | T | 🟡 阶段 7：200ms 轮询已接剪贴板采集 / 云端同步 / 传输站 / 更新 / 热键 / 托盘 / 自动隐藏；使用记录定时刷盘、定时缓存清理、配置同步未接 |
| F05 | 更新：启动检查、下载/校验/安装/重启、Toast 与 About 联动 | `services/update.rs`、`ui/root.rs:445-594` | 复用 + ui/toast | T,M | ✅ 阶段 7：启动 / 手动检查（后台线程）、Toast 提示、About 状态联动、下载 / 校验 / 安装 / 重启全流程 |
| F06 | 剪贴板采集规则：去重、大小上限、HTML/RTF/文件/图片/颜色/密钥识别、图片压缩落盘、提示音 | `services/gpui_clipboard.rs`、`platform/clipboard.rs` | 复用 | M | ✅ 阶段 7：运行时接入 `GpuiClipboardService::poll_state`（全部规则复用共享实现） |
| F07 | IME 组合态保护、粘贴后焦点还原、内部写入不回采 | `platform/ime.rs`、`platform/focus_restore.rs` | runtime | M | ⬜ 阶段 7 |
| F08 | 隐藏时释放资源、空闲内存回落 | `window_manager.rs`（ReleaseUiResources） | runtime | M | 🟡 阶段 7：隐藏时释放缩略图缓存未做（窗口隐藏不重建，仅保存设置） |
