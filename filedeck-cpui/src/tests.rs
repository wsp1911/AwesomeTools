use super::*;
use cpui::{Context, Key, Offscreen, Shortcut};
use std::{fs, path::Path, thread};
use tempfile::TempDir;

#[test]
fn only_reactivation_requests_a_directory_refresh() {
    for initially_focused in [false, true] {
        let mut focus = WindowFocus::default();
        assert!(!focus.reactivated(initially_focused));
        assert!(!focus.reactivated(true));
        assert!(!focus.reactivated(true));
        assert!(!focus.reactivated(false));
        assert!(!focus.reactivated(false));
        assert!(focus.reactivated(true));
        assert!(!focus.reactivated(true));
    }
}

struct Fixture {
    home: TempDir,
    deck: Deck,
    ctx: Context,
    target: Offscreen,
}

impl Fixture {
    fn new() -> Self {
        rust_i18n::set_locale(Settings::default().language.locale());
        let home = tempfile::tempdir().unwrap();
        let left = home.path().join("Projects");
        let right = home.path().join("Documents");
        fs::create_dir(&left).unwrap();
        fs::create_dir(&right).unwrap();
        for name in ["assets", "docs", "src", "tests"] {
            fs::create_dir(left.join(name)).unwrap();
        }
        for name in ["Cargo.toml", "lib.rs", "README.md", "打包脚本.sh"] {
            fs::write(left.join(name), name).unwrap();
        }
        for name in ["archive.zip", "FileDeck.pdf", "Notes.md", "旅行.jpg"] {
            fs::write(right.join(name), name).unwrap();
        }
        let mut deck = Deck::new(Session::default(), left.clone(), None, right.clone());
        deck.drives = vec![Drive {
            name: Some("Macintosh HD".into()),
            path: home.path().to_owned(),
            total: 1 << 40,
            free: 512 << 30,
            read_only: false,
        }];
        deck.places.favorites = vec![left, right];
        let mut f = Self {
            home,
            deck,
            ctx: Context::new(view::Palette::new(&Settings::default()).window_theme()),
            target: Offscreen::new(960., 560., 1.).unwrap(),
        };
        f.wait(|deck| {
            deck.workspace
                .visible()
                .iter()
                .all(|p| !p.tab().is_loading())
        });
        f
    }

    fn frame(&mut self) {
        self.ctx.frame(&mut self.target, &mut self.deck);
    }

    fn wait(&mut self, ready: impl Fn(&Deck) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            self.frame();
            if ready(&self.deck) {
                self.frame();
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for FileDeck");
            thread::sleep(Duration::from_millis(15));
        }
    }

    fn key(&mut self, key: Key) {
        self.ctx.input.keys.push(key);
        self.frame();
        self.frame();
    }

    fn shortcut(&mut self, key: char) {
        self.ctx.input.shortcuts.push(Shortcut::command(key));
        self.frame();
        self.frame();
    }

    fn click(&mut self, x: f32, y: f32) {
        self.ctx.input.pointer = Some((x, y));
        self.ctx.input.pressed = true;
        self.ctx.input.released = true;
        self.frame();
        self.frame();
    }
}

#[test]
fn minimum_window_selection_and_navigation() {
    let mut f = Fixture::new();
    let before = f.target.snapshot().pixels.clone();
    f.key(Key::Down);
    f.ctx.input.shift = true;
    f.key(Key::Down);
    f.ctx.input.shift = false;
    assert_eq!(f.deck.workspace.focused_tab().selected.len(), 2);
    assert_ne!(before, f.target.snapshot().pixels);
    if let Ok(path) = std::env::var("FILEDECK_SNAPSHOT") {
        let image = f.target.snapshot();
        let rgb: Vec<_> = image
            .pixels
            .iter()
            .flat_map(|px| [(px >> 16) as u8, (px >> 8) as u8, *px as u8])
            .collect();
        image::save_buffer(
            path,
            &rgb,
            image.width,
            image.height,
            image::ColorType::Rgb8,
        )
        .unwrap();
    }
    f.key(Key::Home);
    f.key(Key::Enter);
    f.wait(|deck| !deck.workspace.focused_tab().is_loading());
    assert_eq!(f.deck.workspace.focused_tab().location.label(), "assets");
    f.key(Key::Backspace);
    f.wait(|deck| !deck.workspace.focused_tab().is_loading());
    assert_eq!(f.deck.workspace.focused_tab().selected.lead(), Some(0));
    f.click(667., 117.);
    assert_eq!(f.deck.workspace.focused, RIGHT);
    assert_eq!(f.deck.workspace.focused_tab().selected.lead(), Some(0));
}

