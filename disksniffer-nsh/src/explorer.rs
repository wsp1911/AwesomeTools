use disksniffer_core::{scan::ScanProgress, tree::Candidate};
use disksniffer_desktop::{
    format::{format_bytes, format_count},
    fsops,
    layout::MAX_ITEMS,
    model::{Job, Report, SEARCH_LIMIT, Update},
};
use nsh_base::alert_dialog;
use nsh_core::{
    element::desktop::{MenuItem, popup_menu_at},
    prelude::*,
};
use std::{
    sync::{Arc, atomic::Ordering::Relaxed, mpsc::TryRecvError},
    time::Duration,
};

#[derive(Clone, Copy)]
pub enum Nav {
    Up,
    Enter(u32),
    List(u32),
    Map,
    Clear,
}

#[derive(Default)]
pub struct Browser {
    pub report: Option<Box<Report>>,
    pub list: bool,
}

impl Browser {
    fn apply(&mut self, update: Update) {
        match update {
            Update::Report(data) => {
                self.report = Some(data);
                self.list = false;
            }
            Update::Search(rows) => {
                if let Some(data) = self.report.as_mut() {
                    data.hits = Some(rows);
                    data.selected = None;
                    data.jump = None;
                }
            }
            Update::List(rows) => {
                if let Some(data) = self.report.as_mut() {
                    data.dir.list = Some(rows);
                }
            }
            Update::Opened => {}
        }
    }

    pub fn navigate(&mut self, nav: Nav) -> Result<Option<Job>, String> {
        let Some(data) = self.report.as_mut() else {
            return Ok(None);
        };
        match nav {
            Nav::Up if data.hits.is_none() => {
                if let Some(parent) = data.dir.trail.iter().rev().nth(1) {
                    data.enter(parent.id)?;
                }
            }
            Nav::Enter(id) => {
                let from_search = data.hits.is_some();
                data.enter(id)?;
                if from_search && data.selected.is_some() {
                    self.list = true;
                }
            }
            Nav::List(id) => {
                if id != data.dir.id {
                    data.enter(id)?;
                }
                self.list = true;
                data.jump = data.selected.as_ref().map(|x| x.id);
            }
            Nav::Map => self.list = false,
            _ => {}
        }
        data.hits = None;
        if self.list && data.dir.count >= MAX_ITEMS && data.dir.list.is_none() {
            let tree = data.tree.clone();
            let id = data.dir.id;
            return Ok(Some(Job::spawn("正在加载列表", move || {
                Ok(Update::List(tree.children_page(id, usize::MAX)?.children))
            })));
        }
        Ok(None)
    }
}

#[derive(Clone, Copy)]
pub struct Explorer {
    owner: Owner,
    pub browser: Stored<Browser>,
    pub revision: Signal<u32>,
    pub path: Signal<String>,
    pub query: Signal<String>,
    pub busy: Signal<bool>,
    pub progress: Signal<String>,
    pub notice: Signal<String>,
    pub hover: Signal<Option<u32>>,
    pub path_input: ElementRef,
    pub search_input: ElementRef,
    cancel: Stored<Option<Arc<ScanProgress>>>,
    confirming: Stored<bool>,
}

impl Explorer {
    pub fn new() -> Self {
        let app = Self {
            owner: Owner::current(),
            browser: stored(Browser::default()),
            revision: signal(0),
            path: signal(String::new()),
            query: signal(String::new()),
            busy: signal(false),
            progress: signal(String::new()),
            notice: signal(String::new()),
            hover: signal(None),
            path_input: element_ref(),
            search_input: element_ref(),
            cancel: stored(None),
            confirming: stored(false),
        };
        on_key("escape", move |_| {
            if app.busy.get_untracked() {
                app.stop()
            } else {
                app.go(Nav::Clear)
            }
        });
        on_key("backspace", move |_| app.go(Nav::Up));
        on_key("mod+l", move |_| app.path_input.focus());
        on_key("mod+f", move |_| app.search_input.focus());
        cleanup(move || app.stop());
        app
    }

    pub fn available(self) -> bool {
        !self.busy.get_untracked() && !self.confirming.get()
    }

    pub fn read<R>(self, f: impl FnOnce(&Report) -> R) -> Option<R> {
        self.browser.with(|b| b.report.as_deref().map(f))
    }

    pub fn pick(self) {
        if !self.available() {
            return;
        }
        self.owner.run(|| {
            let result = file_dialog().title("选择扫描目录").open_folder();
            spawn(async move {
                match result.await {
                    Ok(Some(path)) => self.scan(path.to_string_lossy().into_owned()),
                    Ok(None) => {}
                    Err(e) => self.notice.set(e),
                }
            });
        });
    }

    pub fn scan(self, path: String) {
        if !self.available() {
            return;
        }
        if path.trim().is_empty() {
            self.pick();
            return;
        }
        self.path.set(path.clone());
        self.run(Job::scan(path));
    }

    pub fn search(self, query: String) {
        if !self.available() {
            return;
        }
        if query.trim().is_empty() {
            self.go(Nav::Clear);
            return;
        }
        if let Some(tree) = self.read(|d| d.tree.clone()) {
            self.run(Job::spawn("正在搜索", move || {
                Ok(Update::Search(tree.search(&query, SEARCH_LIMIT)))
            }));
        }
    }

