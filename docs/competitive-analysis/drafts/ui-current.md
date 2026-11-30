# Clippi 当前 UI 现状审计（v0.6.0 · wait @ 7cdd108）

> 审计对象：Clippi `wait` @ `7cdd108`（v0.6.0，2026-11-26 发布提交），Rust + GPUI（`gpui-pre 0.3.12` + `gpui-kit 0.10.0`），Windows 主验证平台。
> 审计日期：2026-11-28。只读审计：未修改任何源码/配置/数据，本文件是唯一写入产物。
> **证据等级**沿用 [00-scope-and-method.md](../00-scope-and-method.md) §3.2：A=本仓可复现实测（源码计数、行号）；B=仓库文档/构建配置自述或上游 crate 源码；C=外部二手（本文未使用）；D=由代码结构推断、未直接观察。运行期交互与观感一律标注【未验证】。
> **重要限制**：本次**没有运行 GUI、没有任何运行时截图**。所有"看起来/手感/动画观感"结论均来自代码与旧截图，证据等级最高 B/D。`docs/ui-redesign/requirements.md` 与 `design.md` 是**改造目标**，不等于现状；两者与当前代码已出现明显漂移（见 §7 P1-4）。

---

## 一、方法与证据等级

### 1.1 取证范围

- `docs/ui-redesign/requirements.md`（245 行）、`design.md`（566 行）：设计目标与验收口径（B）。
- `src/ui/` 全部 66 个 `.rs`、54,004 行；重点：`design/`（7 文件）、`widgets.rs`（1444）、`root.rs`（3781）、`clipboard_list.rs`（5815）、`clipboard_card.rs`（3253）、`quick_paste.rs`（2783）、`settings/mod.rs`（1381）、`sidebar.rs`（799）、`preview/`、`components/`。
- `assets/theme.json`（117 行）、`src/ui/font.rs`、`src/platform/hotkey.rs`（106 KB）、`src/core/frontend.rs`、`src/core/settings.rs`、`Cargo.toml`。
- 视觉证据：`docs/images/UI.png`、`docs/ui-redesign/baseline/100/{light,dark}/{main,quick,sidebar}.png` 及其 `manifest.json`（见 §八）。

### 1.2 方法

- 静态扫描用 PowerShell `Select-String -CaseSensitive`（本机无 `rg`）统计字面量、令牌调用、动效 API、`role`/`tab_stop`、快捷键分支；所有计数可由文件路径与行号复核（A）。
- 逐文件阅读门禁测试、控件工厂、三个窗口的渲染入口与键盘处理（A/B）。
- 对照设计文档逐条判定"已落地/部分落地/未落地"（B）。

### 1.3 无法取证的项

| 项 | 原因 | 等级 |
|---|---|---|
| 门禁测试是否通过 | `cargo test --bin clippi ui::design::` 在本机构建失败：`ring 0.17.14` 编译时 MSVC `cl.exe` 报 `D8050: cannot execute c1.dll`，与本次改动无关；未跑通全部单测 | 【未验证】 |
| 当前版本真实渲染 | 未启动 GUI，无运行时截图 | 【未验证】 |
| 125%/150% DPI 下的裁切与观感 | 无采集脚本产物、无系统缩放切换 | 【未验证】 |
| 悬停/按下/动画的实际手感 | 仅代码可证，无屏幕录制 | 【未验证】 |
| 屏幕阅读器（Narrator/VoiceOver）实际朗读 | 未运行辅助技术 | 【未验证】 |

---

## 二、界面架构与布局

### 2.1 原生窗口 / 表面清单

| 表面 | 载体 | 尺寸（逻辑像素） | 关键证据 |
|---|---|---|---|
| 主面板 | `RootView`，主窗口 | 默认/最小 324×480，最大 1164×1200；窗口透明、系统画框/DWM 圆角，自绘面板圆角 12 | `src/core/frontend.rs:8-15,46`；`src/ui/root.rs:1808-1895` |
| 快捷粘贴窗 | 独立 `WindowKind::PopUp`，不激活、不走前台 | 宽 430；高 = 5 行×44 + 行条(30/26/26) + 底提示 34，动态计算 | `quick_paste.rs:30-58,323-336`；`window_manager.rs:5912-5926` |
| 标签条 | 附着于主窗口的原生子窗口（`WindowKind::PopUp`，`is_movable:false`） | 宽 36+6=42；行高 24；顶部 65、底部 8 | `src/platform/tag_window.rs:12-31`；`src/ui/sidebar_window.rs:33-57` |
| 悬停预览浮层 | 不激活 `PopUp`，内联紧凑卡 + 同一窗口内展开为全尺寸 | 紧凑 340×(120~480)；展开 760×560 | `preview/panel.rs:25-27`；`preview/flyout.rs:20-21`；`window_manager.rs:5484-5510` |
| 独立预览窗 | 普通窗口 | 760×560，最小 480×360 | `window_manager.rs:5677-5684` |
| 预览连接线覆盖层 | 100×100 透明 `PopUp` | 覆盖全屏的绘制层 | `window_manager.rs:5396-5420` |
| 应用内叠加层 | 主窗口内绝对定位 | 标签筛选、类型筛选配置、标签编辑、右键菜单、确认框、Toast、设置页子对话框 | `root.rs:1940-2135,2240-2360` |

结论：**六个原生表面**（主面板 / 快捷窗 / 标签条 / 悬停预览 / 独立预览 / 连接线）+ 主窗口内叠加层。多窗口意图明确，但预览一层就占三个原生窗口（浮层、连接线、独立窗），复杂度集中在 `window_manager.rs`（8182 行）。

### 2.2 主面板纵向结构

