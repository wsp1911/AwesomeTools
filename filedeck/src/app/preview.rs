use super::{Deck, PaneIndex, PreviewPosition, PreviewState};
use crate::files::{self, Preview};
use gpui_kit::{AppContext, Context, Task};

type PreviewResult = Result<Preview<std::sync::Arc<gpui_kit::RenderImage>>, String>;

#[derive(Default)]
enum PreviewContent {
    #[default]
    Empty,
    Loading {
        _task: Task<()>,
    },
    Finished(PreviewResult),
}

#[derive(Default)]
pub struct PreviewCache {
    pending_click: Option<Task<()>>,
    content: PreviewContent,
}

impl PreviewCache {
    pub fn result(&self) -> Option<&PreviewResult> {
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

    pub(super) fn clear_content(&mut self) {
        self.content = PreviewContent::Empty;
    }

    pub(super) fn finish(&mut self, result: PreviewResult) {
        self.content = PreviewContent::Finished(result);
    }
}

impl Deck {
    pub fn preview_after_click(&mut self, pane_index: PaneIndex, i: usize, cx: &mut Context<Self>) {
        let tab = self.workspace[pane_index].tab_mut();
        if tab.preview == Some(i) {
            return;
        }
        let id = tab.id;
        let delay = cx
            .background_executor()
            .timer(crate::platform::double_click_interval());
        self.tab_ui.get_mut(&id).unwrap().preview.pending_click =
            Some(cx.spawn(async move |this, cx| {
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
                        tab.preview = Some(i);
                        deck.tab_ui.get_mut(&id).unwrap().preview.clear_content();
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
        let cache = &mut self.tab_ui.get_mut(&tab.id).unwrap().preview;
        if !visible {
            cache.cancel_load();
            return;
        }
        if !matches!(cache.content, PreviewContent::Empty) {
            return;
        }
        let Some(entry) = tab.preview.and_then(|i| tab.entries.get(i)) else {
            return;
        };
        let path = entry.path.clone();
        let id = tab.id;
        // Keeping the task on the tab cancels its pending update when the target changes.
        let task = cx.spawn(async move |this, cx| {
            let preview = cx
                .background_spawn(async move {
                    files::preview(&path)
                        .map(|p| p.map_image(super::render_image))
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |deck, cx| {
                if let Some(ui) = deck.tab_ui.get_mut(&id) {
                    ui.preview.finish(preview);
                    cx.notify();
                }
            });
        });
        cache.content = PreviewContent::Loading { _task: task };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiding_retains_finished_content_but_changing_target_drops_it() {
        let mut preview = PreviewCache::default();

        preview.finish(Err("offline".into()));
        preview.cancel_load();
        assert!(matches!(preview.result(), Some(Err(_))));
        preview.clear_content();
        assert!(preview.result().is_none());
    }
}
