#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod map;
use disksniffer_desktop::model;
#[cfg(test)]
mod tests;
mod view;

use cpui::{
    App, BaseColor, Color, FileDialog, FileDialogOutcome, IconName as Icon, Key, Options, Theme, Ui,
};
use disksniffer_desktop::{
    format::{format_bytes, format_count},
    fsops,
};
use model::{Job, Report, SEARCH_LIMIT, Update};
use std::{
    sync::{atomic::Ordering, mpsc::TryRecvError},
    time::Duration,
};
use view::context_menu;

#[derive(Default)]
struct Explorer {
    path: String,
    query: String,
    list: bool,
    job: Option<Job>,
    report: Option<Box<Report>>,
    trash: Option<u32>,
}

enum Action {
    None,
    Back,
    Enter(u32),
    List(u32),
    Map,
    Search,
    Copy(u32),
    Reveal(u32),
    Open(u32),
    Trash(u32),
}

fn pick(ui: &mut Ui<'_>) {
    ui.show_file_dialog("folder", FileDialog::open_folder().title("选择扫描目录"));
}

impl Explorer {
    fn scan(&mut self) {
        self.job = Some(Job::scan(self.path.clone()));
    }

    fn poll(&mut self, ui: &mut Ui<'_>) {
        let Some(job) = &self.job else {
            return;
        };
        let outcome = match job.result.try_recv() {
            Err(TryRecvError::Empty) => {
                ui.request_repaint_after(Duration::from_millis(80));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("后台任务异常结束".into()),
            Ok(result) => result,
        };
        let job = self.job.take().unwrap();
        if job.progress.is_some_and(|p| p.is_cancelled()) {
            ui.toast("扫描已取消");
            return;
        }
        match outcome {
            Err(error) => {
                ui.toast(error).danger();
            }
            Ok(Update::Report(data)) => {
                self.path.clone_from(&data.summary.root);
                self.report = Some(data);
                self.list = false;
                self.query.clear();
            }
            Ok(Update::Search(hits)) => {
                if let Some(data) = &mut self.report {
                    data.hits = Some(hits);
                    data.selected = None;
                }
            }
            Ok(Update::List(rows)) => {
                if let Some(data) = &mut self.report {
                    data.dir.list = Some(rows);
                    self.list = true;
                }
            }
            Ok(Update::Opened) => {}
        }
    }

    fn apply(&mut self, ui: &mut Ui<'_>, action: Action) -> Result<(), String> {
        let Some(data) = &mut self.report else {
            return Ok(());
        };
        let tree = data.tree.clone();
        match action {
            Action::None => return Ok(()),
            Action::Map => self.list = false,
            Action::Back => {
                if data.hits.take().is_some() {
                    self.query.clear();
                } else if let Some(parent) = data.dir.trail.iter().rev().nth(1) {
                    data.enter(parent.id)?;
                }
            }
            Action::Enter(id) => {
                let from_search = data.hits.is_some();
                data.enter(id)?;
                if from_search && data.selected.is_some() {
                    self.list = true;
                }
                self.query.clear();
            }
            Action::List(id) => {
                if id != data.dir.id {
                    data.enter(id)?;
                }
                data.jump = data.selected.as_ref().map(|s| s.id);
                self.list = true;
            }
            Action::Search => {
                let query = self.query.clone();
                if query.trim().is_empty() {
                    data.hits = None;
                } else {
                    self.job = Some(Job::spawn("正在搜索", move || {
                        Ok(Update::Search(tree.search(&query, SEARCH_LIMIT)))
                    }));
                }
            }
            Action::Copy(id) => {
                ui.copy_text(tree.path_string(id));
                ui.toast("已复制完整路径").success();
            }
            Action::Reveal(id) | Action::Open(id) => {
                let open = matches!(action, Action::Open(_));
                self.job = Some(Job::spawn("正在定位", move || {
                    let path = tree.path_string(id);
                    if open {
                        fsops::open_dir(&path)?;
                    } else {
                        fsops::reveal(&path)?;
                    }
                    Ok(Update::Opened)
                }));
            }
            Action::Trash(id) => {
                data.check_trash_target(id)?;
                self.trash = Some(id);
                ui.open_dialog("trash");
            }
        }
        if self.list
            && data.dir.list.is_none()
            && data.dir.count >= disksniffer_desktop::layout::MAX_ITEMS
            && self.job.is_none()
        {
            let id = data.dir.id;
            let tree = data.tree.clone();
            self.job = Some(Job::spawn("正在加载列表", move || {
                Ok(Update::List(tree.children_page(id, usize::MAX)?.children))
            }));
        }
        ui.request_repaint();
        Ok(())
    }

    fn confirm_trash(&mut self, ui: &mut Ui<'_>) {
        let (Some(id), Some(data)) = (self.trash, &self.report) else {
            return;
        };
        let tree = data.tree.clone();
        let item = tree.candidate(id);
        if ui
            .alert_dialog("trash", "移到系统回收站？")
            .description(format!(
                "{}（{}）\n{}",
                if item.is_dir {
                    "整个文件夹及其内容"
                } else {
                    "文件"
                },
                format_bytes(item.size),
                item.path
            ))
            .cancel("取消")
            .confirm("移到回收站")
            .danger()
            .confirmed()
        {
            self.job = Some(data.trash(id));
            self.trash = None;
            ui.request_repaint();
        } else if !ui.is_dialog_open("trash") {
            self.trash = None;
        }
    }

    fn toolbar(&mut self, ui: &mut Ui<'_>, action: &mut Action) {
        let t = ui.theme();
        ui.row()
            .w_fill()
            .px(16)
            .py(12)
            .gap(8)
            .items_center()
            .border(1, t.border)
            .children(|ui| {
                ui.icon(Icon::HardDrive).size(22).text_color(t.accent);
                ui.heading("DiskSniffer").text_size(17);
                let path = ui
                    .text_input(&mut self.path)
                    .w_fill()
                    .placeholder("输入文件夹路径，按回车扫描")
                    .clearable()
                    .response();
                if ui.button("浏览").icon(Icon::FolderOpen).outline().clicked() {
                    pick(ui);
                }
                if ui.button("扫描").primary().clicked() || path.submitted() {
                    ui.clear_focus();
                    if self.path.trim().is_empty() {
                        pick(ui);
                    } else {
                        self.scan();
                    }
                }
                if self.report.is_some() {
                    let search = ui
                        .text_input(&mut self.query)
                        .icon(Icon::Search)
                        .w(208)
                        .placeholder("搜索全部名称，回车确认")
                        .clearable()
                        .response();
                    if search.submitted() || (search.changed() && self.query.is_empty()) {
                        *action = Action::Search;
                    }
                    if !path.focused() && !search.focused() && ui.key_pressed(Key::Backspace) {
                        *action = Action::Back;
                    }
                    if ui.key_pressed(Key::Escape) && self.trash.is_none() {
                        self.query.clear();
                        *action = Action::Search;
                        ui.clear_focus();
                    }
                }
            });
    }
}

fn busy(ui: &mut Ui<'_>, job: &Job) {
    ui.column()
        .fill()
        .p(32)
        .gap(16)
        .items_center()
        .justify_center()
        .children(|ui| {
            ui.spinner();
            ui.heading(job.label);
            if let Some(p) = &job.progress {
                ui.text(format!(
                    "{} 个文件 · {} 个目录 · {}",
                    format_count(p.files.load(Ordering::Relaxed)),
                    format_count(p.dirs.load(Ordering::Relaxed)),
                    format_bytes(p.bytes.load(Ordering::Relaxed))
                ))
                .tabular_nums(true);
                if let Ok(path) = p.current.try_lock() {
                    ui.text(&*path)
                        .muted()
                        .truncate()
                        .w_fill()
                        .text_align(cpui::Align::Center);
                }
                if ui
                    .button(if p.is_cancelled() {
                        "正在停止…"
                    } else {
                        "停止扫描"
                    })
                    .outline()
                    .disabled(p.is_cancelled())
                    .clicked()
                    || ui.key_pressed(Key::Escape)
                {
                    p.cancel.store(true, Ordering::Relaxed);
                }
            }
        });
    ui.request_repaint_after(Duration::from_millis(80));
}

impl App for Explorer {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.poll(ui);
        if self.job.is_none() && self.trash.is_none() {
            let path = match ui.file_dialog_outcome("folder") {
                Some(FileDialogOutcome::Chosen(paths)) => paths.first(),
                Some(FileDialogOutcome::Unavailable) => {
                    ui.toast("系统无法打开选择器，请输入路径或拖入文件夹")
                        .warning();
                    None
                }
                _ => ui.dropped_files().first(),
            };
            if let Some(path) = path {
                self.path = path.to_string_lossy().into_owned();
                self.scan();
            }
        }
        if let Some(job) = &self.job {
            busy(ui, job);
            return;
        }
        let mut action = Action::None;
        self.toolbar(ui, &mut action);
        if let Some(data) = &mut self.report {
            view::workspace(ui, data, self.list, &mut action);
        } else {
            view::welcome(ui);
        }
        if self.job.is_some() {
            ui.request_repaint();
        } else if let Err(error) = self.apply(ui, action) {
            ui.toast(error).danger();
        }
        self.confirm_trash(ui);
    }
}

fn theme() -> Theme {
    Theme::dark()
        .with_base_color(BaseColor::Slate)
        .with_accent(Color::hex(0x51d6bf))
        .with_radius(6)
}

fn main() -> Result<(), cpui::Error> {
    let mut app = Explorer::default();
    if let Some(path) = std::env::args_os().nth(1) {
        app.path = path.to_string_lossy().into_owned();
        app.scan();
    }
    cpui::run(
        Options::new("DiskSniffer · CPUI")
            .size(1200, 760)
            .min_size(900, 560)
            .theme(theme()),
        app,
    )
}
