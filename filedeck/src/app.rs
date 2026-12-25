#[cfg(windows)]
mod computer;
mod file_images;
mod file_view;
mod operations;
mod selection;
pub mod session;
mod tagging;
mod watch;

pub use file_images::ImageKey;
pub use file_view::{FileView, IconSize, ViewMode};
pub use operations::{ClipboardAction, can_move_to};
pub use selection::{Rows, Select};

use crate::{
    config::{Settings, Toggle},
    files::{self, Column, Entry, Preview, Sort},
    places::{self, Drive, Group, PlaceAction, Places, SidebarPlace},
    tags::{Tag, Tags},
    wallpaper::Wallpaper,
};
use gpui_kit::{
    component::{
        WindowExt,
        input::{Input, InputState},
        slider::SliderState,
    },
    *,
};
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use session::{Selection, Session};
use std::{
    cell::Cell,
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    Single,
    Side,
    Stack,
    Quad,
}
impl Layout {
    pub fn count(self) -> usize {
        match self {
            Self::Single => 1,
            Self::Quad => 4,
            _ => 2,
        }
    }
    pub fn name(self) -> SharedString {
        match self {
            Self::Single => t!("layout.single").into(),
            Self::Side => t!("layout.side").into(),
            Self::Stack => t!("layout.stack").into(),
            Self::Quad => t!("layout.quad").into(),
        }
    }
}

// The path variant keeps the original "path" field in saved tabs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Location {
    Path(PathBuf),
    Tag(Tag),
    Computer,
}

impl Location {
    pub fn folder(&self) -> Option<&Path> {
        match self {
            Self::Path(path) => Some(path),
            Self::Computer | Self::Tag(_) => None,
        }
    }

    pub fn parent(&self) -> Option<Self> {
        let path = self.folder()?;
        if let Some(parent) = path.parent() {
            return Some(Self::Path(parent.to_owned()));
        }
        (cfg!(windows) && path.is_absolute()).then_some(Self::Computer)
    }

    pub fn label(&self) -> String {
        match self {
            Self::Path(path) => files::label(path),
            Self::Tag(tag) => t!("tags.title", color = tag.label()).into_owned(),
            Self::Computer => t!("computer.title").into_owned(),
        }
    }

    fn resolve_address(&self, name: &str) -> Option<PathBuf> {
        #[cfg(windows)]
        if let [letter, b':'] = name.as_bytes()
            && letter.is_ascii_alphabetic()
        {
            // A bare Windows drive prefix otherwise refers to a per-drive working directory.
            return Some(PathBuf::from(format!(
                "{}:\\",
                letter.to_ascii_uppercase() as char
            )));
        }
        let path = Path::new(name);
        if path.is_absolute() {
            return Some(path.to_owned());
        }
        if let Ok(tail) = path.strip_prefix("~") {
            return dirs::home_dir().map(|home| home.join(tail));
        }
        self.folder().map(|parent| parent.join(path))
    }
}

pub struct Tab {
    pub id: usize,
    pub location: Location,
    #[cfg(windows)]
    pub selected_drive: Option<char>,
    pub sort: Sort,
    pub view: FileView,
    pub list_width: Pixels,
    pub entries: Vec<Entry>,
    pub loading: bool,
    pub error: Option<String>,
    pub selected: Rows,
    pub marquee: Option<selection::Marquee>,
    wheel_delta: Pixels,
    pub preview_index: Option<usize>,
    pending_click: Option<Task<()>>,
    pub preview: Option<Result<Preview, String>>,
    pub scroll: UniformListScrollHandle,
    pub address_scroll: ScrollHandle,
    revision: u64,
    refreshing: bool,
    refresh_pending: bool,
    preview_task: Option<Task<()>>,
    record_visit: bool,
    restore: Option<Selection>,
}

impl Tab {
    fn new(id: usize, path: PathBuf) -> Self {
        Self::at(id, Location::Path(path))
    }

