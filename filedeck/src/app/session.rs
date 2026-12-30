use super::{Deck, FileView, Layout, Location, Pane, PreviewState, Selection, Tab, TabId};
use crate::{config, files::Sort};
use gpui_kit::{Context, Pixels, ScrollHandle, Size, Window, component::WindowExt, px};
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    time::Duration,
};

pub const DEFAULT_WINDOW_SIZE: Size<Pixels> = Size {
    width: px(1400.),
    height: px(840.),
};
pub const DEFAULT_SIDEBAR_WIDTH: Pixels = px(196.);
pub const MIN_SIDEBAR_WIDTH: Pixels = px(152.);
pub const MIN_OPEN_PREVIEW: Pixels = px(48.);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Session {
    pub window_size: Size<Pixels>,
    pub(super) layout: Layout,
    pub(super) focused: usize,
    pub(super) sidebar_width: Pixels,
    pub(super) splits: BTreeMap<String, f32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) folder_views: BTreeMap<PathBuf, FileView>,
    panes: Vec<SavedPane>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            window_size: DEFAULT_WINDOW_SIZE,
            layout: Layout::Side,
            focused: 0,
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            splits: BTreeMap::new(),
            folder_views: BTreeMap::new(),
            panes: Vec::new(),
        }
    }
}

// Keep the original previewHeight representation for existing layouts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum PreviewHeight {
    Default,
    Custom(Pixels),
    #[default]
    Collapsed,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SavedPane {
    tabs: Vec<SavedTab>,
    active: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    column_splits: Option<[f32; 3]>,
    preview_height: PreviewHeight,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview_width: Option<Pixels>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview_position: Option<config::PreviewPosition>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct SavedTab {
    #[serde(flatten)]
    location: Location,
    #[serde(default)]
    sort: Sort,
    #[serde(default)]
    view: FileView,
    #[serde(flatten)]
    selection: SavedSelection,
}

// Folder tabs store names. Tag tabs need full paths to distinguish equal names.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct SavedSelection {
    #[serde(skip_serializing_if = "Option::is_none")]
    selected: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    additional: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    anchor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview: Option<String>,
}

impl From<Selection> for SavedSelection {
    fn from(selection: Selection) -> Self {
        // JSON cannot represent every native name. Omit only those keys,
        // avoiding lossy conversion that could select another entry.
        let utf8 = |name: OsString| name.into_string().ok();
        Self {
            selected: selection.selected.and_then(utf8),
            additional: selection.additional.into_iter().filter_map(utf8).collect(),
            anchor: selection.anchor.and_then(utf8),
            preview: selection.preview.and_then(utf8),
        }
    }
}

impl From<SavedSelection> for Selection {
    fn from(saved: SavedSelection) -> Self {
        Self {
            selected: saved.selected.map(Into::into),
            additional: saved.additional.into_iter().map(Into::into).collect(),
            anchor: saved.anchor.map(Into::into),
            preview: saved.preview.map(Into::into),
        }
    }
}

impl SavedPane {
    fn capture(pane: &Pane) -> Self {
        let mut saved = Self {
            column_splits: pane.column_splits,
            preview_height: match (pane.preview.expanded, pane.preview.height) {
                (false, _) => PreviewHeight::Collapsed,
                (true, Some(h)) => PreviewHeight::Custom(h),
                (true, None) => PreviewHeight::Default,
            },
            preview_width: pane.preview.width,
            preview_position: pane.preview_position,
            ..Self::default()
        };
        for (index, tab) in pane.tabs.iter().enumerate() {
            // One path that JSON cannot represent must not prevent saving the other panes.
            if tab.location.folder().is_some_and(|p| p.to_str().is_none()) {
                continue;
            }
            if index <= pane.active {
                saved.active = saved.tabs.len();
            }
            saved.tabs.push(SavedTab {
                location: tab.location.clone(),
                sort: tab.sort,
                view: tab.view,
                selection: Selection::capture(tab).into(),
            });
        }
        saved
    }
}

impl Session {
    pub fn load() -> io::Result<Self> {
        config::read(&config::file("layout.json")?)
    }

    fn capture(deck: &Deck) -> Self {
        Self {
            window_size: deck.session.window_size,
            layout: deck.workspace.layout,
            focused: deck.workspace.focused.0,
            sidebar_width: deck.sidebar.width,
            splits: deck.workspace.splits.clone(),
            folder_views: deck.workspace.folder_views.clone(),
            panes: deck
                .workspace
                .panes
                .iter()
                .map(SavedPane::capture)
                .collect(),
        }
    }