| 区域 | 高度 | 实现 | 设计目标对照 |
|---|---|---|---|
| 标题栏 | 30（`titlebarHeight` 令牌） | 左 Logo 20 + 名称；右 6 个 28×28 图标钮（Emoji/热键/中转/收藏/置顶/设置） | 目标 30 + 6 按钮，**已落地**（`titlebar.rs:19-41,219,271-492`） |
| 搜索框 | 28（`Ctrl::Input`） | 左侧图标 + 占位符 + "新建"胶囊按钮（展开 240 ms） | 目标 28，高度已落地；动效时长越界（见 §7 P1-3） |
| 筛选条 | 22（`Ctrl::Chip`） | 类型筛选 = 等宽图标 chip（非分段滑块）；来源应用横向滚动 chip；尾部标签按钮 | 目标 22，高度已落地；**分段控件未落地**（`filter_bar.rs:132,152-165,462-590`） |
| 列表 | flex | `v_virtual_list`；卡片高度 68/96/128 三档；左右内边距 8，上下 4/8；滚动条槽 16 | `clipboard_list.rs:44,47,3787-3788,4039`；`clipboard_card.rs:9,1257-1330` |
| 底栏 | 26（`bottomBarHeight` 令牌） | 前台应用图标 16 + 名称 12 + 窗口标题 10（ellipsis）；右 2 个 22×22 按钮 | 目标 26，**已落地**（`bottom_bar.rs:54,89-181`） |
| 设置页导航 | **36（硬编码 `px(36.)`）** + 6 `mt` | 返回箭头（纯 div）+ "设置" 16px BOLD | 目标"10.2 顶栏返回 28×28 + TITLE"；高度未令牌化（`settings/mod.rs:565-610`） |
| 设置页 Tab | 32（`Ctrl::Btn`） | `WaitTabs` 分段滑块，250 ms 滑移，6 等分 | 目标分段/下划线滑移，**已落地**（`components/wait_tabs.rs:79-150`） |
| 设置分组行 | ≥68（`settingsRowHeight` 令牌） | `widgets::settings_row` 行首图标列 + 标题/描述 + 控件 | `widgets.rs:1121` |

三处以上说明：标题栏 / 搜索 / 筛选 / 底栏四个高度已对齐设计令牌；**设置导航 36 px 是唯一未令牌化的主结构高度**。

### 2.3 快捷窗与侧栏几何

- 快捷窗：5 个可见行 × 44；类型条 30、标签行 26、来源行 26、底部提示条 34；搜索框 158×22；水平内边距 12、列表内缩 4；圆角 8。所有值均为文件内常量而非 `theme.json` 令牌（`quick_paste.rs:30-58`）。
- 标签条：宽 56 = 36（内容）+ 6×2（阴影余量）+ 8 余量（`tag_window.rs:29-31` 实为 36+6=42，截图 42×84 与之一致）；`SIDEBAR_TOP_OFFSET=65` 由标题栏 30 + 1 + 搜索 28 + 6 推导（`sidebar.rs:31`），与主面板结构耦合但未共享令牌。

### 2.4 DPI / 缩放

- Windows 每次 `WM_DPICHANGED` 后比较 `GetDpiForWindow`，变化时发 `WindowManagerEvent::DpiChanged` 触发整窗重排（`window_manager.rs:2706-2717`）。
- 窗口定位与命中换算按物理像素 ÷ 96 转逻辑像素（`window_manager.rs:405,2735-2736`）。
- 用户字号：7 档缩放 0.92–1.30（`font.rs:49-53`），`fs/sc/sx` + rem 双通道（`font.rs` 模块头、`palette.rs:210-242`）；容器间距不随字号缩放（`size.rs:34-38`）。
- 未采 125%/150% 基线，固定像素高度在大字号下的裁切风险【未验证】。

### 2.5 布局侧已知不一致（候选缺口素材）

- `theme.json` 的 `minPanelWidth:340` 与实际 `DEFAULT_WINDOW_WIDTH:324` 不一致，且该键无任何读取点（见 §3.3 表）。
- 布局令牌 15 个只用了 3 个（`titlebarHeight` / `bottomBarHeight` / `settingsRowHeight`），其余 12 个（`searchBarHeight`、`filterBarHeight`、`cardRadius`、`cardTypeWidth`、`favBarWidth`、`icon*`、`minPanelWidth` 等）无人读取；实际值散落在 `Ctrl`/常量里。

---

## 三、视觉规范落地（量化）

### 3.1 令牌与语义层（已建成）

| 层 | 事实 | 证据 |
|---|---|---|
| 令牌表 | `assets/theme.json`：2 模式 × 32 个颜色键 + `layout` 15 键 + `fonts` 6 组栈 + `motion` 6 键（167/250 ms、4 条贝塞尔） | `theme.json` 全文 |
| 解析 | `OnceLock` 单次解析；颜色支持 `#rrggbb` 与 `rgb(r g b / a)`；缺失键启动即 panic（有单测枚举 28 个必需键） | `design/tokens.rs:10-84,103-140` |
| 语义 | `Palette` 29 字段（ink/ink-2/ink-3、layer、stroke、hover/press、control 三态、accent/on-accent、fav/danger/warn/ok/pin、media-scrim、tag、tip…），线程内缓存按 `(mode, primary, foreground, background)` | `design/palette.rs:15-83` |
| 注入组件库 | `apply()` 把令牌灌进 gpui-kit 全局主题（background/surface/primary/border/input/radius 等） | `design/palette.rs:179-243` |
| 动效 | 全仓唯一曲线/时长/混合定义；`transition`/`transition_slow` 在 `reduce_motion` 时归零 | `design/motion.rs:14-21,136-151` |
| 尺寸 | `Radius`(4/6/8/10/999)、`Space`(2/4/6/8/12/16/24)、`Ctrl`(22/24/28/32)、`IconSize`(12/16/20) | `design/size.rs` |
| 排版 | 4 档字号 10/12/13/16 + `LABEL_WEIGHT=MEDIUM` + `tnum` + CJK 回退链 + 系统字体探测 | `design/typography.rs:15-129` |
| 图标 | `product_icons!` 登记 **79 个** Lucide 名；未登记回落 `Circle`；iconfont 已彻底移除（0 命中） | `src/ui/assets.rs:37+` |

### 3.2 设计门禁测试覆盖（`src/ui/design/mod.rs` 底部，3 个测试）