#[test]
fn edit_address_in_new_tab_then_restore_previous_tab() {
    let mut f = Fixture::new();
    f.shortcut('t');
    assert_eq!(f.deck.workspace[LEFT].tabs.len(), 2);
    f.shortcut('l');
    let path = f.home.path().join("Projects/src");
    f.ctx.input.text.push_str(path.to_str().unwrap());
    f.frame();
    f.key(Key::Enter);
    f.wait(|deck| !deck.workspace.focused_tab().is_loading());
    assert_eq!(
        f.deck.workspace.focused_tab().location.folder(),
        Some(path.as_path())
    );
    f.shortcut('w');
    assert_eq!(f.deck.workspace[LEFT].tabs.len(), 1);
    assert_eq!(f.deck.workspace.focused_tab().location.label(), "Projects");
}

#[test]
fn copy_selection_and_observe_external_changes_in_both_panes() {
    let mut f = Fixture::new();
    let dest = f.home.path().join("Documents");
    f.key(Key::End);
    let path = f
        .deck
        .workspace
        .focused_tab()
        .selected_paths()
        .pop()
        .unwrap();
    let copied = dest.join(path.file_name().unwrap());
    let waker = Waker::new(|| {});
    f.deck.apply(
        LEFT,
        Action::Run(Operation::Batch(
            vec![path.clone()],
            Batch::Copy(dest.clone()),
        )),
        &waker,
    );
    f.wait(|deck| deck.operations.is_empty() && contains(deck, RIGHT, &copied));
    assert_eq!(fs::read(&copied).unwrap(), fs::read(&path).unwrap());
    f.deck.apply(LEFT, Action::Go(dest.clone()), &waker);
    f.wait(|deck| contains(deck, LEFT, &copied));
    let added = dest.join("external.txt");
    fs::write(&added, "fresh").unwrap();
    f.wait(|deck| contains(deck, LEFT, &added) && contains(deck, RIGHT, &added));
}

fn contains(deck: &Deck, p: PaneIndex, path: &Path) -> bool {
    deck.workspace[p]
        .tab()
        .entries
        .iter()
        .any(|e| e.path == path)
}

#[test]
fn list_scroll_survives_switching_tabs() {
    let mut f = Fixture::new();
    let large = f.home.path().join("large");
    fs::create_dir(&large).unwrap();
    for i in 0..100 {
        fs::write(large.join(format!("{i:03}")), "").unwrap();
    }
    f.deck.apply(LEFT, Action::Go(large), &Waker::new(|| {}));
    f.wait(|deck| deck.workspace.focused_tab().entries.len() == 100);
    f.key(Key::End);
    f.frame();
    f.shortcut('t');
    f.wait(|deck| !deck.workspace.focused_tab().is_loading());
    f.shortcut('w');
    f.frame();
    f.click(293., 117.);
    let row = f.deck.workspace.focused_tab().selected.lead().unwrap();
    assert!(row >= 80, "visible first row {row}");
}

#[test]
fn address_bar_click_escape_and_sort() {
    let mut f = Fixture::new();
    f.click(820., 61.);
    assert_eq!(f.deck.workspace.focused, RIGHT);
    f.ctx.input.text.push_str("/wrong");
    f.frame();
    f.key(Key::Escape);
    assert_eq!(f.deck.workspace.focused_tab().location.label(), "Documents");
    f.click(926., 92.);
    assert_eq!(f.deck.workspace.focused_tab().sort.column, Column::Size);
}

#[test]
fn save_and_restore_multiple_tabs_with_selection() {
    let mut f = Fixture::new();
    let path = f.home.path().join("layout-cpui.json");
    f.deck.layout = Some(path.clone());
    f.shortcut('t');
    f.wait(|deck| !deck.workspace.focused_tab().is_loading());
    f.key(Key::SelectAll);
    f.deck.save();
    let session: Session = config::read(&path).unwrap();
    f.deck = Deck::new(session, f.home.path().into(), None, f.home.path().into());
    f.wait(|deck| !deck.workspace.focused_tab().is_loading());
    assert_eq!(f.deck.workspace[LEFT].tabs.len(), 2);
    assert_eq!(f.deck.workspace.focused_tab().selected.len(), 4);
}

