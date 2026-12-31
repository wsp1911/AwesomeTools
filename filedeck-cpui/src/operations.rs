use super::*;
use filedeck_core::{app::operations::Changes, archive};

pub enum Operation {
    Batch(Vec<PathBuf>, Batch),
    Compress(Vec<PathBuf>, String, archive::Format),
    Create(PathBuf, bool),
    Rename(PathBuf, PathBuf),
}
impl Operation {
    fn execute(self, c: &mut Changes) -> io::Result<()> {
        match self {
            Self::Batch(paths, batch) => batch.run(paths, c),
            Self::Compress(paths, name, format) => c.compress(&paths, &name, format),
            Self::Create(path, dir) => c.create(path, dir),
            Self::Rename(from, to) => c.rename(from, to),
        }
    }
}
struct Progress {
    started: Instant,
    running: &'static str,
    complete: &'static str,
    shown: bool,
}
#[derive(Default)]
pub struct Operations {
    next: u64,
    running: std::collections::HashMap<u64, Option<Progress>>,
}
impl Operations {
    pub fn is_empty(&self) -> bool {
        self.running.is_empty()
    }
    pub fn show_progress(&mut self, ui: &mut Ui<'_>) {
        for (&id, entry) in &mut self.running {
            let Some(progress) = entry else {
                continue;
            };
            if progress.shown {
                continue;
            }
            let remaining = Duration::from_secs(1).saturating_sub(progress.started.elapsed());
            if remaining.is_zero() {
                ui.toast(t!(progress.running)).key(id).persistent();
                progress.shown = true;
            } else {
                ui.request_repaint_after(remaining);
            }
        }
    }
}
impl Deck {
    pub fn run(&mut self, op: Operation, w: &Waker) {
        let messages = match op {
            Operation::Batch(_, Batch::Copy(_)) => Some(("notice.copying", "notice.copy_done")),
            Operation::Batch(_, Batch::Extract(_)) => {
                Some(("notice.extracting", "notice.extracted"))
            }
            Operation::Compress(..) => Some(("notice.compressing", "notice.compressed")),
            _ => None,
        };
        self.operations.next += 1;
        let id = self.operations.next;
        let progress = messages.map(|(running, complete)| Progress {
            started: Instant::now(),
            running,
            complete,
            shown: false,
        });
        self.operations.running.insert(id, progress);
        self.jobs.submit(w, move || {
            let mut changes = Changes::default();
            let result = op.execute(&mut changes);
            Event::Finished(id, changes, result)
        });
    }
    pub fn finished(&mut self, id: u64, c: Changes, result: io::Result<()>, ui: &mut Ui<'_>) {
        let w = &ui.waker();
        self.clipboard.update_cut(&c);
        if c.affects_places(&self.places) {
            self.change_places(|places| c.update_places(places));
        }
        let reloads = c.apply(&mut self.workspace);
        if c.changed_paths() {
            self.change_tags(|tags| c.update_tags(tags), w);
        }
        for (id, mode) in reloads {
            self.load(id, mode, w);
        }
        self.jobs.sync(&self.workspace, w);
        let progress = self.operations.running.remove(&id).flatten();
        if let Err(err) = result {
            ui.toast(t!("notice.operation_failed", error = err))
                .key(id)
                .danger();
        } else if let Some(progress) = progress
            && progress.started.elapsed() >= Duration::from_secs(1)
        {
            ui.toast(t!(progress.complete)).key(id);
        }
        self.dirty();
    }
    pub fn change_places(&mut self, edit: impl FnOnce(&mut Places)) {
        if !self.places_ok {
            self.error = Some(t!("notice.cannot_save_sidebar").into_owned());
            return;
        }
        let persistent = self.persist;
        if let Err(err) =
            self.places.try_update(
                edit,
                |places| if persistent { places.save() } else { Ok(()) },
            )
        {
            self.error = Some(t!("notice.sidebar_save", error = err).into_owned());
        }
    }
    pub fn change_tags(&mut self, edit: impl FnOnce(&mut Tags), w: &Waker) {
        if !self.tags_ok {
            self.error = Some(t!("tags.read_only").into_owned());
            return;
        }
        let mut next = self.tags.clone();
        edit(&mut next);
        if next == self.tags {
            return;
        }
        if self.persist
            && let Err(e) = next.save()
        {
            self.error = Some(t!("tags.save_error", error = e).into_owned());
            return;
        }
        let old = std::mem::replace(&mut self.tags, next);
        let reloads: Vec<_> = self
            .workspace
            .panes
            .iter()
            .flat_map(|pane| &pane.tabs)
            .filter_map(|tab| match tab.location {
                Location::Tag(tag) if !self.tags.same_paths(&old, tag) => Some(tab.id),
                _ => None,
            })
            .collect();
        for id in reloads {
            self.load(id, Load::Watch, w);
        }
    }
}
