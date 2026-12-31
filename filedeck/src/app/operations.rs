use super::{ClipboardAction, Deck, Load, PaneIndex, can_move_to};
use crate::archive::{Destination, Format};
use filedeck_core::app::operations::{Batch, Changes, FileClipboard};
use gpui_kit::{
    AppContext, AsyncApp, Context, FutureExt, SharedString, UniformListScrollHandle, Window,
    component::{WindowExt, dialog::DialogEntrance, notification::Notification},
};
use rust_i18n::t;
use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

const PROGRESS_DELAY: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OperationId(usize);

#[derive(Default)]
pub(super) struct FileOperations {
    clipboard: FileClipboard,
    next_operation_id: usize,
}

impl FileOperations {
    fn allocate_id(&mut self) -> OperationId {
        let id = OperationId(self.next_operation_id);
        self.next_operation_id += 1;
        id
    }
}

impl Deck {
    fn apply_changes(&mut self, changes: Changes, cx: &mut Context<Self>) {
        self.operations.clipboard.update_cut(&changes);
        if changes.changed_paths() {
            let mut tags = self.sidebar.tags.clone();
            changes.update_tags(&mut tags);
            self.replace_tags(tags, cx);
        }
        let reload = changes.apply(&mut self.workspace);
        if self.sidebar.can_save_places && changes.affects_places(&self.sidebar.places) {
            self.update_places(cx, |places| changes.update_places(places));
        }
        for (id, mode) in reload {
            if matches!(mode, Load::Read) {
                self.tab_ui.get_mut(&id).unwrap().scroll = UniformListScrollHandle::new();
            }
            self.load(id, mode, cx);
        }
    }

    pub fn confirm_delete(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let description: SharedString = match paths.as_slice() {
            [] => return,
            [path] => t!("dialog.trash_item", path = path.display()).into(),
            _ => t!("dialog.trash_items", count = paths.len()).into(),
        };
        let paths = std::rc::Rc::new(paths);
        let owner = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let paths = paths.clone();
            dialog
                .entrance(DialogEntrance::None)
                .confirm()
                .title(SharedString::from(t!("menu.delete")))
                .description(description.clone())
                .cancel_text(t!("dialog.cancel"))
                .ok_text(t!("dialog.move_to_trash"))
                .on_ok(move |_, _, cx| {
                    owner.update(cx, |deck, cx| deck.batch(paths.to_vec(), Batch::Trash, cx));
                    true
                })
        });
    }

    pub fn copy_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.operations.clipboard.cancel_cut();
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
            path.display().to_string(),
        ));
    }

    pub fn put_files(
        &mut self,
        paths: &[PathBuf],
        action: ClipboardAction,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        self.notice = match self.operations.clipboard.write(paths, action) {
            Ok(()) if action == ClipboardAction::Cut => {
                t!("notice.cut", count = paths.len()).into()
            }
            Ok(()) => return,
            Err(e) => e.to_string(),
        };
        cx.notify();
    }

    pub fn paste(&mut self, p: PaneIndex, cx: &mut Context<Self>) {
        self.workspace.focused = p;
        if let Some(path) = self.workspace[p].tab().location.folder() {
            self.paste_into(path.to_owned(), cx);
        }
    }

    pub fn paste_into(&mut self, dest: PathBuf, cx: &mut Context<Self>) {
        match self.operations.clipboard.paste_into(dest) {
            Ok(Some((paths, batch))) => self.batch(paths, batch, cx),
            Ok(None) => {}
            Err(_) => self.notice = t!("notice.clipboard_empty").into(),
        }
        cx.notify();
    }

    pub fn move_entries(&mut self, paths: &[PathBuf], dest: &Path, cx: &mut Context<Self>) {
        if can_move_to(paths, dest) {
            self.batch(paths.to_vec(), Batch::Move(dest.to_owned()), cx);
        }
    }

    pub fn compress(
        &mut self,
        paths: Vec<PathBuf>,
        name: String,
        format: Format,
        cx: &mut Context<Self>,
    ) {
        self.operation(
            Some(("notice.compressing", "notice.compressed")),
            move |changes| changes.compress(&paths, &name, format),
            cx,
        );
    }

    pub fn extract(
        &mut self,
        paths: Vec<PathBuf>,
        destination: Destination,
        cx: &mut Context<Self>,
    ) {
        self.batch(paths, Batch::Extract(destination), cx);
    }

    fn batch(&mut self, paths: Vec<PathBuf>, batch: Batch, cx: &mut Context<Self>) {
        let progress = match batch {
            Batch::Copy(_) => Some(("notice.copying", "notice.copy_done")),
            Batch::Extract(_) => Some(("notice.extracting", "notice.extracted")),
            Batch::Trash | Batch::Move(_) | Batch::PasteCut(..) => None,
        };
        self.operation(progress, move |changes| batch.run(paths, changes), cx);
    }

    pub(super) fn operation(
        &mut self,
        progress: Option<(&'static str, &'static str)>,
        run: impl FnOnce(&mut Changes) -> io::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let handle = self.window;
        let id = self.operations.allocate_id();
        // Replace this job's progress without dismissing notices from concurrent jobs.
        let notify = move |message: String, cx: &mut AsyncApp| {
            let _ = handle.update(cx, |_, window, cx| {
                window.push_notification(Notification::from(message).id1::<OperationId>(id.0), cx);
            });
        };
        let mut work = cx.background_spawn(async move {
            let mut changes = Changes::default();
            let result = run(&mut changes);
            (changes, result)
        });
        cx.spawn(async move |this, cx| {
            let mut success = None;
            let (changes, result) = if let Some((running, done)) = progress {
                // Borrow the task so the timeout only delays feedback, never cancels work.
                match (&mut work)
                    .with_timeout(PROGRESS_DELAY, cx.background_executor())
                    .await
                {
                    Ok(output) => output,
                    Err(_) => {
                        notify(t!(running).into_owned(), cx);
                        success = Some(done);
                        work.await
                    }
                }
            } else {
                work.await
            };
            match (result, success) {
                (Err(e), _) => notify(t!("notice.operation_failed", error = e).into_owned(), cx),
                (Ok(()), Some(key)) => notify(t!(key).into_owned(), cx),
                (Ok(()), None) => {}
            }
            let _ = this.update(cx, |deck, cx| {
                deck.apply_changes(changes, cx);
                cx.notify();
            });
        })
        .detach();
    }
}
