use super::{Deck, PaneIndex, PreviewPosition, PreviewState};
use crate::files::{self, Entry, Preview};
use gpui_kit::{AppContext, Context, Task};

#[derive(Default)]
enum PreviewContent {
    #[default]
    Empty,
    Loading {
        _task: Task<()>,
    },
    Finished(Result<Preview, String>),
}

#[derive(Default)]
pub struct TabPreview {
    index: Option<usize>,
    pending_click: Option<Task<()>>,
    content: PreviewContent,
}

impl TabPreview {
    pub fn index(&self) -> Option<usize> {
        self.index
    }

    pub fn result(&self) -> Option<&Result<Preview, String>> {
        match &self.content {
            PreviewContent::Finished(result) => Some(result),
            _ => None,
        }
    }

    pub(super) fn cancel_click(&mut self) {
        self.pending_click = None;
    }

    pub(super) fn cancel_load(&mut self) {
        if matches!(self.content, PreviewContent::Loading { .. }) {
            self.content = PreviewContent::Empty;
        }
    }

    pub(super) fn select(&mut self, index: usize) {
        self.index = Some(index);
        self.content = PreviewContent::Empty;
    }

    pub(super) fn finish(&mut self, result: Result<Preview, String>) {
        self.content = PreviewContent::Finished(result);
    }

    pub(super) fn reconcile(&mut self, old: &[Entry], entries: &[Entry], index: Option<usize>) {
        // Keep a decoded image or an ongoing read when only the row changed.
        let previous = self.index.and_then(|i| old.get(i));
        let current = index.and_then(|i| entries.get(i));
        if !matches!((previous, current), (Some(a), Some(b))
            if a.path == b.path && a.dir == b.dir && a.modified.is_some()
                && a.modified == b.modified && a.size == b.size)
        {
            self.content = PreviewContent::Empty;
        }
        self.index = index;
    }
}

impl Deck {
    pub fn preview_after_click(&mut self, pane_index: PaneIndex, i: usize, cx: &mut Context<Self>) {
        let tab = self.workspace[pane_index].tab_mut();
        if tab.preview.index == Some(i) {
            return;
        }
        let id = tab.id;
        let delay = cx
            .background_executor()
            .timer(crate::platform::double_click_interval());
        tab.preview.pending_click = Some(cx.spawn(async move |this, cx| {
            delay.await;
            let _ = this.update(cx, |deck, cx| {
                if let Some(pane_index) = deck
                    .workspace
                    .panes
                    .iter()
                    .position(|pane| pane.tab().id == id)
                    .map(PaneIndex)
                {
                    let tab = deck.workspace[pane_index].tab_mut();
                    // A watch refresh may have moved the clicked row during the delay.
                    let Some(i) = tab.selected.lead() else { return };
                    tab.preview.select(i);
                    deck.sync_preview(pane_index, cx);
                    cx.notify();
                }
            });
        }));
    }
    pub fn preview_position(&self, pane_index: PaneIndex) -> PreviewPosition {
        self.workspace[pane_index]
            .preview_position
            .unwrap_or(self.settings.preview_position)
    }

    pub fn set_preview(
        &mut self,
        pane_index: PaneIndex,
        preview: PreviewState,
        cx: &mut Context<Self>,
    ) {
        let previous = self.workspace[pane_index].preview;
        if previous == preview {
            return;
        }
        self.workspace[pane_index].preview = preview;
        if previous.expanded != preview.expanded {
            self.sync_preview(pane_index, cx);
        }
        cx.notify();
    }

    pub(super) fn sync_preview(&mut self, pane_index: PaneIndex, cx: &mut Context<Self>) {
        let visible = pane_index.0 < self.workspace.layout.count()
            && self.workspace[pane_index].preview.expanded;
        let pane = &mut self.workspace[pane_index];
        let tab = pane.tab_mut();
        if !visible {
            tab.preview.cancel_load();
            return;
        }
        if !matches!(tab.preview.content, PreviewContent::Empty) {
            return;
        }
        let Some(entry) = tab.preview.index.and_then(|i| tab.entries.get(i)) else {
            return;
        };
        let path = entry.path.clone();
        let id = tab.id;
        // Keeping the task on the tab cancels its pending update when the target changes.
        let task = cx.spawn(async move |this, cx| {
            let preview = cx
                .background_spawn(async move { files::preview(&path).map_err(|e| e.to_string()) })
                .await;
            let _ = this.update(cx, |deck, cx| {
                if let Some(tab) = deck.workspace.tab_by_id(id) {
                    tab.preview.finish(preview);
                    cx.notify();
                }
            });
        });
        tab.preview.content = PreviewContent::Loading { _task: task };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiding_retains_finished_content_but_changing_target_drops_it() {
        let mut preview = TabPreview::default();
        preview.select(2);
        preview.finish(Err("offline".into()));
        preview.cancel_load();
        assert!(matches!(preview.result(), Some(Err(_))));
        preview.select(0);
        assert!(preview.result().is_none());
        assert_eq!(preview.index(), Some(0));
    }
}