| 测试 | 拦截内容 | 明确不拦 |
|---|---|---|
| `page_layer_has_no_color_literals`（:67-82） | 页面层出现 `rgb(0x` / `rgba(0x`；扫描范围排除 `design/` 与 `rich_preview.rs`，只扫到首个 `#[cfg(test)]` 之前 | `#rrggbb` 字面量、`Hsla::white()/black()`、`rgb(r,g,b)` 形式、`transparent_black` 等构造 |
| `rounded_values_come_from_the_scale`（:84-117） | `rounded(px(N))` 的 N ∉ {4,6,8,10}；计算值放行 | `rounded(sc(…))`、`rounded_full()`、组件内部 |
| `page_layer_declares_no_easing`（:121-139） | 页面出现 ` fn ease` / `cubic_bezier(`；`components/reorder.rs` 特批 | 页面自写 `|t| …` 闭包、`with_animation`、时长字面量、`Animation::new` |
| **未覆盖** | — | 间距档位、字号档位、动效时长（AC-6）、`reduce_motion`（AC-6）、tooltip 单一入口（AC-8）、`iconfont`（AC-7）、`aria/role/tab_stop`、阴影层级 |

### 3.3 残留硬编码扫描（页面层，`src/ui` 排除 `design/`）

| 指标 | 结果 | 判定 |
|---|---|---|
| `rgb(0x)`/`rgba(0x)` | 68 命中：66 在 `rich_preview.rs`（用户 HTML 颜色解析，设计上豁免）、`clipboard_card.rs:363` 与 `widgets.rs:1403` 均在 `#[cfg(test)]` 内 → 生产页面层 **0** | ✅ 达标（AC-1 口径） |
| 十六进制色字面量 | 页面层无 UI 色值；`sidebar.rs:700` 是标签数据颜色解析 | ✅ |
| `rounded(px())` 残留 | 23 处，值 {4×10, 8×8, 10×2, 6×2, 4.0×1}，都在门禁允许集合内 | ◐ 值合规但仍在绕过 `Radius` |
| `text_size(px())` | 1 处 | ✅ 基本收敛 |
| 直接 `fs(10/12/13/24)` | 42+ 处（`clipboard_list.rs:3720/3727…`、`emoji_panel.rs:481` 用 24） | ◐ 值基本在 4 档内，但未走 `type_role` |
| `text_size(sc(N))` | 22 处：10×9、12×8、13×4、**11×1**（`clipboard_card.rs:3113`） | ◐ 11 px 不在 4 档内 |
| `px(…)` 字面量 | 页面层 **985** 处 | ◐ 间距仍大量直写 |
| `Radius::` / `Space::` / `Ctrl::` / `IconSize::` | 118 / 174 / 59 / 39 | ✅ 已成主流 |
| `typography::font(` | 107 处 | ✅ |
| `layout` 令牌读取 | 3 个键（`dimension("titlebarHeight"/"bottomBarHeight"/"settingsRowHeight")`） | ❌ 12/15 未用 |
| `scroll-thumb` / `scroll-thumb-hover` | 仅 `tokens.rs:133-134` 的单测引用，`Palette` 无对应字段、无处消费 | ❌ 滚动条外观不受令牌控制 |
| 阴影 | `flyout_shadow` 仅用于对话框/浮层（`widgets.rs:1216-1275`）；但 `clipboard_card.rs:2838/2869/2899/2925/2959/3008/3046` 给标签 pill 加了 7 处 `BoxShadow`，`slider.rs:606` 旋钮、`type_filter_config.rs:388` 拖拽行也用投影 | ◐ 与 design.md §8.2「仅对话框投影」不一致 |
| 颜色字面量（遗漏形态） | `Hsla::white()/black()` 见 `shortcut_hint.rs:71-73`、`slider.rs:124-125`、`widgets.rs:1415/1421`（后两处在测试） | ◐ 门禁抓不到 |

### 3.4 明暗主题与强调色

- 亮/暗由 `ThemeMode` 决定（不再用背景色比较，`palette.rs:247-256`）；默认强调色 `#207fff` 两模式共用（`theme.json:66,100`），来源是 Orbit 移动端主题色，非 design.md 的卡布里蓝 `#4aa8d8/#3f93bd` → **文档漂移**。
- 支持「跟随系统强调色」：启动读一次 + 1 s 节流刷新（`palette.rs:258-284`）。
- 对比度门禁在 `palette.rs:286-391`：正文 `ink/ink-2` ≥4.5、辅助 `ink-3` ≥**2.78**（注释说明 Argus 同值实测 2.80–2.99）、强调色 ≥3.0、`on-danger/danger` ≥4.5、`fav` ≥3.0，覆盖窗口底/卡片/浮层三层，两模式共约 32 条断言。**未覆盖**：`tag-ink`、`tip` 上的文字、禁用态（0.5 opacity 后的合成色）、hover 态文字、选中面、滚动条、焦点环。

### 3.5 字体、行高、图标

- 行高令牌 `lineHeight:1.4` 只被 `widgets.rs:1154` 与 tooltip（`relative(4/3)`）读取；卡片内部仍用 `line_height(sc(14/16/18))` 显式像素（`clipboard_card.rs:860,883,2083`）→ 与 FR-TYPE-02「行高统一 1.4」不一致。
- 全局字体 `typography::ui_font` 挂 `tnum` + CJK 回退，在 `root.rs:1633` 一次性继承 → 等宽数字与中文字形回退**已落地**。
- 图标尺寸走 `IconSize`（39 处），但设置页返回箭头直接 `fs(16.)`（`settings/mod.rs:600-604`）。

### 3.6 i18n（视觉/交互相关的硬约束）

- 生产代码中中文字符串字面量 **0**（逐文件扫描首个 `#[cfg(test)]` 前的行，排除注释）；`I18nKey::` 使用 865 处 → ✅ AGENTS 6.2 口径达标。
- 卡片工具条动作名 → tooltip 文案映射存在（`hover_toolbar.rs:526-532`，`_ => action.to_string()` 兜底仍在）。