#[test]
fn address_error_can_be_retried_after_the_folder_appears() {
    let mut f = Fixture::new();
    let missing = f.home.path().join("missing");
    f.deck
        .apply(RIGHT, Action::Go(missing.clone()), &Waker::new(|| {}));
    f.wait(|deck| deck.workspace.focused_tab().error.is_some());
    fs::create_dir(&missing).unwrap();
    fs::write(missing.join("ready"), "").unwrap();
    f.key(Key::F5);
    f.wait(|deck| deck.workspace.focused_tab().entries.len() == 1);
    assert!(f.deck.workspace.focused_tab().error.is_none());
}

impl Fixture {
    fn act(&mut self, p: PaneIndex, action: Action) {
        self.deck.apply(p, action, &Waker::new(|| {}));
        self.frame();
        self.frame();
    }
    fn shot(&mut self, name: &str) {
        if let Ok(path) = std::env::var("FILEDECK_SCREEN_DIR") {
            thread::sleep(Duration::from_millis(230));
            self.frame();
            self.frame();
            let s = self.target.snapshot();
            let bytes: Vec<_> = s
                .pixels
                .iter()
                .flat_map(|px| [(px >> 16) as u8, (px >> 8) as u8, *px as u8])
                .collect();
            image::save_buffer(
                Path::new(&path).join(format!("{name}.png")),
                &bytes,
                s.width,
                s.height,
                image::ColorType::Rgb8,
            )
            .unwrap();
        }
    }
}
#[test]
fn settings_and_trash_can_be_dismissed_without_changes() {
    let mut f = Fixture::new();
    f.click(31., 535.);
    assert!(matches!(f.deck.dialog, Some(Dialog::Settings(_))));
    f.shot("settings");
    f.key(Key::Escape);
    assert!(f.deck.dialog.is_none());
    f.key(Key::End);
    let path = f.deck.workspace.focused_tab().selected_paths()[0].clone();
    f.key(Key::Delete);
    assert!(matches!(f.deck.dialog, Some(Dialog::Trash(_))));
    f.key(Key::Escape);
    assert!(f.deck.dialog.is_none() && path.exists());
}
#[test]
fn quad_views_preview_and_hidden_tabs() {
    let mut f = Fixture::new();
    f.target = Offscreen::new(1400., 840., 1.).unwrap();
    f.act(LEFT, Action::Layout(Layout::Quad));
    f.wait(|d| d.workspace.visible().iter().all(|p| !p.tab().is_loading()));
    f.shortcut('1');
    f.shortcut('=');
    assert_eq!(
        f.deck.workspace.focused_tab().view.icon_size,
        IconSize::Large
    );
    f.act(LEFT, Action::Remember);
    f.act(RIGHT, Action::Focus);
    f.shortcut('3');
    assert_eq!(f.deck.workspace[RIGHT].tab().view.mode, ViewMode::Compact);
    f.act(RIGHT, Action::Select(Select::Only(2)));
    f.act(RIGHT, Action::Preview);
    f.act(RIGHT, Action::Position);
    f.wait(|d| d.state.media.previews.values().any(|v| v.1.is_some()));
    f.shot("quad");
    let id = f.deck.workspace[PaneIndex(3)].tab().id;
    f.act(LEFT, Action::Layout(Layout::Single));
    assert_eq!(f.deck.workspace.visible().len(), 1);
    f.act(LEFT, Action::Layout(Layout::Quad));
    assert_eq!(f.deck.workspace[PaneIndex(3)].tab().id, id);
    f.act(LEFT, Action::MoveTab(PaneIndex(3), id));
    assert_eq!(f.deck.workspace[LEFT].tab().id, id);
    assert_ne!(f.deck.workspace[PaneIndex(3)].tab().id, id);
}
#[test]
fn editing_a_filename_preserves_extension_and_tags() {
    let mut f = Fixture::new();
    let root = f.home.path().join("Projects");
    let from = root.join("README.md");
    let to = root.join("notes.md");
    let i = f.deck.workspace[LEFT]
        .tab()
        .entries
        .iter()
        .position(|e| e.path == from)
        .unwrap();
    f.act(LEFT, Action::Toggle(vec![from.clone()], Some(Tag::Blue)));
    f.act(LEFT, Action::Select(Select::Only(i)));
    f.key(Key::F2);
    f.ctx.input.text.push_str("notes");
    f.frame();
    f.shot("rename");
    f.key(Key::Enter);
    f.wait(|d| d.operations.is_empty() && contains(d, LEFT, &to));
    assert!(!from.exists());
    assert!(f.deck.tags.contains(Tag::Blue, &to));
    f.act(LEFT, Action::Tag(Tag::Blue));
    f.wait(|d| contains(d, LEFT, &to));
    assert_eq!(f.deck.workspace[LEFT].tab().entries.len(), 1);
}
#[test]
fn search_in_folder_selects_matching_file() {
    let mut f = Fixture::new();
    let root = f.home.path().join("Projects");
    let file = root.join("src/needle.rs");
    fs::write(&file, "fn example() {}").unwrap();
    f.act(LEFT, Action::Search(Some(root)));
    f.ctx.input.text.push_str("NEEDLE");
    f.frame();
    f.wait(|d| matches!(&d.dialog,Some(Dialog::Search(s)) if s.hit_count()==1));
    f.shot("search");
    f.key(Key::Enter);
    f.wait(|d| contains(d, LEFT, &file));
    assert_eq!(f.deck.workspace.focused_tab().selected_paths(), [file]);
}
#[test]
fn create_archive_and_extract_leave_source_intact() {
    use filedeck_core::archive::{Destination, Format};
    let mut f = Fixture::new();
    let dir = f.home.path().join("Projects");
    let path = dir.join("sample");
    f.act(LEFT, Action::Run(Operation::Create(path.clone(), false)));
    f.wait(|d| d.operations.is_empty() && contains(d, LEFT, &path));
    fs::write(&path, "content").unwrap();
    f.act(
        LEFT,
        Action::Run(Operation::Compress(
            vec![path.clone()],
            "saved".into(),
            Format::Zip,
        )),
    );
    let zip = dir.join("saved.zip");
    f.wait(|d| d.operations.is_empty() && contains(d, LEFT, &zip));
    f.act(
        LEFT,
        Action::Run(Operation::Batch(
            vec![zip.clone()],
            Batch::Extract(Destination::Folder),
        )),
    );
    f.wait(|d| d.operations.is_empty());
    assert_eq!(fs::read(dir.join("saved/sample")).unwrap(), b"content");
    assert!(zip.exists() && path.exists());
}
impl Fixture {
    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.ctx.input.pointer = Some(from);
        self.frame();
        self.ctx.input.pressed = true;
        self.ctx.input.down = true;
        self.frame();
        self.ctx.input.pointer = Some(((from.0 + to.0) / 2., (from.1 + to.1) / 2.));
        self.frame();
        self.ctx.input.pointer = Some(to);
        self.frame();
        self.frame();
        self.ctx.input.down = false;
        self.ctx.input.released = true;
        self.frame();
        self.frame();
    }
}
#[test]
fn pointer_drag_moves_file_to_other_pane() {
    let mut f = Fixture::new();
    let file = f.deck.workspace[LEFT].tab().entries[4].path.clone();
    let dest = f
        .home
        .path()
        .join("Documents")
        .join(file.file_name().unwrap());
    f.drag((260., 237.), (701., 350.));
    f.wait(|d| d.operations.is_empty());
    assert!(dest.exists() && !file.exists());
}
#[test]
fn pointer_resize_layout_and_columns() {
    let mut f = Fixture::new();
    f.drag((298., 94.), (331., 94.));
    assert!(f.deck.workspace[LEFT].column_splits.is_some());
    f.drag((578., 241.), (620., 241.));
    assert!(
        f.deck
            .workspace
            .splits
            .get("side")
            .is_some_and(|v| *v > 0.51)
    );
    f.drag((199., 140.), (229., 140.));
    assert!(f.deck.state.sidebar > 210.);
}
#[test]
fn context_menu_and_keyboard_focus() {
    let mut f = Fixture::new();
    f.ctx.input.pointer = Some((273., 238.));
    f.ctx.input.secondary = true;
    f.frame();
    f.frame();
    f.shot("menu");
    assert_eq!(f.deck.workspace.focused_tab().selected.lead(), Some(4));
    f.key(Key::Escape);
    f.key(Key::Home);
    f.key(Key::F2);
    f.key(Key::Delete);
    assert!(f.deck.state.edit.is_some() && f.deck.dialog.is_none());
    f.key(Key::Escape);
    assert!(f.deck.state.edit.is_none());
}
#[test]
fn pointer_drag_tab_preserves_both_workspaces() {
    let mut f = Fixture::new();
    let tab = f.deck.workspace[LEFT].tab().id;
    f.drag((259., 22.), (670., 217.));
    assert_eq!(f.deck.workspace[RIGHT].tab().id, tab);
    assert_ne!(f.deck.workspace[LEFT].tab().id, tab);
}
#[test]
fn settings_sidebar_save_and_outside_cancel() {
    let mut f = Fixture::new();
    let before = f.deck.settings.enabled(Toggle::Drives);
    f.click(31., 535.);
    f.click(142., 228.);
    f.shot("sidebar-settings");
    assert_eq!(f.deck.settings_tab, 3);
    f.click(318., 105.);
    f.click(840., 481.);
    assert!(f.deck.dialog.is_none());
    assert_ne!(before, f.deck.settings.enabled(Toggle::Drives));
    f.click(31., 535.);
    f.click(318., 105.);
    f.click(930., 355.);
    assert!(f.deck.dialog.is_none());
    assert_ne!(before, f.deck.settings.enabled(Toggle::Drives));
    assert_eq!(f.deck.workspace.focused, LEFT);
}
#[test]
fn marquee_from_whitespace_and_list_gutter() {
    let mut f = Fixture::new();
    f.drag((302., 422.), (275., 298.));
    assert_eq!(f.deck.workspace.focused_tab().selected.len(), 2);
    f.drag((206., 118.), (296., 175.));
    assert_eq!(f.deck.workspace.focused_tab().selected.len(), 3);
}
#[test]
fn settings_filter_and_font_samples() {
    let mut f = Fixture::new();
    f.click(31., 535.);
    f.click(162., 73.);
    f.ctx.input.text.push_str("fonts");
    f.frame();
    f.frame();
    assert_eq!(f.deck.settings_tab, 2);
    f.key(Key::Enter);
    f.shot("fonts");
    f.key(Key::Escape);
    assert!(f.deck.dialog.is_none());
}
#[test]
fn sidebar_icon_picker_updates_matching_paths() {
    let mut f = Fixture::new();
    let path = f.home.path().join("Projects");
    f.act(LEFT, Action::Dialog(Dialog::Icon(path.clone(), 460.)));
    f.shot("picker");
    f.click(220., 375.);
    assert!(f.deck.dialog.is_none());
    assert!(f.deck.places.custom_icon(&path).is_some());
}

