use super::{CloseTabs, Deck, Layout, Load, Location, PaneIndex, TabId};
use crate::files::Column;
use gpui_kit::{Context, UniformListScrollHandle};
use rust_i18n::t;
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

impl Deck {
    pub fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        let previous_count = self.workspace.layout.count();
        let path = if self.workspace.panes.len() < layout.count() {
            self.new_tab_path()
        } else {
            PathBuf::new()
        };
        let created = self.workspace.set_layout(layout, &path);
        for &id in &created {
            self.tab_ui.entry(id).or_default();
            self.load(id, Load::Read, cx);
        }
        for i in previous_count.min(layout.count())..previous_count.max(layout.count()) {
            let pane = PaneIndex(i);
            if !created.contains(&self.workspace[pane].tab().id) {
                self.activate_pane(pane, cx);
            }
        }
        cx.notify();
    }

    fn deactivate(&mut self, id: TabId) {
        let ui = self.tab_ui.get_mut(&id).unwrap();
        ui.marquee = None;
        ui.preview.cancel_click();
        ui.preview.cancel_load();
    }

    pub(super) fn show_new_tab(
        &mut self,
        pane: PaneIndex,
        previous: TabId,
        mode: Load,
        cx: &mut Context<Self>,
    ) {
        self.deactivate(previous);
        let id = self.workspace[pane].tab().id;
        self.tab_ui.entry(id).or_default();
        self.tab_scroll[pane.0].scroll_to_item(self.workspace[pane].active);
        self.load(id, mode, cx);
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
        let previous = self.workspace[pane].tab().id;
        self.workspace.open_tab(pane, Location::Path(path));
        self.show_new_tab(
            pane,
            previous,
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

        if let Some((pane_index, index)) = self.workspace.find_visible_tab(&path) {
            let previous = self.workspace[pane_index].tab().id;
            if self.workspace.select_tab(pane_index, index) {
                self.deactivate(previous);
            }
            self.tab_scroll[pane_index.0].scroll_to_item(index);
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
        let previous = self.workspace[pane].tab().id;
        if self.workspace.duplicate_tab(pane, id).is_some() {
            self.show_new_tab(pane, previous, Load::Read, cx);
        }
    }

    pub fn move_tab(&mut self, from: PaneIndex, to: PaneIndex, id: TabId, cx: &mut Context<Self>) {
        if to.0 >= self.workspace.layout.count()
            || from.0 >= self.workspace.layout.count()
            || from == to
        {
            return;
        }
        let previous = self.workspace[to].tab().id;
        let replace = self.workspace[from].tabs.len() == 1;
        let path = replace.then(|| self.new_tab_path());
        if !self.workspace.move_tab(from, to, id, path) {
            return;
        }
        self.deactivate(previous);
        for p in [from, to] {
            self.tab_scroll[p.0].scroll_to_item(self.workspace[p].active);
        }
        if replace {
            let fresh = self.workspace[from].tab().id;
            self.tab_ui.entry(fresh).or_default();
            self.load(fresh, Load::Read, cx);
        } else {
            self.activate_pane(from, cx);
        }
        self.activate_pane(to, cx);
        cx.notify();
    }
    pub fn select_tab(&mut self, pane_index: PaneIndex, index: usize, cx: &mut Context<Self>) {
        let previous = self.workspace[pane_index].tab().id;
        if self.workspace.select_tab(pane_index, index) {
            self.deactivate(previous);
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
        let keep = self
            .workspace
            .panes
            .iter()
            .flat_map(|p| p.tabs.iter().map(|t| t.id))
            .collect::<std::collections::HashSet<_>>();
        self.tab_ui.retain(|id, _| keep.contains(id));
        self.tab_scroll[pane.0].scroll_to_item(self.workspace[pane].active);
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
        self.tab_ui.get_mut(&id).unwrap().scroll = UniformListScrollHandle::new();
        self.load(id, Load::Read, cx);
    }

    pub fn sort(&mut self, pane_index: PaneIndex, col: Column, cx: &mut Context<Self>) {
        let id = self.workspace.sort(pane_index, col);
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
