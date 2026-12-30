#[cfg(windows)]
mod computer;
mod file_images;
mod file_view;
mod inline_edit;
mod loading;
mod operations;
mod preview;
mod selection;
pub mod session;
mod sidebar;
mod tagging;
mod watch;
mod workspace;
use sidebar::SidebarState;
use workspace::Workspace;

pub use file_images::ImageKey;
pub use file_view::{FileLayout, FileView, IconSize, ViewMode};
pub use inline_edit::{EditTarget, InlineEdit};
pub use operations::{ClipboardAction, can_move_to};
pub use selection::{Rows, Select};

use crate::{
    config::{PreviewPosition, Settings, Toggle},
    files::{self, Entry, Sort},
    places::Places,
    tags::{Tag, Tags},
    wallpaper::Wallpaper,
};
use gpui_kit::{
    component::{
        WindowExt,
        dialog::DialogEntrance,
        input::{Input, InputState},
    },
    *,
};
use loading::{Load, LoadState};
use rust_i18n::t;
use selection::Selection;
use serde::{Deserialize, Serialize};
use session::Session;
#[cfg(windows)]
use std::collections::BTreeMap;
use std::{
    cell::Cell,
    ffi::OsString,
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
    fn indices(self) -> impl Iterator<Item = PaneIndex> {
        (0..self.count()).map(PaneIndex)
    }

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

/// A pane is addressed by its fixed slot in the current layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PaneIndex(pub usize);

/// A tab keeps its identity across reorders, moves and asynchronous work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabId(pub usize);

pub struct Tab {
    pub id: TabId,
    pub location: Location,
    #[cfg(windows)]
    pub selected_drive: Option<char>,
    pub sort: Sort,
    pub view: FileView,
    pub list_width: Pixels,
    pub metrics: file_view::FileMetrics,
    pub entries: Vec<Entry>,
    load_state: LoadState,
    pub error: Option<String>,
    pub selected: Rows,
    pub marquee: Option<selection::Marquee>,
    wheel_delta: Pixels,
    pub preview: preview::TabPreview,
    pub scroll: UniformListScrollHandle,
    record_visit: bool,
    restore: Option<Selection>,
}

impl Tab {
    fn new(id: TabId, path: PathBuf) -> Self {
        Self::at(id, Location::Path(path))
    }

    fn at(id: TabId, location: Location) -> Self {
        Self {
            id,
            location,
            #[cfg(windows)]
            selected_drive: None,
            sort: Sort::default(),
            view: FileView::default(),
            list_width: px(0.),
            metrics: Default::default(),
            entries: Vec::new(),
            load_state: LoadState::default(),
            error: None,
            selected: Rows::default(),
            marquee: None,
            wheel_delta: px(0.),
            preview: Default::default(),
            scroll: UniformListScrollHandle::new(),
            record_visit: true,
            restore: None,
        }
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
    pub preview_position: Option<PreviewPosition>,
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

#[derive(Clone, Copy)]
pub enum Create {
    File,
    Folder,
    Group,
}

#[derive(Clone, Copy)]
pub enum CloseTabs {
    One,
    Others,
    Right,
}

pub struct AppearanceState {
    pub fonts: crate::fonts::Fonts,
    pub wallpaper: Option<Entity<Wallpaper>>,
    pub palette: crate::theme::Palette,
}

impl AppearanceState {
    fn new(settings: &Settings, window: &mut Window, cx: &mut App) -> Self {
        let palette = settings.appearance.palette();
        palette.apply(window, cx);
        Self {
            palette,
            fonts: settings.fonts.apply(cx),
            wallpaper: Wallpaper::for_settings(
                settings.appearance.background_image.as_ref(),
                None,
                cx,
            ),
        }
    }
}

pub struct Deck {
    pub workspace: Workspace,
    pub sidebar: SidebarState,
    pub appearance: AppearanceState,
    pub images: file_images::FileImages,
    window: AnyWindowHandle,
    session: session::SessionStore,
    operations: operations::FileOperations,
    #[cfg(windows)]
    pub volumes: BTreeMap<char, computer::Volume>,
    pub notice: String,
    pub settings: Settings,
    pub settings_navigation: std::rc::Rc<crate::view::SettingsNavigation>,
    #[cfg(not(windows))]
    pub changing_defaults: bool,
    pub focus: FocusHandle,
    pub editor: Option<InlineEdit>,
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
        let appearance = AppearanceState::new(&settings, window, cx);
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
        let (panes, last_tab_id, reveal) = session.restore_panes(cwd, start, &new_tab);
        let mut deck = Self {
            workspace: Workspace::new(
                panes,
                last_tab_id,
                session.layout,
                session.focused,
                session.splits,
                session.folder_views,
            ),
            sidebar: SidebarState::new(session.sidebar_width, saved, tags),
            appearance,
            images: Default::default(),
            operations: Default::default(),
            window: window.window_handle(),
            session: session::SessionStore::new(window.window_bounds().get_bounds().size),
            notice,
            settings,
            settings_navigation: Default::default(),
            #[cfg(not(windows))]
            changing_defaults: false,
            #[cfg(windows)]
            volumes: BTreeMap::new(),
            focus,
            editor: None,
        };
        deck.track_activation(window, cx);
        if can_save_layout {
            deck.track_session(window, cx);
        }
        let mut reveal = reveal;
        for p in deck.workspace.layout.indices() {
            let mode = reveal.take().map_or(Load::Restore, Load::Reveal);
            deck.load(deck.workspace[p].tab().id, mode, cx);
        }
        if deck.settings.enabled(Toggle::Drives) {
            deck.refresh_drives(cx);
        }
        deck
    }
    pub fn activate(&mut self, p: PaneIndex, path: PathBuf, dir: bool, cx: &mut Context<Self>) {
        self.workspace.focused = p;
        if dir {
            self.navigate(p, path, cx);
        } else {
            self.operation(None, move |_| open::that(path), cx);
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
    pub fn prompt_create(
        &mut self,
        kind: Create,
        parent: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = match kind {
            Create::File => t!("dialog.new_file"),
            Create::Folder => t!("dialog.new_folder"),
            Create::Group => t!("sidebar.new_group"),
        };
        let input = cx.new(|cx| InputState::new(window, cx));
        let entity = cx.entity();
        let first = Cell::new(true);
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            let (entity, input, parent) = (entity.clone(), input.clone(), parent.clone());
            dialog
                .entrance(DialogEntrance::None)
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
                    entity.update(cx, |deck, cx| deck.create(kind, parent.clone(), name, cx));
                    true
                })
        });
        cx.notify();
    }
    fn create(&mut self, kind: Create, parent: PathBuf, name: String, cx: &mut Context<Self>) {
        match kind {
            Create::Group => {
                self.update_places(cx, |places| places.pin_in_group(name, parent));
                return;
            }
            Create::File | Create::Folder => {
                let to = match files::child_path(&parent, &name) {
                    Ok(to) => to,
                    Err(e) => {
                        self.notice = e.to_string();
                        cx.notify();
                        return;
                    }
                };
                self.operation(
                    None,
                    move |changes| {
                        changes.refresh(parent);
                        if matches!(kind, Create::File) {
                            fs::File::create_new(to).map(drop)
                        } else {
                            fs::create_dir(to)
                        }
                    },
                    cx,
                );
            }
        }
        cx.notify();
    }
}
