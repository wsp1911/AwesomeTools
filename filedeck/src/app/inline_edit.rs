use super::{Deck, Location, PaneIndex, Tab, TabId};
use crate::files;
use gpui_kit::{
    AppContext, Context, Entity, Focusable, Pixels, ScrollStrategy, Subscription, Window,
    component::input::InputState, point, px,
};
use rust_i18n::t;
use std::path::{Path, PathBuf};

pub enum EditTarget {
    Address,
    Folder,
    Entry(PathBuf),
}

pub struct InlineEdit {
    pub tab_id: TabId,
    pub target: EditTarget,
    pub input: Entity<InputState>,
    location: Location,
    _blur: Subscription,
}

fn selection_end(name: &str, dir: bool) -> usize {
    if dir {
        return name.len();
    }
    Path::new(name)
        .file_stem()
        .map_or(name.len(), |stem| stem.len())
}

// A watch refresh may reorder the rows or remove the target while typing.
fn selected_index(tab: &Tab, path: &Path) -> Option<usize> {
    let i = tab.selected.lead()?;
    (tab.selected.len() == 1 && tab.entries.get(i)?.path == path).then_some(i)
}

impl InlineEdit {
    fn current(&self, tab: &Tab) -> bool {
        self.tab_id == tab.id
            && self.location == tab.location
            && match &self.target {
                EditTarget::Entry(path) => selected_index(tab, path).is_some(),
                _ => true,
            }
    }
}

impl Deck {
    pub fn edit_address(
        &mut self,
        pane_index: PaneIndex,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self.workspace[pane_index]
            .tab()
            .location
            .folder()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        self.start_edit(
            pane_index,
            EditTarget::Address,
            value.len(),
            value,
            window,
            cx,
        );
    }

    pub fn rename_entry(
        &mut self,
        pane_index: PaneIndex,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.workspace[pane_index].tab();
        let Some(i) = selected_index(tab, &path) else {
            return;
        };
        let entry = &tab.entries[i];
        self.tab_ui[&tab.id].scroll.scroll_to_item(
            self.tab_ui[&tab.id].file_layout(tab).row(i),
            ScrollStrategy::Nearest,
        );
        let end = selection_end(&entry.name, entry.dir);
        let name = entry.name.clone();
        self.tab_ui.get_mut(&tab.id).unwrap().preview.cancel_click();
        self.start_edit(pane_index, EditTarget::Entry(path), end, name, window, cx);
    }

    pub fn rename_folder(
        &mut self,
        pane_index: PaneIndex,
        id: TabId,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = &self.workspace[pane_index];
        let Some(index) = pane.tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        if pane.tabs[index].location.folder() != Some(&path) || path.parent().is_none() {
            return;
        }
        let name = files::label(&path);
        self.tab_scroll[pane_index.0].scroll_to_item(index);
        self.select_tab(pane_index, index, cx);
        self.start_edit(pane_index, EditTarget::Folder, name.len(), name, window, cx);
    }

    fn start_edit(
        &mut self,
        pane_index: PaneIndex,
        target: EditTarget,
        end: usize,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(value, window, cx);
            state.set_selected_range(0..end, cx);
            if matches!(target, EditTarget::Address) {
                // Select-all skips caret reveal. Layout clamps this to the end of the path.
                state.set_scroll_offset(point(Pixels::MIN, px(0.)), cx);
            }
            state
        });
        let focus = input.focus_handle(cx);
        let blur = cx.on_blur(&focus, window, |deck, _, cx| {
            deck.editor = None;
            cx.notify();
        });
        self.workspace.focused = pane_index;
        let tab = self.workspace[pane_index].tab();
        self.editor = Some(InlineEdit {
            tab_id: tab.id,
            location: tab.location.clone(),
            target,
            input,
            _blur: blur,
        });
        focus.focus(window, cx);
        cx.notify();
    }

    pub fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = self.editor.take() {
            if edit.input.focus_handle(cx).is_focused(window) {
                self.focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    pub fn check_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = &self.editor
            && !edit.current(self.workspace.focused_tab())
        {
            self.cancel_edit(window, cx);
        }
    }

    pub fn submit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check_edit(window, cx);
        let Some(edit) = &self.editor else { return };
        let value = edit.input.read(cx).value();
        if value.is_empty() {
            return;
        }
        let from = match &edit.target {
            EditTarget::Address => {
                let Some(path) = edit.location.resolve_address(&value) else {
                    self.notice = t!("error.absolute_path").into_owned();
                    cx.notify();
                    return;
                };
                self.cancel_edit(window, cx);
                self.navigate(self.workspace.focused, path, cx);
                return;
            }
            EditTarget::Folder => edit.location.folder(),
            EditTarget::Entry(path) => Some(path.as_path()),
        };
        let Some(from) = from else { return };
        let Some(parent) = from.parent() else { return };
        let to = match files::child_path(parent, &value) {
            Ok(path) => path,
            Err(e) => {
                self.notice = e.to_string();
                cx.notify();
                return;
            }
        };
        let from = from.to_owned();
        self.cancel_edit(window, cx);
        if from == to {
            return;
        }
        self.operation(None, move |changes| changes.rename(from, to), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Rows;

    #[test]
    fn rename_selects_the_stem_in_utf8_bytes_and_the_whole_folder_name() {
        for (name, dir, selected) in [
            ("报告.txt", false, "报告"),
            ("报告.最终版.pdf", false, "报告.最终版"),
            (".gitignore", false, ".gitignore"),
            ("README", false, "README"),
            ("folder.v1", true, "folder.v1"),
        ] {
            assert_eq!(&name[..selection_end(name, dir)], selected);
        }
    }

    #[test]
    fn refresh_tracks_the_selected_path_even_with_duplicate_file_names() {
        let root = tempfile::tempdir().unwrap();
        let from = root.path().join("a/note.txt");
        let other = root.path().join("b/note.txt");
        let mut tab = Tab::new(crate::app::TabId(1), root.path().to_owned());
        tab.entries = files::tagged(vec![from.clone(), other.clone()], Default::default());
        tab.selected = Rows::single(0);
        assert_eq!(selected_index(&tab, &from), Some(0));
        assert_eq!(selected_index(&tab, &other), None);
        tab.entries.swap(0, 1);
        assert_eq!(selected_index(&tab, &from), None);
        tab.selected = Rows::single(1);
        assert_eq!(selected_index(&tab, &from), Some(1));
        tab.entries.clear();
        assert_eq!(selected_index(&tab, &from), None);
    }
}
