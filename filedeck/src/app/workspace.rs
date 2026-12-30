use super::{CloseTabs, Deck, FileView, Layout, Load, Location, Pane, PreviewState, Tab, watch};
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
    pub focused: usize,
    pub splits: BTreeMap<String, f32>,
    pub folder_views: BTreeMap<PathBuf, FileView>,
    pub preview_grab: Point<Pixels>,
    pub(super) watches: BTreeMap<PathBuf, watch::Watch>,
    pub(super) next_id: usize,
}

impl Workspace {
    pub(super) fn new(
        panes: Vec<Pane>,
        next_id: usize,
        layout: Layout,
        focused: usize,
        splits: BTreeMap<String, f32>,
        folder_views: BTreeMap<PathBuf, FileView>,
    ) -> Self {
        Self {
            panes,
            next_id,
            layout,
            focused,
            splits,
            folder_views,
            preview_grab: Point::default(),
            watches: BTreeMap::new(),
        }
    }

    pub fn visible(&self) -> &[Pane] {
        &self.panes[..self.layout.count()]
    }

    fn fresh(&mut self, path: PathBuf, fallback: FileView) -> Tab {
        self.next_id += 1;
        let view = self.folder_views.get(&path).copied().unwrap_or(fallback);
        let mut tab = Tab::new(self.next_id, path);
        tab.view = view;
        tab
    }

    pub(super) fn tab_by_id(&mut self, id: usize) -> Option<&mut Tab> {
        self.panes
            .iter_mut()
            .flat_map(|p| &mut p.tabs)
            .find(|t| t.id == id)
    }

    fn navigate(&mut self, pane: usize, location: Location) -> usize {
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
        tab.id
    }