    fn at(id: usize, location: Location) -> Self {
        Self {
            id,
            location,
            #[cfg(windows)]
            selected_drive: None,
            sort: Sort::default(),
            view: FileView::default(),
            list_width: px(0.),
            entries: Vec::new(),
            loading: true,
            error: None,
            selected: Rows::default(),
            marquee: None,
            wheel_delta: px(0.),
            preview_index: None,
            pending_click: None,
            preview: None,
            scroll: UniformListScrollHandle::new(),
            address_scroll: ScrollHandle::new(),
            revision: 0,
            refreshing: false,
            refresh_pending: false,
            preview_task: None,
            record_visit: true,
            restore: None,
        }
    }

    fn begin_load(&mut self, quiet: bool) -> Option<u64> {
        if quiet && (self.loading || self.refreshing) {
            // Finish the current scan (including any reveal or sort) and catch up once.
            self.refresh_pending = true;
            return None;
        }
        self.refresh_pending = false;
        self.refreshing = quiet;
        self.revision += 1;
        Some(self.revision)
    }

    fn clear_selection(&mut self) {
        self.marquee = None;
        self.selected = Rows::default();
        self.pending_click = None;
        self.preview_index = None;
        self.preview = None;
        self.preview_task = None;
    }

    fn update_preview(&mut self, entries: &[Entry], preview: Option<usize>) {
        // Avoid re-decoding a large image on every write to an unrelated file.
        let previous = self.preview_index.and_then(|i| self.entries.get(i));
        let current = preview.and_then(|i| entries.get(i));
        if !matches!((previous, current), (Some(a), Some(b))
            if a.path == b.path && a.dir == b.dir && a.modified.is_some()
                && a.modified == b.modified && a.size == b.size)
        {
            self.preview_task = None;
            self.preview = None;
        }
        self.preview_index = preview;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PreviewState {
    pub expanded: bool,
    pub height: Option<Pixels>,
    pub width: Option<Pixels>,
}

pub struct Pane {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub tab_scroll: ScrollHandle,
    pub column_splits: Option<[f32; 3]>,
    pub preview: PreviewState,
}
impl Pane {
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    fn find_tab(&self, path: &Path) -> Option<usize> {
        if self.tab().location.folder() == Some(path) {
            Some(self.active)
        } else {
            self.tabs
                .iter()
                .position(|tab| tab.location.folder() == Some(path))
        }
    }
    fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }
    fn remove_tab(&mut self, index: usize) -> Tab {
        debug_assert!(self.tabs.len() > 1);
        let tab = self.tabs.remove(index);
        if index < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len() - 1);
        tab
    }
}

#[derive(Clone)]
pub enum Edit {
    Path,
    File,
    Folder,
    Rename(PathBuf),
    Group,
}

#[derive(Clone, Copy)]
pub enum CloseTabs {
    One,
    Others,
    Right,
}

enum Load {
    Read,
    Restore,
    Resort,
    Watch,
    Reveal(OsString),
}

pub struct Deck {
    pub panes: Vec<Pane>,
    pub images: file_images::FileImages,
    pub folder_views: BTreeMap<PathBuf, FileView>,
    pub sidebar_width: Pixels,
    pub sidebar_scroll: ScrollHandle,
    pub layout: Layout,
    pub splits: BTreeMap<String, f32>,
    window_size: Size<Pixels>,
    watches: BTreeMap<PathBuf, watch::Watch>,
    last_session: Option<Session>,
    save_task: Option<Task<()>>,
    pub focused: usize,
    pub places: Places,
    pub tags: Tags,
    can_save_tags: bool,
    pub drives: Vec<Drive>,
    #[cfg(windows)]
    pub volumes: BTreeMap<char, computer::Volume>,
    pub notice: String,
    pub settings: Settings,
    pub preview_handle_opacity: Entity<SliderState>,
    #[cfg(not(windows))]
    pub changing_defaults: bool,
    pub wallpaper: Option<Entity<Wallpaper>>,
    pub palette: crate::theme::Palette,
    pub focus: FocusHandle,
    next_id: usize,
    clipboard: operations::FileClipboard,
    can_save: bool,
}

