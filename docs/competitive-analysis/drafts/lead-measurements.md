# 本机测量记录（lead）

> 用途：为性能章节提供同机安装体积与常驻观测。只读采样，未启动/关闭任何竞品进程，未修改系统设置。
> 采样时间：2026-11-28 15:00–15:20（Asia/Shanghai）

## 机器

| 项 | 值 |
|---|---|
| CPU | AMD Ryzen 7 7840H（8C/16T，3.8 GHz） |
| 内存 | 27.7 GB 可用总量（系统报告） |
| GPU / 显示 | AMD Radeon 780M + 多个虚拟显示适配器（Oray / MuMu / ToDesk / GameViewer），当前为远程/虚拟显示环境 |
| 系统 | Windows 11（具体 build 见后续补充） |
| 备注 | 与 `docs/list-render-perf-report.md` / `perf-audit-2026-11-25.md` 使用的 Ryzen 5 3600 / 32 GB / 4K160Hz 机器**不是同一台**，数字不可直接拼比 |

## 安装体积（同机，文件系统实测）

| 应用 | 版本 | 可执行文件 | 安装目录合计 | 备注 |
|---|---|---:|---:|---|
| Clippi | 0.6.0 | 35.40 MB | 35.8 MB（2 个文件） | `C:\Program Files\Clippi\clippi.exe`，2026-11-26 构建 |
| EcoPaste | 1.3.1 | 26.01 MB | 26.1 MB（3 个文件） | Tauri 单文件主程序 |
| Ditto | 3.25.113.0 | 5.41 MB | 16.3 MB（50 个文件） | 依赖 MFC/VC 运行库（mfc140u.dll 5.4 MB 等） |

相对关系：Clippi 可执行文件 = 6.5 × Ditto、1.36 × EcoPaste；安装目录 = 2.2 × Ditto、1.37 × EcoPaste。

## Clippi 0.6.0 常驻观测（官方渠道，隐藏态）

| 指标 | 采样值 | 方法 |
|---|---|---|
| 进程 | PID 6940，启动于 08:46，文件版本 0.6.0 | 同机已安装版本 |
| 工作集（WS） | 16.3–19.4 MB（多次采样） | `Get-Process WorkingSet64`，0.5 s × 5 + 20 s 前后各一次 |
| 私有提交 | 225.5 MB | `PrivateMemorySize64` |
| 线程 / 句柄 | 61 / 1550 | 同一进程 |
| 隐藏态 CPU | 20 s 内 421.9 ms ≈ 2.11% 单核 ≈ 0.13% 全核 | `TotalProcessorTime` 差分 |
| 隐藏态 IO | 10 s 读 174 B、写 0 B | `Win32_Process` IO 计数差分 |
| 用户数据 | `%APPDATA%\cn.wait.clippi\clippi.db` 18.0 MB（15:04 时点） | 目录只读列举，未读取内容 |

说明：
- 进程路径/标题因权限不可见（进程可能以管理员模式运行），版本由安装目录 `clippi.exe` 的文件版本确认。
- WS 与私有提交差距很大，说明大量提交是保留/驱动占用而非常驻物理页；性能对比时必须分开报，不能只挑一个数。
- 未启动 Ditto / EcoPaste 做同机运行时对比（避免在用户桌面弹窗、写第三方配置）；它们的运行时数据只采用公开资料并标注可信度。

## 官方 Release 体积（GitHub API，2026-11-28）

最新公开 Release 仍是 v0.5.6（后续 tag 未生成 GitHub Release）：

| 资产 | 大小 |
|---|---:|
| `Clippi_0.5.6_x64-setup.exe`（NSIS） | 8.82 MB |
| `clippi-x86_64-pc-windows-msvc.zip` | 11.67 MB |
| `Clippi_x86_64.dmg` | 15.88 MB |
| `Clippi_aarch64.dmg` | 14.37 MB |

用于说明「安装包压缩后约 9–16 MB，与解压后 35 MB 的差异主要来自 GPUI/图标等资源的压缩率」。
