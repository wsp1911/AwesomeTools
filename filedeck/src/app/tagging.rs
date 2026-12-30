use super::{Deck, Load, Location, Tab, Tag, Tags};
use gpui_kit::{Context, Window};
use rust_i18n::t;
use std::path::PathBuf;

impl Deck {
    pub fn open_tag(&mut self, tag: Tag, window: &mut Window, cx: &mut Context<Self>) {
        let pane_index = self.workspace.focused;
        let location = Location::Tag(tag);
        let pane = &self.workspace[pane_index];
        if let Some(index) = pane.tabs.iter().position(|tab| tab.location == location) {
            self.select_tab(pane_index, index, cx);
            self.workspace[pane_index].tab_scroll.scroll_to_item(index);
        } else {
            let (index, view) = (pane.tabs.len(), pane.tab().view);
            let id = self.workspace.allocate_tab_id();
            let mut tab = Tab::at(id, location);
            tab.view = view;
            self.insert_tab(pane_index, index, tab, cx);
            self.load(id, Load::Read, cx);
        }
        self.focus.focus(window, cx);
    }

    pub fn toggle_tag(&mut self, paths: &[PathBuf], tag: Option<Tag>, cx: &mut Context<Self>) {
        if paths.iter().any(|path| path.to_str().is_none()) {
            self.notice = t!("tags.invalid_path").into_owned();
        } else {
            let mut updated = self.sidebar.tags.clone();
            updated.toggle(paths, tag);
            self.replace_tags(updated, cx);
        }
        cx.notify();
    }

    pub fn clear_tag(&mut self, tag: Tag, cx: &mut Context<Self>) {
        let mut updated = self.sidebar.tags.clone();
        updated.clear(tag);
        self.replace_tags(updated, cx);
        cx.notify();
    }

    pub(super) fn replace_tags(&mut self, updated: Tags, cx: &mut Context<Self>) {
        let previous = match self.sidebar.replace_tags(updated) {
            Ok(Some(previous)) => previous,
            Ok(None) => return,
            Err(error) => {
                self.notice = error;
                return;
            }
        };
        for pane_index in self.workspace.layout.indices() {
            let tab = self.workspace[pane_index].tab();
            if let Location::Tag(tag) = tab.location
                && !self.sidebar.tags.same_paths(&previous, tag)
            {
                self.load(tab.id, Load::Watch, cx);
            }
        }
    }
}