---

## 四、交互一致性

### 4.1 状态覆盖（全 `src/ui` 扫描，A）

| 状态 | 计数 | 说明 |
|---|---|---|
| `.hover()` | 62 | 覆盖较广：按钮/卡片/chip/图标/菜单项 |
| `.active()`（press） | **4** | 仅 `widgets.rs` 的按钮遮罩、`ghost_icon`、`titlebar_button`、`chip` 等少数 |
| `.disabled()` | 5（另有 `inert/inert_dimmed` 13 处调用） | 禁用态以 `ButtonExt` 为主 |
| `CursorStyle::PointingHand` | 108 | 指针语义较一致 |
| 可见焦点环 | **0 调用** | `widgets::focus_ring` 定义于 `widgets.rs:80-92`，全仓无调用点 |
| `tab_stop` | 19 处 | 分布见 §5.2 |

### 4.2 剪贴板卡片状态

- 悬停与选中**共用同一条视觉**：`lit = selected || is_hovered`，同一 167 ms 过渡把描边混向强调色 55%、叠一层强调色 12% 面（`clipboard_card.rs:1756-1794`）。→ 选中与悬停不可区分（主路径风险）。
- 设计目标「选中 = 强调色 15% 底 + 左侧 3px 竖条」未落地；左侧 3px 竖条实际语义是**置顶/中转永久保留/收藏**（`clipboard_card.rs:3200-3222`）。
- 注释声称「顶部 2 px 强调线由 32 px 拉长到 96 px」（`clipboard_card.rs:1758`），但代码中不存在该元素（搜索 `lit_t` 只用于描边与面）→ 注释与实现漂移。
- 多选徽标：左上 16×16 圆形强调色 + 序号（`clipboard_card.rs:3226-3249`）。
- 卡片工具条：167 ms `ease_out` 淡入 + 宽度滑出（`clipboard_card.rs:3079-3090`）；工具条按钮 24×24 幽灵钮，禁用 0.35 透明度（`widgets.rs:273-302`）。

### 4.3 控件工厂与采纳度

| 工厂 | 页面调用 | 状态 |
|---|---|---|
| `widgets::btn` / `btn_small` | 6 / 25 | ✅ 主按钮体系 |
| `widgets::tool_icon_btn` / `ghost_icon` | 4 / 1 | ◐ 页面仍有大量自拼图标钮（如标题栏 6 个、设置返回） |
| `widgets::chip` | 3（另有 `filter_bar::filter_chip` 本地实现） | ◐ |
| `widgets::select` / `dialog_panel` / `settings_row` | 1 / 2 / 2 | ◐ |
| `widgets::empty_state` | **0** | ❌ 空态未接入 |
| `widgets::keycaps` / `tooltip_with_shortcut` / `focus_ring` / `icon_btn` / `select_compact` | **0** | ❌ 文档列出的能力未使用 |
| `widgets::tooltip` | 19（另有 5 处 `Tooltip::` 直接构造、23 处 `.tooltip(`） | ◐ AC-8「唯一入口」未完全成立 |

`src/ui/mod.rs:34-36` 对 `widgets` 模块加了 `#[allow(dead_code)]`，注释直言"控件工厂仍在逐屏接入：尚未迁到页面的构造器允许暂未引用" → **设计系统建成、页面接入未完成**是当前 UI 的结构性事实。

按钮外观也已偏离 design.md：不是「32 高 / 6 圆角 / 1px 描边 + `control_edge`」，而是「实色超椭圆面（`design/squircle.rs`）+ 无描边 + ink 遮罩 hover/press」（`widgets.rs:223-247,410-493`），代码注释明确写「对齐 Orbit 移动端」。文档与实现是两套视觉语言。

### 4.4 菜单、对话框、Toast

- 右键菜单：宽 184/136，行 30，8 圆角，无阴影（`context_menu.rs:135-146,801`）；**仅鼠标**，键盘只处理 Esc（`context_menu.rs:805-812`）；菜单项有 `Role::MenuItem` + `aria_label`（:873-874），无方向键移动/Enter 触发。
- 确认对话框：scrim + 卡片，250 ms `ease_out`；支持 Enter/Esc（`confirm_dialog.rs:384-410`），危险操作走 `hold_seconds` 冷静期，倒计时内 Enter 不放行（`confirm_dialog.rs:337-345,391-403`）；但**无 `Role::Dialog`、无 aria 标题/描述**（全文仅 `track_focus`）。
- Toast：`tip` 面 + 1px 描边、无阴影，3 s 自动消失，进出 167 ms（`components/toast.rs:7-14,96-190`；`root.rs:24-27,1538-1556`）；错误/警告有 `ToastKind`；**无 role/live region**。
- 悬停工具条：`flyout` 面 + `stroke_strong`、无阴影；动作约 20 个，tooltip 映射完整（`hover_toolbar.rs:526-532`）。

### 4.5 空态、加载、错误

- 列表空态：**仅两行文字**（"暂无条目" + "复制的内容将显示在这里"），无图标、无主操作（`clipboard_list.rs:4007-4037`）；`widgets::empty_state` 定义了图标+标题+说明+按钮四要素（`widgets.rs:1181-1214`），但 0 调用。
- 加载：传送站刷新用 17 px 圆形 spinner（`root.rs:1848-1881`）；列表加载失败有"重试"文案与按钮（`clipboard_list.rs:3722-3750`）；预览有 `PreviewLoading`。
- 错误反馈：以 Toast 为主（`state.show_toast(...)` 多处），无字段级内联错误；设置项保存失败也走 toast（`sync.rs` 等）。

### 4.6 动效与 `reduce_motion`