    pub(super) fn restore_panes(
        &mut self,
        cwd: PathBuf,
        start: Option<(PathBuf, Option<OsString>)>,
        new_tab: &Path,
    ) -> (Vec<Pane>, TabId, Option<OsString>) {
        self.panes.truncate(Layout::Quad.count());
        self.panes.resize_with(
            self.panes.len().max(self.layout.count()),
            SavedPane::default,
        );
        self.focused = self.focused.min(self.layout.count() - 1);
        self.sidebar_width = self.sidebar_width.max(MIN_SIDEBAR_WIDTH);
        self.splits.retain(|_, ratio| *ratio > 0. && *ratio < 1.);
        let mut last_tab_id = 0;
        let mut fresh = |location| {
            last_tab_id += 1;
            Tab::at(TabId(last_tab_id), location)
        };
        let mut panes = Vec::new();
        for (p, saved) in self.panes.drain(..).enumerate() {
            let mut tabs = Vec::new();
            let mut active = 0;
            for (i, tab) in saved.tabs.into_iter().enumerate() {
                match &tab.location {
                    Location::Path(path) if !path.is_absolute() => continue,
                    Location::Computer if !cfg!(windows) => continue,
                    _ => {}
                }
                if i <= saved.active {
                    active = tabs.len();
                }
                let mut restored = fresh(tab.location);
                restored.sort = tab.sort;
                restored.view = tab.view;
                restored.record_visit = false;
                restored.restore = Some(tab.selection.into());
                tabs.push(restored);
            }
            if tabs.is_empty() {
                let path = if p == 0 {
                    start.as_ref().map_or(&cwd, |(path, _)| path)
                } else {
                    new_tab
                };
                let mut tab = fresh(Location::Path(path.to_owned()));
                tab.view = self.folder_views.get(path).copied().unwrap_or_default();
                tabs.push(tab);
            }
            let preview = match saved.preview_height {
                PreviewHeight::Collapsed => PreviewState::default(),
                PreviewHeight::Custom(h) if h < MIN_OPEN_PREVIEW => PreviewState::default(),
                height => PreviewState {
                    expanded: true,
                    height: if let PreviewHeight::Custom(h) = height {
                        Some(h)
                    } else {
                        None
                    },
                    width: saved.preview_width.filter(|w| *w >= MIN_OPEN_PREVIEW),
                },
            };
            panes.push(Pane {
                tabs,
                active,
                tab_scroll: ScrollHandle::new(),
                column_splits: saved
                    .column_splits
                    .filter(|&[a, b, c]| 0. <= a && a <= b && b <= c && c <= 1.),
                preview,
                preview_position: saved.preview_position,
            });
        }
        let reveal = start.and_then(|(path, name)| {
            self.focused = 0;
            let first = &mut panes[0];
            first.active = first.find_tab(&path).unwrap_or_else(|| {
                let view = self
                    .folder_views
                    .get(&path)
                    .copied()
                    .unwrap_or(first.tab().view);
                let mut tab = fresh(Location::Path(path));
                tab.view = view;
                first.tabs.push(tab);
                first.tabs.len() - 1
            });
            name
        });
        for pane in &panes {
            pane.tab_scroll.scroll_to_item(pane.active);
        }
        (panes, TabId(last_tab_id), reveal)
    }
}

pub(super) struct SessionStore {
    window_size: Size<Pixels>,
    last_session: Option<Session>,
    save_task: Option<gpui_kit::Task<()>>,
}

impl SessionStore {
    pub(super) fn new(window_size: Size<Pixels>) -> Self {
        Self {
            window_size,
            last_session: None,
            save_task: None,
        }
    }

    fn save(&mut self, current: Session) -> io::Result<()> {
        if self.last_session.as_ref() != Some(&current) {
            config::write(&config::file("layout.json")?, &current)?;
            self.last_session = Some(current);
        }
        Ok(())
    }
}

