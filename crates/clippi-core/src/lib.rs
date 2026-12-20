//! Clippi 的 UI 框架无关逻辑，由 gpui 壳（仓库根的 `clippi`）与 rune 壳
//! （`apps/desktop-rune`）共用同一份实现。
//!
//! - `core`：数据模型、数据库、设置、路径、检索、内容识别等纯逻辑；
//! - `platform`：系统能力（剪贴板、热键、键盘钩子、粘贴、托盘、监视器……），
//!   只收发原生句柄，不依赖任何 UI 框架；
//! - `services`：后台服务（剪贴板采集、同步、传输站、更新、提示音……）；
//! - `state`：应用状态 `AppState` 与同步视图模型。
//!
//! 这些模块互相引用成一个整体，所以放在同一个 crate 里。

pub mod core;
pub mod platform;
pub mod services;
pub mod state;
