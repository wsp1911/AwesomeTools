use super::{
    CloseTabs, Deck, FileView, Layout, Load, Location, Pane, PaneIndex, PreviewState, Tab, TabId,
    watch,
};
use crate::files::Column;
use gpui_kit::{Context, Pixels, Point, ScrollHandle, UniformListScrollHandle};
use rust_i18n::t;
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    path::{Path, PathBuf},
};

pub struct Workspace {
    pub panes: Vec<Pane>,
    pub layout: Layout,
    pub focused: PaneIndex,
    pub splits: BTreeMap<String, f32>,
    pub folder_views: BTreeMap<PathBuf, FileView>,
    pub preview_grab: Point<Pixels>,
    pub(super) watches: BTreeMap<PathBuf, watch::Watch>,
    last_tab_id: TabId,
}

impl std::ops::Index<PaneIndex> for Workspace {
    type Output = Pane;
    fn index(&self, index: PaneIndex) -> &Pane {
        &self.panes[index.0]
    }
}

impl std::ops::IndexMut<PaneIndex> for Workspace {
    fn index_mut(&mut self, index: PaneIndex) -> &mut Pane {
        &mut self.panes[index.0]
    }
}

impl Workspace {
    pub fn focused_tab(&self) -> &Tab {
        self[self.focused].tab()
    }

    pub(super) fn new(
        panes: Vec<Pane>,
        last_tab_id: TabId,
        layout: Layout,
        focused: usize,
        splits: BTreeMap<String, f32>,
        folder_views: BTreeMap<PathBuf, FileView>,
    ) -> Self {
        Self {
            panes,
            last_tab_id,
            layout,
            focused: PaneIndex(focused),
            splits,
            folder_views,
            preview_grab: Point::default(),
            watches: BTreeMap::new(),
        }
    }

    pub fn visible(&self) -> &[Pane] {
        &self.panes[..self.layout.count()]
    }

    pub(super) fn allocate_tab_id(&mut self) -> TabId {
        self.last_tab_id.0 += 1;
        self.last_tab_id
    }

    fn fresh(&mut self, path: PathBuf, fallback: FileView) -> Tab {
        let view = self.folder_views.get(&path).copied().unwrap_or(fallback);
        let mut tab = Tab::new(self.allocate_tab_id(), path);
        tab.view = view;
        tab
    }

    pub(super) fn tab_by_id(&mut self, id: TabId) -> Option<&mut Tab> {
        self.panes
            .iter_mut()
            .flat_map(|pane| &mut pane.tabs)
            .find(|t| t.id == id)
    }

    fn navigate(&mut self, pane: PaneIndex, location: Location) -> TabId {
        self.focused = pane;
        let tab = self.panes[pane.0].tab_mut();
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
        tab.id
    }

    fn close_tabs(&mut self, pane: PaneIndex, index: usize, scope: CloseTabs) -> bool {
        let target = &mut self.panes[pane.0];
        if target.tabs.len() == 1 || index >= target.tabs.len() {
            return false;
        }
        match scope {
            CloseTabs::One => {
                target.remove_tab(index);
            }
            CloseTabs::Others => {
                let keep = target.tabs[index].id;
                target.tabs.retain(|tab| tab.id == keep);
            }
            CloseTabs::Right => target.tabs.truncate(index + 1),
        }
        target.active = target.active.min(target.tabs.len() - 1);
        target.tab_scroll.scroll_to_item(target.active);
        self.focused = pane;
        true
    }

    fn select_tab(&mut self, pane_index: PaneIndex, index: usize) -> bool {
        self.focused = pane_index;
        let pane = &mut self[pane_index];
        if pane.active != index {
            let previous = pane.tab_mut();
            previous.marquee = None;
            previous.preview.cancel_click();
            previous.preview.cancel_load();
            pane.active = index;
            true
        } else {
            false
        }
    }
}

impl Deck {
    fn add_pane(&mut self, path: PathBuf, mode: Load, cx: &mut Context<Self>) {
        let tab = self.workspace.fresh(path, FileView::default());
        let id = tab.id;
        self.workspace.panes.push(Pane {
            tabs: vec![tab],
            active: 0,
            tab_scroll: ScrollHandle::new(),
            column_splits: None,
            preview: PreviewState::default(),
            preview_position: None,
        });
        self.load(id, mode, cx);
    }