| 项 | 事实 | 判定 |
|---|---|---|
| 时长令牌 | `t-fast=167ms`、`t-slow=250ms`（`motion.rs:14-21`；`tokens.rs:142-148` 单测） | ✅ |
| 减少动态 | `transition`/`transition_slow` 在 `reduce_motion` 时 `Duration::ZERO`（`motion.rs:136-151`）；`transition.rs:39-44` 对旧式 `keyed_transition` 同样归零；`smooth_scroll.rs`、窗口显隐（`window_manager.rs:5255`）、图标动效触发点均判 `reduce_motion` | ✅ 覆盖面较大 |
| **越界时长** | 搜索框"新建"展开 **240 ms**（`search_box.rs:38`，用于 :197-204）；类型筛选拖拽落位 **140 ms**（`type_filter_config.rs:34`，用于 :320-336） | ❌ AC-6 名义违规（reduce_motion 下仍归零，但时长不在 {167,250}） |
| 图标微动效 | 260/320/420/460/620 ms 六档，独立常量（`icon_motion.rs:89-97`） | ◐ 与 AC-6 冲突，属自有意外的第三套时长 |
| 循环动画 | spinner `Animation::new(800ms).repeat()`（`spinner.rs:15-17`、`widgets.rs:648-650`），**不复用 `reduce_motion`** | ◐ 加载指示器可辩护，但规则未声明例外 |
| 弹簧 | 预览浮层/连接线使用刚度 420、阻尼 34、质量 0.9 的自写弹簧（`motion.rs:78-102`），不在 design.md 的 4 曲线 + 2 时长体系内 | ◐ 文档未覆盖 |
| 其它 | 主视图/Tab 切换 167 ms（`root.rs:28-36`）；对话框 250 ms（`confirm_dialog.rs:45-48`）；Toast 167 ms | ✅ |

### 4.7 键盘模型（从代码提取）

| 场景 | 键位 | 证据 |
|---|---|---|
| 全局热键 | 主面板 `Alt+V`；快捷窗 `Alt+C`（默认**关闭**）；纯文本粘贴默认空；每个条目/最新 N 槽可自定义 | `core/settings.rs:349,464-482` |
| 主列表 | `↑/↓` 选中、`Enter` 粘贴、`Shift+Enter` 纯文本、`Space` 智能打开、`F2` 备注、`Delete/Backspace` 删除、`Esc` 逐层退出→隐藏 | `clipboard_list.rs:3925-3986` |
| 主列表（Ctrl/Cmd） | `P` 预览、`F` 搜索、`Enter` 位图/默认粘贴、`Shift+Enter` 清理后粘贴、`D` 收藏、`A` 全选、`E` 编辑、`C` 复制、`T` 标签选择器 | `clipboard_list.rs:3847-3912` |
| Alt 快捷 | `E` Emoji、`H` 热键筛选、`T` 中转站、`D` 收藏筛选、`1..9` 类型筛选（可关） | `root.rs:1668-1734` |
| 快捷窗 | `↑/↓` 选择、`←/→` 翻页、`Enter` 粘贴、`Shift+Enter` 纯文本、`Ctrl+Enter` 高级、`Esc` 关闭、`1..5` 直接选、`Ctrl+↑/↓` 切换高级模式；搜索框靠低级键盘钩子接收 | `platform/hotkey.rs:1193-1248`；`window_manager.rs:5912-5926` |
| 对话框 | `Enter` 确认（冷静期内不放行）、`Esc` 取消 | `confirm_dialog.rs:384-410` |
| 右键菜单 | 仅 `Esc`，无方向键/Enter | `context_menu.rs:805-812` |

---

## 五、可访问性

### 5.1 焦点可见性

- `widgets::focus_ring`（2 px 强调色、外扩 3 px、圆角 +3，`widgets.rs:78-92`）**全仓零调用**。
- 使用 gpui-kit `Button` 的控件（`widgets::btn/btn_small/wait_switch/select`）自动获得库内置 focus line（上游 `gpui-component-0.10.0/src/button/button.rs`：`focus_ring_enabled: true`、Enter/Space 激活、`Role::Button`，B 级证据）→ 焦点可见、键盘可点。
- 自绘 `div` 控件普遍 `tab_stop(true)` 但**既无焦点样式、也无 Enter/Space 处理**：标题栏 6 个按钮（`titlebar.rs:19-41,271-492`）、`ghost_icon`（`widgets.rs:332-370`）、筛选 chip（`filter_bar.rs:152-165`）、设置 Tab（`wait_tabs.rs:112-146`）、设置返回钮（`settings/mod.rs:581-615`）、标签条行（`sidebar.rs`）。
- 结论：Tab 可以停在部分控件上，但**看不见焦点、按 Enter 也不生效**。

### 5.2 语义标注

- 手写 `Role::` 共 24 处：`Button` 15、`List` 2、`ListItem`/`MenuItem`/`Switch`/`Tab`/`ComboBox`/`ListBoxOption` 各 1（A）。
- `aria_label` / `accessibility_label` 29 处（标题栏 6 个按钮、底栏 2 个按钮、筛选标签钮、卡片更多菜单等，`titlebar.rs:272-485`、`bottom_bar.rs:140-181`）。
- `tab_stop` 19 处；无显式 tab 顺序（FR-A11Y-02 的「搜索 → 列表 → 筛选 → 标题栏」未实现）。
- **状态语义为空**：全仓无 `aria_selected` / `aria_expanded` / `aria_checked` / `aria_value` / `accessibility_state`（0 命中）→ 列表选中、菜单展开、开关状态对辅助技术不可见。
- `confirm_dialog` 无 `Role::Dialog`/标题标注；Toast 无 `role=status/alert`；滑杆无 `Role::Slider`。

### 5.3 纯键盘可完成度（D，基于代码）