impl Deck {
    pub(super) fn track_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.observe_window_bounds(window, |deck, window, cx| {
            let size = window.window_bounds().get_bounds().size;
            if size != deck.session.window_size && size.width > px(0.) && size.height > px(0.) {
                deck.session.window_size = size;
                cx.notify();
            }
        })
        .detach();
        // Coalesce drag events. Only a change to persisted fields writes a file.
        let handle = window.window_handle();
        cx.observe_self(move |deck, cx| {
            let delay = cx.background_executor().timer(Duration::from_millis(400));
            deck.session.save_task = Some(cx.spawn(async move |this, cx| {
                delay.await;
                let _ = this.update(cx, |deck, cx| {
                    if let Err(e) = deck.save_session() {
                        let _ = handle.update(cx, |_, window, cx| {
                            window.push_notification(
                                t!("notice.layout_save", error = e).into_owned(),
                                cx,
                            );
                        });
                    }
                });
            }));
        })
        .detach();
        cx.on_release(|deck, _| {
            if let Err(e) = deck.save_session() {
                eprintln!("{}", t!("notice.layout_save", error = e));
            }
        })
        .detach();
    }

    fn save_session(&mut self) -> io::Result<()> {
        let current = Session::capture(self);
        self.session.save(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{IconSize, Rows, ViewMode};
    use crate::files::{self, Column};
    use serde_json::json;

    #[test]
    #[cfg(windows)]
    fn this_pc_round_trips_alongside_folder_tabs_without_a_fake_path() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path();
        let mut session: Session = serde_json::from_value(json!({
            "layout": "single",
            "panes": [{"active":1,"tabs":[{"path":cwd},{"computer":null}]}]
        }))
        .unwrap();
        let (panes, _, _) = session.restore_panes(cwd.into(), None, cwd);
        assert_eq!(panes[0].tab().location, Location::Computer);
        assert_eq!(panes[0].find_tab(cwd), Some(0));
        let saved = SavedPane::capture(&panes[0]);
        let encoded = serde_json::to_value(&saved).unwrap();
        assert!(encoded["tabs"][1].get("path").is_none());
        let restored: SavedPane = serde_json::from_value(encoded).unwrap();
        assert_eq!(restored, saved);
    }

    #[test]
    fn tag_tabs_restore_selection_and_preview_by_path_even_with_equal_names() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path();
        let mut session: Session = serde_json::from_value(json!({
            "layout": "single", "panes": [{"tabs":[{"tag":"blue"}]}]
        }))
        .unwrap();
        let (mut panes, _, _) = session.restore_panes(cwd.into(), None, cwd);
        let tab = panes[0].tab_mut();
        assert_eq!(tab.location, Location::Tag(crate::tags::Tag::Blue));
        assert!(tab.location.folder().is_none());
        let paths = ["a", "b"].map(|name| {
            let folder = cwd.join(name);
            std::fs::create_dir(&folder).unwrap();
            let file = folder.join("same.txt");
            std::fs::write(&file, name).unwrap();
            file
        });
        tab.restore = None;
        tab.entries = files::tagged(paths.to_vec(), tab.sort);
        assert_eq!(tab.entries[0].path, paths[0]);
        tab.selected = Rows::single(1);
        tab.preview.select(0);
        let saved = SavedPane::capture(&panes[0]);
        let restored: SavedPane =
            serde_json::from_value(serde_json::to_value(&saved).unwrap()).unwrap();
        assert_eq!(saved, restored);
        let tab = panes[0].tab_mut();
        tab.entries.reverse();
        let selection = Selection::from(restored.tabs[0].selection.clone());
        assert_eq!(
            selection.resolve(&tab.entries, &tab.location),
            (Rows::single(0), Some(1))
        );
        assert_eq!(
            selection.resolve(&tab.entries[1..], &tab.location),
            (Rows::default(), Some(0))
        );
    }

    #[test]
    fn first_launch_uses_startup_and_new_tab_paths() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path();
        let home = cwd.join("home");
        let mut session: Session = config::read(&cwd.join("layout.json")).unwrap();
        let (panes, last_tab_id, reveal) = session.restore_panes(cwd.into(), None, &home);
        assert_eq!(session.layout, Layout::Side);
        assert_eq!(panes.len(), 2);
        assert_eq!(panes[0].tab().location.folder(), Some(cwd));
        assert_eq!(panes[1].tab().location.folder(), Some(home.as_path()));
        assert!(panes.iter().all(|p| p.tab().record_visit));
        assert_eq!(last_tab_id, TabId(2));
        assert_eq!(reveal, None);
    }

    #[test]
    fn remembered_folders_apply_to_new_tabs_without_overriding_existing_tabs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photos");
        let remembered = FileView {
            mode: ViewMode::Compact,
            icon_size: IconSize::Small,
        };
        let mut session = Session::default();
        session.folder_views.insert(path.clone(), remembered);
        session.panes.push(SavedPane {
            tabs: vec![SavedTab {
                location: Location::Path(dir.path().into()),
                view: FileView::default(),
                sort: Sort::default(),
                selection: SavedSelection::default(),
            }],
            ..Default::default()
        });
        session.folder_views.insert(dir.path().into(), remembered);
        let mut session: Session =
            serde_json::from_str(&serde_json::to_string(&session).unwrap()).unwrap();
        let (panes, _, _) =
            session.restore_panes(dir.path().into(), Some((path.clone(), None)), &path);
        assert_eq!(panes[0].tabs[0].view, FileView::default());
        assert_eq!(panes[0].tab().view, remembered);
        assert_eq!(panes[1].tab().view, remembered);
    }

    #[test]
    fn hidden_panes_duplicate_tabs_and_independent_splits_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path();
        let file = cwd.join("layout.json");
        let expected: Session = serde_json::from_value(json!({
            "layout":"stack", "focused":1, "sidebarWidth":271,
            "windowSize":{"width":1234,"height":765},
            "splits":{"side":0.4,"stack":0.3,"quad":0.6,"upper":0.47,"lower":0.55},
            "panes":[
                {"active":1,"columnSplits":[0.4,0.4,0.8],"previewHeight":{"custom":152.5},"tabs":[
                    {"path":cwd,"selected":"A","preview":"B"},
                    {"path":cwd,"sort":{"column":"size","reverse":true},"view":{"mode":"icons","iconSize":"extraLarge"}}
                ]},
                {"tabs":[{"path":cwd.join("offline")}],"previewHeight":"default","previewWidth":320,"previewPosition":"right"},
                {"tabs":[{"path":cwd.join("third")}],"previewPosition":"bottom"},
                {"tabs":[{"path":cwd.join("fourth"),"view":{"iconSize":"small"}}]}
            ]
        }))
        .unwrap();
        config::write(&file, &expected).unwrap();
        let mut session: Session = config::read(&file).unwrap();
        let (panes, last_tab_id, _) = session.restore_panes(cwd.into(), None, cwd);
        assert_eq!(last_tab_id, TabId(5));
        assert_eq!(panes[0].column_splits, Some([0.4, 0.4, 0.8]));
        assert_eq!(panes[1].column_splits, None);
        assert!(panes[0].preview.expanded);
        assert_eq!(panes[0].preview.height, Some(px(152.5)));
        assert_eq!(panes[0].preview.width, None);
        assert!(panes[1].preview.expanded);
        assert_eq!(panes[1].preview.width, Some(px(320.)));
        assert_eq!(panes[0].preview_position, None);
        assert_eq!(
            panes[1].preview_position,
            Some(config::PreviewPosition::Right)
        );
        assert_eq!(
            panes[2].preview_position,
            Some(config::PreviewPosition::Bottom)
        );
        assert!(!panes[2].preview.expanded);
        assert_eq!(panes[0].tab().sort.column, Column::Size);
        assert!(panes[0].tab().sort.reverse);
        assert_eq!(panes[0].tabs[0].view, FileView::default());
        assert_eq!(
            panes[0].tab().view,
            FileView {
                mode: ViewMode::Icons,
                icon_size: IconSize::ExtraLarge
            }
        );
        assert_eq!(
            panes[3].tab().view,
            FileView {
                mode: ViewMode::List,
                icon_size: IconSize::Small
            }
        );
        assert_ne!(panes[0].tabs[0].id, panes[0].tabs[1].id);
        assert!(
            panes
                .iter()
                .flat_map(|p| &p.tabs)
                .all(|tab| !tab.record_visit)
        );
        session.panes = panes.iter().map(SavedPane::capture).collect();
        assert_eq!(session, expected);
    }

    #[test]
    fn explicit_launch_reuses_or_appends_in_first_pane() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path();
        for (target, count) in [(cwd.join("a"), 2), (cwd.join("new"), 3)] {
            let mut session: Session = serde_json::from_value(json!({
                "focused":1,
                "panes":[{"active":1,"tabs":[{"path":cwd.join("a")},{"path":cwd.join("b"),"view":{"mode":"icons"}}]}]
            }))
            .unwrap();
            let start = Some((target.clone(), Some("main.rs".into())));
            let (panes, _, reveal) = session.restore_panes(cwd.into(), start, cwd);
            assert_eq!(session.focused, 0);
            assert_eq!(panes[0].tabs.len(), count);
            assert_eq!(panes[0].tab().location.folder(), Some(target.as_path()));
            assert_eq!(
                panes[0].tab().view.mode,
                if count == 2 {
                    ViewMode::List
                } else {
                    ViewMode::Icons
                }
            );
            assert_eq!(panes[0].tabs[1].location, Location::Path(cwd.join("b")));
            assert_eq!(reveal, Some("main.rs".into()));
        }
    }

    #[test]
    fn invalid_sizes_indices_and_empty_panes_are_safe() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path();
        let mut session: Session = serde_json::from_value(json!({
            "layout":"single", "focused":9, "sidebarWidth":-1, "splits":{"side":1.2,"quad":0},
            "panes":[
                {"active":99,"tabs":[{"path":"relative"},{"path":cwd},{"path":cwd.join("last")}],
                 "previewHeight":{"custom":-80},"columnSplits":[0.5,0.2,0.8]},
                {},{},{},{}
            ]
        }))
        .unwrap();
        let (panes, _, _) = session.restore_panes(cwd.into(), None, cwd);
        assert_eq!(panes.len(), 4);
        assert_eq!(panes[0].tab().location, Location::Path(cwd.join("last")));
        assert!(!panes[0].preview.expanded);
        assert_eq!(panes[0].column_splits, None);
        assert_eq!(panes[1].tab().location.folder(), Some(cwd));
        assert_eq!(session.focused, 0);
        assert_eq!(session.sidebar_width, MIN_SIDEBAR_WIDTH);
        assert!(session.splits.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn saving_omits_only_non_utf8_names_without_selecting_lossy_matches() {
        use std::os::unix::ffi::OsStringExt;
        let invalid = OsString::from_vec(vec![0xff]);
        let selection = Selection {
            selected: Some(invalid.clone()),
            additional: vec![invalid.clone(), "valid".into()],
            preview: Some(invalid),
            anchor: Some("valid".into()),
        };
        let saved = serde_json::to_value(SavedSelection::from(selection)).unwrap();
        assert_eq!(saved, json!({"additional":["valid"],"anchor":"valid"}));
    }

    #[test]
    fn multiple_rows_restore_by_name_with_the_range_anchor_and_lead() {
        let dir = tempfile::tempdir().unwrap();
        let mut tab = Tab::new(TabId(1), dir.path().into());
        for name in ["a", "b", "c", "d"] {
            std::fs::write(dir.path().join(name), name).unwrap();
        }
        tab.entries = files::list(dir.path(), tab.sort).unwrap();
        tab.selected = Rows::single(0);
        tab.selected.apply(
            crate::app::Select::Range {
                end: 2,
                additive: false,
            },
            4,
        );
        let encoded = serde_json::to_value(SavedSelection::from(Selection::capture(&tab))).unwrap();
        let saved = Selection::from(serde_json::from_value::<SavedSelection>(encoded).unwrap());
        tab.entries.reverse();
        let (rows, _) = saved.resolve(&tab.entries, &tab.location);
        assert_eq!(rows.indices, [1, 2, 3].into());
        assert_eq!(rows.lead, Some(1));
        assert_eq!(rows.anchor, Some(3));
        let (remaining, _) = saved.resolve(&tab.entries[2..3], &tab.location);
        assert_eq!(remaining, Rows::single(0));

        let legacy: SavedSelection = serde_json::from_value(json!({"selected":"d"})).unwrap();
        let legacy = Selection::from(legacy);
        assert_eq!(
            legacy.resolve(&tab.entries, &tab.location).0,
            Rows::single(0)
        );
    }

    #[test]
    fn selection_and_preview_follow_names_after_directory_changes() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path();
        let mut tab = Tab::new(TabId(1), cwd.into());
        for name in ["b", "c"] {
            std::fs::write(cwd.join(name), "sample").unwrap();
        }
        tab.entries = files::list(cwd, tab.sort).unwrap();
        tab.selected = Rows::single(0);
        tab.preview.select(1);
        let saved = Selection::capture(&tab);
        std::fs::write(cwd.join("a"), "sample").unwrap();
        let entries = files::list(cwd, tab.sort).unwrap();
        assert_eq!(
            saved.resolve(&entries, &tab.location),
            (Rows::single(1), Some(2))
        );
        assert_eq!(
            saved.resolve(&entries[..2], &tab.location),
            (Rows::single(1), None)
        );
    }
}
