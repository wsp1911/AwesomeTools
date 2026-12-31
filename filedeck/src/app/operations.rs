use super::{Deck, Load, PaneIndex, Tab};
use crate::{
    archive::{self, Destination, Format},
    files, platform,
};
use gpui_kit::{
    AppContext, AsyncApp, Context, FutureExt, SharedString, UniformListScrollHandle, Window,
    component::{WindowExt, dialog::DialogEntrance, notification::Notification},
};
use rust_i18n::t;
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

const PROGRESS_DELAY: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ClipboardAction {
    Copy,
    Cut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OperationId(usize);

#[derive(Default)]
pub(super) struct FileOperations {
    clipboard: FileClipboard,
    next_operation_id: usize,
}

#[derive(Default)]
struct FileClipboard {
    system: Option<arboard::Clipboard>,
    cut: Option<Cut>,
    cut_id: u64,
}

struct Cut {
    // The OS can normalize paths (notably symlinks). Move the original entries only.
    published: Vec<PathBuf>,
    sequence: Option<u64>,
    remaining: Vec<PathBuf>,
    busy: bool,
}

impl FileOperations {
    fn allocate_id(&mut self) -> OperationId {
        let id = OperationId(self.next_operation_id);
        self.next_operation_id += 1;
        id
    }
}

impl FileClipboard {
    fn system(&mut self) -> Result<&mut arboard::Clipboard, arboard::Error> {
        if self.system.is_none() {
            self.system = Some(arboard::Clipboard::new()?);
        }
        Ok(self.system.as_mut().unwrap())
    }

    fn cancel_cut(&mut self) {
        self.cut = None;
    }

    fn write(&mut self, paths: &[PathBuf], action: ClipboardAction) -> Result<(), arboard::Error> {
        self.cancel_cut();
        self.system()?.set().file_list(paths)?;
        if action == ClipboardAction::Cut {
            let sequence = platform::clipboard_sequence();
            let published = self.system()?.get().file_list()?;
            self.cut_id += 1;
            self.cut = Some(Cut {
                published,
                sequence,
                remaining: paths.to_vec(),
                busy: false,
            });
        }
        Ok(())
    }

    fn update_cut(&mut self, changes: &Changes) {
        let Some(cut) = &mut self.cut else { return };
        // An older paste can finish after the user has cut a new group.
        if changes.finished_cut == Some(self.cut_id) {
            cut.busy = false;
        }
        cut.remaining
            .retain(|path| matches!(changes.path_change(path), PathChange::Unchanged));
    }

    fn resolve(
        &mut self,
        paths: Vec<PathBuf>,
        sequence: Option<u64>,
        dest: PathBuf,
    ) -> Option<(Vec<PathBuf>, Batch)> {
        if let Some(cut) = &mut self.cut
            && cut.sequence == sequence
            && paths == cut.published
        {
            if cut.busy || !can_move_to(&cut.remaining, &dest) {
                return None;
            }
            cut.busy = true;
            return Some((cut.remaining.clone(), Batch::PasteCut(dest, self.cut_id)));
        }
        self.cancel_cut();
        Some((paths, Batch::Copy(dest)))
    }
}

pub fn can_move_to(paths: &[PathBuf], dest: &Path) -> bool {
    !paths.is_empty()
        && paths
            .iter()
            .all(|path| path.parent() != Some(dest) && !dest.starts_with(path))
}

enum Batch {
    Copy(PathBuf),
    Move(PathBuf),
    PasteCut(PathBuf, u64),
    Trash,
    Extract(Destination),
}

impl Batch {
    fn run(self, paths: Vec<PathBuf>, changes: &mut Changes) -> io::Result<()> {
        let total = paths.len();
        let mut failed = 0;
        let mut first_error = None;
        match &self {
            Self::Copy(dest) => changes.refresh(dest.clone()),
            Self::Move(dest) | Self::PasteCut(dest, _) => {
                changes.refresh(dest.clone());
                if let Some(parent) = dest.parent() {
                    changes.refresh(parent.to_owned());
                }
                if let Self::PasteCut(_, id) = self {
                    changes.finished_cut = Some(id);
                }
                files::check_move_destination(&paths, dest)?;
            }
            Self::Trash | Self::Extract(_) => {}
        }
        for path in paths {
            if !matches!(self, Self::Copy(_))
                && let Some(parent) = path.parent()
            {
                changes.refresh(parent.to_owned());
            }
            let result = match &self {
                Self::Extract(destination) => archive::extract(&path, *destination),
                Self::Copy(dest) => files::paste(&path, dest),
                Self::Move(dest) | Self::PasteCut(dest, _) => changes.move_into(&path, dest),
                Self::Trash => platform::move_to_trash(&path).map(|_| {
                    changes.deleted.insert(path.clone());
                }),
            };
            if let Err(error) = result {
                if total == 1 {
                    return Err(error);
                }
                failed += 1;
                first_error.get_or_insert_with(|| format!("{} — {error}", files::label(&path)));
            }
        }
        match first_error {
            Some(error) => Err(io::Error::other(t!(
                "error.batch",
                total = total,
                failed = failed,
                error = error
            ))),
            None => Ok(()),
        }
    }
}

// One background job per user action. Only successful moves/deletions redirect
// paths, and each affected tab is reloaded once even if many children changed.
#[derive(Default)]
pub(super) struct Changes {
    directories: HashSet<PathBuf>,
    moved: HashMap<PathBuf, PathBuf>,
    deleted: HashSet<PathBuf>,
    finished_cut: Option<u64>,
}

enum PathChange<'a> {
    Unchanged,
    Moved(PathBuf),
    Deleted { root: &'a Path },
}

impl Changes {
    pub(super) fn refresh(&mut self, path: PathBuf) {
        self.directories.insert(path);
    }

    pub(super) fn rename(&mut self, from: PathBuf, to: PathBuf) -> io::Result<()> {
        self.refresh(from.parent().ok_or(io::ErrorKind::InvalidInput)?.to_owned());
        renamore::rename_exclusive(&from, &to)?;
        self.moved(from, to);
        Ok(())
    }

    fn moved(&mut self, from: PathBuf, to: PathBuf) {
        self.moved.insert(from, to);
    }

    fn move_into(&mut self, path: &Path, dest: &Path) -> io::Result<()> {
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let to = dest.join(name);
        files::move_entry(path, &to)?;
        self.moved(path.to_owned(), to);
        Ok(())
    }

    fn path_change<'a>(&self, path: &'a Path) -> PathChange<'a> {
        // Tag tabs can select both an ancestor and a descendant. A deletion
        // covers the outermost removed tree, but the most specific move wins.
        if !self.deleted.is_empty()
            && let Some(root) = path
                .ancestors()
                .filter(|p| self.deleted.contains(*p))
                .last()
        {
            return PathChange::Deleted { root };
        }
        if !self.moved.is_empty() {
            for from in path.ancestors() {
                if let Some(to) = self.moved.get(from) {
                    let tail = path.strip_prefix(from).unwrap();
                    return PathChange::Moved(if tail.as_os_str().is_empty() {
                        to.clone()
                    } else {
                        to.join(tail)
                    });
                }
            }
        }
        PathChange::Unchanged
    }

    fn update_saved_path(&self, path: &mut PathBuf) -> bool {
        match self.path_change(path) {
            PathChange::Deleted { .. } => return false,
            PathChange::Moved(to) => *path = to,
            PathChange::Unchanged => {}
        }
        true
    }

    fn update_places(&self, places: &mut crate::places::Places) {
        if !self.moved.is_empty() {
            for path in places.paths_mut() {
                if let PathChange::Moved(to) = self.path_change(path) {
                    *path = to;
                }
            }
        }
        // Apply moves after removing old keys so a stale destination cannot
        // override the icon of the directory that just moved there.
        let mut moved = Vec::new();
        places
            .icons
            .retain(|path, icon| match self.path_change(path) {
                PathChange::Unchanged => true,
                PathChange::Deleted { .. } => false,
                PathChange::Moved(to) => {
                    if to.to_str().is_some() {
                        moved.push((to, std::mem::take(icon)));
                    }
                    false
                }
            });
        places.icons.extend(moved);
    }

    fn reload(&self, tab: &mut Tab) -> Option<Load> {
        let super::Location::Path(path) = &mut tab.location else {
            return None;
        };
        match self.path_change(path) {
            PathChange::Deleted { root } => {
                *path = root.parent()?.to_owned();
                tab.scroll = UniformListScrollHandle::new();
                Some(Load::Read)
            }
            PathChange::Moved(to) => {
                *path = to;
                Some(Load::Restore)
            }
            PathChange::Unchanged if self.directories.contains(path) => {
                // Keep the renamed item selected even if sorting moves it to another row.
                if tab.selected.len() == 1
                    && let Some(entry) = tab.selected.lead().and_then(|i| tab.entries.get(i))
                    && let Some(to) = self.moved.get(&entry.path)
                    && to.parent() == Some(path)
                    && let Some(name) = to.file_name()
                {
                    return Some(Load::Reveal(name.to_owned()));
                }
                Some(Load::Restore)
            }
            PathChange::Unchanged => None,
        }
    }

    fn apply(self, deck: &mut Deck, cx: &mut Context<Deck>) {
        if self.directories.is_empty() {
            return;
        }
        deck.operations.clipboard.update_cut(&self);
        if !self.moved.is_empty() || !self.deleted.is_empty() {
            let mut tags = deck.sidebar.tags.clone();
            tags.update_paths(|path| self.update_saved_path(path));
            deck.replace_tags(tags, cx);
            deck.workspace.folder_views = std::mem::take(&mut deck.workspace.folder_views)
                .into_iter()
                .filter_map(|(mut path, view)| {
                    (self.update_saved_path(&mut path) && path.to_str().is_some())
                        .then_some((path, view))
                })
                .collect();
        }
        let reload: Vec<_> = deck
            .workspace
            .panes
            .iter_mut()
            .flat_map(|pane| &mut pane.tabs)
            .filter_map(|tab| {
                let mode = self.reload(tab)?;
                if matches!(mode, Load::Read)
                    && let Some(view) = deck.workspace.folder_views.get(tab.location.folder()?)
                {
                    tab.view = *view;
                }
                Some((tab.id, mode))
            })
            .collect();
        if deck.sidebar.can_save_places
            && (!self.moved.is_empty()
                || (!self.deleted.is_empty() && !deck.sidebar.places.icons.is_empty()))
        {
            deck.update_places(cx, |places| self.update_places(places));
        }
        for (id, mode) in reload {
            deck.load(id, mode, cx);
        }
    }
}

