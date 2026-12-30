#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(test)]
mod tests;
mod view;

#[cfg(target_os = "macos")]
gpui_kit::actions!(disksniffer, [Quit]);

use disksniffer_core::scan::ScanProgress;
use disksniffer_desktop::{
    format::format_bytes,
    fsops,
    layout::MAX_ITEMS,
    model::{Job, Report, SEARCH_LIMIT, Update},
};
use gpui_kit::{
    component::{
        Theme, ThemeMode, WindowExt,
        input::{InputEvent, InputState},
        notification::Notification,
    },
    *,
};
use std::{
    sync::{Arc, atomic::Ordering, mpsc::TryRecvError},
    time::Duration,
};

#[derive(Clone, Copy)]
enum Command {
    Pick,
    Scan,
    Cancel,
    Search,
    Clear,
    Back,
    Enter(u32),
    List(u32),
    Map,
    Reveal(u32),
    Open(u32),
    Copy(u32),
    Trash(u32),
}

struct Busy {
    label: &'static str,
    progress: Option<Arc<ScanProgress>>,
}

struct Explorer {
    focus: FocusHandle,
    path: Entity<InputState>,
    query: Entity<InputState>,
    data: Option<Box<Report>>,
    list: bool,
    scroll: UniformListScrollHandle,
    map_size: Size<Pixels>,
    hover: Option<u32>,
    busy: Option<Busy>,
    confirming: bool,
}