| 任务 | 可完成? | 依据 |
|---|---|---|
| 唤起主窗 → 搜索 → 选条目 → 粘贴 | ✅ | 主列表完整键位 + 搜索框输入框 |
| 类型/来源筛选 | ◐ | 有 Alt+1..9 切类型；来源应用 chip 不可键盘操作 |
| 打开设置并切换 Tab | ❌ | 设置 Tab 仅鼠标 `on_mouse_down`（`wait_tabs.rs:145-152`） |
| 调字号 | ❌ | 步进滑杆仅鼠标（`components/slider.rs:450-460`，无 Role/tab_stop/键处理） |
| 打开/关闭 Emoji、热键、中转、收藏筛选 | ◐ | 有 Alt 快捷，但无 Alt 直达置顶/设置 |
| 卡片右键菜单动作 | ❌ | 菜单仅鼠标；部分动作有 Ctrl 快捷键替代 |
| 确认危险操作 | ◐ | 浮层内有 Enter/Esc 与冷静期，但无焦点环与读屏语义 |
| 关闭窗口/退出浮层 | ✅ | Esc 分层退出（`root.rs:1735-1801`） |

### 5.4 对比度与视觉可辨

- 门禁覆盖正文/辅助/强调/危险/收藏在窗口/卡片/浮层三种底上的对比度（§3.4）；`ink-3` 以 2.78 放宽并注明原因，属**主动降标准**且只防变浅。
- 未覆盖：`tag-ink` 标签文字、`tip` 提示文字、禁用态合成色、hover/press 叠加后的文字、`highlight` 搜索命中的黑/白文字规则（`palette.rs:140-152` 按明暗取黑白，有门禁外风险）。
- 选中态与悬停态视觉相同（§4.2）在低对比/强光环境下进一步削弱状态可辨性。

### 5.5 缩放与高 DPI

- 系统 DPI 变化有处理（§2.4）；字号有 7 档用户缩放；两者叠加时容器固定高度不缩放（`size.rs` 注释明示），大字号下卡片 68 px 档的裁切【未验证】。
- 125%/150% 无基线截图；design.md/requirements 的 AC-11 只完成 100%。

---

## 六、评分表（1–5，证据约束下的可比估计）

| 维度 | 分 | 主要依据 | 置信度 |
|---|---|---|---|
| **U1 布局与信息架构** | **4** | 6 个原生表面职责清楚；主面板四段高度 3/4 走令牌；虚拟列表与三档卡片高度、快捷窗 5×44 + 动态高度、侧栏 65 px 对齐都精确；扣分项：设置导航 36 硬编码、布局令牌 12/15 未用、minPanelWidth 与实现不一致、筛选条为图标 chip 非分段 | A/B |
| **U2 交互一致性与反馈** | **2** | hover 62 vs press 4、disabled 5；选中=悬停；div 控件焦点不可见且不可键盘激活；菜单仅鼠标；空态仅两行文字且 `empty_state` 0 调用；动效时长出现 240/140 ms 等第三套值；优点：列表键盘模型完整、Toast/加载/坏帧重试存在、`reduce_motion` 覆盖主干 | A/B |
| **U3 视觉规范落地** | **4** | 令牌→语义→控件→页面四层真实存在；页面层颜色字面量 0；3 条门禁 + 32 条对比度断言；79 个 Lucide 图标；4 档字号 + tnum + CJK 回退；扣分项：文档/实现两种视觉语言（Orbit vs Fluent）、阴影 7 处越界、滚动条令牌悬空、行高未统一 1.4、985 处 `px()` 直写 | A/B |
| **U4 可访问性与键盘效率** | **2** | 焦点环 0 调用；自绘控件"可 Tab、不可见、不可激活"；0 个状态型 aria；滑杆/菜单/设置 Tab 纯鼠标；对话框与 Toast 无语义；优点：正文对比度门禁、`reduce_motion` 体系化、7 档字号缩放、系统 DPI 处理、列表纯键盘主路径可用 | A/B/D |

> 四项均非"A 级实测"分数：没有运行时截图与真实辅助技术验证，分差 ±1 属正常。U2/U4 的 2 分是"关键能力缺失"，不是"完全不可用"。

---

## 七、P0 / P1 / P2 候选缺口

> P0 = 影响主路径/数据安全；P1 = 明显体验或规范缺口；P2 = 打磨项。每条给文件:行号证据。

### P0

| # | 缺口 | 证据 | 影响 |
|---|---|---|---|
| P0-1 | **选中态与悬停态视觉完全相同**：同一 `lit` 驱动描边 55% 强调色 + 12% 强调色面，选中卡片与鼠标悬停卡片无法区分 | `clipboard_card.rs:1756-1794`（`lit = selected || is_hovered`） | 选中错误导致粘贴/删除错对象，是剪贴板主路径的核心反馈 |
| P0-2 | **自绘控件焦点不可见且不可键盘激活**：`focus_ring` 零调用；标题栏 6 按钮、筛选 chip、设置 Tab、设置返回钮均 `tab_stop(true)` + 仅 `on_mouse_down` | `widgets.rs:80-92`（定义无调用）；`titlebar.rs:19-41,271-492`；`filter_bar.rs:152-165`；`wait_tabs.rs:112-152`；`settings/mod.rs:581-615` | 纯键盘用户可用 Tab 到达但看不到位置、按 Enter 无反应；FR-STATE-02 / FR-A11Y-01/02 未落地 |
| P0-3 | **设置页字号滑杆纯鼠标**：无 `Role::Slider`、无 `tab_stop`、无按键处理，仅鼠标拖动/点击 | `components/slider.rs:343-460`（`SteppedSlider` 渲染，只有 `on_mouse_down`/`on_mouse_event`） | 字号是既有可访问性设置（requirements C2），却无法用键盘调整 |

### P1

