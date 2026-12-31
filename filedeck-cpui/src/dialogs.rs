use super::*;
use cpui::{IconName as Icon, Key};
use filedeck_core::{
    archive::Format,
    places::SIDEBAR_ICONS,
    search::{self, Hit, Scope},
};
use smol::channel::Receiver;

pub enum Dialog {
    Trash(Vec<PathBuf>),
    Prompt(Prompt, String, bool),
    Properties(PathBuf),
    Info(Vec<(String, String)>),
    Icon(PathBuf, f32),
    Search(Search),
    Settings(Box<settings::Editor>),
    #[cfg(not(windows))]
    Defaults(open_with::defaults::FileDefaults, usize),
    #[cfg(windows)]
    WindowsDefault(PathBuf),
}
pub enum Prompt {
    Create(PathBuf, bool),
    Group(PathBuf),
    Compress(Vec<PathBuf>, usize),
}
impl Dialog {
    pub fn create(path: &Path, dir: bool) -> Self {
        Self::Prompt(Prompt::Create(path.into(), dir), String::new(), true)
    }
    pub fn group(path: &Path) -> Self {
        Self::Prompt(Prompt::Group(path.into()), String::new(), true)
    }
    pub fn compress(paths: Vec<PathBuf>) -> Self {
        let name = match paths.as_slice() {
            [path] if path.is_dir() => files::label(path),
            [path] => path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            _ => t!("dialog.archive_name").into_owned(),
        };
        Self::Prompt(Prompt::Compress(paths, 0), name, true)
    }
    fn title(&self) -> String {
        match self {
            Self::Trash(_) => t!("dialog.move_to_trash"),
            Self::Prompt(kind, ..) => match kind {
                Prompt::Compress(..) => t!("dialog.compress"),
                Prompt::Create(_, true) => t!("dialog.new_folder"),
                Prompt::Create(_, false) => t!("dialog.new_file"),
                Prompt::Group(_) => t!("sidebar.new_group"),
            },
            Self::Properties(_) | Self::Info(_) => t!("menu.properties"),
            Self::Icon(..) => t!("sidebar.icon_title"),
            Self::Search(search) => {
                if matches!(search.scope, Scope::Folder(_)) {
                    t!("search.folder")
                } else {
                    t!("search.global")
                }
            }
            Self::Settings(_) => t!("settings.title"),
            #[cfg(not(windows))]
            Self::Defaults(apps, _) => t!("file_default.title", kind = apps.label),
            #[cfg(windows)]
            Self::WindowsDefault(_) => t!("menu.change_default"),
        }
        .into_owned()
    }
}

