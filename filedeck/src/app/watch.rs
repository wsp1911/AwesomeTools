use super::{Deck, Load};
use gpui_kit::{AppContext, Context, Task, Window};
use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use smol::channel::{self, Receiver, Sender};
use std::{path::Path, time::Duration};

const BATCH_WINDOW: Duration = Duration::from_millis(250);

fn listen(path: &Path, changed: Sender<()>) -> notify::Result<RecommendedWatcher> {
    // Exclude access events so reading the list or a preview cannot trigger another scan.
    let config = Config::default().with_event_kinds(EventKindMask::CORE);
    let mut watcher = RecommendedWatcher::new(
        move |event: notify::Result<notify::Event>| {
            if let Err(error) = event {
                eprintln!("FileDeck: {error}");
            }
            // A full channel already represents a pending rescan, including on event loss.
            let _ = changed.try_send(());
        },
        config,
    )?;
    watcher.watch(path, RecursiveMode::NonRecursive)?;
    Ok(watcher)
}

// One subscription per distinct visible path. Dropping the task closes the
// receiver, so native watcher shutdown (which can join a thread) runs off the UI.
pub(super) struct Watch {
    pub(super) ready: Receiver<()>,
    task: Task<()>,
}

impl Watch {
    fn new(path: &Path, cx: &mut Context<Deck>) -> Self {
        let (changed, events) = channel::bounded(1);
        let (started, ready) = channel::bounded(1);
        let root = path.to_owned();
        cx.background_spawn(async move {
            let result = listen(&root, changed.clone());
            // All concurrent initial listings can proceed, even if watching failed.
            drop(started);
            match result {
                Ok(_watcher) => changed.closed().await,
                Err(error) => eprintln!("FileDeck: {}: {error}", root.display()),
            }
        })
        .detach();
        let path = path.to_owned();
        let task = cx.spawn(async move |this, cx| {
            while events.recv().await.is_ok() {
                // Use a fixed window so continuous writes cannot starve refreshes.
                cx.background_executor().timer(BATCH_WINDOW).await;
                let _ = events.try_recv();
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
                for p in 0..deck.layout.count() {
                    deck.end_marquee(p, true, cx);
                }
            } else if std::mem::take(&mut was_inactive) {
                deck.refresh_visible(None, cx);
            }
        })
        .detach();
    }

    pub(super) fn sync_watches(&mut self, cx: &mut Context<Self>) {
        let visible = &self.panes[..self.layout.count()];
        self.watches.retain(|path, watch| {
            !watch.task.is_ready()
                && visible.iter().any(|pane| {
                    pane.tab().location.folder() == Some(path.as_path())
                        && pane.tab().error.is_none()
                })
        });
        for pane in visible {
            let tab = pane.tab();
            if let Some(path) = tab.location.folder()
                && tab.error.is_none()
                && !self.watches.contains_key(path)
            {
                self.watches.insert(path.to_owned(), Watch::new(path, cx));
            }
        }
    }

    fn refresh_visible(&mut self, path: Option<&Path>, cx: &mut Context<Self>) {
        for p in 0..self.layout.count() {
            let tab = self.panes[p].tab();
            if path.is_none_or(|path| tab.location.folder() == Some(path)) {
                self.load(tab.id, Load::Watch, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::Tab,
        files::{self, Preview},
    };
    use std::fs;

    #[test]
    fn events_during_a_scan_queue_one_follow_up_without_invalidating_the_scan() {
        let mut tab = Tab::new(1, "dir".into());
        assert_eq!(tab.begin_load(false), Some(1));
        assert_eq!(tab.begin_load(true), None);
        assert!(tab.refresh_pending);
        tab.loading = false;
        assert_eq!(tab.begin_load(true), Some(2));
        assert!(!tab.refresh_pending);
        for _ in 0..100 {
            assert_eq!(tab.begin_load(true), None);
        }
        assert_eq!(tab.revision, 2);
        assert!(tab.refresh_pending);
        // Explicit navigation supersedes both the scan and its queued refresh.
        assert_eq!(tab.begin_load(false), Some(3));
        assert!(!tab.refresh_pending && !tab.refreshing);
    }

    #[test]
    fn preview_follows_the_file_and_reloads_only_when_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b");
        fs::write(&path, "text").unwrap();
        let mut tab = Tab::new(1, dir.path().into());
        tab.entries = files::list(dir.path(), tab.sort).unwrap();
        tab.preview_index = Some(0);
        tab.preview = Some(Ok(Preview::Text("text".into(), false)));

        fs::write(dir.path().join("a"), "other").unwrap();
        let entries = files::list(dir.path(), tab.sort).unwrap();
        tab.update_preview(&entries, Some(1));
        assert!(tab.preview.is_some());
        tab.entries = entries;
        fs::write(&path, "changed").unwrap();
        tab.update_preview(&files::list(dir.path(), tab.sort).unwrap(), Some(1));
        assert!(tab.preview.is_none());
    }

    fn wait_for_change(events: &Receiver<()>) {
        smol::block_on(smol::future::or(
            async {
                events.recv().await.unwrap();
                smol::Timer::after(BATCH_WINDOW).await;
                let _ = events.try_recv();
            },
            async {
                smol::Timer::after(Duration::from_secs(5)).await;
                panic!("no filesystem event received");
            },
        ));
    }

    #[test]
    fn external_file_changes_wake_the_watcher() {
        let dir = tempfile::tempdir().unwrap();
        let (changed, events) = channel::bounded(1);
        let _watcher = listen(dir.path(), changed).unwrap();
        let file = dir.path().join("first");
        let renamed = dir.path().join("renamed");
        fs::write(&file, "new").unwrap();
        wait_for_change(&events);
        fs::write(&file, "updated").unwrap();
        wait_for_change(&events);
        fs::rename(&file, &renamed).unwrap();
        wait_for_change(&events);
        fs::remove_file(&renamed).unwrap();
        wait_for_change(&events);
    }
}
