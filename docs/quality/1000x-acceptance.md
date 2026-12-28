# 1000× 验收口径与基线（冻结版）

> 冻结日期：2026-12-27。本文件在 `gpui-fast` 迁移前登记；检查项只能追加，不能删除或改写分母。状态变化必须在 `scripts/perf/checklists.json` 中留下证据。

## 1. 硬门槛定义

三个维度都按“坏工作量 / 缺口计数降到基线的 ≤0.1%”计算：

| 维度 | 计数 | 基线 | 1000× 门槛 |
|---|---|---:|---|
| 运行时 | `W`：主窗内容未变化的 120 帧内，卡片元素重建总数（`frame_trace` 的 `cards` 总和） | `W0` 见第 5 节 | `W1 ≤ W0 / 1000` |
| 表现力 | `E`：`scripts/perf/checklists.json` 的 `expressiveness` 未通过项数 | `E0 = 23` | `E1 ≤ E0 / 1000`，即 0 |
| 功能覆盖 | `F`：`checklists.json` 的 `coverage` 未通过项数 | `F0 = 20` | `F1 ≤ F0 / 1000`，即 0 |

这不是墙钟时间 ×1000，也不是功能数量 ×1000。墙钟时间单独测量并如实公布；任何场景墙钟 p95 回退超过 5% 即判定该里程碑不通过。

`W` 的覆盖范围：应用侧可观测的卡片元素重建次数。它对应既有性能审计中“每帧重复解析/克隆/字体整形”的主要应用层工作，但不包含 Taffy 布局与 GPU 绘制；因此墙钟护栏是必需的，不能只看 `W`。若迁移后 `gpui-fast` 能在不改应用代码的前提下暴露更完整的重复工作量计数，可另加 `W'` 作为补充，但不得替换已冻结的 `W`。

## 2. 场景与统计

| 场景 | 用途 | 说明 |
|---|---|---|
| `idle` | `W` 主指标 + 空闲 CPU | 窗口可见、无输入；`CLIPPI_FRAME_TRACE` 主动请求帧，使未变化帧的重建可见 |
| `scroll` | 墙钟护栏 | 鼠标滚轮在列表内来回滚动 |
| `hover` | 墙钟护栏 | 指针在两张卡片间移动，触发悬停预览 |
| `search` | 墙钟护栏 | Ctrl+F 聚焦搜索，输入 `sample`、`note` 并清空 |
| `quick` | 墙钟护栏 | Alt+C 打开/关闭快速窗口 |
| `insert` / `theme` | 人工检查 | 不自动改用户剪贴板；按第 6 节人工走查 |

数据档位：10k 与 100k 行合成库（`scripts/perf/seed_db.py`，固定种子 20261227）。全部内容为随机英文词，不含真实剪贴板数据、真实路径或账号信息。

采集协议：

- `apps/desktop-gpui` release 构建（`opt-level = "s"` + LTO）；同一台 Windows 机器、固定电源计划、无视频/编译等重负载。
- 便携方式：二进制保留在 `apps/desktop-gpui/target/release/`，其旁的 `clippi.toml` 由脚本写入并把 `db_path` 指向 `.out/perf/rows-<N>-<scenario>-<theme>/clippi.db`；配置模板来自 `scripts/perf/clippi.toml.template`，不读写 `%APPDATA%/cn.wait.clippi*`。
- 每组跑 3 次，取中位数；首次启动的迁移与预热不计入场景时长。
- 原始 trace、`clippi.log`、summary 留在 `.out/perf/`，不入库；仓库只记录汇总值。
- 空闲 CPU 用进程 `TotalProcessorTime` 差分除以墙钟时间，单位为“单核百分比”。

