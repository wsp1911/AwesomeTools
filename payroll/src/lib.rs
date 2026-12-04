//! 工资单：记录每月工资、五险一金、扣税与到手，并按滚动区间合计。
//!
//! 界面在 `app::Payroll` 里，由 cpui 每帧重新构建；`model` 是记录与合计，`format` 负责
//! 金额和月份的读写。`main.rs` 只负责开窗。

pub mod app;
pub mod format;
pub mod icon;
pub mod model;

mod summary;
mod table;
mod view;