struct Results {
    hits: Receiver<Hit>,
    done: Receiver<io::Result<usize>>,
}
pub struct Search {
    scope: Scope,
    query: String,
    results: Option<Results>,
    hits: Vec<Hit>,
    selected: usize,
    status: String,
    focus: bool,
}
impl Search {
    #[cfg(test)]
    pub fn hit_count(&self) -> usize {
        self.hits.len()
    }
    pub fn new(folder: Option<PathBuf>, _settings: &Settings) -> Self {
        let scope = match folder {
            Some(path) => Scope::Folder(path),
            #[cfg(target_os = "macos")]
            None if _settings.enabled(Toggle::Spotlight) => Scope::Spotlight,
            None => Scope::All,
        };
        Self {
            scope,
            query: String::new(),
            results: None,
            hits: Vec::new(),
            selected: 0,
            status: String::new(),
            focus: true,
        }
    }
    fn restart(&mut self, threads: search::SearchThreads, w: Waker) {
        // Dropping the old receiver cancels both the debounce and the running scanner.
        self.results = None;
        self.hits.clear();
        self.selected = 0;
        self.status.clear();
        let query = self.query.trim().to_owned();
        if query.is_empty() {
            return;
        }
        let scope = self.scope.clone();
        let (tx, hits) = smol::channel::unbounded();
        let (finished, done) = smol::channel::bounded(1);
        self.results = Some(Results { hits, done });
        self.status = t!("search.running").into_owned();
        smol::spawn(async move {
            smol::Timer::after(Duration::from_millis(200)).await;
            if tx.is_closed() {
                return;
            }
            let result =
                smol::unblock(move || smol::block_on(search::run(scope, query, threads, tx))).await;
            if finished.send(result).await.is_ok() {
                w.wake();
            }
        })
        .detach();
    }
    fn update(&mut self, ui: &mut Ui<'_>) {
        if let Some(r) = &self.results {
            while let Ok(hit) = r.hits.try_recv() {
                self.hits.push(hit);
            }
            if let Ok(done) = r.done.try_recv() {
                while let Ok(hit) = r.hits.try_recv() {
                    self.hits.push(hit);
                }
                let n = self.hits.len();
                self.status = match done {
                    Err(err) => t!("search.error", error = err),
                    _ if n >= search::LIMIT => t!("search.limit", n = n),
                    Ok(skipped) if skipped > 0 => t!("search.partial", n = n, skipped = skipped),
                    _ if n == 0 => t!("search.empty"),
                    _ => t!("search.count", n = n),
                }
                .into_owned();
                self.results = None;
            } else {
                ui.request_repaint_after(Duration::from_millis(50));
            }
        }
    }
    fn show(&mut self, ui: &mut Ui<'_>, d: &mut Deck) -> Option<(PathBuf, Option<OsString>)> {
        let up = ui.take_key(Key::Up);
        let down = ui.take_key(Key::Down);
        match &self.scope {
            Scope::Folder(p) => ui.row().w_fill().gap(6).items_center().children(|ui| {
                ui.icon(Icon::Folder);
                ui.text(p.display()).muted().w_fill().truncate();
            }),
            Scope::All => {
                ui.text(t!("search.all")).muted();
            }
            #[cfg(target_os = "macos")]
            Scope::Spotlight => {}
        }
        let old = self.query.clone();
        let input = ui
            .text_input(&mut self.query)
            .icon(Icon::Search)
            .placeholder(t!("search.placeholder"))
            .w_fill()
            .response();
        if self.focus {
            ui.focus(&input);
            self.focus = false;
        }
        if old != self.query {
            self.restart(d.settings.search_threads, ui.waker());
        }
        self.update(ui);
        if up {
            self.selected = self.selected.saturating_sub(1);
        }
        if down {
            self.selected = (self.selected + 1).min(self.hits.len().saturating_sub(1));
        }
        ui.text(&self.status).muted().w_fill().truncate();
        let mut open = input.submitted();
        let color = ui.theme().muted;
        let c = view::Palette::new(&d.settings);
        let list = ui
            .list(self.hits.len())
            .row_height(48)
            .fill()
            .show(|ui, i| {
                let hit = &self.hits[i];
                let (_, r) = ui
                    .row()
                    .fill()
                    .items_center()
                    .gap(8)
                    .px(8)
                    .rounded(5)
                    .bg(if i == self.selected {
                        c.focused
                    } else {
                        c.rail
                    })
                    .hover(|s| s.bg(color))
                    .children_with_response(|ui| {
                        ui.icon(if hit.dir { Icon::Folder } else { Icon::File })
                            .text_color(c.folder);
                        ui.column().w_fill().children(|ui| {
                            ui.text(files::label(&hit.path))
                                .w_fill()
                                .truncate()
                                .text_size(c.files)
                                .font(cpui::FontKind::Custom(1));
                            ui.text(hit.path.display())
                                .w_fill()
                                .truncate()
                                .muted()
                                .text_size(11);
                        });
                    });
                if r.clicked() {
                    self.selected = i;
                    open = true;
                }
                ui.context_menu(&r).children(|ui| {
                    if ui
                        .menu_item(t!("menu.copy_path"))
                        .icon(Icon::Copy)
                        .clicked()
                    {
                        d.clipboard.cancel_cut();
                        ui.copy_text(hit.path.display());
                    }
                });
            });
        if up || down {
            ui.scroll_to_row(&list, self.selected);
        }
        if open {
            let (path, name) = self.hits.get(self.selected)?.target();
            Some((path.into(), name.map(ToOwned::to_owned)))
        } else {
            None
        }
    }
}