    pub fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        while self.workspace.panes.len() < layout.count() {
            let path = self.new_tab_path();
            self.add_pane(path, Load::Read, cx);
        }
        self.workspace.focused = self.workspace.focused.min(PaneIndex(layout.count() - 1));
        let previous_count = self.workspace.layout.count();
        self.workspace.layout = layout;
        for pane_index in previous_count.min(layout.count())..previous_count.max(layout.count()) {
            self.activate_pane(PaneIndex(pane_index), cx);
        }
        cx.notify();
    }

    fn new_tab_path(&mut self) -> PathBuf {
        self.settings.tab_path().unwrap_or_else(|e| {
            self.notice = t!("notice.tab_path", error = e).into_owned();
            dirs::home_dir()
                .or_else(|| {
                    self.workspace
                        .focused_tab()
                        .location
                        .folder()
                        .map(Path::to_owned)
                })
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_default()
        })
    }

    pub fn new_tab(&mut self, pane: PaneIndex, cx: &mut Context<Self>) {
        let path = self.new_tab_path();
        self.open_tab(pane, path, None, cx);
    }

    pub fn open_tab(
        &mut self,
        pane: PaneIndex,
        path: PathBuf,
        reveal: Option<&OsStr>,
        cx: &mut Context<Self>,
    ) {
        let tab = self.workspace.fresh(path, self.workspace[pane].tab().view);
        let id = tab.id;
        self.insert_tab(pane, self.workspace[pane].tabs.len(), tab, cx);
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
        reveal: Option<std::ffi::OsString>,
        cx: &mut Context<Self>,
    ) {
        let current = self.workspace.focused;

        let found = std::iter::once(current)
            .chain(
                self.workspace
                    .layout
                    .indices()
                    .filter(|pane_index| *pane_index != current),
            )
            .find_map(|pane_index| {
                self.workspace[pane_index]
                    .find_tab(&path)
                    .map(|index| (pane_index, index))
            });
        if let Some((pane_index, index)) = found {
            // The explicit refresh below replaces any pending session load.
            self.workspace[pane_index].tabs[index].restore = None;
            self.select_tab(pane_index, index, cx);
            self.workspace[pane_index].tab_scroll.scroll_to_item(index);
            // Refresh so a just-downloaded file is present even in an existing tab.
            self.load(
                self.workspace[pane_index].tab().id,
                reveal.map_or(Load::Read, Load::Reveal),
                cx,
            );
        } else {
            self.open_tab(current, path, reveal.as_deref(), cx);
        }
    }

    pub fn duplicate_tab(&mut self, pane: PaneIndex, id: TabId, cx: &mut Context<Self>) {
        let Some(index) = self.workspace[pane]
            .tabs
            .iter()
            .position(|tab| tab.id == id)
        else {
            return;
        };
        let original = &self.workspace[pane].tabs[index];
        let (sort, view) = (original.sort, original.view);
        let location = original.location.clone();
        let mut tab = Tab::at(self.workspace.allocate_tab_id(), location);
        tab.sort = sort;
        tab.view = view;
        let id = tab.id;
        self.insert_tab(pane, index + 1, tab, cx);
        self.load(id, Load::Read, cx);
    }

    pub(super) fn insert_tab(
        &mut self,
        pane: PaneIndex,
        index: usize,
        tab: Tab,
        cx: &mut Context<Self>,
    ) {
        let target = &mut self.workspace[pane];
        if index <= target.active {
            target.active += 1;
        }
        target.tabs.insert(index, tab);
        target.tab_scroll.scroll_to_item(index);
        self.select_tab(pane, index, cx);
    }

    pub fn move_tab(&mut self, from: PaneIndex, to: PaneIndex, id: TabId, cx: &mut Context<Self>) {
        if from == to
            || from.0 >= self.workspace.layout.count()
            || to.0 >= self.workspace.layout.count()
        {
            return;
        }
        let Some(index) = self.workspace[from]
            .tabs
            .iter()
            .position(|tab| tab.id == id)
        else {
            return;
        };
        if self.workspace[from].tabs.len() == 1 {
            let path = self.new_tab_path();
            let replacement = self.workspace.fresh(path, self.workspace[from].tab().view);
            let replacement_id = replacement.id;
            self.workspace[from].tabs.push(replacement);
            self.load(replacement_id, Load::Read, cx);
        }
        let source = &mut self.workspace[from];
        let tab = source.remove_tab(index);
        source.tab_scroll.scroll_to_item(source.active);
        self.activate_pane(from, cx);
        self.insert_tab(to, self.workspace[to].tabs.len(), tab, cx);
    }

    pub fn select_tab(&mut self, pane_index: PaneIndex, index: usize, cx: &mut Context<Self>) {
        if self.workspace.select_tab(pane_index, index) {
            self.activate_pane(pane_index, cx);
        }
        cx.notify();
    }

    pub fn close_tabs(
        &mut self,
        pane: PaneIndex,
        index: usize,
        scope: CloseTabs,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace.close_tabs(pane, index, scope) {
            return;
        }
        self.activate_pane(pane, cx);
        cx.notify();
    }

    pub fn navigate(&mut self, pane: PaneIndex, path: PathBuf, cx: &mut Context<Self>) {
        self.go_to(pane, Location::Path(path), cx);
    }

    pub fn go_up(&mut self, pane: PaneIndex, cx: &mut Context<Self>) {
        if let Some(parent) = self.workspace[pane].tab().location.parent() {
            self.go_to(pane, parent, cx);
        }
    }

    pub fn go_to(&mut self, pane: PaneIndex, location: Location, cx: &mut Context<Self>) {
        let id = self.workspace.navigate(pane, location);
        self.load(id, Load::Read, cx);
    }

    pub fn sort(&mut self, pane_index: PaneIndex, col: Column, cx: &mut Context<Self>) {
        self.workspace.focused = pane_index;
        let tab = self.workspace[pane_index].tab_mut();
        tab.sort.choose(col);
        let id = tab.id;
        self.load(id, Load::Resort, cx);
    }

    pub fn refresh_tab(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        self.load(tab_id, Load::Restore, cx);
    }

    fn activate_pane(&mut self, pane_index: PaneIndex, cx: &mut Context<Self>) {
        let tab = self.workspace[pane_index].tab();
        if pane_index.0 < self.workspace.layout.count()
            && let Some(mode) = tab.activation_load()
        {
            self.load(tab.id, mode, cx);
        } else {
            self.sync_watches(cx);
            self.sync_preview(pane_index, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::session::Session;

    fn workspace_at(root: &Path) -> Workspace {
        let mut saved = Session::default();
        let (panes, last_tab_id, _) = saved.restore_panes(root.into(), None, root);
        Workspace::new(
            panes,
            last_tab_id,
            saved.layout,
            saved.focused,
            saved.splits,
            saved.folder_views,
        )
    }

    #[test]
    fn closed_tab_ids_cannot_address_replacements() {
        let root = tempfile::tempdir().unwrap();
        let mut workspace = workspace_at(root.path());
        let pane = PaneIndex(0);
        let closed = workspace[pane].tab().id;
        let other = workspace.fresh(root.path().join("other"), FileView::default());
        workspace[pane].tabs.push(other);
        workspace.close_tabs(pane, 0, CloseTabs::One);
        let replacement = workspace.fresh(root.path().into(), FileView::default());
        let id = replacement.id;
        workspace[pane].tabs.push(replacement);
        assert!(workspace.tab_by_id(closed).is_none());
        assert_eq!(
            workspace.tab_by_id(id).unwrap().location.folder(),
            Some(root.path())
        );
    }

    #[test]
    fn selecting_and_closing_tabs_preserves_a_valid_active_tab() {
        let root = tempfile::tempdir().unwrap();
        let mut workspace = workspace_at(root.path());
        let extra = workspace.fresh(root.path().join("other"), FileView::default());
        let id = extra.id;
        workspace.panes[1].tabs.push(extra);
        assert!(workspace.select_tab(PaneIndex(1), 1));
        assert_eq!(workspace.focused, PaneIndex(1));
        assert!(!workspace.select_tab(PaneIndex(1), 1));
        assert!(workspace.close_tabs(PaneIndex(1), 0, CloseTabs::One));
        assert_eq!(workspace.focused_tab().id, id);
        assert!(!workspace.close_tabs(PaneIndex(1), 0, CloseTabs::One));
    }
}
