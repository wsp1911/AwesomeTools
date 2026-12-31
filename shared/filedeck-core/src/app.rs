//! Workspace state and operations. Callers execute jobs and apply their results on the UI thread.
pub mod loading;
pub mod operations;
mod selection;
pub mod session;
pub mod watch;
mod workspace;

use crate::{
    config::PreviewPosition,
    files::{self, Entry, Sort},
    tags::Tag,
};
pub use loading::Load;
use loading::LoadState;
use rust_i18n::t;
use selection::Selection;
pub use selection::{Rows, Select};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
pub use workspace::Workspace;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewMode {
    #[default]
    List,
    Icons,
    Compact,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IconSize {
    Small,
    #[default]
    Medium,
    Large,
    ExtraLarge,
}

impl IconSize {
    pub const ALL: [Self; 4] = [Self::Small, Self::Medium, Self::Large, Self::ExtraLarge];

    pub fn edge(self) -> f32 {
        match self {
            Self::Small => 32.,
            Self::Medium => 64.,
            Self::Large => 96.,
            Self::ExtraLarge => 144.,
        }
    }

    pub fn step(self, delta: isize) -> Self {
        Self::ALL[(self as usize)
            .saturating_add_signed(delta)
            .min(Self::ALL.len() - 1)]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileView {
    pub mode: ViewMode,
    pub icon_size: IconSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    Single,
    Side,
    Stack,
    Quad,
}
impl Layout {
    pub fn indices(self) -> impl Iterator<Item = PaneIndex> {
        (0..self.count()).map(PaneIndex)
    }

    pub fn count(self) -> usize {
        match self {
            Self::Single => 1,
            Self::Quad => 4,
            _ => 2,
        }
    }
    pub fn name(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Single => t!("layout.single"),
            Self::Side => t!("layout.side"),
            Self::Stack => t!("layout.stack"),
            Self::Quad => t!("layout.quad"),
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

    pub fn resolve_address(&self, name: &str) -> Option<PathBuf> {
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabId(pub usize);

pub struct Tab {
    pub id: TabId,
    pub location: Location,
    #[cfg(windows)]
    pub selected_drive: Option<char>,
    pub sort: Sort,
    pub view: FileView,
    pub entries: Vec<Entry>,
    load_state: LoadState,
    pub error: Option<String>,
    pub selected: Rows,
    pub preview: Option<usize>,
    record_visit: bool,
    restore: Option<Selection>,
}

impl Tab {
    pub fn new(id: TabId, path: PathBuf) -> Self {
        Self::at(id, Location::Path(path))
    }

    pub fn at(id: TabId, location: Location) -> Self {
        Self {
            id,
            location,
            #[cfg(windows)]
            selected_drive: None,
            sort: Sort::default(),
            view: FileView::default(),
            entries: Vec::new(),
            load_state: LoadState::default(),
            error: None,
            selected: Rows::default(),
            preview: Default::default(),
            record_visit: true,
            restore: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PreviewState {
    pub expanded: bool,
    pub height: Option<f32>,
    pub width: Option<f32>,
}

pub struct Pane {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub column_splits: Option<[f32; 3]>,
    pub preview: PreviewState,
    pub preview_position: Option<PreviewPosition>,
}
impl Pane {
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    pub fn find_tab(&self, path: &Path) -> Option<usize> {
        if self.tab().location.folder() == Some(path) {
            Some(self.active)
        } else {
            self.tabs
                .iter()
                .position(|tab| tab.location.folder() == Some(path))
        }
    }
    pub fn tab_mut(&mut self) -> &mut Tab {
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
