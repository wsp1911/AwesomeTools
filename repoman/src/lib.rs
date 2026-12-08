//! 仓库管家：把本地克隆按分组管理，按组或单独做 `fetch` + 快进。
//!
//! 界面在 `app::RepoMan` 里，由 cpui 每帧重新构建；`model` 是仓库与分组的清单，
//! `git` 是实际的 git 操作，`proxy` 替窗口进程找系统代理，`update` 是后台队列。
//! `main.rs` 只负责开窗。

pub mod app;
pub mod git;
pub mod icon;
pub mod logs;
pub mod model;
pub mod proxy;
pub mod update;

mod view;