impl Deck {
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
        match self
            .operations
            .clipboard
            .system()
            .and_then(|c| c.get().file_list())
        {
            Ok(paths) if !paths.is_empty() => {
                if let Some((paths, batch)) =
                    self.operations
                        .clipboard
                        .resolve(paths, platform::clipboard_sequence(), dest)
                {
                    self.batch(paths, batch, cx);
                }
            }
            _ => {
                self.operations.clipboard.cancel_cut();
                self.notice = t!("notice.clipboard_empty").into();
            }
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
            move |changes| {
                if let Some(parent) = paths.first().and_then(|path| path.parent()) {
                    changes.refresh(parent.to_owned());
                }
                archive::compress(&paths, &name, format)
            },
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
                changes.apply(deck, cx);
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn cut_clipboard(paths: &[PathBuf]) -> FileClipboard {
        FileClipboard {
            cut: Some(Cut {
                published: paths.to_vec(),
                sequence: Some(1),
                remaining: paths.to_vec(),
                busy: false,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn sidebar_icons_follow_moves_and_are_cleared_when_trashed() {
        let mut places = crate::places::Places::default();
        let from = PathBuf::from("from/project");
        let to = PathBuf::from("to/renamed");
        let other = PathBuf::from("from/project-old");
        places.pin(None, from.clone());
        places.icons.insert(from.clone(), "briefcase".into());
        places.icons.insert(from.join("src"), "code-xml".into());
        places.icons.insert(to.clone(), "star".into());
        places.icons.insert(other.clone(), "layers".into());
        let mut changes = Changes::default();
        changes.moved(from.clone(), to.clone());
        changes.update_places(&mut places);
        assert_eq!(places.custom_icon(&from), None);
        assert_eq!(places.favorites[0], to);
        assert_eq!(places.icon(&to), "briefcase");
        assert_eq!(places.icon(&to.join("src")), "code-xml");
        let mut trash = Changes::default();
        trash.deleted.insert(to);
        trash.update_places(&mut places);
        assert_eq!(places.icons.len(), 1);
        assert_eq!(places.icon(&other), "layers");
    }

    #[test]
    fn moving_or_trashing_a_folder_updates_all_descendant_tags_only() {
        use crate::tags::{Tag, Tags};
        let mut tags = Tags::default();
        let folder = PathBuf::from("from/project");
        let child = folder.join("notes/todo");
        let other = PathBuf::from("from/project-old/notes/todo");
        tags.toggle(
            &[folder.clone(), child.clone(), other.clone()],
            Some(Tag::Red),
        );
        tags.toggle(&[child], Some(Tag::Blue));
        let mut changes = Changes::default();
        let dest = PathBuf::from("to/renamed");
        changes.moved(folder.clone(), dest.clone());
        tags.update_paths(|path| changes.update_saved_path(path));
        assert!(!tags.contains(Tag::Red, &folder));
        assert!(tags.contains(Tag::Red, &dest));
        assert_eq!(
            tags.for_path(&dest.join("notes/todo")).collect::<Vec<_>>(),
            [Tag::Red, Tag::Blue]
        );
        let mut trash = Changes::default();
        trash.deleted.insert(dest);
        tags.update_paths(|path| trash.update_saved_path(path));
        assert_eq!(tags.paths(Tag::Red), [other]);
        assert_eq!(tags.used().collect::<Vec<_>>(), [(Tag::Red, 1)]);
    }

    #[test]
    fn invalid_group_destinations_never_move_a_subset() {
        let paths = vec![PathBuf::from("left/a"), PathBuf::from("left/b")];
        for dir in ["left", "left/b", "left/a/child"] {
            assert!(!can_move_to(&paths, Path::new(dir)));
        }
        assert!(can_move_to(&paths, Path::new("left/another")));
        assert!(can_move_to(&paths, Path::new("right")));
    }

    #[cfg(unix)]
    #[test]
    fn aliases_of_invalid_destinations_reject_the_whole_batch_and_allow_retry() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("tree");
        let child = folder.join("child");
        let file = root.path().join("file");
        fs::create_dir_all(&child).unwrap();
        fs::write(&file, "data").unwrap();
        let paths = vec![file.clone(), folder.clone()];
        for (name, target) in [("nested", &child), ("original", &folder)] {
            let alias = root.path().join(name);
            std::os::unix::fs::symlink(target, &alias).unwrap();
            let mut group = paths.clone();
            if name == "original" {
                group[1] = child.clone();
            }
            assert!(can_move_to(&group, &alias));
            let mut clipboard = cut_clipboard(&group);
            let (_, paste) = clipboard
                .resolve(group.clone(), Some(1), alias.clone())
                .unwrap();
            for action in [Batch::Move(alias), paste] {
                let mut changes = Changes::default();
                assert!(action.run(group.clone(), &mut changes).is_err());
                assert!(changes.moved.is_empty());
                assert!(file.exists() && child.exists());
                clipboard.update_cut(&changes);
            }
            assert!(
                clipboard
                    .resolve(group, Some(1), root.path().join("retry"))
                    .is_some()
            );
        }
    }

    #[test]
    fn retry_cut_after_conflict_only_moves_remaining_items() {
        let root = tempfile::tempdir().unwrap();
        let left = root.path().join("left");
        let right = root.path().join("right");
        fs::create_dir_all(left.join("folder/nested")).unwrap();
        fs::write(left.join("a"), "source").unwrap();
        fs::create_dir(&right).unwrap();
        fs::write(right.join("a"), "existing").unwrap();
        let paths = vec![left.join("a"), left.join("folder")];
        let mut clipboard = cut_clipboard(&paths);
        let paste = |clipboard: &mut FileClipboard| {
            clipboard.resolve(paths.clone(), Some(1), right.clone())
        };
        assert!(
            clipboard
                .resolve(paths.clone(), Some(1), left.clone())
                .is_none()
        );
        let (group, action) = paste(&mut clipboard).unwrap();
        assert!(paste(&mut clipboard).is_none());
        let mut changes = Changes::default();
        assert!(action.run(group, &mut changes).is_err());
        assert_eq!(fs::read(right.join("a")).unwrap(), b"existing");
        assert_eq!(fs::read(left.join("a")).unwrap(), b"source");
        assert!(!left.join("folder").exists());
        assert!(right.join("folder/nested").is_dir());
        assert_eq!(changes.moved.len(), 1);
        let mut tab = Tab::new(crate::app::TabId(1), left.join("folder/nested"));
        assert!(matches!(changes.reload(&mut tab), Some(Load::Restore)));
        assert_eq!(tab.location.folder().unwrap(), right.join("folder/nested"));
        assert!(matches!(
            changes.path_change(&left.join("a")),
            PathChange::Unchanged
        ));
        clipboard.update_cut(&changes);
        let (retry, action) = clipboard
            .resolve(paths.clone(), Some(1), root.path().to_owned())
            .unwrap();
        assert_eq!(retry, [left.join("a")]);
        let mut completed = Changes::default();
        action.run(retry, &mut completed).unwrap();
        clipboard.update_cut(&completed);
        assert!(paste(&mut clipboard).is_none());
        assert_eq!(fs::read(root.path().join("a")).unwrap(), b"source");
    }

    #[test]
    fn clipboard_replacement_turns_a_cut_into_an_ordinary_copy() {
        let paths = vec![PathBuf::from("folder/a")];
        for (published, sequence) in [
            (paths.clone(), Some(2)),
            (vec![PathBuf::from("folder/b")], Some(1)),
        ] {
            let mut clipboard = cut_clipboard(&paths);
            let (items, action) = clipboard
                .resolve(published.clone(), sequence, "right".into())
                .unwrap();
            assert_eq!(items, published);
            assert!(matches!(action, Batch::Copy(_)));
            assert!(clipboard.cut.is_none());
        }
    }

    #[test]
    fn copy_continues_after_failure_and_refreshes_destination_once() {
        let root = tempfile::tempdir().unwrap();
        let dest = root.path().join("dest");
        fs::create_dir(&dest).unwrap();
        let paths = ["a", "missing", "b"].map(|name| root.path().join(name));
        fs::write(&paths[0], "a").unwrap();
        fs::write(&paths[2], "b").unwrap();
        let mut changes = Changes::default();
        assert!(
            Batch::Copy(dest.clone())
                .run(paths.to_vec(), &mut changes)
                .is_err()
        );
        assert_eq!(changes.directories, [dest.clone()].into());
        for file in ["a", "b"] {
            assert!(root.path().join(file).exists());
            assert_eq!(fs::read_to_string(dest.join(file)).unwrap(), file);
        }
    }

    #[test]
    fn batch_extraction_continues_after_a_broken_archive_and_refreshes_once() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let file = dir.join("source");
        fs::write(&file, "data").unwrap();
        archive::compress(&[file], "good", Format::Zip).unwrap();
        let broken = dir.join("broken.zip");
        fs::write(&broken, "bad").unwrap();
        let mut changes = Changes::default();
        let error = Batch::Extract(Destination::Folder)
            .run(vec![broken, dir.join("good.zip")], &mut changes)
            .unwrap_err();
        assert!(error.to_string().contains("broken.zip"));
        assert_eq!(changes.directories, [dir.to_owned()].into());
        assert!(!dir.join("broken").exists());
        assert_eq!(fs::read(dir.join("good/source")).unwrap(), b"data");
    }

    #[test]
    fn nested_moves_use_the_most_specific_destination_for_every_descendant() {
        let mut changes = Changes::default();
        changes.moved("work/Z/A".into(), "dest/A".into());
        changes.moved("work/Z".into(), "dest/Z".into());
        let mut tab = Tab::new(crate::app::TabId(1), "work/Z/A/notes".into());
        let mut saved = PathBuf::from("work/Z/A/notes");
        let mut clipboard = cut_clipboard(&[saved.clone(), "work/Z-other".into()]);
        clipboard.update_cut(&changes);
        assert_eq!(
            clipboard.cut.unwrap().remaining,
            [PathBuf::from("work/Z-other")]
        );
        assert!(changes.update_saved_path(&mut saved));
        assert_eq!(saved, Path::new("dest/A/notes"));
        assert!(matches!(changes.reload(&mut tab), Some(Load::Restore)));
        assert_eq!(tab.location.folder(), Some(saved.as_path()));
    }

    #[test]
    fn nested_deletions_skip_the_entire_removed_tree_but_not_failed_parents() {
        let mut changes = Changes::default();
        changes.deleted.insert("work/Z/middle/A".into());
        let mut tab = Tab::new(crate::app::TabId(1), "work/Z/middle/A/notes".into());
        assert!(matches!(changes.reload(&mut tab), Some(Load::Read)));
        assert_eq!(tab.location.folder(), Some(Path::new("work/Z/middle")));

        changes.deleted.insert("work/Z".into());
        for path in ["work/Z/middle/A/notes", "work/Z/middle/A", "work/Z/middle"] {
            let mut tab = Tab::new(crate::app::TabId(1), path.into());
            assert!(matches!(changes.reload(&mut tab), Some(Load::Read)));
            assert_eq!(tab.location.folder(), Some(Path::new("work")));
        }
    }

    #[test]
    fn rename_never_overwrites_and_only_follows_a_successful_rename() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("a.txt");
        let existing = root.path().join("b.txt");
        fs::write(&source, "a").unwrap();
        fs::write(&existing, "b").unwrap();
        let mut tab = Tab::new(crate::app::TabId(1), root.path().to_owned());
        tab.entries = files::list(root.path(), tab.sort).unwrap();
        tab.selected = crate::app::Rows::single(0);

        let mut changes = Changes::default();
        assert!(changes.rename(source.clone(), existing.clone()).is_err());
        assert_eq!(fs::read(&existing).unwrap(), b"b");
        assert_eq!(fs::read(&source).unwrap(), b"a");
        assert!(matches!(changes.reload(&mut tab), Some(Load::Restore)));

        let dest = root.path().join("z.txt");
        changes.rename(source, dest.clone()).unwrap();
        assert_eq!(fs::read(dest).unwrap(), b"a");
        assert!(matches!(changes.reload(&mut tab), Some(Load::Reveal(name)) if name == "z.txt"));
        tab.selected = crate::app::Rows::single(1);
        assert!(matches!(changes.reload(&mut tab), Some(Load::Restore)));
    }

    #[test]
    fn only_tabs_below_trashed_items_navigate_to_the_parent() {
        let mut changes = Changes::default();
        changes.deleted.insert("left/removed".into());
        changes.refresh("left".into());
        let mut removed = Tab::new(crate::app::TabId(1), "left/removed/sub".into());
        let mut kept = Tab::new(crate::app::TabId(2), "left/kept".into());
        assert!(matches!(changes.reload(&mut removed), Some(Load::Read)));
        assert_eq!(removed.location.folder(), Some(Path::new("left")));
        assert!(changes.reload(&mut kept).is_none());
    }
}
