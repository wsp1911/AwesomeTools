use super::{Deck, Load, Location, Tab, Tag, Tags};
use gpui_kit::{Context, Window};
use rust_i18n::t;
use std::path::PathBuf;

impl Deck {
    pub fn open_tag(&mut self, tag: Tag, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.focused;
        let location = Location::Tag(tag);
        let pane = &self.panes[p];
        if let Some(index) = pane.tabs.iter().position(|tab| tab.location == location) {
            self.select_tab(p, index, cx);
            self.panes[p].tab_scroll.scroll_to_item(index);
        } else {
            self.next_id += 1;
            let mut tab = Tab::at(self.next_id, location);
            tab.view = pane.tab().view;
            let id = tab.id;
            self.insert_tab(p, pane.tabs.len(), tab, cx);
            self.load(id, Load::Read, cx);
        }
        self.focus.focus(window, cx);
    }

    pub fn toggle_tag(&mut self, paths: &[PathBuf], tag: Option<Tag>, cx: &mut Context<Self>) {
        if paths.iter().any(|path| path.to_str().is_none()) {
            self.notice = t!("tags.invalid_path").into_owned();
        } else {
            let mut updated = self.tags.clone();
            updated.toggle(paths, tag);
            self.replace_tags(updated, cx);
        }
        cx.notify();
    }

    pub fn clear_tag(&mut self, tag: Tag, cx: &mut Context<Self>) {
        let mut updated = self.tags.clone();
        updated.clear(tag);
        self.replace_tags(updated, cx);
        cx.notify();
    }

    pub(super) fn replace_tags(&mut self, updated: Tags, cx: &mut Context<Self>) {
        if updated == self.tags {
            return;
        }
        if !self.can_save_tags {
            self.notice = t!("tags.read_only").into_owned();
            return;
        }
        if let Err(e) = updated.save() {
            self.notice = t!("tags.save_error", error = e).into_owned();
            return;
        }
        let previous = std::mem::replace(&mut self.tags, updated);
        for p in 0..self.layout.count() {
            let tab = self.panes[p].tab();
            if let Location::Tag(tag) = tab.location
                && !self.tags.same_paths(&previous, tag)
            {
                self.load(tab.id, Load::Watch, cx);
            }
        }
    }
}