| # | 缺口 | 证据 | 影响 |
|---|---|---|---|
| P1-1 | 右键菜单无键盘导航（仅 Esc），菜单项 `Role::MenuItem` 但无方向键/Enter | `context_menu.rs:805-812,873-874` | 卡片级动作（置顶/标签/清理粘贴等）键盘不可达，只能记忆 Ctrl 快捷键 |
| P1-2 | 空状态只有两行文字，无图标/主操作；工厂 `empty_state` 0 调用 | `clipboard_list.rs:4007-4037`；`widgets.rs:1181-1214` | 首次使用/筛选无结果时不知道该做什么；FR-COMP-10 未落地 |
| P1-3 | 动效时长越界：搜索"新建"展开 240 ms、类型筛选落位 140 ms；图标动效 260–620 ms；spinner 800 ms 循环无 `reduce_motion` 分支 | `search_box.rs:38,197-204`；`type_filter_config.rs:34,320-336`；`icon_motion.rs:89-97`；`spinner.rs:15-17` | AC-6 已不成立；reduce_motion 下主干归零，但规则例外未文档化 |
| P1-4 | **设计文档与实现漂移**：按钮/选中态/阴影/强调色/gpui-kit 版本（0.9.1 vs 0.10.0）与"Orbit 移动端"实现不符；requirements AC-5（字号 ⊆{10,12,13,26,16}）/AC-6/AC-8 已与代码冲突 | `design.md:404-429` vs `widgets.rs:223-247,410-493`；`theme.json:66,100` vs `design.md:124,173`；`Cargo.toml:27`；`requirements.md:190-195` | 下一阶段任何"按 design.md 验收"都会误判；方案基线需重写（审计结论，非代码缺陷） |
| P1-5 | **视觉证据过期**：唯一的 100% 基线截图来自 `d7e6dee`（2026-11-18，比 HEAD 早 **71 个提交**），无当前版本截图、无 125%/150% | `baseline/100/light/manifest.json`（`git: d7e6dee`, `dpiPercent: 100`）；`requirements.md:206` | 任何"看起来如何"的判断都缺当前证据；改用代码证据为主 |
| P1-6 | 语义状态缺失：全仓 0 个 `aria_selected/checked/expanded`；确认框无 `Role::Dialog`/标题；Toast 无 live region | 扫描 0 命中；`confirm_dialog.rs` 全文无 `Role::`；`toast.rs:96-190` | 屏幕阅读器读不出"哪个被选中""菜单是否展开""这一句是错误提示" |
| P1-7 | 滚动条令牌悬空：`scroll-thumb`/`scroll-thumb-hover` 定义并单测，但 `Palette` 无字段、滚动条实际取 gpui-kit 主题色 | `theme.json:81,115`；`tokens.rs:133-134`；`design/palette.rs:15-59`；`widgets.rs:1279-1282` | FR-COMP-09 未落地；亮暗主题下滚动条不可控 |
| P1-8 | 禁用态口径不一：`tool_icon_btn` 用 0.35 透明度，`inert_dimmed` 用 0.5 | `widgets.rs:290-294` vs `widgets.rs:390-394` | 同一屏内禁用强度不一致 |
| P1-9 | 布局令牌与实现不一致：`minPanelWidth:340` 无读取且实际 324；12/15 布局键未用；设置导航 36 硬编码 | `theme.json:20`；`core/frontend.rs:8`；`settings/mod.rs:572` | 设计令牌表失真，后续改尺寸改不到点上 |

### P2

| # | 缺口 | 证据 |
|---|---|---|
| P2-1 | 投影规则被局部破坏：标签 pill ×7、滑杆旋钮、拖拽行仍有 `BoxShadow` | `clipboard_card.rs:2838/2869/2899/2925/2959/3008/3046`；`slider.rs:606`；`type_filter_config.rs:388` |
| P2-2 | 排版档位缺 26（DISPLAY），且 42+ 处直接 `fs(10/12/13/24)`；1 处 11 px | `typography.rs:18-27`；`clipboard_list.rs:3720`；`emoji_panel.rs:481`；`clipboard_card.rs:3113` |
| P2-3 | 行高未统一 1.4：卡片内部显式像素行高 | `clipboard_card.rs:860,883,2083`；`tokens.rs:44-52` |
| P2-4 | 标签 pill 阴影颜色借用 `media_scrim`（媒体遮罩语义），语义错用 | `clipboard_card.rs:2840,2871` 等 |
| P2-5 | 图标动效时长自成一套（260–620 ms），且与 `reduce_motion` 的联动依赖调用点自觉 | `icon_motion.rs:89-97,164-180`；`widgets.rs:203-217` |
| P2-6 | 弹簧常量（刚度/阻尼/质量）只在代码里，design.md 未登记 | `motion.rs:78-102` |
| P2-7 | 标题栏/设置返回/滑杆等自绘控件不复用 `widgets` 工厂，导致状态与语义再次分叉 | `titlebar.rs:19-41`；`settings/mod.rs:581-615`；`slider.rs:450+` |
| P2-8 | 卡片注释与实现漂移（"顶部 2 px 强调线"不存在） | `clipboard_card.rs:1758` vs 全文无该元素 |

---

## 八、证据索引

### 8.1 关键文件:行号