    fn close_tabs(&mut self, pane: usize, index: usize, scope: CloseTabs) -> bool {
        let p = &mut self.panes[pane];
        if p.tabs.len() == 1 || index >= p.tabs.len() {
            return false;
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
        true
    }

    fn select_tab(&mut self, p: usize, index: usize) -> bool {
        self.focused = p;
        let pane = &mut self.panes[p];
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
        self.workspace.focused = self.workspace.focused.min(layout.count() - 1);
        let previous_count = self.workspace.layout.count();
        self.workspace.layout = layout;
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
                    self.workspace.panes[self.workspace.focused]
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
        let tab = self
            .workspace
            .fresh(path, self.workspace.panes[pane].tab().view);
        let id = tab.id;
        self.insert_tab(pane, self.workspace.panes[pane].tabs.len(), tab, cx);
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
        let visible = self.workspace.visible();
        let found = std::iter::once(current)
            .chain((0..visible.len()).filter(|p| *p != current))
            .find_map(|p| visible[p].find_tab(&path).map(|index| (p, index)));
        if let Some((p, index)) = found {
            // The explicit refresh below replaces any pending session load.
            self.workspace.panes[p].tabs[index].restore = None;
            self.select_tab(p, index, cx);
            self.workspace.panes[p].tab_scroll.scroll_to_item(index);
            // Refresh so a just-downloaded file is present even in an existing tab.
            self.load(
                self.workspace.panes[p].tab().id,
                reveal.map_or(Load::Read, Load::Reveal),
                cx,
            );
        } else {
            self.open_tab(current, path, reveal.as_deref(), cx);
        }
    }

    pub fn duplicate_tab(&mut self, pane: usize, id: usize, cx: &mut Context<Self>) {
        let Some(index) = self.workspace.panes[pane]
            .tabs
            .iter()
            .position(|tab| tab.id == id)
        else {
            return;
        };
        let original = &self.workspace.panes[pane].tabs[index];
        let (sort, view) = (original.sort, original.view);
        self.workspace.next_id += 1;
        let mut tab = Tab::at(self.workspace.next_id, original.location.clone());
        tab.sort = sort;
        tab.view = view;
        let id = tab.id;
        self.insert_tab(pane, index + 1, tab, cx);
        self.load(id, Load::Read, cx);
    }

    pub(super) fn insert_tab(
        &mut self,
        pane: usize,
        index: usize,
        tab: Tab,
        cx: &mut Context<Self>,
    ) {
        let p = &mut self.workspace.panes[pane];
        if index <= p.active {
            p.active += 1;
        }
        p.tabs.insert(index, tab);
        p.tab_scroll.scroll_to_item(index);
        self.select_tab(pane, index, cx);
    }

    pub fn move_tab(&mut self, from: usize, to: usize, id: usize, cx: &mut Context<Self>) {
        if from == to
            || from >= self.workspace.layout.count()
            || to >= self.workspace.layout.count()
        {
            return;
        }
        let Some(index) = self.workspace.panes[from]
            .tabs
            .iter()
            .position(|tab| tab.id == id)
        else {
            return;
        };
        if self.workspace.panes[from].tabs.len() == 1 {
            let path = self.new_tab_path();
            let replacement = self
                .workspace
                .fresh(path, self.workspace.panes[from].tab().view);
            let replacement_id = replacement.id;
            self.workspace.panes[from].tabs.push(replacement);
            self.load(replacement_id, Load::Read, cx);
        }
        let source = &mut self.workspace.panes[from];
        let tab = source.remove_tab(index);
        source.tab_scroll.scroll_to_item(source.active);
        self.activate_pane(from, cx);
        self.insert_tab(to, self.workspace.panes[to].tabs.len(), tab, cx);
    }

    pub fn select_tab(&mut self, p: usize, index: usize, cx: &mut Context<Self>) {
        if self.workspace.select_tab(p, index) {
            self.activate_pane(p, cx);
        }
        cx.notify();
    }

    pub fn close_tabs(
        &mut self,
        pane: usize,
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

    pub fn navigate(&mut self, pane: usize, path: PathBuf, cx: &mut Context<Self>) {
        self.go_to(pane, Location::Path(path), cx);
    }

    pub fn go_up(&mut self, pane: usize, cx: &mut Context<Self>) {
        if let Some(parent) = self.workspace.panes[pane].tab().location.parent() {
            self.go_to(pane, parent, cx);
        }
    }

    pub fn go_to(&mut self, pane: usize, location: Location, cx: &mut Context<Self>) {
        let id = self.workspace.navigate(pane, location);
        self.load(id, Load::Read, cx);
    }

    pub fn sort(&mut self, p: usize, col: Column, cx: &mut Context<Self>) {
        self.workspace.focused = p;
        let tab = self.workspace.panes[p].tab_mut();
        tab.sort.choose(col);
        let id = tab.id;
        self.load(id, Load::Resort, cx);
    }

    pub fn refresh_tab(&mut self, tab_id: usize, cx: &mut Context<Self>) {
        self.load(tab_id, Load::Restore, cx);
    }

    fn activate_pane(&mut self, p: usize, cx: &mut Context<Self>) {
        let tab = self.workspace.panes[p].tab();
        if p < self.workspace.layout.count()
            && let Some(mode) = tab.activation_load()
        {
            self.load(tab.id, mode, cx);
        } else {
            self.sync_watches(cx);
            self.sync_preview(p, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::session::Session;

    #[test]
    fn selecting_and_closing_tabs_preserves_a_valid_active_tab() {
        let root = tempfile::tempdir().unwrap();
        let mut saved = Session::default();
        let (panes, next_id, _) = saved.restore_panes(root.path().into(), None, root.path());
        let mut workspace = Workspace::new(
            panes,
            next_id,
            saved.layout,
            saved.focused,
            saved.splits,
            saved.folder_views,
        );
        let extra = workspace.fresh(root.path().join("other"), FileView::default());
        let id = extra.id;
        workspace.panes[1].tabs.push(extra);
        assert!(workspace.select_tab(1, 1));
        assert_eq!(workspace.focused, 1);
        assert!(!workspace.select_tab(1, 1));
        assert!(workspace.close_tabs(1, 0, CloseTabs::One));
        assert_eq!(workspace.panes[1].tab().id, id);
        assert!(!workspace.close_tabs(1, 0, CloseTabs::One));
    }
}
