#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(windows)]
mod computer;
mod dialogs;
mod jobs;
mod media;
mod operations;
mod settings;
#[cfg(test)]
mod tests;
mod view;
rust_i18n::i18n!("../filedeck/locales", fallback = "zh-CN");

use cpui::{App, Options, Ui, Waker, Window};
use dialogs::Dialog;
use filedeck_core::{
    app::{
        CloseTabs, FileView, IconSize, Layout, Load, Location, PaneIndex, Rows, Select, TabId,
        ViewMode, Workspace,
        loading::Start,
        operations::{Batch, ClipboardAction, FileClipboard},
        session::{Session, WindowSize},
    },
    config::{self, PreviewPosition, Settings, Toggle},
    files::{self, Column},
    open_with,
    places::{self, Drive, PlaceAction, Places, SidebarPlace},
    tags::{Tag, Tags},
};
use jobs::{Event, Jobs};
use operations::Operation;
use rust_i18n::t;
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const LEFT: PaneIndex = PaneIndex(0);
#[cfg(test)]
const RIGHT: PaneIndex = PaneIndex(1);
enum Action {
    Focus,
    CopiedPath,
    Go(PathBuf),
    Parent,
    Open(usize),
    Reveal(PathBuf, Option<OsString>),
    Refresh,
    Reload(TabId),
    Select(Select),
    Box(Rows),
    Sort(Column),
    Activate(usize),
    NewTab(PathBuf),
    Close(usize, CloseTabs),
    Duplicate(TabId),
    MoveTab(PaneIndex, TabId),
    Layout(Layout),
    View(FileView),
    Remember,
    Preview,
    Position,
    Columns(Option<[f32; 3]>),
    Put(Vec<PathBuf>, ClipboardAction),
    Paste(PathBuf),
    Run(Operation),
    Dialog(Dialog),
    Edit(PathBuf, bool),
    EditFolder(TabId, PathBuf),
    Launch(open_with::Target, Option<open_with::AppId>),
    Terminal(PathBuf),
    #[cfg(not(windows))]
    Defaults(PathBuf),
    Drives,
    Tag(Tag),
    Toggle(Vec<PathBuf>, Option<Tag>),
    Clear(Tag),
    Place(SidebarPlace, PlaceAction),
    Pin(Option<usize>, PathBuf),
    Swap(usize, usize),
    Settings,
    Search(Option<PathBuf>),
    #[cfg(windows)]
    Computer,
    #[cfg(windows)]
    SelectDrive(Option<char>),
}

#[derive(Default)]
enum WindowFocus {
    #[default]
    Initial,
    Active,
    Inactive,
}

impl WindowFocus {
    fn reactivated(&mut self, focused: bool) -> bool {
        // CPUI can lay out the window before it receives initial focus. The
        // restore scan already covers that transition, including watch setup.
        if focused {
            let refresh = matches!(self, Self::Inactive);
            *self = Self::Active;
            refresh
        } else {
            if matches!(self, Self::Active) {
                *self = Self::Inactive;
            }
            false
        }
    }
}

