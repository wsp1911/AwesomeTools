use super::{Deck, FileView, Location, Rows, Selection, Tab};
use crate::files::{self, Entry, Sort};
use gpui_kit::{AppContext, Context, ScrollStrategy};
use std::{ffi::OsString, io, path::PathBuf};

pub(super) enum Load {
    Read,
    Restore,
    Resort,
    Watch,
    Reveal(OsString),
}

#[derive(Default)]
pub(super) struct LoadState {
    revision: u64,
    active: Option<ActiveLoad>,
}

struct ActiveLoad {
    quiet: bool,
    pending: bool,
}

enum Start {
    Queued,
    Computer,
    Scan(Scan),
}

struct Scan {
    revision: u64,
    location: Location,
    sort: Sort,
    resort: Option<Vec<Entry>>,
    target: Target,
}

enum Target {
    Clear,
    Reveal(OsString),
    Restore(Selection),
}

struct Listing {
    location: Location,
    entries: Vec<Entry>,
    selected: Rows,
    preview: Option<usize>,
    snapshot: Option<Selection>,
}

struct Effects {
    visit: Option<PathBuf>,
    preview: bool,
    refresh: bool,
}

impl Tab {
    pub fn is_loading(&self) -> bool {
        self.load_state.revision == 0
            || self
                .load_state
                .active
                .as_ref()
                .is_some_and(|load| !load.quiet)
    }

    pub(super) fn activation_load(&self) -> Option<Load> {
        if self.load_state.revision == 0 {
            // New tabs get an explicit read or reveal from their creator.
            self.restore.as_ref().map(|_| Load::Restore)
        } else {
            Some(Load::Watch)
        }
    }

    fn begin_load(&mut self, mode: Load) -> Start {
        let quiet = matches!(mode, Load::Watch) && self.error.is_none();
        if quiet && let Some(active) = &mut self.load_state.active {
            active.pending = true;
            return Start::Queued;
        }

        let resort = matches!(mode, Load::Resort)
            && self.load_state.active.is_none()
            && self.load_state.revision != 0
            && self.error.is_none();
        self.load_state.revision += 1;
        if self.location == Location::Computer {
            self.load_state.active = None;
            self.restore = None;
            self.record_visit = false;
            self.error = None;
            self.clear_selection();
            return Start::Computer;
        }

        let target = match mode {
            Load::Read => Target::Clear,
            Load::Reveal(name) => Target::Reveal(name),
            Load::Restore | Load::Resort | Load::Watch => Target::Restore(Selection::capture(self)),
        };
        if !quiet {
            self.restore = match &target {
                Target::Restore(selection) => Some(selection.clone()),
                _ => None,
            };
            self.error = None;
            self.clear_selection();
        }
        self.load_state.active = Some(ActiveLoad {
            quiet,
            pending: false,
        });
        Start::Scan(Scan {
            revision: self.load_state.revision,
            location: self.location.clone(),
            sort: self.sort,
            resort: resort.then(|| std::mem::take(&mut self.entries)),
            target,
        })
    }

    fn finish_load(
        &mut self,
        revision: u64,
        result: io::Result<Listing>,
        resolved_view: Option<FileView>,
        visible: bool,
    ) -> Option<Effects> {
        if revision != self.load_state.revision {
            return None;
        }
        let active = self.load_state.active.take()?;
        let mut effects = Effects {
            visit: None,
            preview: false,
            refresh: active.pending && visible,
        };
        let mut listing = match result {
            Ok(listing) => listing,
            Err(error) => {
                if active.quiet {
                    self.restore = Some(Selection::capture(self));
                    self.clear_selection();
                }
                self.entries = Vec::new();
                self.error = Some(error.to_string());
                return Some(effects);
            }
        };
        if active.quiet {
            // Preserve changes made by the user while the worker was scanning.
            let current = Selection::capture(self);
            if Some(&current) != listing.snapshot.as_ref() {
                (listing.selected, listing.preview) =
                    current.resolve(&listing.entries, &listing.location);
            }
        }
        if self.location != listing.location
            && let Some(view) = resolved_view
        {
            self.view = view;
        }
        self.error = None;
        self.restore = None;
        self.update_preview(&listing.entries, listing.preview);
        self.marquee = None;
        self.selected = listing.selected;
        self.entries = listing.entries;
        self.location = listing.location;
        if !active.quiet
            && let Some(index) = self.selected.lead()
        {
            self.scroll
                .scroll_to_item(self.file_layout().row(index), ScrollStrategy::Center);
        }
        if std::mem::take(&mut self.record_visit) {
            effects.visit = self.location.folder().map(PathBuf::from);
        }
        effects.preview = self.preview_index.is_some() && visible;
        Some(effects)
    }