    pub fn stop(self) {
        if let Some(Some(progress)) = self.cancel.try_with(|v| v.clone()) {
            progress.cancel.store(true, Relaxed);
        }
    }

    fn refresh(self) {
        self.hover.set(None);
        self.revision.update(|n| *n += 1);
    }

    // The window owns the task. Navigation can unmount the initiating button.
    fn run(self, job: Job) {
        self.cancel.replace(job.progress.clone());
        self.path_input.blur();
        self.search_input.blur();
        self.busy.set(true);
        self.notice.set(String::new());
        self.progress.set(job.label.to_owned());
        self.owner.run(|| {
            spawn(async move {
                let mut delay = 10;
                let result = loop {
                    match job.result.try_recv() {
                        Ok(value) => break value,
                        Err(TryRecvError::Disconnected) => break Err("后台任务异常结束".to_owned()),
                        Err(TryRecvError::Empty) => {}
                    }
                    timer(Duration::from_millis(delay)).await;
                    delay = 75;
                    if let Some(p) = &job.progress {
                        self.progress.set(format!(
                            "{}   ·   {} 个文件   ·   {} 个目录   ·   {}",
                            if p.is_cancelled() {
                                "正在停止"
                            } else {
                                job.label
                            },
                            format_count(p.files.load(Relaxed)),
                            format_count(p.dirs.load(Relaxed)),
                            format_bytes(p.bytes.load(Relaxed))
                        ));
                    }
                };
                self.cancel.replace(None);
                if job.progress.as_ref().is_some_and(|p| p.is_cancelled()) {
                    self.notice.set("扫描已取消".into());
                } else {
                    match result {
                        Ok(update) => {
                            if let Update::Report(data) = &update {
                                self.path.set(data.summary.root.clone());
                                self.query.set(String::new());
                            }
                            self.browser.with(|b| b.apply(update));
                            self.refresh();
                        }
                        Err(err) => self.notice.set(err),
                    }
                }
                self.busy.set(false);
            });
        });
    }

    pub fn can_cancel(self) -> bool {
        self.cancel.with(|v| v.is_some())
    }

    pub fn go(self, nav: Nav) {
        if !self.available() {
            return;
        }
        self.path_input.blur();
        self.search_input.blur();
        self.notice.set(String::new());
        match self.browser.with(|b| b.navigate(nav)) {
            Err(e) => self.notice.set(e),
            Ok(job) => {
                self.query.set(String::new());
                if let Some(job) = job {
                    self.run(job)
                } else {
                    self.refresh()
                }
            }
        }
    }

    pub fn copy(self, id: u32) {
        if let Some(path) = self.read(|d| d.tree.path_string(id)) {
            self.owner.run(|| {
                let copied = set_clipboard_text(path);
                spawn(async move {
                    self.notice.set(
                        if matches!(copied.await, ClipboardWrite::Failed) {
                            "复制失败"
                        } else {
                            "已复制完整路径"
                        }
                        .into(),
                    );
                });
            });
        }
    }

    pub fn reveal(self, id: u32, open: bool) {
        if self.available()
            && let Some(path) = self.read(|d| d.tree.path_string(id))
        {
            self.run(Job::spawn("正在打开文件管理器", move || {
                if open {
                    fsops::open_dir(&path)?
                } else {
                    fsops::reveal(&path)?
                }
                Ok(Update::Opened)
            }));
        }
    }

    pub fn menu(self, id: u32, at: Point<Points>) {
        if !self.available() {
            return;
        }
        let Some((folder, root)) = self.read(|d| (d.tree.candidate(id).is_dir, d.tree.root == id))
        else {
            return;
        };
        let mut items = Vec::new();
        if folder {
            items.push(MenuItem::new("进入文件夹").on_select(move || self.go(Nav::Enter(id))));
            items.push(MenuItem::new("在系统中打开").on_select(move || self.reveal(id, true)));
        }
        items.push(MenuItem::new("在文件管理器中定位").on_select(move || self.reveal(id, false)));
        items.push(MenuItem::new("复制完整路径").on_select(move || self.copy(id)));
        if !root {
            items.push(MenuItem::separator());
            items.push(
                MenuItem::new("移到回收站…")
                    .destructive(true)
                    .on_select(move || self.confirm(id)),
            );
        }
        self.owner.run(|| {
            drop(popup_menu_at(items, at));
        });
    }

    fn confirm(self, id: u32) {
        if !self.available() {
            return;
        }
        let Some(target) = self.read(|d| d.check_trash_target(id).map(|_| d.tree.candidate(id)))
        else {
            return;
        };
        let item = match target {
            Ok(item) => item,
            Err(err) => {
                self.notice.set(err);
                return;
            }
        };
        self.confirming.replace(true);
        self.owner.run(|| {
            let answer = alert_dialog()
                .title("移到系统回收站？")
                .description(description(&item))
                .cancel("cancel", "取消")
                .destructive("trash", "移到回收站")
                .show();
            spawn(async move {
                let yes = answer
                    .await
                    .is_ok_and(|a| a.action.as_deref() == Some("trash"));
                self.confirming.replace(false);
                if yes && let Some(job) = self.read(|d| d.trash(id)) {
                    self.run(job)
                }
            });
        });
    }
}

fn description(item: &Candidate) -> String {
    format!(
        "{} · {}\n{}",
        if item.is_dir {
            "文件夹及全部内容"
        } else {
            "文件"
        },
        format_bytes(item.size),
        item.path
    )
}