复现命令（示例）：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/perf/run_perf.ps1 -Scenario idle -Rows 10000 -Seconds 10 -SkipBuild
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/perf/run_perf.ps1 -Scenario idle -Rows 10000 -Seconds 10 -SkipBuild -Passive
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/perf/run_perf.ps1 -Scenario scroll -Rows 10000 -Seconds 8 -SkipBuild
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/perf/run_perf.ps1 -Scenario hover -Rows 10000 -Seconds 8 -SkipBuild
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/perf/run_perf.ps1 -Scenario search -Rows 10000 -Seconds 8 -SkipBuild
python scripts/perf/summarize.py checklists
```

## 3. 表现力检查表（E）

完整条目与证据见 `scripts/perf/checklists.json`，共 23 项：选中/悬停可区分、焦点环、Enter/Space 激活、右键菜单与滑杆键盘、对话框 Role、Toast live region、`aria_selected/checked/expanded`、三类空态主操作、动效令牌、图标动效/Spinner 减少动态效果、视觉基线矩阵、大字号不裁切、图标按钮标签、纯键盘 10 项任务。

基线 `E0 = 23`：全部未通过，证据沿用 `docs/competitive-analysis/01-ui-comparison.md` 的 U-G1–U-G8。

## 4. 功能覆盖检查表（F）

完整条目见 `scripts/perf/checklists.json`，共 24 项：4 种粘贴格式、5 项粘贴栈能力、6 项导出/导入能力（含 99% 往返一致率）、5 项首启引导能力、4 项既有核心功能回归。

基线 `F0 = 20`：前 20 项新能力全部缺失；F21–F24 现有核心能力通过，作为回归护栏保留。

## 5. 改造前基线（`gpui-pre 0.3.12` / `gpui-kit 0.10.0`）

采集于 2026-12-27，`wait` 提交 `9f3f056` 的 release 构建；3 次取中位数，原始数据在 `.out/perf/`（不入库），机器可读汇总见 `docs/quality/1000x-baseline.json`。

| 指标 | 值 | 采集方式 |
|---|---:|---|
| `W0`（idle，10k 行） | **3600** 张卡片 / 480 帧（三次 2896 / 3600 / 3600） | `run_perf.ps1 -Scenario idle` |
| `W0`（idle，100k 行） | 3600 张卡片 / 600 帧（三次 3600 / 3600 / 2160） | 同上，`-Rows 100000` |
| 空闲单核 CPU（被动，10k 行） | **2.964%**，10 s 内 0 帧 | `-Scenario idle -Passive` |
| 空闲单核 CPU（追踪主动出帧，10k 行） | 18.111% | `-Scenario idle` |
| 滚动帧间隔 avg / p95（10k 行） | 24.81 ms / 35 ms | `-Scenario scroll` |
| 悬停帧间隔 avg / p95（10k 行） | 16.204 ms / 18 ms | `-Scenario hover` |
| 搜索帧间隔 avg / p95（10k 行） | 15.92 ms / 20 ms | `-Scenario search` |
| `E0` | **23** | `summarize.py checklists` |
| `F0` | **20** | 同上 |

结论：`W0 = 3600 > 0`，`E0 = 23 > 0`，`F0 = 20 > 0`，Gate 0 通过。注意被动空闲 0 帧、CPU 2.964%，说明当前应用本来就不在空闲时连续出帧；`W` 测的是“被主动出帧时的重复重建”，不是空闲帧率。迁移后的 `W1` 必须降到 0（`3600 / 1000 = 3.6`，整数门槛为 0），同时被动空闲 CPU 不得高于基线 +5%（即 ≤3.11%）。

## 6. 人工检查项

- `insert`：清空剪贴板并改用自造文本后，复制一条新内容，确认列表新增且预览正确；结束后恢复自造文本，不恢复真实剪贴板内容。
- `theme`：分别用 `-Theme light` / `-Theme dark` 启动，确认主题切换无残留旧色。
- 视觉基线：按 `scripts/capture_ui_baseline.ps1` 采集浅/暗 × 100/125/150% DPI × 中英文关键界面，截图只放 `.out/`；125/150% 需要先在 Windows 设置里改缩放。
- 纯键盘 10 项任务：搜索、选择、粘贴、置顶、打标签、打开设置、切 Tab、切开关、调字号、打开右键菜单。

## 7. 停止规则

- `W0/E0/F0` 任一为 0：该项没有“再提升 1000×”的空间，标记 N/A 并停止该项；不凑数。
- `W0` 无法用可复现的计数取得，或只能拿墙钟时间代替：Gate 0 不通过，不进入 M1。
- 任一里程碑门槛不通过：该里程碑不合并为完成态；保留分支与原始数据，报告实测差距。
- 不接受删除检查项、修改分母、缩短统计窗口、关闭 vsync 后只报帧率等方式让门槛变绿。

## 8. M1 迁移记录（gpui-fast 0.1.24 / gpui-kit 1.1.0）

迁移后 `cargo tree -i gpui-pre` 无匹配，`cargo tree -i gpui-fast` 为 0.1.24。`open_window` 在 gpui-fast 中改为异步 `Task`，主窗、快窗、侧栏、预览连接线、预览飞窗和独立预览窗改为异步创建并用 opening 标记/代际防止重复与陈旧完成；主窗句柄安装时把初始显示标记为 pending，避免可见性守卫在 `ShowWindow` 落地前误隐藏窗口。

量测夹具同步修正：帧追踪改为独立的零尺寸 `FrameDriver` 子视图记录帧并请求下一帧，避免在 `RootView::render` 中请求动画帧把根视图逐帧标脏；预热 4 s 后截取稳态 trace。否则保留模式会被量测本身破坏。

稳态结果（release，10k 行合成库，360 帧）：

| 指标 | 基线 | gpui-fast | 结论 |
|---|---:|---:|---|
| `W`（稳态 idle 卡片重建） | 3600 | **0**（多次均 0） | `0 ≤ 3600/1000`，通过 |
| 强制出帧时单核 CPU | 18.111% | 7.271% / 8.067% | 约 2.3× 改善 |
| 被动空闲 CPU | 2.964% | **0.156%** | 约 19× 改善，0 帧 |
| 强制出帧帧间隔 avg | 16.676 ms | 16.183 / 16.193 ms | 不回退 |

冒烟（release，便携合成库）：主窗显示与列表渲染、滚动、悬停预览飞窗（日志 `preview flyout show: panel visible, window ready`，无错误）、搜索、快窗创建均通过。`quick hotkey` 在本机被另一个已运行的 Clippi 进程占用，日志有快捷键冲突告警，与迁移无关；托盘、跨屏 DPI、拖出、隐藏/恢复与 macOS 真机尚未人工逐项复核。

## 9. M2 运行时门槛复测（10k 行，release，3 次中位数）

夹具修复：滚动/悬停/搜索过程中周期性保持主窗前台，避免 gpui-fast 按非活动窗口 30 fps 节流；搜索/滚动/悬停若 `cards_rendered=0` 判为无效轮次；保留 4 s 预热。

| 场景 | 基线 avg / p95 | gpui-fast avg / p95 | 墙钟判定 |
|---|---:|---:|---|
| 滚动 | 24.81 / 35 ms | 16.12 / 18 ms | 通过 |
| 搜索 | 15.92 / 20 ms | 16.32 / 19 ms | 通过（avg +2.5%，p95 -1 ms） |
| 悬停 | 16.204 / 18 ms | 16.13 / 18 ms | 通过（3 次 12 s：p95 18 / 18 / 19，中位数 18） |

悬停优化：`open_preview_panel_for` 更新预览面板并发出飞窗事件后不再额外 `cx.notify()` 整个列表（指针重定向路径本就不通知列表，`preview_hover_index` 不参与渲染）。优化后悬停 CPU 为 12.2–14.2%，低于基线 21.227%。

结论：`W1=0` 满足运行时 1000× 工作门槛，滚动/搜索/悬停的 3 次中位数墙钟 p95 均未超过基线 5%，M2 通过。

## 10. M5 门禁与复测记录（2026-12-28）

- 根 `clippi-core`：`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings` 零告警（修复 `OnboardingState::next` 命名与 3 处 Rust 1.101 lint）；单测 969 passed / 2 ignored，doctest 重跑通过。
- gpui 壳：`fmt --check`、`clippy -D warnings` 零告警，299 passed / 1 ignored。
- NSH 壳（Rust 1.100）：`fmt --check`、`clippy -D warnings`、测试通过（24 + 29 passed，`pipefail` 复核）。
- 性能夹具模板补 `onboarding_completed = true`，防止首启引导遮挡列表；搜索输入改用 `keybd_event` 规避 `SendKeys` 的 UIPI 拒绝。
- 10k release 复测（当前主显示器 120 Hz，帧间隔约 7.85 ms，不与 60 Hz 基线直接比绝对帧间隔）：scroll avg 7.86 / p95 11 ms；hover 有效轮 avg 7.86 / p95 11–12 ms；search 有效轮 avg 7.82–8.07 / p95 11–12 ms，均优于 60 Hz 基线 p95。部分轮因 `-ReuseDb` 底部视口或焦点问题出现 `cards_rendered=0`，按夹具规则判无效剔除。
- 仍未做：125%/150% DPI 视觉矩阵（E20）、大字号 7 档人工确认（E21）、纯键盘 10 项走查（E23）及 M4 新功能真机逐项冒烟。
