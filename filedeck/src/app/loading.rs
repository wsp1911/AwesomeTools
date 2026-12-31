use super::{Deck, Load, TabId};
use filedeck_core::app::loading::Start;
use gpui_kit::{AppContext, Context, ScrollStrategy};

impl Deck {
    pub(super) fn load(&mut self, id: TabId, mode: Load, cx: &mut Context<Self>) {
        let metrics = self.file_metrics();
        let Some(tab) = self.workspace.tab_by_id(id) else {
            return;
        };
        let ui = self.tab_ui.get_mut(&id).unwrap();
        ui.set_metrics(tab, metrics);
        let start = tab.begin_load(mode);
        let notify = tab.is_loading();
        if !matches!(start, Start::Queued) && (notify || matches!(start, Start::Computer)) {
            ui.marquee = None;
            ui.preview = Default::default();
        }
        self.sync_watches(cx);
        let scan = match start {
            Start::Queued => return,
            Start::Computer => {
                #[cfg(windows)]
                self.refresh_volumes(cx);
                cx.notify();
                return;
            }
            Start::Scan(scan) => scan,
        };
        let ready = scan
            .location()
            .folder()
            .and_then(|path| self.watches.get(path))
            .map(|watch| watch.ready.clone());
        let tagged = scan.tagged_paths(&self.sidebar.tags);
        let work = cx.background_spawn(async move {
            // Subscribe before scanning so no change can slip between the two.
            if let Some(ready) = ready {
                let _ = ready.recv().await;
            }
            scan.execute(tagged)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |deck, cx| {
                let Some((id, pane, effects)) = deck.workspace.finish_load(result) else {
                    return;
                };
                let ui = deck.tab_ui.get_mut(&id).unwrap();
                ui.marquee = None;
                if effects.invalidate_preview {
                    ui.preview.clear_content();
                }
                if let Some(index) = effects.reveal {
                    let tab = deck.workspace.tab_by_id(id).unwrap();
                    ui.scroll
                        .scroll_to_item(ui.file_layout(tab).row(index), ScrollStrategy::Center);
                }
                if let Some(path) = effects.visit
                    && deck.sidebar.can_save_places
                {
                    deck.update_places(cx, |places| places.visit(path));
                }
                if effects.preview
                    && let Some(p) = pane
                {
                    deck.sync_preview(p, cx);
                }
                deck.sync_watches(cx);
                if effects.refresh {
                    deck.load(id, Load::Watch, cx);
                }
                cx.notify();
            });
        })
        .detach();
        if notify {
            cx.notify();
        }
    }
}