#[test]
fn independent_jobs_update_both_panes_even_if_one_fails() {
    let mut f = Fixture::new();
    let left = f.home.path().join("Projects/one");
    let right = f.home.path().join("Documents/two");
    let original = f.home.path().join("Projects/README.md");
    let w = Waker::new(|| {});
    for path in [&left, &right, &original] {
        f.deck.run(Operation::Create(path.clone(), false), &w);
    }
    f.wait(|d| d.operations.is_empty() && contains(d, LEFT, &left) && contains(d, RIGHT, &right));
    assert_eq!(fs::read_to_string(original).unwrap(), "README.md");
}

#[test]
fn pointer_preview_is_lazy_and_remembers_position() {
    let mut f = Fixture::new();
    f.click(254., 122.);
    assert!(f.deck.state.media.previews.is_empty());
    f.click(545., 62.);
    f.wait(|d| {
        d.state
            .media
            .previews
            .values()
            .any(|entry| entry.1.is_some())
    });
    assert!(f.deck.workspace[LEFT].preview.expanded);
    f.drag((362., 376.), (362., 323.));
    assert!(
        f.deck.workspace[LEFT]
            .preview
            .height
            .is_some_and(|h| h > 210.)
    );
    f.click(518., 342.);
    assert_eq!(
        f.deck.workspace[LEFT].preview_position,
        Some(PreviewPosition::Right)
    );
    assert!(f.deck.workspace[RIGHT].preview_position.is_none());
    f.click(545., 62.);
    assert!(!f.deck.workspace[LEFT].preview.expanded);
    f.click(545., 62.);
    assert_eq!(
        f.deck.workspace[LEFT].preview_position,
        Some(PreviewPosition::Right)
    );
}

#[test]
fn list_and_icons_after_switching_layout() {
    let mut f = Fixture::new();
    f.target = Offscreen::new(1400., 840., 1.).unwrap();
    f.act(LEFT, Action::Layout(Layout::Stack));
    f.act(LEFT, Action::Layout(Layout::Side));
    f.act(
        RIGHT,
        Action::View(FileView {
            mode: ViewMode::Icons,
            ..Default::default()
        }),
    );
    f.act(LEFT, Action::Select(Select::Only(0)));
    f.act(
        LEFT,
        Action::Select(Select::Range {
            end: 2,
            additive: false,
        }),
    );
    assert_eq!(f.deck.workspace[LEFT].tab().selected.len(), 3);
    f.shot("workspace");
}