impl Deck {
    pub fn new(
        session: io::Result<Session>,
        cwd: PathBuf,
        start: Option<(PathBuf, Option<OsString>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = Places::load();
        let tags = Tags::load();
        let settings = Settings::load();
        settings
            .as_ref()
            .map(|s| s.language)
            .unwrap_or_default()
            .apply();
        let mut notice = [
            session
                .as_ref()
                .err()
                .map(|e| t!("notice.layout_read", error = e).into_owned()),
            tags.as_ref()
                .err()
                .map(|e| t!("tags.read_error", error = e).into_owned()),
            saved
                .as_ref()
                .err()
                .map(|e| t!("notice.sidebar_read", error = e).into_owned()),
            settings
                .as_ref()
                .err()
                .map(|e| t!("notice.settings_read", error = e).into_owned()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let settings = settings.unwrap_or_default();
        let palette = settings.appearance.palette();
        palette.apply(cx);
        let can_save_layout = session.as_ref().err().is_none_or(|e| {
            matches!(
                e.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
            )
        });
        let mut session = session.unwrap_or_default();
        let new_tab = settings.tab_path().unwrap_or_else(|e| {
            notice = t!("notice.tab_path", error = e).into_owned();
            dirs::home_dir().unwrap_or_else(|| cwd.clone())
        });
        let (panes, next_id, reveal) = session.restore_panes(cwd, start, &new_tab);
        let mut deck = Self {
            panes,
            images: Default::default(),
            folder_views: session.folder_views,
            sidebar_width: session.sidebar_width,
            sidebar_scroll: ScrollHandle::new(),
            layout: session.layout,
            focused: session.focused,
            splits: session.splits,
            window_size: window.window_bounds().get_bounds().size,
            watches: BTreeMap::new(),
            last_session: None,
            save_task: None,
            notice,
            wallpaper: Wallpaper::for_settings(
                settings.appearance.background_image.as_ref(),
                None,
                cx,
            ),
            preview_handle_opacity: cx.new(|_| {
                SliderState::new().default_value(settings.preview_handle_opacity.percent())
            }),
            settings,
            #[cfg(not(windows))]
            changing_defaults: false,
            palette,
            can_save_tags: tags.is_ok(),
            tags: tags.unwrap_or_default(),
            can_save: saved.is_ok(),
            places: saved.unwrap_or_default(),
            drives: vec![],
            #[cfg(windows)]
            volumes: BTreeMap::new(),
            focus,
            next_id,
            clipboard: Default::default(),
        };
        deck.track_activation(window, cx);
        if can_save_layout {
            deck.track_session(window, cx);
        }
        let mut reveal = reveal;
        for p in 0..deck.layout.count() {
            let mode = reveal.take().map_or(Load::Restore, Load::Reveal);
            deck.load(deck.panes[p].tab().id, mode, cx);
        }
        if deck.settings.enabled(Toggle::Drives) {
            deck.refresh_drives(cx);
        }
        deck
    }
    fn fresh(&mut self, path: PathBuf, fallback: FileView) -> Tab {
        self.next_id += 1;
        let view = self.folder_views.get(&path).copied().unwrap_or(fallback);
        let mut tab = Tab::new(self.next_id, path);
        tab.view = view;
        tab
    }
    fn add_pane(&mut self, path: PathBuf, mode: Load, cx: &mut Context<Self>) {
        let tab = self.fresh(path, FileView::default());
        let id = tab.id;
        self.panes.push(Pane {
            tabs: vec![tab],
            active: 0,
            tab_scroll: ScrollHandle::new(),
            column_splits: None,
            preview: PreviewState::default(),
        });
        self.load(id, mode, cx);
    }
    fn tab_by_id(&mut self, id: usize) -> Option<&mut Tab> {
        self.panes
            .iter_mut()
            .flat_map(|p| &mut p.tabs)
            .find(|t| t.id == id)
    }
    pub fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        while self.panes.len() < layout.count() {
            let path = self.new_tab_path();
            self.add_pane(path, Load::Read, cx);
        }
        self.focused = self.focused.min(layout.count() - 1);
        let previous_count = self.layout.count();
        self.layout = layout;
        for p in previous_count.min(layout.count())..previous_count.max(layout.count()) {
            self.activate_pane(p, cx);
        }
        cx.notify();
    }
    fn new_tab_path(&mut self) -> PathBuf {
        self.settings.tab_path().unwrap_or_else(|e| {
            self.notice = t!("notice.tab_path", error = e).into_owned();
            dirs::home_dir()
                .or_else(|| {
                    self.panes[self.focused]
                        .tab()
                        .location
                        .folder()
                        .map(Path::to_owned)
                })
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_default()
        })
    }
    pub fn new_tab(&mut self, pane: usize, cx: &mut Context<Self>) {
        let path = self.new_tab_path();
        self.open_tab(pane, path, None, cx);
    }
    pub fn open_tab(
        &mut self,
        pane: usize,
        path: PathBuf,
        reveal: Option<&OsStr>,
        cx: &mut Context<Self>,
    ) {
        let tab = self.fresh(path, self.panes[pane].tab().view);
        let id = tab.id;
        self.insert_tab(pane, self.panes[pane].tabs.len(), tab, cx);
        self.load(
            id,
            reveal.map_or(Load::Read, |name| Load::Reveal(name.to_owned())),
            cx,
        );
    }
    #[cfg(target_os = "macos")]
    pub fn open_external(
        &mut self,
        path: PathBuf,
        reveal: Option<OsString>,
        cx: &mut Context<Self>,
    ) {
        let current = self.focused;
        let visible = &self.panes[..self.layout.count()];
        let found = std::iter::once(current)
            .chain((0..visible.len()).filter(|p| *p != current))
            .find_map(|p| visible[p].find_tab(&path).map(|index| (p, index)));
        if let Some((p, index)) = found {
            // The explicit refresh below replaces any pending session load.
            self.panes[p].tabs[index].restore = None;
            self.select_tab(p, index, cx);
            self.panes[p].tab_scroll.scroll_to_item(index);
            // Refresh so a just-downloaded file is present even in an existing tab.
            self.load(
                self.panes[p].tab().id,
                reveal.map_or(Load::Read, Load::Reveal),
                cx,
            );
        } else {
            self.open_tab(current, path, reveal.as_deref(), cx);
        }
    }
    pub fn duplicate_tab(&mut self, pane: usize, id: usize, cx: &mut Context<Self>) {
        let Some(index) = self.panes[pane].tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let original = &self.panes[pane].tabs[index];
        let (sort, view) = (original.sort, original.view);
        self.next_id += 1;
        let mut tab = Tab::at(self.next_id, original.location.clone());
        tab.sort = sort;
        tab.view = view;
        let id = tab.id;
        self.insert_tab(pane, index + 1, tab, cx);
        self.load(id, Load::Read, cx);
    }
    fn insert_tab(&mut self, pane: usize, index: usize, tab: Tab, cx: &mut Context<Self>) {
        let p = &mut self.panes[pane];
        if index <= p.active {
            p.active += 1;
        }
        p.tabs.insert(index, tab);
        p.tab_scroll.scroll_to_item(index);
        self.select_tab(pane, index, cx);
    }
    pub fn move_tab(&mut self, from: usize, to: usize, id: usize, cx: &mut Context<Self>) {
        if from == to || from >= self.layout.count() || to >= self.layout.count() {
            return;
        }
        let Some(index) = self.panes[from].tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        if self.panes[from].tabs.len() == 1 {
            let path = self.new_tab_path();
            let replacement = self.fresh(path, self.panes[from].tab().view);
            let replacement_id = replacement.id;
            self.panes[from].tabs.push(replacement);
            self.load(replacement_id, Load::Read, cx);
        }
        let source = &mut self.panes[from];
        let tab = source.remove_tab(index);
        source.tab_scroll.scroll_to_item(source.active);
        self.activate_pane(from, cx);
        self.insert_tab(to, self.panes[to].tabs.len(), tab, cx);
    }
    pub fn select_tab(&mut self, p: usize, index: usize, cx: &mut Context<Self>) {
        let pane = &mut self.panes[p];
        if pane.active != index {
            let previous = pane.tab_mut();
            previous.marquee = None;
            previous.pending_click = None;
            previous.preview_task = None;
            pane.active = index;
            self.activate_pane(p, cx);
        }
        self.focused = p;
        cx.notify();
    }
    pub fn close_tabs(
        &mut self,
        pane: usize,
        index: usize,
        scope: CloseTabs,
        cx: &mut Context<Self>,
    ) {
        let p = &mut self.panes[pane];
        if p.tabs.len() == 1 || index >= p.tabs.len() {
            return;
        }
        match scope {
            CloseTabs::One => {
                p.remove_tab(index);
            }
            CloseTabs::Others => {
                let keep = p.tabs[index].id;
                p.tabs.retain(|tab| tab.id == keep);
            }
            CloseTabs::Right => p.tabs.truncate(index + 1),
        }
        p.active = p.active.min(p.tabs.len() - 1);
        p.tab_scroll.scroll_to_item(p.active);
        self.focused = pane;
        self.activate_pane(pane, cx);
        cx.notify();
    }
    fn persist(&mut self) {
        if self.can_save
            && let Err(e) = self.places.save()
        {
            self.notice = t!("notice.sidebar_save", error = e).into_owned();
        }
    }
    fn load(&mut self, id: usize, mode: Load, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_by_id(id) else {
            return;
        };
        let quiet = matches!(mode, Load::Watch) && tab.error.is_none();
        let Some(rev) = tab.begin_load(quiet) else {
            self.sync_watches(cx);
            return;
        };
        let mut location = tab.location.clone();
        if location == Location::Computer {
            tab.loading = false;
            tab.refreshing = false;
            tab.restore = None;
            tab.record_visit = false;
            tab.error = None;
            tab.clear_selection();
            self.sync_watches(cx);
            #[cfg(windows)]
            self.refresh_volumes(cx);
            cx.notify();
            return;
        };
        let sort = tab.sort;
        let restore = match mode {
            Load::Restore | Load::Resort | Load::Watch => Some(Selection::capture(tab)),
            _ => None,
        };
        let resort = matches!(mode, Load::Resort).then(|| std::mem::take(&mut tab.entries));
        if !quiet {
            tab.restore = restore.clone();
            tab.loading = true;
            tab.error = None;
            tab.clear_selection();
        }
        self.sync_watches(cx);
        let ready = location
            .folder()
            .and_then(|path| self.watches.get(path))
            .map(|watch| watch.ready.clone());
        let tagged = match location {
            Location::Tag(tag) if resort.is_none() => self.tags.paths(tag),
            _ => Vec::new(),
        };
        let work = cx.background_spawn(async move {
            if let Some(ready) = ready {
                // Subscribe before scanning so no change can slip between the two.
                let _ = ready.recv().await;
            }
            let entries = if let Some(mut entries) = resort {
                sort.apply(&mut entries);
                entries
            } else if let Location::Path(path) = &mut location {
                // Resolve ".." through the filesystem even when the address crosses a link.
                if path
                    .components()
                    .any(|c| c == std::path::Component::ParentDir)
                {
                    *path = dunce::canonicalize(&*path)?;
                }
                files::list(path, sort)?
            } else {
                files::tagged(tagged, sort)
            };
            let (selected, preview) = if let Load::Reveal(name) = mode {
                let row = entries
                    .iter()
                    .position(|e| e.path.file_name() == Some(&name));
                (row.map(Rows::single).unwrap_or_default(), None)
            } else if let Some(restore) = &restore {
                restore.resolve(&entries, &location)
            } else {
                (Rows::default(), None)
            };
            Ok::<_, io::Error>((location, entries, selected, preview, restore))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |deck, cx| {
                let resolved_view = result
                    .as_ref()
                    .ok()
                    .and_then(|(location, ..)| deck.folder_views.get(location.folder()?))
                    .copied();
                let Some(tab) = deck.tab_by_id(id).filter(|t| t.revision == rev) else {
                    return;
                };
                tab.loading = false;
                tab.refreshing = false;
                let pending = std::mem::take(&mut tab.refresh_pending);
                match result {
                    Ok((location, entries, mut selected, mut preview, restore)) => {
                        if quiet {
                            // A user may have changed the selection while the scan ran.
                            let current = Selection::capture(tab);
                            if Some(&current) != restore.as_ref() {
                                (selected, preview) = current.resolve(&entries, &location);
                            }
                        }
                        // A typed path containing ".." was resolved by the worker.
                        if tab.location != location
                            && let Some(view) = resolved_view
                        {
                            tab.view = view;
                        }
                        tab.error = None;
                        tab.restore = None;
                        tab.update_preview(&entries, preview);
                        tab.marquee = None;
                        tab.selected = selected;
                        if !quiet && let Some(index) = tab.selected.lead() {
                            tab.scroll
                                .scroll_to_item(index / tab.columns(), ScrollStrategy::Center);
                        }
                        tab.entries = entries;
                        tab.location = location;
                        if std::mem::take(&mut tab.record_visit)
                            && let Some(path) = tab.location.folder().map(Path::to_owned)
                        {
                            deck.places.visit(path);
                            deck.persist();
                        }
                        if preview.is_some()
                            && let Some(p) = deck.panes.iter().position(|pane| pane.tab().id == id)
                        {
                            deck.sync_preview(p, cx);
                        }
                    }
                    Err(e) => {
                        if quiet {
                            tab.restore = Some(Selection::capture(tab));
                            tab.clear_selection();
                        }
                        tab.entries = Vec::new();
                        tab.error = Some(e.to_string());
                    }
                }
                deck.sync_watches(cx);
                if pending
                    && deck.panes[..deck.layout.count()]
                        .iter()
                        .any(|p| p.tab().id == id)
                {
                    deck.load(id, Load::Watch, cx);
                }
                cx.notify();
            });
        })
        .detach();
        if !quiet {
            cx.notify();
        }
    }
    pub fn navigate(&mut self, pane: usize, path: PathBuf, cx: &mut Context<Self>) {
        self.go_to(pane, Location::Path(path), cx);
    }

    pub fn go_up(&mut self, pane: usize, cx: &mut Context<Self>) {
        if let Some(parent) = self.panes[pane].tab().location.parent() {
            self.go_to(pane, parent, cx);
        }
    }

    pub fn go_to(&mut self, pane: usize, location: Location, cx: &mut Context<Self>) {
        self.focused = pane;
        let tab = self.panes[pane].tab_mut();
        if tab.location != location
            && let Some(view) = location
                .folder()
                .and_then(|path| self.folder_views.get(path))
        {
            tab.view = *view;
        }
        #[cfg(windows)]
        {
            tab.selected_drive = None;
        }
        tab.record_visit = tab.location != location || tab.record_visit;
        tab.location = location;
        tab.scroll = UniformListScrollHandle::new();
        tab.entries = Vec::new();
        let id = tab.id;
        self.load(id, Load::Read, cx);
    }
    pub fn sort(&mut self, p: usize, col: Column, cx: &mut Context<Self>) {
        self.focused = p;
        let tab = self.panes[p].tab_mut();
        tab.sort.choose(col);
        let mode = if tab.loading || tab.refreshing || tab.error.is_some() {
            Load::Restore
        } else {
            Load::Resort
        };
        let id = tab.id;
        self.load(id, mode, cx);
    }
    pub fn refresh_drives(&mut self, cx: &mut Context<Self>) {
        let work = cx.background_spawn(async { places::drives() });
        cx.spawn(async move |this, cx| {
            let drives = work.await;
            let _ = this.update(cx, |deck, cx| {
                deck.drives = drives;
                cx.notify();
            });
        })
        .detach();
    }
    pub fn refresh(&mut self, p: usize, cx: &mut Context<Self>) {
        self.focused = p;
        self.load(self.panes[p].tab().id, Load::Restore, cx);
    }
    pub fn preview_after_click(&mut self, p: usize, i: usize, cx: &mut Context<Self>) {
        let tab = self.panes[p].tab_mut();
        if tab.preview_index == Some(i) {
            return;
        }
        let id = tab.id;
        let delay = cx
            .background_executor()
            .timer(crate::platform::double_click_interval());
        tab.pending_click = Some(cx.spawn(async move |this, cx| {
            delay.await;
            let _ = this.update(cx, |deck, cx| {
                if let Some(p) = deck.panes.iter().position(|pane| pane.tab().id == id) {
                    let tab = deck.panes[p].tab_mut();
                    // A watch refresh may have moved the clicked row during the delay.
                    let Some(i) = tab.selected.lead() else { return };
                    tab.preview_task = None;
                    tab.preview_index = Some(i);
                    tab.preview = None;
                    deck.sync_preview(p, cx);
                    cx.notify();
                }
            });
        }));
    }
    pub fn set_preview(&mut self, p: usize, preview: PreviewState, cx: &mut Context<Self>) {
        let previous = self.panes[p].preview;
        if previous == preview {
            return;
        }
        self.panes[p].preview = preview;
        if previous.expanded != preview.expanded {
            self.sync_preview(p, cx);
        }
        cx.notify();
    }

    fn activate_pane(&mut self, p: usize, cx: &mut Context<Self>) {
        let tab = self.panes[p].tab();
        if p < self.layout.count() && tab.restore.is_some() && tab.revision == 0 {
            self.load(tab.id, Load::Restore, cx);
        } else if p < self.layout.count() && tab.revision > 0 {
            self.load(tab.id, Load::Watch, cx);
        } else {
            self.sync_watches(cx);
            self.sync_preview(p, cx);
        }
    }

    fn sync_preview(&mut self, p: usize, cx: &mut Context<Self>) {
        let pane = &mut self.panes[p];
        let visible = p < self.layout.count() && pane.preview.expanded;
        let tab = pane.tab_mut();
        if !visible {
            tab.preview_task = None;
            return;
        }
        if tab.preview.is_some() || tab.preview_task.is_some() {
            return;
        }
        let Some(entry) = tab.preview_index.and_then(|i| tab.entries.get(i)) else {
            return;
        };
        let path = entry.path.clone();
        let id = tab.id;
        // Keeping the task on the tab cancels its pending update when the target changes.
        tab.preview_task = Some(cx.spawn(async move |this, cx| {
            let preview = cx
                .background_spawn(async move { files::preview(&path).map_err(|e| e.to_string()) })
                .await;
            let _ = this.update(cx, |deck, cx| {
                if let Some(tab) = deck.tab_by_id(id) {
                    tab.preview = Some(preview);
                    cx.notify();
                }
            });
        }));
    }
    pub fn activate(&mut self, p: usize, path: PathBuf, dir: bool, cx: &mut Context<Self>) {
        self.focused = p;
        if dir {
            self.navigate(p, path, cx);
        } else {
            self.operation(Some("notice.opened"), move |_| open::that(path), cx);
        }
    }
    pub fn open_with(
        &mut self,
        target: crate::open_with::Target,
        app: Option<crate::open_with::AppId>,
        cx: &mut Context<Self>,
    ) {
        self.operation(None, move |_| target.launch(app), cx);
    }
    #[cfg(windows)]
    pub fn open_default_app_settings(&mut self, cx: &mut Context<Self>) {
        self.operation(None, |_| open::that("ms-settings:defaultapps"), cx);
    }

    pub fn open_in_terminal(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.operation(None, move |_| crate::platform::open_in_terminal(&path), cx);
    }
    pub fn copy_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.clipboard.cancel_cut();
        cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
        self.notice = t!("notice.path_copied").into();
        cx.notify();
    }
    pub fn edit_place(
        &mut self,
        place: &SidebarPlace,
        action: PlaceAction,
        cx: &mut Context<Self>,
    ) {
        if self.can_save {
            let mut updated = self.places.clone();
            updated.edit(place, action);
            match updated.save() {
                Ok(()) => self.places = updated,
                Err(e) => self.notice = t!("notice.sidebar_save", error = e).into_owned(),
            }
        } else {
            self.notice = t!("notice.cannot_save_sidebar").into();
        }
        cx.notify();
    }

