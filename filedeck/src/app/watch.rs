use super::{Deck, Load};
use filedeck_core::app::watch::{next_batch, subscribe};
use gpui_kit::{AppContext, Context, Task, Window};
use smol::channel::Receiver;
use std::path::Path;

// One subscription per distinct visible path. Dropping the task closes the
// receiver, so native watcher shutdown (which can join a thread) runs off the UI.
pub(super) struct Watch {
    pub(super) ready: Receiver<()>,
    task: Task<()>,
}

impl Watch {
    fn new(path: &Path, cx: &mut Context<Deck>) -> Self {
        let (subscription, worker) = subscribe(path);
        cx.background_spawn(worker).detach();
        let ready = subscription.ready;
        let path = path.to_owned();
        let task = cx.spawn(async move |this, cx| {
            while next_batch(&subscription.events).await {
                let _ = this.update(cx, |deck, cx| deck.refresh_visible(Some(&path), cx));
            }
        });
        Self { ready, task }
    }
}

impl Deck {
    pub(super) fn track_activation(&self, window: &mut Window, cx: &mut Context<Self>) {
        let mut was_inactive = false;
        cx.observe_window_activation(window, move |deck, window, cx| {
            if !window.is_window_active() {
                was_inactive = true;
                for p in deck.workspace.layout.indices() {
                    deck.end_marquee(p, true, cx);
                }
            } else if std::mem::take(&mut was_inactive) {
                deck.refresh_visible(None, cx);
            }
        })
        .detach();
    }

    pub(super) fn sync_watches(&mut self, cx: &mut Context<Self>) {
        let paths = self.workspace.watched_paths();
        self.watches
            .retain(|path, watch| !watch.task.is_ready() && paths.contains(path.as_path()));
        for path in paths {
            if !self.watches.contains_key(path) {
                self.watches.insert(path.to_owned(), Watch::new(path, cx));
            }
        }
    }

    fn refresh_visible(&mut self, path: Option<&Path>, cx: &mut Context<Self>) {
        for p in self.workspace.layout.indices() {
            let tab = self.workspace[p].tab();
            if path.is_none_or(|path| tab.location.folder() == Some(path)) {
                self.load(tab.id, Load::Watch, cx);
            }
        }
    }
}
