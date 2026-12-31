//! End-to-end model tests using only the public API, without a window or GUI executor.
use filedeck_core::{
    app::{
        CloseTabs, Layout, Load, Location, PaneIndex, Select, Tab, ViewMode,
        loading::{Scan, Start},
        operations::Changes,
        session::{DEFAULT_WINDOW_SIZE, Session},
    },
    tags::{Tag, Tags},
};
use std::fs;

const LEFT: PaneIndex = PaneIndex(0);
const RIGHT: PaneIndex = PaneIndex(1);

fn scan(tab: &mut Tab, mode: Load) -> Scan {
    let Start::Scan(scan) = tab.begin_load(mode) else {
        panic!("expected a directory scan")
    };
    scan
}

#[test]
fn pending_scan_tracks_a_moved_tab_and_cannot_update_a_closed_tab() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("target"), "first").unwrap();
    let mut workspace = Session::default()
        .restore(root.into(), None, root)
        .workspace;
    let id = workspace[LEFT].tab().id;
    let job = scan(workspace[LEFT].tab_mut(), Load::Reveal("target".into()));
    let worker = std::thread::spawn(move || job.execute(vec![]));
    assert!(workspace.move_tab(LEFT, RIGHT, id, Some(root.into())));
    assert_ne!(workspace[LEFT].tab().id, id);
    let (loaded, pane, effects) = workspace.finish_load(worker.join().unwrap()).unwrap();
    assert_eq!((loaded, pane, effects.reveal), (id, Some(RIGHT), Some(0)));
    assert_eq!(
        workspace.focused_tab().selected_paths(),
        [root.join("target")]
    );
    assert!(workspace[LEFT].tab().entries.is_empty());

    let job = scan(workspace[RIGHT].tab_mut(), Load::Watch);
    assert!(workspace.close_tabs(RIGHT, 1, CloseTabs::One));
    assert!(workspace.finish_load(job.execute(vec![])).is_none());
    assert!(workspace[RIGHT].tab().entries.is_empty());
}

#[test]
fn rename_updates_hidden_tabs_selection_tags_and_saved_views() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let from = root.join("folder");
    let to = root.join("renamed");
    fs::create_dir(&from).unwrap();
    let mut workspace = Session::default()
        .restore(root.into(), None, &from)
        .workspace;
    let mut tags = Tags::default();
    tags.toggle(std::slice::from_ref(&from), Some(Tag::Blue));
    let initial = scan(workspace[LEFT].tab_mut(), Load::Read);
    workspace.finish_load(initial.execute(vec![])).unwrap();
    workspace.select(LEFT, Select::Only(0)).unwrap();
    workspace.toggle_folder_view(RIGHT).unwrap();
    workspace.set_view(
        RIGHT,
        filedeck_core::app::FileView {
            mode: ViewMode::Icons,
            ..Default::default()
        },
    );
    workspace.set_layout(Layout::Single, root);
    let mut changes = Changes::default();
    changes.rename(from.clone(), to.clone()).unwrap();
    changes.update_tags(&mut tags);
    let reloads = changes.apply(&mut workspace);
    assert_eq!(reloads.len(), 2);
    for (id, mode) in reloads {
        let job = scan(workspace.tab_by_id(id).unwrap(), mode);
        workspace.finish_load(job.execute(vec![])).unwrap();
    }
    assert!(tags.contains(Tag::Blue, &to));
    assert!(!tags.contains(Tag::Blue, &from));
    assert_eq!(
        workspace.focused_tab().selected_paths(),
        std::slice::from_ref(&to)
    );
    assert_eq!(workspace.watched_paths(), [root].into());

    let saved = Session::capture(&workspace, DEFAULT_WINDOW_SIZE, 208.);
    let bytes = serde_json::to_vec(&saved).unwrap();
    let restored =
        serde_json::from_slice::<Session>(&bytes)
            .unwrap()
            .restore(root.into(), None, root);
    assert_eq!(restored.sidebar_width, 208.);
    let mut reopened = restored.workspace;
    assert!(reopened.set_layout(Layout::Side, root).is_empty());
    assert_eq!(reopened[RIGHT].tab().location.folder(), Some(to.as_path()));
    assert_eq!(reopened.folder_views[&to].mode, ViewMode::Icons);
    assert!(!reopened.folder_views.contains_key(&from));
}

#[test]
fn stale_navigation_and_duplicate_watch_events_leave_the_new_directory_intact() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let next = root.join("next");
    fs::create_dir(&next).unwrap();
    let mut workspace = Session::default()
        .restore(root.into(), None, root)
        .workspace;
    assert_eq!(workspace.watched_paths().len(), 1);
    let old = scan(workspace[LEFT].tab_mut(), Load::Read);
    workspace.navigate(LEFT, Location::Path(next.clone()));
    let current = scan(workspace[LEFT].tab_mut(), Load::Read);
    assert!(matches!(
        workspace[LEFT].tab_mut().begin_load(Load::Watch),
        Start::Queued
    ));
    assert!(workspace.finish_load(old.execute(vec![])).is_none());
    let (_, _, effects) = workspace.finish_load(current.execute(vec![])).unwrap();
    assert!(effects.refresh);
    assert_eq!(
        workspace.focused_tab().location.folder(),
        Some(next.as_path())
    );
    assert_eq!(workspace.watched_paths().len(), 2);
}

#[test]
fn core_loads_the_same_locales_as_the_desktop() {
    rust_i18n::set_locale("en");
    assert_eq!(Layout::Single.name(), "Single pane");
    rust_i18n::set_locale("zh-CN");
    assert_eq!(Layout::Single.name(), "单面板");
}