fn properties(path: &Path) -> io::Result<Vec<(String, String)>> {
    let m = path.symlink_metadata()?;
    let kind = if m.is_symlink() {
        t!("file.symlink")
    } else if m.is_dir() {
        t!("file.folder")
    } else if m.is_file() {
        t!("file.generic")
    } else {
        t!("file.special")
    };
    let mut v = vec![
        (t!("column.name").into_owned(), files::label(path)),
        (
            t!("properties.path").into_owned(),
            path.display().to_string(),
        ),
        (t!("column.kind").into_owned(), kind.into_owned()),
    ];
    if m.is_file() {
        v.push((t!("column.size").into_owned(), files::size(m.len())));
    }
    if let Ok(time) = m.modified() {
        v.push((t!("column.modified").into_owned(), files::full_date(time)));
    }
    Ok(v)
}

pub fn buttons(ui: &mut Ui<'_>, label: &str, enabled: bool) -> (bool, bool) {
    let mut out = (false, false);
    ui.row().w_fill().justify_end().gap(8).children(|ui| {
        out.0 = ui.button(t!("dialog.cancel")).ghost().clicked();
        out.1 = ui.button(label).primary().disabled(!enabled).clicked();
    });
    out
}

impl Deck {
    #[cfg(not(windows))]
    fn set_default(&mut self, change: open_with::defaults::Change, w: &Waker) {
        if self.changing_defaults {
            return;
        }
        self.changing_defaults = true;
        self.jobs.submit(w, move || {
            let result = smol::block_on(change.apply());
            Event::DefaultChanged(change, result)
        });
    }
    pub fn dialogs(&mut self, ui: &mut Ui<'_>) {
        ui.set_toast_position(cpui::ToastPosition::BottomCenter);
        self.operations.show_progress(ui);
        #[cfg(not(windows))]
        if let Some((msg, undo)) = &self.undo {
            let mut apply = false;
            let mut dismiss = false;
            let surface = ui.theme().surface;
            ui.overlay(cpui::Place::At(
                (self.size.width - 460.) / 2.,
                self.size.height - 65.,
            ))
            .w(460)
            .p(9)
            .bg(surface)
            .rounded(7)
            .children(|ui| {
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    ui.text(msg).w_fill().truncate();
                    if undo.is_some() {
                        apply = ui.button(t!("file_default.undo")).small().clicked();
                    }
                    dismiss = ui.button("").icon(Icon::Close).small().ghost().clicked();
                });
            });
            if apply || dismiss {
                let undo = self.undo.take().and_then(|(_, undo)| undo);
                if apply && let Some(change) = undo {
                    self.set_default(change, &ui.waker());
                }
            }
        }
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        if let Dialog::Properties(path) = &dialog {
            match properties(path) {
                Ok(v) => dialog = Dialog::Info(v),
                Err(e) => {
                    self.error = Some(e.to_string());
                    return;
                }
            }
        }
        let title = dialog.title();
        let mut close = false;
        let w = ui.waker();
        // CPUI's built-in dialog has a fixed width. The two larger panels use FileDeck's dimensions.
        if matches!(
            dialog,
            Dialog::Settings(_) | Dialog::Search(_) | Dialog::Icon(..)
        ) {
            let picker = matches!(dialog, Dialog::Icon(..));
            let (position, width, height) = match &dialog {
                Dialog::Icon(_, y) => (
                    cpui::Place::At(
                        self.state.sidebar.min(self.size.width - 276.),
                        (y - 158.).clamp(6., (self.size.height - 322.).max(6.)),
                    ),
                    268,
                    316,
                ),
                Dialog::Search(_) => (cpui::Place::Center, 660, 470),
                _ => (cpui::Place::Center, 800, 464),
            };
            let settings = matches!(dialog, Dialog::Settings(_));
            let c = view::Palette::new(&self.settings);
            let (_, scrim) = ui
                .overlay(cpui::Place::At(0., 0.))
                .w(self.size.width)
                .h(self.size.height)
                .bg(cpui::Color {
                    a: if picker { 0.0 } else { 0.48 },
                    ..cpui::Color::hex(0)
                })
                .children_with_response(|_| {});
            ui.overlay(position)
                .w(width)
                .h(height)
                .bg(c.canvas)
                .border(1, c.line)
                .rounded(9)
                .overflow_hidden()
                .p(if settings {
                    0
                } else if picker {
                    12
                } else {
                    16
                })
                .gap(if settings {
                    0
                } else if picker {
                    6
                } else {
                    10
                })
                .children(|ui| match &mut dialog {
                    Dialog::Search(search) => {
                        ui.heading(title);
                        ui.column().w_fill().h(398).gap(10).children(|ui| {
                            if let Some((path, name)) = search.show(ui, self) {
                                let id = self
                                    .workspace
                                    .open_tab(self.workspace.focused, Location::Path(path));
                                self.load(id, name.map_or(Load::Read, Load::Reveal), &w);
                                self.dirty();
                                close = true;
                            }
                        });
                    }
                    Dialog::Settings(editor) => close = editor.draw(ui, self),
                    Dialog::Icon(path, _) => {
                        use view::sidebar::place_icon;
                        let automatic = places::automatic_icon(path);
                        let custom = self.places.custom_icon(path);
                        ui.row().w_fill().items_center().children(|ui| {
                            ui.text(title).font_semibold().w_fill();
                            close = ui
                                .button("")
                                .icon(Icon::Close)
                                .small()
                                .ghost()
                                .tooltip(t!("sidebar.close_picker"))
                                .clicked();
                        });
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.icon(place_icon(custom.unwrap_or(automatic))).size(16);
                            ui.text(path.display())
                                .text_size(12)
                                .muted()
                                .w_fill()
                                .truncate()
                                .tooltip(path.display());
                        });
                        ui.row().w_fill().h(1).bg(c.line).children(|_| {});
                        let reset = ui
                            .button(t!("sidebar.icon_auto"))
                            .w_fill()
                            .icon(place_icon(automatic));
                        if (if custom.is_some() {
                            reset.ghost()
                        } else {
                            reset
                        })
                        .clicked()
                        {
                            self.change_places(|v| v.set_icon(path, None));
                            close = true;
                        }
                        for row in SIDEBAR_ICONS.chunks(6) {
                            ui.row().w_fill().justify_between().children(|ui| {
                                for &name in row {
                                    let key = format!("sidebar_icon.{name}");
                                    let option = ui
                                        .button("")
                                        .w(36)
                                        .icon(place_icon(name))
                                        .tooltip(t!(&key));
                                    if (if custom == Some(name) {
                                        option
                                    } else {
                                        option.ghost()
                                    })
                                    .clicked()
                                    {
                                        self.change_places(|v| v.set_icon(path, Some(name)));
                                        close = true;
                                    }
                                }
                            });
                        }
                        ui.text(t!("sidebar.icon_scope"))
                            .w_fill()
                            .text_size(11)
                            .muted();
                    }
                    _ => unreachable!(),
                });
            if close || scrim.clicked() || ui.take_key(Key::Escape) {
                ui.clear_focus();
                ui.request_repaint();
            } else {
                self.dialog = Some(dialog);
            }
            return;
        }
        if ui.dialog_dismissed("deck") {
            ui.request_repaint();
            return;
        }
        if !ui.is_dialog_open("deck") {
            ui.open_dialog("deck");
        }
        ui.dialog("deck").title(title).children(|ui| {
            ui.column()
                .w_fill()
                .gap(12)
                .children(|ui| match &mut dialog {
                    Dialog::Trash(paths) => {
                        let message = if paths.len() == 1 {
                            t!("dialog.trash_item", path = paths[0].display())
                        } else {
                            t!("dialog.trash_items", count = paths.len())
                        };
                        ui.text(message).w_fill();
                        ui.row().w_fill().justify_end().gap(8).children(|ui| {
                            close = ui.button(t!("dialog.cancel")).ghost().clicked();
                            if ui
                                .button(t!("dialog.move_to_trash"))
                                .danger()
                                .disabled(paths.is_empty())
                                .clicked()
                            {
                                self.run(Operation::Batch(std::mem::take(paths), Batch::Trash), &w);
                                close = true;
                            }
                        });
                    }
                    Dialog::Prompt(kind, input, first) => {
                        let field = ui.text_input(input).w_fill().response();
                        if *first {
                            ui.focus(&field);
                            ui.select_text(&field, 0..input.len());
                            *first = false;
                        }
                        let label = if let Prompt::Compress(_, idx) = kind {
                            ui.row().gap(6).children(|ui| {
                                for (i, name) in
                                    ["ZIP", "7z", "TAR.GZ", "TAR"].into_iter().enumerate()
                                {
                                    let b = ui.button(name).small();
                                    if (if i == *idx { b } else { b.ghost() }).clicked() {
                                        *idx = i;
                                    }
                                }
                            });
                            t!("dialog.compress_ok")
                        } else {
                            t!("dialog.ok")
                        };
                        let valid = !input.trim().is_empty();
                        let (cancel, save) = buttons(ui, &label, valid);
                        close = cancel;
                        if valid && (save || field.submitted()) {
                            close = true;
                            match kind {
                                Prompt::Create(path, dir) => match files::child_path(path, input) {
                                    Ok(target) => self.run(Operation::Create(target, *dir), &w),
                                    Err(err) => {
                                        self.error = Some(err.to_string());
                                        close = false;
                                    }
                                },
                                Prompt::Group(path) => self.change_places(|places| {
                                    places.pin_in_group(input.trim().into(), path.clone())
                                }),
                                Prompt::Compress(paths, idx) => self.run(
                                    Operation::Compress(
                                        paths.clone(),
                                        input.clone(),
                                        Format::ALL[*idx],
                                    ),
                                    &w,
                                ),
                            }
                        }
                    }
                    Dialog::Properties(_) => unreachable!(),
                    Dialog::Info(fields) => {
                        for (label, value) in fields {
                            ui.row().gap(8).w_fill().children(|ui| {
                                ui.text(label).w(84).muted();
                                ui.text(value).selectable().w_fill();
                            });
                        }
                        close = ui.button(t!("dialog.ok")).clicked();
                    }
                    Dialog::Search(_) | Dialog::Settings(_) | Dialog::Icon(..) => unreachable!(),
                    #[cfg(not(windows))]
                    Dialog::Defaults(data, index) => {
                        let current = data
                            .apps
                            .default
                            .as_ref()
                            .map(|app| app.name.clone())
                            .unwrap_or_else(|| t!("file_default.none").into_owned());
                        ui.text(t!("file_default.current", app = current));
                        ui.text(t!("file_default.scope")).muted().w_fill();
                        ui.scroll().w_fill().h(176).children(|ui| {
                            for (i, app) in data.apps.others.iter().enumerate() {
                                let b = ui.button(&app.name).w_fill();
                                if (if *index == i { b } else { b.ghost() }).clicked() {
                                    *index = i;
                                }
                            }
                        });
                        let (cancel, save) =
                            buttons(ui, &t!("file_default.set"), !self.changing_defaults);
                        close = cancel || save;
                        if save && let Some(change) = data.change(&data.apps.others[*index].id) {
                            self.set_default(change, &w);
                        }
                    }
                    #[cfg(windows)]
                    Dialog::WindowsDefault(path) => {
                        let ext = path.extension().unwrap_or_default().to_string_lossy();
                        ui.text(t!("file_default.windows", ext = format!(".{ext}")))
                            .w_fill();
                        if ui.button(t!("file_default.settings")).clicked() {
                            self.jobs
                                .launch(&w, || open::that("ms-settings:defaultapps"));
                            close = true;
                        }
                    }
                });
        });

        if close {
            ui.close_dialog("deck");
            ui.clear_focus();
            ui.request_repaint();
        } else if ui.is_dialog_open("deck") {
            self.dialog = Some(dialog);
        }
    }
}