impl Explorer {
    fn new(start: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let path =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入文件夹路径，按回车扫描"));
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("搜索全部名称，按回车"));
        cx.subscribe_in(
            &path,
            window,
            |this: &mut Self, _, event: &InputEvent, w, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.dispatch(Command::Scan, w, cx);
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &query,
            window,
            |this: &mut Self, input, event: &InputEvent, w, cx| match event {
                InputEvent::PressEnter { .. } => this.dispatch(Command::Search, w, cx),
                InputEvent::Change
                    if input.read(cx).value().is_empty()
                        && this.data.as_ref().is_some_and(|r| r.hits.is_some()) =>
                {
                    this.dispatch(Command::Clear, w, cx)
                }
                _ => {}
            },
        )
        .detach();
        let mut this = Self {
            focus,
            path,
            query,
            data: None,
            list: false,
            scroll: UniformListScrollHandle::new(),
            map_size: Size::default(),
            hover: None,
            busy: None,
            confirming: false,
        };
        if let Some(path) = start {
            this.scan(path, window, cx);
        }
        this
    }

    fn pick(&self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择扫描目录".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(result) = picker.await {
                let _ = this.update_in(cx, |this, w, cx| match result {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.first() {
                            this.scan(path.to_string_lossy().into_owned(), w, cx);
                        }
                    }
                    Err(e) => {
                        w.push_notification(Notification::error(e.to_string()), cx);
                    }
                    _ => {}
                });
            }
        })
        .detach();
    }

    fn scan(&mut self, path: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.confirming {
            return;
        }
        if path.trim().is_empty() {
            self.pick(w, cx);
            return;
        }
        self.path
            .update(cx, |input, cx| input.set_value(path.clone(), w, cx));
        self.run(Job::scan(path), w, cx);
    }

    // Only schedule wake-ups while a worker is active. Closing the window drops the weak view.
    fn run(&mut self, job: Job, w: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(w, cx);
        self.hover = None;
        self.busy = Some(Busy {
            label: job.label,
            progress: job.progress,
        });
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let mut delay = 8;
            let result = loop {
                match job.result.try_recv() {
                    Ok(result) => break result,
                    Err(TryRecvError::Disconnected) => break Err("后台任务异常结束".to_string()),
                    Err(TryRecvError::Empty) => {}
                }
                cx.background_executor()
                    .timer(Duration::from_millis(delay))
                    .await;
                delay = 80;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            };
            let _ = this.update_in(cx, |this, w, cx| {
                let cancelled = this
                    .busy
                    .take()
                    .and_then(|b| b.progress)
                    .is_some_and(|p| p.is_cancelled());
                if cancelled {
                    w.push_notification("扫描已取消", cx);
                } else {
                    match result {
                        Ok(Update::Report(data)) => {
                            this.path.update(cx, |input, cx| {
                                input.set_value(data.summary.root.clone(), w, cx)
                            });
                            this.data = Some(data);
                            this.clear_query(w, cx);
                            this.list = false;
                        }
                        Ok(Update::Search(hits)) => {
                            if let Some(r) = this.data.as_mut() {
                                r.hits = Some(hits);
                                r.selected = None;
                                r.jump = None;
                                this.scroll = UniformListScrollHandle::new();
                            }
                        }
                        Ok(Update::List(rows)) => {
                            if let Some(r) = this.data.as_mut() {
                                r.dir.list = Some(rows);
                                this.scroll_to_selection();
                            }
                        }
                        Ok(Update::Opened) => {}
                        Err(error) => {
                            w.push_notification(Notification::error(error), cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn clear_query(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(data) = &mut self.data {
            data.hits = None;
        }
        if !self.query.read(cx).value().is_empty() {
            self.query
                .update(cx, |input, cx| input.set_value("", w, cx));
        }
        self.scroll = UniformListScrollHandle::new();
    }

    fn scroll_to_selection(&mut self) {
        if self.list
            && let Some(data) = &mut self.data
            && let Some(id) = data.jump.take()
            && let Some(i) = data
                .dir
                .list
                .as_ref()
                .unwrap_or(&data.dir.rows)
                .iter()
                .position(|c| c.id == id)
        {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    fn navigate(
        &mut self,
        cmd: Command,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(data) = &mut self.data else {
            return Ok(());
        };
        let previous = data.dir.id;
        match cmd {
            Command::Back if data.hits.is_none() => {
                if let Some(parent) = data.dir.trail.iter().rev().nth(1) {
                    data.enter(parent.id)?;
                }
            }
            Command::Enter(id) => {
                let searching = data.hits.is_some();
                data.enter(id)?;
                if searching && data.selected.is_some() {
                    self.list = true;
                }
            }
            Command::List(id) => {
                if id != previous {
                    data.enter(id)?;
                }
                data.jump = data.selected.as_ref().map(|item| item.id);
                self.list = true;
            }
            Command::Map => self.list = false,
            _ => {}
        }
        self.clear_query(w, cx);
        let data = self.data.as_ref().unwrap();
        if self.list && data.dir.count >= MAX_ITEMS && data.dir.list.is_none() {
            let tree = data.tree.clone();
            let folder = data.dir.id;
            self.run(
                Job::spawn("正在加载列表", move || {
                    Ok(Update::List(
                        tree.children_page(folder, usize::MAX)?.children,
                    ))
                }),
                w,
                cx,
            );
        } else {
            self.scroll_to_selection();
        }
        Ok(())
    }

    fn confirm(&mut self, id: u32, w: &mut Window, cx: &mut Context<Self>) {
        let Some(data) = &self.data else {
            return;
        };
        if let Err(msg) = data.check_trash_target(id) {
            w.push_notification(Notification::error(msg), cx);
            return;
        }
        let item = data.tree.candidate(id);
        let detail = format!(
            "{} · {}\n{}",
            if item.is_dir {
                "文件夹及全部内容"
            } else {
                "文件"
            },
            format_bytes(item.size),
            item.path
        );
        self.confirming = true;
        let answer = w.prompt(
            PromptLevel::Warning,
            "移到系统回收站？",
            Some(&detail),
            &[
                PromptButton::cancel("取消"),
                PromptButton::new("移到回收站"),
            ],
            cx,
        );
        cx.spawn_in(w, async move |this, cx| {
            let confirmed = matches!(answer.await, Ok(1));
            let _ = this.update_in(cx, |this, w, cx| {
                this.confirming = false;
                if confirmed && let Some(data) = &this.data {
                    this.run(data.trash(id), w, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cancel(&self) {
        if let Some(progress) = self.busy.as_ref().and_then(|b| b.progress.as_ref()) {
            progress.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn dispatch(&mut self, cmd: Command, w: &mut Window, cx: &mut Context<Self>) {
        if self.confirming {
            return;
        }
        if self.busy.is_some() {
            if matches!(cmd, Command::Cancel) {
                self.cancel();
                cx.notify();
            }
            return;
        }
        self.focus.focus(w, cx);
        self.hover = None;
        match cmd {
            Command::Pick => self.pick(w, cx),
            Command::Scan => self.scan(self.path.read(cx).value().to_string(), w, cx),
            Command::Cancel => {}
            Command::Trash(id) => self.confirm(id, w, cx),
            Command::Map
            | Command::Back
            | Command::Clear
            | Command::List(_)
            | Command::Enter(_) => {
                if let Err(msg) = self.navigate(cmd, w, cx) {
                    w.push_notification(Notification::error(msg), cx);
                }
            }
            _ => {
                let Some(data) = &self.data else {
                    return;
                };
                let tree = data.tree.clone();
                match cmd {
                    Command::Search => {
                        let query = self.query.read(cx).value();
                        if query.trim().is_empty() {
                            self.clear_query(w, cx);
                        } else {
                            self.run(
                                Job::spawn("正在搜索", move || {
                                    Ok(Update::Search(tree.search(&query, SEARCH_LIMIT)))
                                }),
                                w,
                                cx,
                            );
                        }
                    }
                    Command::Copy(id) => {
                        cx.write_to_clipboard(ClipboardItem::new_string(tree.path_string(id)));
                        w.push_notification("已复制完整路径", cx);
                    }
                    Command::Reveal(id) | Command::Open(id) => {
                        self.run(
                            Job::spawn("正在打开文件管理器", move || {
                                let path = tree.path_string(id);
                                if matches!(cmd, Command::Open(_)) {
                                    fsops::open_dir(&path)?;
                                } else {
                                    fsops::reveal(&path)?;
                                }
                                Ok(Update::Opened)
                            }),
                            w,
                            cx,
                        );
                    }
                    _ => unreachable!(),
                }
            }
        }
        cx.notify();
    }

    fn keyboard(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = &e.keystroke;
        let editing =
            self.path.focus_handle(cx).is_focused(w) || self.query.focus_handle(cx).is_focused(w);
        match key.key.as_str() {
            "escape" if self.busy.is_some() => self.dispatch(Command::Cancel, w, cx),
            "escape" => self.dispatch(Command::Clear, w, cx),
            "backspace" if !editing => self.dispatch(Command::Back, w, cx),
            "f" if key.modifiers.secondary(cx) && self.data.is_some() && self.busy.is_none() => {
                self.query.focus_handle(cx).focus(w, cx)
            }
            "l" if key.modifiers.secondary(cx) && self.busy.is_none() => {
                self.path.focus_handle(cx).focus(w, cx)
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Drop for Explorer {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn main() {
    let start = std::env::args_os()
        .nth(1)
        .map(|s| s.to_string_lossy().into_owned());
    gpui_kit::application()
        .with_assets(assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            view::configure_theme(cx);
            #[cfg(target_os = "macos")]
            {
                cx.on_action(|_: &Quit, cx| cx.quit());
                cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
                cx.set_menus([Menu::new("DiskSniffer GPUI")
                    .items([MenuItem::action("退出 DiskSniffer GPUI", Quit)])]);
            }
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1200.), px(760.)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(900.), px(560.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("DiskSniffer · GPUI".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
                move |window, cx| cx.new(|cx| Explorer::new(start, window, cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
