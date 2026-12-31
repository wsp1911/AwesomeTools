use crate::media;
use cpui::Waker;
use filedeck_core::app::{
    Workspace,
    loading::{CompletedScan, Scan},
    operations::Changes,
    watch,
};
use filedeck_core::{app::TabId, files, open_with, places::Drive};
use std::{collections::HashMap, path::PathBuf, sync::mpsc};

pub enum Event {
    #[cfg(windows)]
    Volume(char, u64, crate::computer::Volume),
    #[cfg(target_os = "macos")]
    External(PathBuf, Option<std::ffi::OsString>),
    #[cfg(target_os = "macos")]
    Integration(std::io::Result<()>),
    Changed(PathBuf),
    Loaded(CompletedScan),
    Finished(u64, Changes, std::io::Result<()>),
    Drives(Vec<Drive>),
    Preview(TabId, media::Key, std::io::Result<files::Preview>),
    Thumbnail(media::Key, Option<image::RgbaImage>),
    Wallpaper(PathBuf, std::io::Result<image::RgbaImage>),
    Apps(PathBuf, open_with::Applications),
    #[cfg(not(windows))]
    Defaults(std::io::Result<open_with::defaults::FileDefaults>),
    #[cfg(not(windows))]
    DefaultChanged(open_with::defaults::Change, std::io::Result<()>),
    OpenFailed(String),
}

struct Watch {
    ready: smol::channel::Receiver<()>,
    // Dropping the task releases the subscription when the last pane leaves.
    _task: smol::Task<()>,
}

pub struct Jobs {
    watches: HashMap<PathBuf, Watch>,
    sender: mpsc::Sender<Event>,
    pub events: mpsc::Receiver<Event>,
}

impl Default for Jobs {
    fn default() -> Self {
        let (sender, events) = mpsc::channel();
        Self {
            watches: HashMap::new(),
            sender,
            events,
        }
    }
}

impl Jobs {
    pub fn notify(&self, waker: Waker) -> impl Fn(Event) + Send + 'static + use<> {
        let sender = self.sender.clone();
        move |event| {
            if sender.send(event).is_ok() {
                waker.wake();
            }
        }
    }

    pub fn sync(&mut self, workspace: &Workspace, waker: &Waker) {
        let paths = workspace.watched_paths();
        self.watches
            .retain(|path, _| paths.contains(path.as_path()));
        for path in paths {
            if self.watches.contains_key(path) {
                continue;
            }
            let (watch::Subscription { ready, events }, worker) = watch::subscribe(path);
            smol::spawn(worker).detach();
            let notify = self.notify(waker.clone());
            let root = path.to_owned();
            let task = smol::spawn(async move {
                while watch::next_batch(&events).await {
                    notify(Event::Changed(root.clone()));
                }
            });
            self.watches
                .insert(path.to_owned(), Watch { ready, _task: task });
        }
    }

    pub fn scan(&self, scan: Scan, tagged: Vec<PathBuf>, waker: Waker) {
        let ready = scan
            .location()
            .folder()
            .and_then(|path| self.watches.get(path))
            .map(|watch| watch.ready.clone());
        let notify = self.notify(waker);
        smol::spawn(async move {
            // Start listening before the first read to avoid missing a change.
            if let Some(ready) = ready {
                let _ = ready.recv().await;
            }
            let result = smol::unblock(move || scan.execute(tagged)).await;
            notify(Event::Loaded(result));
        })
        .detach();
    }

    pub fn submit(&self, waker: &Waker, job: impl FnOnce() -> Event + Send + 'static) {
        let notify = self.notify(waker.clone());
        smol::spawn(async move { notify(smol::unblock(job).await) }).detach();
    }

    pub fn launch(
        &self,
        waker: &Waker,
        job: impl FnOnce() -> std::io::Result<()> + Send + 'static,
    ) {
        let notify = self.notify(waker.clone());
        smol::spawn(async move {
            if let Err(error) = smol::unblock(job).await {
                notify(Event::OpenFailed(error.to_string()));
            }
        })
        .detach();
    }
}