    fn clear_selection(&mut self) {
        self.marquee = None;
        self.selected = Rows::default();
        self.pending_click = None;
        self.preview_index = None;
        self.preview = None;
        self.preview_task = None;
    }

    fn update_preview(&mut self, entries: &[Entry], preview: Option<usize>) {
        // Avoid re-decoding a large image on every write to an unrelated file.
        let previous = self.preview_index.and_then(|i| self.entries.get(i));
        let current = preview.and_then(|i| entries.get(i));
        if !matches!((previous, current), (Some(a), Some(b))
            if a.path == b.path && a.dir == b.dir && a.modified.is_some()
                && a.modified == b.modified && a.size == b.size)
        {
            self.preview_task = None;
            self.preview = None;
        }
        self.preview_index = preview;
    }
}

impl Scan {
    fn run(mut self, tagged: Vec<PathBuf>) -> io::Result<Listing> {
        let entries = if let Some(mut entries) = self.resort {
            self.sort.apply(&mut entries);
            entries
        } else if let Location::Path(path) = &mut self.location {
            // Resolve ".." through the filesystem even when the address crosses a link.
            if path
                .components()
                .any(|c| c == std::path::Component::ParentDir)
            {
                *path = dunce::canonicalize(&*path)?;
            }
            files::list(path, self.sort)?
        } else {
            files::tagged(tagged, self.sort)
        };
        let (selected, preview, snapshot) = match self.target {
            Target::Clear => (Rows::default(), None, None),
            Target::Reveal(name) => {
                let row = entries
                    .iter()
                    .position(|e| e.path.file_name() == Some(&name));
                (row.map(Rows::single).unwrap_or_default(), None, None)
            }
            Target::Restore(selection) => {
                let (selected, preview) = selection.resolve(&entries, &self.location);
                (selected, preview, Some(selection))
            }
        };
        Ok(Listing {
            location: self.location,
            entries,
            selected,
            preview,
            snapshot,
        })
    }
}

impl Deck {
    pub(super) fn load(&mut self, id: usize, mode: Load, cx: &mut Context<Self>) {
        let metrics = self.file_metrics();
        let Some(tab) = self.tab_by_id(id) else {
            return;
        };
        tab.set_metrics(metrics);
        let start = tab.begin_load(mode);
        let notify = tab.is_loading();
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
            .location
            .folder()
            .and_then(|path| self.watches.get(path))
            .map(|watch| watch.ready.clone());
        let tagged = match scan.location {
            Location::Tag(tag) if scan.resort.is_none() => self.tags.paths(tag),
            _ => Vec::new(),
        };
        let revision = scan.revision;
        let work = cx.background_spawn(async move {
            // Subscribe before scanning so no change can slip between the two.
            if let Some(ready) = ready {
                let _ = ready.recv().await;
            }
            scan.run(tagged)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |deck, cx| {
                let resolved_view = result
                    .as_ref()
                    .ok()
                    .and_then(|listing| deck.folder_views.get(listing.location.folder()?))
                    .copied();
                let pane = deck.panes[..deck.layout.count()]
                    .iter()
                    .position(|p| p.tab().id == id);
                let Some(effects) = deck.tab_by_id(id).and_then(|tab| {
                    tab.finish_load(revision, result, resolved_view, pane.is_some())
                }) else {
                    return;
                };
                if let Some(path) = effects.visit
                    && deck.can_save_places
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Preview;
    use std::fs;

    fn start(tab: &mut Tab, mode: Load) -> Scan {
        let Start::Scan(scan) = tab.begin_load(mode) else {
            panic!("expected scan")
        };
        scan
    }

    fn complete(tab: &mut Tab, scan: Scan, visible: bool) -> Effects {
        tab.finish_load(scan.revision, scan.run(vec![]), None, visible)
            .unwrap()
    }

    #[test]
    fn changes_during_reveal_coalesce_and_only_visible_tabs_catch_up() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("target"), "").unwrap();
        for visible in [true, false] {
            let mut tab = Tab::new(1, dir.path().into());
            let scan = start(&mut tab, Load::Reveal("target".into()));
            for _ in 0..100 {
                assert!(matches!(tab.begin_load(Load::Watch), Start::Queued));
            }
            let effects = complete(&mut tab, scan, visible);
            assert_eq!(effects.refresh, visible);
            assert_eq!(effects.visit.as_deref(), Some(dir.path()));
            assert_eq!(tab.selected.lead(), Some(0));
            let scan = start(&mut tab, Load::Watch);
            assert!(!tab.is_loading());
            let effects = complete(&mut tab, scan, true);
            assert!(!effects.refresh && effects.visit.is_none());
            assert_eq!(tab.selected.lead(), Some(0));
        }
    }

    #[test]
    fn a_stale_result_cannot_replace_navigation_or_consume_its_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let next = dir.path().join("folder");
        fs::create_dir(&next).unwrap();
        let mut tab = Tab::new(1, dir.path().into());
        let old = start(&mut tab, Load::Read);
        tab.location = Location::Path(next.clone());
        let current = start(&mut tab, Load::Read);
        assert!(matches!(tab.begin_load(Load::Watch), Start::Queued));
        assert!(
            tab.finish_load(old.revision, old.run(vec![]), None, true)
                .is_none()
        );
        assert!(tab.is_loading());
        let effects = complete(&mut tab, current, true);
        assert!(effects.refresh);
        assert_eq!(effects.visit, Some(next));
        assert!(tab.entries.is_empty());
        assert!(!tab.is_loading());
    }

    #[test]
    fn watch_keeps_the_latest_selection_and_only_invalidates_changed_previews() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c");
        fs::write(&path, "text").unwrap();
        fs::write(dir.path().join("b"), "").unwrap();
        let mut tab = Tab::new(1, dir.path().into());
        let first = start(&mut tab, Load::Reveal("b".into()));
        complete(&mut tab, first, true);
        let scan = start(&mut tab, Load::Watch);
        fs::write(dir.path().join("a"), "").unwrap();
        tab.selected = Rows::single(1);
        tab.preview_index = Some(1);
        tab.preview = Some(Ok(Preview::Text("text".into(), false)));
        assert!(complete(&mut tab, scan, true).preview);
        assert_eq!(tab.selected.lead(), Some(2));
        assert_eq!(tab.preview_index, Some(2));
        assert!(tab.preview.is_some());
        fs::write(path, "changed").unwrap();
        let scan = start(&mut tab, Load::Watch);
        assert!(complete(&mut tab, scan, true).preview);
        assert!(tab.preview.is_none());
    }

