use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use smol::channel::{self, Receiver, Sender};
use std::{path::Path, time::Duration};

const BATCH_WINDOW: Duration = Duration::from_millis(250);

/// Start the returned future on a worker. The ready channel closes after the
/// subscription attempt, including failure. Drop the events receiver to stop.
pub struct Subscription {
    pub ready: Receiver<()>,
    pub events: Receiver<()>,
}

pub fn subscribe(
    path: &Path,
) -> (
    Subscription,
    impl Future<Output = ()> + Send + 'static + use<>,
) {
    let (changed, events) = channel::bounded(1);
    let (started, ready) = channel::bounded(1);
    let root = path.to_owned();
    let worker = async move {
        let result = listen(&root, changed.clone());
        drop(started);
        match result {
            Ok(_watcher) => changed.closed().await,
            Err(error) => eprintln!("FileDeck: {}: {error}", root.display()),
        }
    };
    (Subscription { ready, events }, worker)
}

/// Use a fixed window so continuous writes cannot starve refreshes.
pub async fn next_batch(events: &Receiver<()>) -> bool {
    if events.recv().await.is_err() {
        return false;
    }
    smol::Timer::after(BATCH_WINDOW).await;
    let _ = events.try_recv();
    true
}

impl super::Workspace {
    pub fn watched_paths(&self) -> std::collections::HashSet<&Path> {
        self.visible()
            .iter()
            .map(|pane| pane.tab())
            .filter(|tab| tab.error.is_none())
            .filter_map(|tab| tab.location.folder())
            .collect()
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn wait_for_change(events: &Receiver<()>) {
        smol::block_on(smol::future::or(
            async {
                assert!(next_batch(events).await);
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
        let (subscription, worker) = subscribe(dir.path());
        let worker = smol::spawn(worker);
        let Subscription { ready, events } = subscription;
        assert!(smol::block_on(ready.recv()).is_err());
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
        drop(events);
        smol::block_on(worker);
    }
}
