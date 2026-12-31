use super::{CloseTabs, FileView, Layout, Location, Pane, PaneIndex, PreviewState, Tab, TabId};
use crate::files::Column;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub struct Workspace {
    pub panes: Vec<Pane>,
    pub layout: Layout,
    pub focused: PaneIndex,
    pub splits: BTreeMap<String, f32>,
    pub folder_views: BTreeMap<PathBuf, FileView>,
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
        }
    }

    pub fn visible(&self) -> &[Pane] {
        &self.panes[..self.layout.count()]
    }

    fn allocate_tab_id(&mut self) -> TabId {
        self.last_tab_id.0 += 1;
        self.last_tab_id
    }

    fn fresh(&mut self, path: PathBuf, fallback: FileView) -> Tab {
        let view = self.folder_views.get(&path).copied().unwrap_or(fallback);
        let mut tab = Tab::new(self.allocate_tab_id(), path);
        tab.view = view;
        tab
    }

    pub fn tab_by_id(&mut self, id: TabId) -> Option<&mut Tab> {
        self.panes
            .iter_mut()
            .flat_map(|pane| &mut pane.tabs)
            .find(|t| t.id == id)
    }

    pub fn navigate(&mut self, pane: PaneIndex, location: Location) -> TabId {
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
        tab.entries = Vec::new();
        tab.id
    }

    pub fn close_tabs(&mut self, pane: PaneIndex, index: usize, scope: CloseTabs) -> bool {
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
        self.focused = pane;
        true
    }

    pub fn select_tab(&mut self, pane_index: PaneIndex, index: usize) -> bool {
        if index >= self[pane_index].tabs.len() {
            return false;
        }
        self.focused = pane_index;
        let pane = &mut self[pane_index];
        if pane.active != index {
            pane.active = index;
            true
        } else {
            false
        }
    }

    /// Hidden panes remain available when the previous layout is restored.
    pub fn set_layout(&mut self, layout: Layout, new_path: &Path) -> Vec<TabId> {
        let mut created = Vec::new();
        while self.panes.len() < layout.count() {
            let tab = self.fresh(new_path.to_owned(), FileView::default());
            created.push(tab.id);
            self.panes.push(Pane {
                tabs: vec![tab],
                active: 0,
                column_splits: None,
                preview: PreviewState::default(),
                preview_position: None,
            });
        }
        self.focused = self.focused.min(PaneIndex(layout.count() - 1));
        self.layout = layout;
        created
    }

    pub fn open_tab(&mut self, pane: PaneIndex, location: Location) -> TabId {
        let view = self[pane].tab().view;
        let tab = match location {
            Location::Path(path) => self.fresh(path, view),
            _ => {
                let mut tab = Tab::at(self.allocate_tab_id(), location);
                tab.view = view;
                tab
            }
        };
        self.insert_tab(pane, self[pane].tabs.len(), tab)
    }

    fn insert_tab(&mut self, pane: PaneIndex, index: usize, tab: Tab) -> TabId {
        let id = tab.id;
        self[pane].tabs.insert(index, tab);
        self.select_tab(pane, index);
        id
    }

    pub fn duplicate_tab(&mut self, pane: PaneIndex, id: TabId) -> Option<TabId> {
        let index = self[pane].tabs.iter().position(|tab| tab.id == id)?;
        let original = &self[pane].tabs[index];
        let (location, sort, view) = (original.location.clone(), original.sort, original.view);
        let mut tab = Tab::at(self.allocate_tab_id(), location);
        tab.sort = sort;
        tab.view = view;
        Some(self.insert_tab(pane, index + 1, tab))
    }

    /// Keep the moved tab's identity so pending scans can still find it.
    pub fn move_tab(
        &mut self,
        from: PaneIndex,
        to: PaneIndex,
        id: TabId,
        replacement: Option<PathBuf>,
    ) -> bool {
        if from == to || from.0 >= self.layout.count() || to.0 >= self.layout.count() {
            return false;
        }
        let Some(index) = self[from].tabs.iter().position(|tab| tab.id == id) else {
            return false;
        };
        if self[from].tabs.len() == 1 {
            let Some(path) = replacement else {
                return false;
            };
            let tab = self.fresh(path, self[from].tab().view);
            self[from].tabs.push(tab);
        }
        let tab = self[from].remove_tab(index);
        self.insert_tab(to, self[to].tabs.len(), tab);
        true
    }

    pub fn select(&mut self, pane: PaneIndex, action: super::Select) -> Option<TabId> {
        self.focused = pane;
        let tab = self[pane].tab_mut();
        if tab.is_loading() {
            return None;
        }
        tab.selected.apply(action, tab.entries.len());
        Some(tab.id)
    }

    pub fn set_view(&mut self, pane: PaneIndex, view: FileView) {
        self.focused = pane;
        let tab = self.panes[pane.0].tab_mut();
        tab.view = view;
        if let Some(path) = tab.location.folder()
            && let Some(saved) = self.folder_views.get_mut(path)
        {
            *saved = view;
        }
    }

    pub fn toggle_folder_view(&mut self, pane: PaneIndex) -> std::io::Result<()> {
        self.focused = pane;
        let tab = self.panes[pane.0].tab();
        if let Some(path) = tab.location.folder()
            && self.folder_views.remove(path).is_none()
        {
            if path.to_str().is_none() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    rust_i18n::t!("view.invalid_path"),
                ));
            }
            self.folder_views.insert(path.to_owned(), tab.view);
        }
        Ok(())
    }

    pub fn sort(&mut self, pane: PaneIndex, col: Column) -> TabId {
        self.focused = pane;
        let tab = self[pane].tab_mut();
        tab.sort.choose(col);
        tab.id
    }

    pub fn find_visible_tab(&self, path: &Path) -> Option<(PaneIndex, usize)> {
        std::iter::once(self.focused)
            .chain(self.layout.indices().filter(|&p| p != self.focused))
            .find_map(|p| self[p].find_tab(path).map(|i| (p, i)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::session::Session;

    fn workspace_at(root: &Path) -> Workspace {
        Session::default()
            .restore(root.to_owned(), None, root)
            .workspace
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