    #[test]
    fn failed_watch_preserves_selection_for_queued_retry() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("target"), "").unwrap();
        let mut tab = Tab::new(1, dir.path().into());
        let first = start(&mut tab, Load::Reveal("target".into()));
        complete(&mut tab, first, true);
        let scan = start(&mut tab, Load::Watch);
        assert!(matches!(tab.begin_load(Load::Watch), Start::Queued));
        let failure = Err(io::Error::other("offline"));
        assert!(
            tab.finish_load(scan.revision, failure, None, true)
                .unwrap()
                .refresh
        );
        assert_eq!(tab.error.as_deref(), Some("offline"));
        assert!(tab.entries.is_empty());
        let retry = start(&mut tab, Load::Watch);
        assert!(tab.is_loading());
        assert!(!complete(&mut tab, retry, true).refresh);
        assert!(tab.error.is_none());
        assert_eq!(tab.selected.lead(), Some(0));
    }

    #[cfg(unix)]
    #[test]
    fn sorting_preserves_non_utf8_selection_and_preview() {
        use std::os::unix::ffi::OsStringExt;
        let dir = tempfile::tempdir().unwrap();
        let mut tab = Tab::new(1, dir.path().into());
        let path = dir.path().join(OsString::from_vec(vec![0xff]));
        let other = dir.path().join("�");
        tab.entries = files::tagged(vec![other, path.clone()], tab.sort);
        tab.load_state.revision = 1;
        let index = tab
            .entries
            .iter()
            .position(|entry| entry.path == path)
            .unwrap();
        tab.selected = Rows::single(index);
        tab.preview_index = Some(index);
        tab.sort.reverse = true;
        let scan = start(&mut tab, Load::Resort);
        complete(&mut tab, scan, true);
        assert_eq!(tab.selected_paths(), [path]);
        assert_eq!(tab.preview_index, Some(1 - index));
    }

    #[test]
    fn sorting_reuses_idle_entries_but_supersedes_an_active_scan() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("b"), "").unwrap();
        let mut tab = Tab::new(1, dir.path().into());
        let first = start(&mut tab, Load::Reveal("b".into()));
        complete(&mut tab, first, true);
        fs::write(dir.path().join("a"), "").unwrap();
        let sort = start(&mut tab, Load::Resort);
        complete(&mut tab, sort, true);
        assert_eq!(tab.entries.len(), 1);
        let old = start(&mut tab, Load::Watch);
        assert!(matches!(tab.begin_load(Load::Watch), Start::Queued));
        let sort = start(&mut tab, Load::Resort);
        assert!(!complete(&mut tab, sort, true).refresh);
        assert!(
            tab.finish_load(old.revision, old.run(vec![]), None, true)
                .is_none()
        );
        assert_eq!(tab.entries.len(), 2);
        assert_eq!(tab.selected.lead(), Some(1));
    }
}