struct Deck {
    #[cfg(windows)]
    computer: computer::Computer,
    #[cfg(target_os = "macos")]
    requests: Option<filedeck_core::macos::open::Requests>,
    workspace: Workspace,
    jobs: Jobs,
    clipboard: FileClipboard,
    operations: operations::Operations,
    changing_defaults: bool,
    new_tab: PathBuf,
    settings: Settings,
    places: Places,
    tags: Tags,
    drives: Vec<Drive>,
    persist: bool,
    places_ok: bool,
    tags_ok: bool,
    state: view::State,
    dialog: Option<Dialog>,
    settings_tab: usize,
    settings_scroll: [f32; 7],
    settings_open: bool,
    #[cfg(not(windows))]
    undo: Option<(String, Option<open_with::defaults::Change>)>,
    started: bool,
    focus: WindowFocus,
    layout: Option<PathBuf>,
    size: WindowSize,
    save_at: Option<Instant>,
    saved: Option<Session>,
    error: Option<String>,
    notice: Option<String>,
}
impl Deck {
    fn new(session: Session, cwd: PathBuf, start: Option<PathBuf>, new_tab: PathBuf) -> Self {
        let size = session.window_size;
        let restored = session.restore(cwd, start.map(|p| (p, None)), &new_tab);
        Self {
            #[cfg(windows)]
            computer: Default::default(),
            #[cfg(target_os = "macos")]
            requests: None,
            workspace: restored.workspace,
            jobs: Jobs::default(),
            clipboard: FileClipboard::default(),
            operations: Default::default(),
            changing_defaults: false,
            new_tab,
            settings: Settings::default(),
            places: Places::default(),
            tags: Tags::default(),
            drives: vec![],
            persist: false,
            places_ok: true,
            tags_ok: true,
            state: view::State::new(restored.sidebar_width),
            dialog: None,
            settings_tab: 0,
            settings_scroll: [0.; 7],
            settings_open: false,
            #[cfg(not(windows))]
            undo: None,
            started: false,
            focus: WindowFocus::default(),
            layout: None,
            size,
            save_at: None,
            saved: None,
            error: None,
            notice: None,
        }
    }
    fn load(&mut self, id: TabId, mode: Load, w: &Waker) {
        let Some(tab) = self.workspace.tab_by_id(id) else {
            return;
        };
        let job = tab.begin_load(mode);
        self.jobs.sync(&self.workspace, w);
        #[cfg(windows)]
        if matches!(job, Start::Computer) {
            self.refresh_volumes(w);
        }
        if let Start::Scan(scan) = job {
            let paths = scan.tagged_paths(&self.tags);
            self.jobs.scan(scan, paths, w.clone());
        }
    }
    fn activate(&mut self, p: PaneIndex, w: &Waker) {
        let tab = self.workspace[p].tab();
        self.load(tab.id, tab.activation_load().unwrap_or(Load::Read), w)
    }
    fn poll(&mut self, ui: &mut Ui<'_>) {
        let w = ui.waker();
        let reactivated = self.focus.reactivated(ui.window_focused());
        if !self.started {
            self.started = true;
            #[cfg(target_os = "macos")]
            let initial = self.requests.as_ref().and_then(|requests| {
                let receiver = requests.receiver.clone();
                let first = receiver.try_recv().ok();
                let notify = self.jobs.notify(w.clone());
                smol::spawn(async move {
                    while let Ok((path, name)) = receiver.recv().await {
                        notify(Event::External(path, name));
                    }
                })
                .detach();
                first
            });
            #[cfg(not(target_os = "macos"))]
            let initial: Option<(PathBuf, Option<OsString>)> = None;
            let reveal = initial.and_then(|(path, name)| {
                // Reuse the first launch's placeholder, but keep every restored tab.
                let first = &self.workspace[LEFT];
                if let Some(i) = first.find_tab(&path) {
                    self.workspace.select_tab(LEFT, i);
                } else if first.tabs.len() == 1 && first.tab().activation_load().is_none() {
                    self.workspace.navigate(LEFT, Location::Path(path));
                } else {
                    self.workspace.open_tab(LEFT, Location::Path(path));
                }
                name
            });
            if self.persist {
                self.jobs.submit(&w, || Event::Drives(places::drives()));
            }
            for p in self.workspace.layout.indices() {
                let mode = if p == LEFT {
                    reveal.clone().map_or(Load::Restore, Load::Reveal)
                } else {
                    Load::Restore
                };
                self.load(self.workspace[p].tab().id, mode, &w);
            }
        } else if reactivated {
            for p in self.workspace.layout.indices() {
                self.load(self.workspace[p].tab().id, Load::Watch, &w);
            }
        }
        if let Some(bg) = &self.settings.appearance.background_image {
            if !self
                .state
                .media
                .wallpaper
                .as_ref()
                .is_some_and(|v| v.0 == bg.path)
            {
                let path = bg.path.clone();
                self.state.media.wallpaper = Some((path.clone(), None));
                self.jobs.submit(&w, move || {
                    let img = path
                        .metadata()
                        .and_then(|m| filedeck_core::image_preview::load(&path, m.len()));
                    Event::Wallpaper(path, img)
                });
            }
        } else {
            self.state.media.wallpaper = None;
        }
        while let Ok(event) = self.jobs.events.try_recv() {
            match event {
                Event::Changed(path) => {
                    for p in self.workspace.layout.indices() {
                        let tab = self.workspace[p].tab();
                        if tab.location.folder() == Some(&path) {
                            self.load(tab.id, Load::Watch, &w);
                        }
                    }
                }
                Event::Loaded(done) => {
                    if let Some((id, pane, effects)) = self.workspace.finish_load(done) {
                        self.jobs.sync(&self.workspace, &w);
                        if effects.invalidate_preview {
                            self.state.media.previews.remove(&id);
                        }
                        if let (Some(p), Some(row)) = (pane, effects.reveal) {
                            self.state.panes[p.0].reveal = Some(row);
                        }
                        if let Some(path) = effects.visit {
                            self.change_places(|places| places.visit(path));
                        }
                        if effects.refresh {
                            self.load(id, Load::Watch, &w);
                        }
                        self.dirty();
                    }
                }
                #[cfg(target_os = "macos")]
                Event::Integration(result) => {
                    self.changing_defaults = false;
                    match result {
                        Ok(()) => self.notice = Some(t!("settings.integration_done").into_owned()),
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
                #[cfg(target_os = "macos")]
                Event::External(path, name) => {
                    let p = self
                        .workspace
                        .find_visible_tab(&path)
                        .map_or(self.workspace.focused, |v| v.0);
                    self.apply(p, Action::Reveal(path, name), &w);
                    ui.focus_window();
                }
                Event::Drives(drives) => self.drives = drives,
                #[cfg(windows)]
                Event::Volume(letter, request, volume) => {
                    if let Some(v) = self.computer.drives.get_mut(&letter)
                        && v.pending == Some(request)
                    {
                        *v = volume;
                    }
                }
                Event::Preview(id, key, res) => {
                    if let Some((current, data)) = self.state.media.previews.get_mut(&id)
                        && *current == key
                    {
                        *data = Some(
                            res.map(|v| v.map_image(media::bitmap))
                                .map_err(|e| e.to_string()),
                        );
                    }
                }
                Event::Thumbnail(k, img) => self.state.media.insert(k, img),
                Event::Wallpaper(path, res) => {
                    if let Some((wanted, bitmap)) = &mut self.state.media.wallpaper
                        && path == *wanted
                    {
                        *bitmap = res.ok().map(media::bitmap);
                    }
                }
                Event::Apps(path, apps) => {
                    if self.state.apps.as_ref().is_some_and(|v| v.0 == path) {
                        self.state.apps = Some((path, Some(apps)));
                    }
                }
                Event::Finished(id, changes, result) => self.finished(id, changes, result, ui),
                Event::OpenFailed(e) => self.error = Some(e),
                #[cfg(not(windows))]
                Event::Defaults(result) => match result {
                    Ok(data) => self.dialog = Some(Dialog::Defaults(data, 0)),
                    Err(err) => self.error = Some(err.to_string()),
                },
                #[cfg(not(windows))]
                Event::DefaultChanged(change, result) => {
                    self.state.apps = None;
                    self.changing_defaults = false;
                    match result {
                        Ok(()) => self.undo = Some((change.message(), change.undo())),
                        Err(err) => self.error = Some(err.to_string()),
                    }
                }
            }
        }
    }
    fn apply(&mut self, p: PaneIndex, action: Action, w: &Waker) {
        if !matches!(action, Action::Reload(_)) {
            self.workspace.focused = p;
        }
        let pane = &self.workspace[p];
        let tab = pane.tab();
        match action {
            Action::Focus => {}
            Action::CopiedPath => self.clipboard.cancel_cut(),
            Action::Go(path) => {
                self.navigate(p, Location::Path(path), Load::Read, w);
            }
            Action::Parent => {
                if let Some(parent) = tab.location.parent() {
                    let name = tab
                        .location
                        .folder()
                        .and_then(Path::file_name)
                        .map(ToOwned::to_owned);
                    self.navigate(p, parent, name.map_or(Load::Read, Load::Reveal), w);
                }
            }
            Action::Open(i) => {
                if let Some(e) = tab.entries.get(i) {
                    let path = e.path.clone();
                    if e.dir {
                        self.navigate(p, Location::Path(path), Load::Read, w);
                    } else {
                        self.jobs.launch(w, move || open::that(path));
                    }
                }
            }
            Action::Reveal(path, name) => {
                let id = if let Some(i) = pane.find_tab(&path) {
                    self.workspace.select_tab(p, i);
                    self.workspace[p].tab().id
                } else {
                    self.workspace.open_tab(p, Location::Path(path))
                };
                self.load(id, name.map_or(Load::Read, Load::Reveal), w);
            }
            Action::Refresh => self.load(tab.id, Load::Restore, w),
            Action::Reload(id) => self.load(id, Load::Restore, w),
            Action::Sort(col) => {
                let id = self.workspace.sort(p, col);
                self.load(id, Load::Resort, w);
            }
            Action::Select(s) => {
                if self.workspace.select(p, s).is_some() {
                    let tab = self.workspace[p].tab_mut();
                    tab.preview = tab.selected.lead();
                    self.state.panes[p.0].reveal = tab.preview;
                }
            }
            Action::Box(rows) => {
                let tab = self.workspace[p].tab_mut();
                tab.selected = rows;
                tab.preview = tab.selected.lead();
            }
            Action::Activate(i) => {
                if self.workspace.select_tab(p, i) {
                    self.activate(p, w);
                }
            }
            Action::Close(i, scope) => {
                let old = tab.id;
                if self.workspace.close_tabs(p, i, scope) {
                    let exists = |id: &TabId| self.workspace[p].tabs.iter().any(|t| t.id == *id);
                    self.state.panes[p.0].scroll.retain(|id, _| exists(id));
                    self.state.media.previews.retain(|id, _| {
                        self.workspace
                            .panes
                            .iter()
                            .any(|p| p.tabs.iter().any(|t| t.id == *id))
                    });
                    if self.workspace[p].tab().id != old {
                        self.activate(p, w);
                    }
                }
            }
            Action::NewTab(path) => {
                let id = self.workspace.open_tab(p, Location::Path(path));
                self.load(id, Load::Read, w);
            }
            Action::Duplicate(id) => {
                if let Some(new) = self.workspace.duplicate_tab(p, id) {
                    self.load(new, Load::Read, w);
                }
            }
            Action::MoveTab(from, id) => {
                if from != p
                    && self
                        .workspace
                        .move_tab(from, p, id, Some(self.new_tab.clone()))
                {
                    if let Some(pos) = self.state.panes[from.0].scroll.remove(&id) {
                        self.state.panes[p.0].scroll.insert(id, pos);
                    }
                    self.activate(from, w);
                    self.activate(p, w);
                }
            }
            Action::Layout(layout) => {
                let previous = self.workspace.layout.count();
                self.workspace.set_layout(layout, &self.new_tab);
                self.jobs.sync(&self.workspace, w);
                for index in previous..layout.count() {
                    self.activate(PaneIndex(index), w);
                }
            }
            Action::View(view) => {
                let lead = tab.selected.lead();
                self.workspace.set_view(p, view);
                self.state.panes[p.0].reveal = lead;
            }
            Action::Remember => {
                if let Err(e) = self.workspace.toggle_folder_view(p) {
                    self.error = Some(e.to_string());
                }
            }
            Action::Preview => {
                self.workspace[p].preview.expanded = !pane.preview.expanded;
            }
            Action::Position => {
                self.workspace[p].preview_position = Some(
                    match pane
                        .preview_position
                        .unwrap_or(self.settings.preview_position)
                    {
                        PreviewPosition::Bottom => PreviewPosition::Right,
                        PreviewPosition::Right => PreviewPosition::Bottom,
                    },
                );
            }
            Action::Columns(splits) => self.workspace[p].column_splits = splits,
            Action::Tag(tag) => {
                let loc = Location::Tag(tag);
                if let Some(i) = pane.tabs.iter().position(|t| t.location == loc) {
                    self.workspace.select_tab(p, i);
                    self.activate(p, w);
                } else {
                    let id = self.workspace.open_tab(p, loc);
                    self.load(id, Load::Read, w);
                }
            }
            Action::Toggle(paths, tag) => {
                if paths.iter().any(|p| p.to_str().is_none()) {
                    self.error = Some(t!("tags.invalid_path").into_owned());
                } else {
                    self.change_tags(|tags| tags.toggle(&paths, tag), w);
                }
            }
            Action::Clear(tag) => self.change_tags(|tags| tags.clear(tag), w),
            Action::Place(item, action) => self.change_places(|places| places.edit(&item, action)),
            Action::Pin(group, path) => self.change_places(|places| places.pin(group, path)),
            Action::Swap(i, j) => self.change_places(|places| places.section_order.swap(i, j)),
            Action::Drives => self.jobs.submit(w, || Event::Drives(places::drives())),
            Action::EditFolder(id, path) => {
                if let Some(i) = pane.tabs.iter().position(|tab| tab.id == id) {
                    if self.workspace.select_tab(p, i) {
                        self.activate(p, w);
                    }
                    self.state.edit = Some(view::Edit::new(id, path, true));
                }
            }
            Action::Edit(path, dir) => self.state.edit = Some(view::Edit::new(tab.id, path, dir)),
            Action::Dialog(dialog) => self.dialog = Some(dialog),
            Action::Search(path) => {
                self.dialog = Some(Dialog::Search(dialogs::Search::new(path, &self.settings)))
            }
            Action::Settings => {
                self.settings_open = false;
                self.dialog = Some(Dialog::Settings(Box::new(settings::Editor::new(
                    &self.settings,
                    self.settings_tab,
                ))));
            }
            Action::Put(paths, action) => {
                if !paths.is_empty() {
                    match self.clipboard.write(&paths, action) {
                        Ok(()) if action == ClipboardAction::Cut => {
                            self.notice = Some(t!("notice.cut", count = paths.len()).into_owned())
                        }
                        Err(e) => self.error = Some(e.to_string()),
                        _ => {}
                    }
                }
            }
            Action::Paste(path) => match self.clipboard.paste_into(path) {
                Ok(Some((paths, batch))) => self.run(Operation::Batch(paths, batch), w),
                Err(_) => self.error = Some(t!("notice.clipboard_empty").into_owned()),
                _ => {}
            },
            Action::Run(op) => self.run(op, w),
            Action::Launch(target, app) => self.jobs.launch(w, move || target.launch(app)),
            Action::Terminal(path) => self
                .jobs
                .launch(w, move || filedeck_core::platform::open_in_terminal(&path)),
            #[cfg(not(windows))]
            Action::Defaults(path) => self.jobs.submit(w, move || {
                Event::Defaults(open_with::defaults::FileDefaults::load(&path))
            }),
            #[cfg(windows)]
            Action::Computer => self.navigate(p, Location::Computer, Load::Read, w),
            #[cfg(windows)]
            Action::SelectDrive(d) => self.workspace[p].tab_mut().selected_drive = d,
        }
        self.dirty();
    }
    fn navigate(&mut self, p: PaneIndex, loc: Location, load: Load, w: &Waker) {
        self.state.panes[p.0]
            .scroll
            .remove(&self.workspace[p].tab().id);
        self.state.panes[p.0].reveal = None;
        let id = self.workspace.navigate(p, loc);
        self.load(id, load, w);
    }
    fn options(&self) -> Options {
        Options::new("FileDeck")
            .icon(media::application_icon())
            .size(self.size.width.max(940.), self.size.height.max(590.))
            .min_size(940, 590)
            .integrated_title_bar(true)
            .theme(view::Palette::new(&self.settings).window_theme())
            .fonts(settings::fonts(&self.settings))
    }
    fn dirty(&mut self) {
        self.save_at = Some(Instant::now() + Duration::from_millis(400));
    }
    fn save(&mut self) {
        self.save_at = None;
        if let Some(path) = &self.layout {
            let session = Session::capture(&self.workspace, self.size, self.state.sidebar);
            if self.saved.as_ref() != Some(&session) {
                match config::write(path, &session) {
                    Ok(()) => self.saved = Some(session),
                    Err(err) => {
                        self.error = Some(t!("notice.layout_save", error = err).into_owned())
                    }
                }
            }
        }
    }
}
impl App for Deck {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.poll(ui);
        let (width, height) = ui.window_size();
        let size = WindowSize { width, height };
        if size != self.size && width > 0. && height > 0. {
            self.size = size;
            self.dirty();
        }
        let theme = view::Palette::new(&self.settings);
        ui.with_theme(theme.theme(), |ui| {
            if let Some((p, action)) = self.view(ui, theme) {
                self.apply(p, action, &ui.waker());
                ui.request_repaint();
            }
            self.dialogs(ui);
        });
        if let Some(deadline) = self.save_at {
            if Instant::now() >= deadline {
                self.save();
            } else {
                ui.request_repaint_after(deadline.saturating_duration_since(Instant::now()));
            }
        }
        if let Some(error) = self.error.take() {
            ui.toast(error).danger();
        }
        if let Some(text) = self.notice.take() {
            ui.toast(text);
        }
    }
    fn close_requested(&mut self, _: Window) -> bool {
        if self.changing_defaults || !self.operations.is_empty() {
            return false;
        }
        self.save();
        true
    }
}
fn main() -> Result<(), cpui::Error> {
    let settings = Settings::load();
    rust_i18n::set_locale(settings.as_ref().map_or("zh-CN", |s| s.language.locale()));
    let cwd = std::env::current_dir().unwrap_or_else(|_| dirs::home_dir().unwrap_or_default());
    let start = std::env::args_os().nth(1).map(|arg| cwd.join(arg));
    let layout = config::file("layout-cpui.json").and_then(|path| Ok((config::read(&path)?, path)));
    let (session, file, error) = match layout {
        Ok((s, f)) => (s, Some(f), None),
        Err(e) => (
            Session::default(),
            None,
            Some(t!("notice.layout_read", error = e).into_owned()),
        ),
    };
    let mut startup_error = error;
    let new_tab = settings
        .as_ref()
        .ok()
        .and_then(|s| {
            s.tab_path()
                .map_err(|err| {
                    startup_error = Some(t!("notice.tab_path", error = err).into_owned());
                })
                .ok()
        })
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| cwd.clone());
    let mut d = Deck::new(session, cwd, start, new_tab);
    d.persist = true;
    d.layout = file;
    d.error = startup_error;
    match settings {
        Ok(s) => d.settings = s,
        Err(e) => d.error = Some(t!("notice.settings_read", error = e).into_owned()),
    }
    match Places::load() {
        Ok(v) => d.places = v,
        Err(e) => {
            d.places_ok = false;
            d.error = Some(t!("notice.sidebar_read", error = e).into_owned());
        }
    }
    match Tags::load() {
        Ok(v) => d.tags = v,
        Err(e) => {
            d.tags_ok = false;
            d.error = Some(t!("tags.read_error", error = e).into_owned());
        }
    }
    let options = d.options();
    #[cfg(target_os = "macos")]
    {
        d.requests = Some(filedeck_core::macos::open::Requests::listen(true));
    }
    cpui::run(options, d)
}