| 主题 | 证据 |
|---|---|
| 窗口尺寸/圆角/系统画框 | `src/core/frontend.rs:8-15,19-46`；`src/ui/root.rs:1808-1895` |
| 主面板结构 | `src/ui/root.rs:1808-1895,1940-2135` |
| 标题栏 30 + 6 按钮 + aria | `src/ui/titlebar.rs:19-41,219,271-492` |
| 搜索框 28 / 240 ms 展开 | `src/ui/search_box.rs:38,197-204,241` |
| 筛选条 22 / chip | `src/ui/filter_bar.rs:132,152-165,462-590` |
| 底栏 26 | `src/ui/bottom_bar.rs:54,140-181` |
| 列表虚拟化/滚动/空态 | `src/ui/clipboard_list.rs:44,3787-3788,4007-4037,4039,4417-4421` |
| 卡片状态/竖条/徽标/工具条 | `src/ui/clipboard_card.rs:1756-1794,2838-3046,3079-3090,3200-3249` |
| 快捷窗几何/动态高度 | `src/ui/quick_paste.rs:30-58,323-336` |
| 标签条尺寸/附着窗口 | `src/platform/tag_window.rs:12-31`；`src/ui/sidebar_window.rs:33-57`；`src/ui/sidebar.rs:31-35` |
| 预览浮层/展开/独立窗 | `src/ui/preview/panel.rs:25-27`；`preview/flyout.rs:20-21`；`window_manager.rs:5396-5420,5484-5510,5677-5684` |
| DPI 变化 | `src/ui/window_manager.rs:2706-2717,2735-2736` |
| 令牌表/解析 | `assets/theme.json`；`src/ui/design/tokens.rs:10-84,86-148` |
| 语义调色板/暗色/强调色/对比度 | `src/ui/design/palette.rs:15-83,179-256,258-284,286-391` |
| 尺寸档位/字号档位 | `src/ui/design/size.rs`；`src/ui/design/typography.rs:15-129` |
| 动效/曲线/弹簧 | `src/ui/design/motion.rs:14-21,44-102,136-151` |
| 门禁测试（3 个） | `src/ui/design/mod.rs:25-140` |
| 控件工厂/焦点环/按钮/空态/阴影 | `src/ui/widgets.rs:78-92,223-247,332-370,410-493,527-551,1121-1214,1216-1275,1279-1282` |
| 图标登记 | `src/ui/assets.rs:15-37+`（79 个名字） |
| 设置页/Tab/导航 | `src/ui/settings/mod.rs:545-690`；`src/ui/components/wait_tabs.rs:1-155` |
| 滑杆（纯鼠标） | `src/ui/components/slider.rs:343-460` |
| 右键菜单（仅 Esc） | `src/ui/context_menu.rs:135-146,805-812,873-874` |
| 确认框（Enter/Esc + 冷静期） | `src/ui/components/confirm_dialog.rs:45-48,337-345,384-410` |
| Toast（3 s / 167 ms） | `src/ui/components/toast.rs:7-14,96-190`；`src/ui/root.rs:24-27,1538-1556` |
| 主列表键盘 | `src/ui/clipboard_list.rs:3847-3986` |
| Alt 快捷 / 全局热键 | `src/ui/root.rs:1668-1734`；`src/platform/hotkey.rs:1193-1248`；`src/core/settings.rs:349,464-482` |
| 快捷窗键盘钩子 | `src/ui/window_manager.rs:5912-5926`；`src/platform/keyboard_hook.rs` |
| 按钮库键盘/焦点能力（B） | `gpui-component-0.10.0/src/button/button.rs`（`focus_ring_enabled:true`、Enter/Space、`Role::Button`） |

### 8.2 文档 / 截图证据

| 证据 | 内容 | 时间 / 版本 | 等级 |
|---|---|---|---|
| `docs/images/UI.png` | 官方主视觉（绿强调色 #287a55 时代、旧标题栏/设置页），**早于当前实现**，仅可作"产品自我表达"参考 | 1774×719，未标日期 | B（旧） |
| `docs/ui-redesign/baseline/100/light/{main,quick,sidebar}.png` | 100% DPI 浅色：主窗 340×488（含透明边）、快捷 430×320、侧栏 42×84 | 2026-11-18，`git=d7e6dee`，`dpi=96` | B（比 HEAD 早 71 提交） |
| `docs/ui-redesign/baseline/100/dark/*.png` | 同上暗色 | 同上 | B（同上） |
| `docs/ui-redesign/requirements.md:199-207` | 自述 AC-1~AC-9 于 2026-11-18 通过；AC-11 仅 100% 完成 | 2026-11-18 | B（自述，未复跑） |
| `docs/ui-design-review.md:1-5` | 改造前基线（289 处硬编码颜色等），文件头已声明"历史快照" | 2026-11 | B（历史） |

截图观感（仅旧图）：主窗为浅灰底 + 白色卡片 + 蓝色强调；标题栏含 Logo/名称 + 2 个可见图标钮；筛选条为 9 个等宽图标 chip；卡片左 36 px 类型区 + 内容 + 右下两枚 pill（字符数 / 相对时间）；快捷窗 5 行 + 底部提示条 + 右侧搜索框；侧栏为蓝色标签胶囊。**这些不能代表 v0.6.0 当前渲染**（尤其强调色已改为 `#207fff`、按钮改为实色超椭圆、设置 Tab 改分段）。

### 8.3 复现命令（PowerShell，无 `rg`）

```powershell
# 颜色字面量（排除 design/）
Get-ChildItem src/ui -Recurse -Filter *.rs | Where-Object { $_.FullName -notmatch '\\design\\' } |
  Select-String -CaseSensitive -Pattern 'rgba?\(0x'
# 圆角/字号残留
Get-ChildItem src/ui -Recurse -Filter *.rs | Select-String -Pattern 'rounded\(px\(([0-9.]+)\)'
Get-ChildItem src/ui -Recurse -Filter *.rs | Select-String -Pattern 'text_size\(sc\(([0-9.]+)\)'
# 令牌/状态/语义调用计数
Get-ChildItem src/ui -Recurse -Filter *.rs | Select-String -CaseSensitive -Pattern 'Radius::|Space::|Ctrl::|IconSize::'
Get-ChildItem src/ui -Recurse -Filter *.rs | Select-String -CaseSensitive -Pattern 'Role::'
Get-ChildItem src/ui -Recurse -Filter *.rs | Select-String -CaseSensitive -Pattern 'focus_ring\('
# 动效时长
Get-ChildItem src/ui -Recurse -Filter *.rs | Select-String -Pattern 'from_millis\([0-9]+\)'
```

> 注意：`Select-String` 默认大小写不敏感，统计 `Role::`/`Role::Button` 时必须加 `-CaseSensitive`，否则会混入 `type_role::BODY` 等。

### 8.4 尚未验证清单（留给下一阶段）

1. 门禁单测与全部 UI 单测能否在本机/CI 通过（本次 cargo 构建失败于 MSVC 工具链）。
2. v0.6.0 真实截图与 125%/150% DPI 表现。
3. 自绘控件在真实键盘 Tab 下的焦点顺序与是否真的"看不见"（代码推断为是）。
4. 大字号（1.30）下卡片 68 px 档与快捷窗 44 px 行的裁切。
5. Narrator/VoiceOver 对现有 24 个 role + 29 个 label 的实际朗读效果。
6. 悬停预览/连接线弹簧在 30 fps 非激活窗口下的观感（`inactive_frame_interval: None` 已针对抖动，未实测）。