    pub fn pin(&mut self, group: Option<usize>, cx: &mut Context<Self>) {
        let Some(path) = self.panes[self.focused]
            .tab()
            .location
            .folder()
            .map(Path::to_owned)
        else {
            return;
        };
        let paths = match group {
            None => &mut self.places.favorites,
            Some(i) => &mut self.places.groups[i].paths,
        };
        if !paths.contains(&path) {
            paths.push(path);
            self.persist();
        }
        cx.notify();
    }
    pub fn prompt(&mut self, p: usize, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        self.focused = p;
        let location = match &edit {
            Edit::Rename(path) => {
                let Some(parent) = path.parent() else { return };
                Location::Path(parent.to_owned())
            }
            _ => self.panes[p].tab().location.clone(),
        };
        if location.folder().is_some() || matches!(edit, Edit::Path) {
            self.prompt_in(p, edit, location, window, cx);
        }
    }
    pub fn prompt_in(
        &mut self,
        p: usize,
        edit: Edit,
        location: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, initial) = match &edit {
            Edit::Path => (
                t!("dialog.go_to"),
                location
                    .folder()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
            Edit::File => (t!("dialog.new_file"), String::new()),
            Edit::Folder => (t!("dialog.new_folder"), String::new()),
            Edit::Rename(path) => (t!("dialog.rename"), files::label(path)),
            Edit::Group => (t!("sidebar.new_group"), String::new()),
        };
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(initial, window, cx);
            state.select_all(window, cx);
            state
        });
        let entity = cx.entity();
        let first = Cell::new(true);
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            let (entity, input, edit, location) = (
                entity.clone(),
                input.clone(),
                edit.clone(),
                location.clone(),
            );
            dialog
                .confirm()
                .title(SharedString::from(title.clone()))
                .child(Input::new(&input))
                .cancel_text(t!("dialog.cancel"))
                .ok_text(t!("dialog.ok"))
                .on_ok(move |_, _, cx| {
                    let name = input.read(cx).value().to_string();
                    if name.is_empty() {
                        return false;
                    }
                    entity.update(cx, |deck, cx| {
                        deck.apply_edit(p, edit.clone(), location.clone(), name, cx)
                    });
                    true
                })
        });
        cx.notify();
    }
    fn apply_edit(
        &mut self,
        p: usize,
        edit: Edit,
        location: Location,
        name: String,
        cx: &mut Context<Self>,
    ) {
        if matches!(edit, Edit::Path) {
            if let Some(dest) = location.resolve_address(&name) {
                self.navigate(p, dest, cx);
            } else {
                self.notice = t!("error.absolute_path").into_owned();
                cx.notify();
            }
            return;
        }
        let Location::Path(parent) = location else {
            return;
        };
        match edit {
            Edit::Group => {
                if let Some(i) = self.places.groups.iter().position(|g| g.name == name) {
                    self.pin(Some(i), cx);
                } else {
                    self.places.groups.push(Group {
                        name,
                        paths: vec![parent],
                    });
                    self.persist();
                }
            }
            _ => {
                let to = match files::child_path(&parent, &name) {
                    Ok(to) => to,
                    Err(e) => {
                        self.notice = e.to_string();
                        cx.notify();
                        return;
                    }
                };
                self.operation(
                    Some("notice.done"),
                    move |changes| {
                        changes.refresh(parent);
                        match edit {
                            Edit::File => fs::File::create_new(to).map(drop),
                            Edit::Folder => fs::create_dir(to),
                            Edit::Rename(from) if from != to => {
                                renamore::rename_exclusive(&from, &to)?;
                                changes.moved(from, to);
                                Ok(())
                            }
                            _ => Ok(()),
                        }
                    },
                    cx,
                );
            }
        }
        cx.notify();
    }
}
