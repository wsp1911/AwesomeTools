pub mod session;

use crate::{
    config::{Settings, Toggle},
    files::{self, Column, Entry, Preview, Sort},
    places::{self, Drive, Group, PlaceAction, Places, SidebarPlace},
    wallpaper::Wallpaper,
};
use gpui_kit::{
    component::{
        WindowExt,
        input::{Input, InputState},
    },
    *,
};
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use session::{Selection, Session};
use std::{
    cell::Cell,
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    Single,
    Side,
    Stack,
    Quad,
}
impl Layout {
    pub fn count(self) -> usize {
        match self {
            Self::Single => 1,
            Self::Quad => 4,
            _ => 2,
        }
    }
    pub fn name(self) -> SharedString {
        match self {
            Self::Single => t!("layout.single").into(),
            Self::Side => t!("layout.side").into(),
            Self::Stack => t!("layout.stack").into(),
            Self::Quad => t!("layout.quad").into(),
        }
    }
}

pub struct Tab {
    pub id: usize,
    pub path: PathBuf,
    pub sort: Sort,
    pub entries: Vec<Entry>,
    pub loading: bool,
    pub error: Option<String>,
    pub selected: Option<usize>,
    pub preview_index: Option<usize>,
    pending_click: Option<Task<()>>,
    pub preview: Option<Result<Preview, String>>,
    pub scroll: UniformListScrollHandle,
    pub address_scroll: ScrollHandle,
    revision: u64,
    preview_task: Option<Task<()>>,
    record_visit: bool,
    restore: Option<Selection>,
}

impl Tab {
    fn new(id: usize, path: PathBuf) -> Self {
        Self {
            id,
            path,
            sort: Sort::default(),
            entries: Vec::new(),
            loading: true,
            error: None,
            selected: None,
            preview_index: None,
            pending_click: None,
            preview: None,
            scroll: UniformListScrollHandle::new(),
            address_scroll: ScrollHandle::new(),
            revision: 0,
            preview_task: None,
            record_visit: true,
            restore: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PreviewHeight {
    Default,
    Custom(Pixels),
    #[default]
    Collapsed,
}

pub struct Pane {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub tab_scroll: ScrollHandle,
    pub preview_height: PreviewHeight,
}
impl Pane {
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }
    fn find_tab(&self, path: &Path) -> Option<usize> {
        if self.tab().path == path {
            Some(self.active)
        } else {
            self.tabs.iter().position(|tab| tab.path == path)
        }
    }
    fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }
    fn remove_tab(&mut self, index: usize) -> Tab {
        debug_assert!(self.tabs.len() > 1);
        let tab = self.tabs.remove(index);
        if index < self.active {
            self.active -= 1;
        }
        self.active = self.active.min(self.tabs.len() - 1);
        tab
    }
}

#[derive(Clone)]
pub enum Edit {
    Path,
    File,
    Folder,
    Rename(PathBuf),
    Group,
}

#[derive(Clone, Copy)]
pub enum CloseTabs {
    One,
    Others,
    Right,
}

enum Load {
    Read,
    Restore,
    Resort(Vec<Entry>),
    Reveal(OsString),
}

enum Change {
    Contents(PathBuf),
    Delete(PathBuf),
    Rename { from: PathBuf, to: PathBuf },
}

pub struct Deck {
    pub panes: Vec<Pane>,
    pub sidebar_width: Pixels,
    pub sidebar_scroll: ScrollHandle,
    pub layout: Layout,
    pub splits: BTreeMap<String, f32>,
    window_size: Size<Pixels>,
    last_session: Option<Session>,
    save_task: Option<Task<()>>,
    pub focused: usize,
    pub places: Places,
    pub drives: Vec<Drive>,
    pub notice: String,
    pub settings: Settings,
    #[cfg(target_os = "macos")]
    pub changing_defaults: bool,
    pub wallpaper: Option<Entity<Wallpaper>>,
    pub palette: crate::theme::Palette,
    pub focus: FocusHandle,
    next_id: usize,
    clipboard: Option<arboard::Clipboard>,
    can_save: bool,
}

impl Deck {
    pub fn new(
        session: io::Result<Session>,
        cwd: PathBuf,
        start: Option<(PathBuf, Option<OsString>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = Places::load();
        let settings = Settings::load();
        settings
            .as_ref()
            .map(|s| s.language)
            .unwrap_or_default()
            .apply();
        let mut notice = [
            session
                .as_ref()
                .err()
                .map(|e| t!("notice.layout_read", error = e).into_owned()),
            saved
                .as_ref()
                .err()
                .map(|e| t!("notice.sidebar_read", error = e).into_owned()),
            settings
                .as_ref()
                .err()
                .map(|e| t!("notice.settings_read", error = e).into_owned()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let settings = settings.unwrap_or_default();
        let palette = settings.appearance.palette();
        palette.apply(cx);
        let can_save_layout = session.as_ref().err().is_none_or(|e| {
            matches!(
                e.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
            )
        });
        let mut session = session.unwrap_or_default();
        let new_tab = settings.tab_path().unwrap_or_else(|e| {
            notice = t!("notice.tab_path", error = e).into_owned();
            dirs::home_dir().unwrap_or_else(|| cwd.clone())
        });
        let (panes, next_id, reveal) = session.restore_panes(cwd, start, &new_tab);
        let mut deck = Self {
            panes,
            sidebar_width: session.sidebar_width,
            sidebar_scroll: ScrollHandle::new(),
            layout: session.layout,
            focused: session.focused,
            splits: session.splits,
            window_size: window.window_bounds().get_bounds().size,
            last_session: None,
            save_task: None,
            notice,
            wallpaper: Wallpaper::for_settings(
                settings.appearance.background_image.as_ref(),
                None,
                cx,
            ),
            settings,
            #[cfg(target_os = "macos")]
            changing_defaults: false,
            palette,
            can_save: saved.is_ok(),
            places: saved.unwrap_or_default(),
            drives: vec![],
            focus,
            next_id,
            clipboard: None,
        };
        if can_save_layout {
            deck.track_session(window, cx);
        }
        let mut reveal = reveal;
        for p in 0..deck.layout.count() {
            let mode = reveal.take().map_or(Load::Restore, Load::Reveal);
            deck.load(deck.panes[p].tab().id, mode, cx);
        }
        if deck.settings.enabled(Toggle::Drives) {
            deck.refresh_drives(cx);
        }
        deck
    }
    fn fresh(&mut self, path: PathBuf) -> Tab {
        self.next_id += 1;
        Tab::new(self.next_id, path)
    }
    fn add_pane(&mut self, path: PathBuf, mode: Load, cx: &mut Context<Self>) {
        let tab = self.fresh(path);
        let id = tab.id;
        self.panes.push(Pane {
            tabs: vec![tab],
            active: 0,
            tab_scroll: ScrollHandle::new(),
            preview_height: PreviewHeight::Collapsed,
        });
        self.load(id, mode, cx);
    }
    fn tab_by_id(&mut self, id: usize) -> Option<&mut Tab> {
        self.panes
            .iter_mut()
            .flat_map(|p| &mut p.tabs)
            .find(|t| t.id == id)
    }
    pub fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        while self.panes.len() < layout.count() {
            let path = self.new_tab_path();
            self.add_pane(path, Load::Read, cx);
        }
        self.focused = self.focused.min(layout.count() - 1);
        let previous_count = self.layout.count();
        self.layout = layout;
        for p in previous_count.min(layout.count())..previous_count.max(layout.count()) {
            self.activate_pane(p, cx);
        }
        cx.notify();
    }
    fn new_tab_path(&mut self) -> PathBuf {
        self.settings.tab_path().unwrap_or_else(|e| {
            self.notice = t!("notice.tab_path", error = e).into_owned();
            dirs::home_dir().unwrap_or_else(|| self.panes[self.focused].tab().path.clone())
        })
    }
    pub fn new_tab(&mut self, pane: usize, cx: &mut Context<Self>) {
        let path = self.new_tab_path();
        self.open_tab(pane, path, None, cx);
    }
    pub fn open_tab(
        &mut self,
        pane: usize,
        path: PathBuf,
        reveal: Option<&OsStr>,
        cx: &mut Context<Self>,
    ) {
        let tab = self.fresh(path);
        let id = tab.id;
        self.insert_tab(pane, self.panes[pane].tabs.len(), tab, cx);
        self.load(
            id,
            reveal.map_or(Load::Read, |name| Load::Reveal(name.to_owned())),
            cx,
        );
    }
    #[cfg(target_os = "macos")]
    pub fn open_external(
        &mut self,
        path: PathBuf,
        reveal: Option<OsString>,
        cx: &mut Context<Self>,
    ) {
        let current = self.focused;
        let visible = &self.panes[..self.layout.count()];
        let found = std::iter::once(current)
            .chain((0..visible.len()).filter(|p| *p != current))
            .find_map(|p| visible[p].find_tab(&path).map(|index| (p, index)));
        if let Some((p, index)) = found {
            // The explicit refresh below replaces any pending session load.
            self.panes[p].tabs[index].restore = None;
            self.select_tab(p, index, cx);
            self.panes[p].tab_scroll.scroll_to_item(index);
            // Refresh so a just-downloaded file is present even in an existing tab.
            self.load(
                self.panes[p].tab().id,
                reveal.map_or(Load::Read, Load::Reveal),
                cx,
            );
        } else {
            self.open_tab(current, path, reveal.as_deref(), cx);
        }
    }
    pub fn duplicate_tab(&mut self, pane: usize, id: usize, cx: &mut Context<Self>) {
        let Some(index) = self.panes[pane].tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        let original = &self.panes[pane].tabs[index];
        let sort = original.sort;
        let mut tab = self.fresh(original.path.clone());
        tab.sort = sort;
        let id = tab.id;
        self.insert_tab(pane, index + 1, tab, cx);
        self.load(id, Load::Read, cx);
    }
    fn insert_tab(&mut self, pane: usize, index: usize, tab: Tab, cx: &mut Context<Self>) {
        let p = &mut self.panes[pane];
        if index <= p.active {
            p.active += 1;
        }
        p.tabs.insert(index, tab);
        p.tab_scroll.scroll_to_item(index);
        self.select_tab(pane, index, cx);
    }
    pub fn move_tab(&mut self, from: usize, to: usize, id: usize, cx: &mut Context<Self>) {
        if from == to || from >= self.layout.count() || to >= self.layout.count() {
            return;
        }
        let Some(index) = self.panes[from].tabs.iter().position(|tab| tab.id == id) else {
            return;
        };
        if self.panes[from].tabs.len() == 1 {
            let path = self.new_tab_path();
            let replacement = self.fresh(path);
            let replacement_id = replacement.id;
            self.panes[from].tabs.push(replacement);
            self.load(replacement_id, Load::Read, cx);
        }
        let source = &mut self.panes[from];
        let tab = source.remove_tab(index);
        source.tab_scroll.scroll_to_item(source.active);
        self.activate_pane(from, cx);
        self.insert_tab(to, self.panes[to].tabs.len(), tab, cx);
    }
    pub fn select_tab(&mut self, p: usize, index: usize, cx: &mut Context<Self>) {
        let pane = &mut self.panes[p];
        if pane.active != index {
            let previous = pane.tab_mut();
            previous.pending_click = None;
            previous.preview_task = None;
            pane.active = index;
            self.activate_pane(p, cx);
        }
        self.focused = p;
        cx.notify();
    }
    pub fn close_tabs(
        &mut self,
        pane: usize,
        index: usize,
        scope: CloseTabs,
        cx: &mut Context<Self>,
    ) {
        let p = &mut self.panes[pane];
        if p.tabs.len() == 1 || index >= p.tabs.len() {
            return;
        }
        match scope {
            CloseTabs::One => {
                p.remove_tab(index);
            }
            CloseTabs::Others => {
                let keep = p.tabs[index].id;
                p.tabs.retain(|tab| tab.id == keep);
            }
            CloseTabs::Right => p.tabs.truncate(index + 1),
        }
        p.active = p.active.min(p.tabs.len() - 1);
        p.tab_scroll.scroll_to_item(p.active);
        self.focused = pane;
        self.activate_pane(pane, cx);
        cx.notify();
    }
    fn persist(&mut self) {
        if self.can_save
            && let Err(e) = self.places.save()
        {
            self.notice = t!("notice.sidebar_save", error = e).into_owned();
        }
    }
    fn load(&mut self, id: usize, mode: Load, cx: &mut Context<Self>) {
        let Some(tab) = self.tab_by_id(id) else {
            return;
        };
        tab.revision += 1;
        let rev = tab.revision;
        let (path, sort) = (tab.path.clone(), tab.sort);
        tab.loading = true;
        tab.error = None;
        tab.selected = None;
        tab.pending_click = None;
        tab.preview_index = None;
        tab.preview = None;
        tab.preview_task = None;
        if !matches!(mode, Load::Restore) {
            tab.restore = None;
        }
        let restore = tab.restore.clone();
        let work = cx.background_spawn(async move {
            if let Load::Resort(mut entries) = mode {
                sort.apply(&mut entries);
                Ok((path, entries, None, None))
            } else {
                // Resolve ".." through the filesystem so parent navigation also works
                // when the address crosses a symbolic link.
                let path = if path
                    .components()
                    .any(|c| c == std::path::Component::ParentDir)
                {
                    dunce::canonicalize(path)?
                } else {
                    path
                };
                let entries = files::list(&path, sort)?;
                let (selected, preview) = if let Load::Reveal(name) = mode {
                    (
                        entries
                            .iter()
                            .position(|e| e.path.file_name() == Some(&name)),
                        None,
                    )
                } else if let Some(restore) = restore {
                    restore.resolve(&entries)
                } else {
                    (None, None)
                };
                Ok::<_, io::Error>((path, entries, selected, preview))
            }
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |deck, cx| {
                let Some(tab) = deck.tab_by_id(id).filter(|t| t.revision == rev) else {
                    return;
                };
                tab.loading = false;
                match result {
                    Ok((path, entries, selected, preview)) => {
                        tab.restore = None;
                        tab.preview_index = preview;
                        tab.selected = selected;
                        if let Some(index) = selected {
                            tab.scroll.scroll_to_item(index, ScrollStrategy::Center);
                        }
                        tab.path = path;
                        tab.entries = entries;
                        if std::mem::take(&mut tab.record_visit) {
                            let path = tab.path.clone();
                            deck.places.visit(path);
                            deck.persist();
                        }
                        if preview.is_some()
                            && let Some(p) = deck.panes.iter().position(|pane| pane.tab().id == id)
                        {
                            deck.sync_preview(p, cx);
                        }
                    }
                    Err(e) => {
                        tab.entries = Vec::new();
                        tab.error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub fn navigate(&mut self, pane: usize, path: PathBuf, cx: &mut Context<Self>) {
        self.focused = pane;
        let tab = self.panes[pane].tab_mut();
        tab.record_visit = tab.path != path || tab.record_visit;
        tab.path = path;
        tab.scroll = UniformListScrollHandle::new();
        tab.entries = Vec::new();
        let id = tab.id;
        self.load(id, Load::Read, cx);
    }
    pub fn sort(&mut self, p: usize, col: Column, cx: &mut Context<Self>) {
        self.focused = p;
        let tab = self.panes[p].tab_mut();
        tab.sort.choose(col);
        let mode = if tab.loading || tab.error.is_some() {
            Load::Read
        } else {
            Load::Resort(std::mem::take(&mut tab.entries))
        };
        let id = tab.id;
        self.load(id, mode, cx);
    }
    pub fn refresh_drives(&mut self, cx: &mut Context<Self>) {
        let work = cx.background_spawn(async { places::drives() });
        cx.spawn(async move |this, cx| {
            let drives = work.await;
            let _ = this.update(cx, |deck, cx| {
                deck.drives = drives;
                cx.notify();
            });
        })
        .detach();
    }
    pub fn refresh(&mut self, p: usize, cx: &mut Context<Self>) {
        self.focused = p;
        self.load(self.panes[p].tab().id, Load::Read, cx);
    }
    pub fn select(&mut self, p: usize, i: usize, cx: &mut Context<Self>) {
        self.focused = p;
        let tab = self.panes[p].tab_mut();
        tab.pending_click = None;
        tab.selected = Some(i);
        cx.notify();
    }
    pub fn preview_after_click(&mut self, p: usize, i: usize, cx: &mut Context<Self>) {
        let tab = self.panes[p].tab_mut();
        if tab.preview_index == Some(i) {
            return;
        }
        let id = tab.id;
        let delay = cx
            .background_executor()
            .timer(crate::platform::double_click_interval());
        tab.pending_click = Some(cx.spawn(async move |this, cx| {
            delay.await;
            let _ = this.update(cx, |deck, cx| {
                if let Some(p) = deck.panes.iter().position(|pane| pane.tab().id == id) {
                    let tab = deck.panes[p].tab_mut();
                    tab.preview_task = None;
                    tab.preview_index = Some(i);
                    tab.preview = None;
                    deck.sync_preview(p, cx);
                    cx.notify();
                }
            });
        }));
    }
    pub fn set_preview_height(&mut self, p: usize, height: PreviewHeight, cx: &mut Context<Self>) {
        let previous = self.panes[p].preview_height;
        if previous == height {
            return;
        }
        self.panes[p].preview_height = height;
        if previous == PreviewHeight::Collapsed || height == PreviewHeight::Collapsed {
            self.sync_preview(p, cx);
        }
        cx.notify();
    }

    fn activate_pane(&mut self, p: usize, cx: &mut Context<Self>) {
        let tab = self.panes[p].tab();
        if p < self.layout.count() && tab.restore.is_some() && tab.revision == 0 {
            self.load(tab.id, Load::Restore, cx);
        } else {
            self.sync_preview(p, cx);
        }
    }

    fn sync_preview(&mut self, p: usize, cx: &mut Context<Self>) {
        let pane = &mut self.panes[p];
        let visible = p < self.layout.count() && pane.preview_height != PreviewHeight::Collapsed;
        let tab = pane.tab_mut();
        if !visible {
            tab.preview_task = None;
            return;
        }
        if tab.preview.is_some() || tab.preview_task.is_some() {
            return;
        }
        let Some(entry) = tab.preview_index.and_then(|i| tab.entries.get(i)) else {
            return;
        };
        let path = entry.path.clone();
        let id = tab.id;
        // Keeping the task on the tab cancels its pending update when the target changes.
        tab.preview_task = Some(cx.spawn(async move |this, cx| {
            let preview = cx
                .background_spawn(async move { files::preview(&path).map_err(|e| e.to_string()) })
                .await;
            let _ = this.update(cx, |deck, cx| {
                if let Some(tab) = deck.tab_by_id(id) {
                    tab.preview = Some(preview);
                    cx.notify();
                }
            });
        }));
    }
    pub fn activate(&mut self, p: usize, path: PathBuf, dir: bool, cx: &mut Context<Self>) {
        self.focused = p;
        if dir {
            self.navigate(p, path, cx);
        } else {
            self.operation(None, Some("notice.opened"), move || open::that(path), cx);
        }
    }
    pub fn open_with(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.operation(None, None, move || crate::platform::open_with(&path), cx);
    }
    pub fn open_in_terminal(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.operation(
            None,
            None,
            move || crate::platform::open_in_terminal(&path),
            cx,
        );
    }
    pub fn copy_path(&mut self, path: &Path, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
        self.notice = t!("notice.path_copied").into();
        cx.notify();
    }
    pub fn confirm_delete(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let owner = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let owner = owner.clone();
            let target = path.clone();
            dialog
                .confirm()
                .title(SharedString::from(t!("menu.delete")))
                .description(SharedString::from(t!(
                    "dialog.trash_item",
                    path = path.display()
                )))
                .cancel_text(t!("dialog.cancel"))
                .ok_text(t!("dialog.move_to_trash"))
                .on_ok(move |_, _, cx| {
                    let path = target.clone();
                    owner.update(cx, |deck, cx| {
                        deck.operation(
                            Some(Change::Delete(path.clone())),
                            Some("notice.trashed"),
                            move || crate::platform::move_to_trash(&path),
                            cx,
                        )
                    });
                    true
                })
        });
    }
    fn clipboard(&mut self) -> Result<&mut arboard::Clipboard, arboard::Error> {
        if self.clipboard.is_none() {
            self.clipboard = Some(arboard::Clipboard::new()?);
        }
        Ok(self.clipboard.as_mut().unwrap())
    }
    pub fn copy(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.notice = match self.clipboard().and_then(|c| c.set().file_list(&[path])) {
            Ok(()) => t!("notice.copied").into(),
            Err(e) => e.to_string(),
        };
        cx.notify();
    }
    pub fn paste(&mut self, p: usize, cx: &mut Context<Self>) {
        self.focused = p;
        self.paste_into(self.panes[p].tab().path.clone(), cx);
    }
    pub fn paste_into(&mut self, dest: PathBuf, cx: &mut Context<Self>) {
        match self.clipboard().and_then(|c| c.get().file_list()) {
            Ok(paths) if !paths.is_empty() => {
                self.notice = t!("notice.copying").into();
                self.operation(
                    Some(Change::Contents(dest.clone())),
                    Some("notice.copy_done"),
                    move || {
                        for path in paths {
                            files::paste(&path, &dest)?;
                        }
                        Ok(())
                    },
                    cx,
                );
            }
            _ => {
                self.notice = t!("notice.clipboard_empty").into();
            }
        }
        cx.notify();
    }
    pub fn move_entry(&mut self, from: &Path, dest: &Path, cx: &mut Context<Self>) {
        let Some(name) = from.file_name() else {
            return;
        };
        let to = dest.join(name);
        let from = from.to_owned();
        self.operation(
            Some(Change::Rename {
                from: from.clone(),
                to: to.clone(),
            }),
            None,
            move || files::move_entry(&from, &to),
            cx,
        );
    }
    fn operation(
        &mut self,
        changed: Option<Change>,
        success: Option<&'static str>,
        run: impl FnOnce() -> io::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let work = cx.background_spawn(async move { run() });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |deck, cx| {
                let succeeded = result.is_ok();
                deck.notice = result
                    .err()
                    .map(|e| t!("notice.operation_failed", error = e).into_owned())
                    .unwrap_or_else(|| success.map(|key| t!(key).into_owned()).unwrap_or_default());
                if let Some(change) = changed {
                    deck.refresh_changed(change, succeeded, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn refresh_changed(&mut self, change: Change, succeeded: bool, cx: &mut Context<Self>) {
        let (parent, destination) = match &change {
            Change::Contents(dir) => (dir.as_path(), None),
            Change::Delete(from) => (from.parent().unwrap_or(from), None),
            Change::Rename { from, to } => (
                from.parent().unwrap_or(from),
                to.parent().filter(|dir| Some(*dir) != from.parent()),
            ),
        };
        let mut reload = Vec::new();
        for tab in self.panes.iter_mut().flat_map(|pane| &mut pane.tabs) {
            // A folder drop also changes the folder's timestamp and preview in its parent.
            if tab.path == parent
                || destination.is_some_and(|dir| tab.path == dir || dir.parent() == Some(&tab.path))
            {
                reload.push(tab.id);
            } else if succeeded {
                match &change {
                    Change::Rename { from, to } if rebase(&mut tab.path, from, to) => {
                        reload.push(tab.id)
                    }
                    Change::Delete(path) if tab.path.starts_with(path) => {
                        tab.path = parent.to_owned();
                        tab.scroll = UniformListScrollHandle::new();
                        reload.push(tab.id);
                    }
                    _ => {}
                }
            }
        }
        if let Change::Rename { from, to } = &change
            && succeeded
        {
            let paths = self
                .places
                .favorites
                .iter_mut()
                .chain(
                    self.places
                        .groups
                        .iter_mut()
                        .flat_map(|group| &mut group.paths),
                )
                .chain(self.places.visits.iter_mut().map(|visit| &mut visit.path));
            for path in paths {
                rebase(path, from, to);
            }
            self.persist();
        }
        for id in reload {
            if destination.is_some()
                && let Some(tab) = self.tab_by_id(id)
            {
                tab.restore = Some(Selection::capture(tab));
                self.load(id, Load::Restore, cx);
            } else {
                self.load(id, Load::Read, cx);
            }
        }
    }

    pub fn edit_place(
        &mut self,
        place: &SidebarPlace,
        action: PlaceAction,
        cx: &mut Context<Self>,
    ) {
        if self.can_save {
            let mut updated = self.places.clone();
            updated.edit(place, action);
            match updated.save() {
                Ok(()) => self.places = updated,
                Err(e) => self.notice = t!("notice.sidebar_save", error = e).into_owned(),
            }
        } else {
            self.notice = t!("notice.cannot_save_sidebar").into();
        }
        cx.notify();
    }

    pub fn pin(&mut self, group: Option<usize>, cx: &mut Context<Self>) {
        let path = self.panes[self.focused].tab().path.clone();
        let paths = match group {
            None => &mut self.places.favorites,
            Some(i) => &mut self.places.groups[i].paths,
        };
        if !paths.contains(&path) {
            paths.push(path);
            self.persist();
        }
        cx.notify();
    }
    pub fn prompt(&mut self, p: usize, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        self.focused = p;
        let parent = self.panes[p].tab().path.clone();
        self.prompt_in(p, edit, parent, window, cx);
    }
    pub fn prompt_in(
        &mut self,
        p: usize,
        edit: Edit,
        parent: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, initial) = match &edit {
            Edit::Path => (t!("dialog.go_to"), parent.display().to_string()),
            Edit::File => (t!("dialog.new_file"), String::new()),
            Edit::Folder => (t!("dialog.new_folder"), String::new()),
            Edit::Rename(path) => (t!("dialog.rename"), files::label(path)),
            Edit::Group => (t!("sidebar.new_group"), String::new()),
        };
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(initial, window, cx);
            state.select_all(window, cx);
            state
        });
        let entity = cx.entity();
        let first = Cell::new(true);
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            let (entity, input, edit, parent) =
                (entity.clone(), input.clone(), edit.clone(), parent.clone());
            dialog
                .confirm()
                .title(SharedString::from(title.clone()))
                .child(Input::new(&input))
                .cancel_text(t!("dialog.cancel"))
                .ok_text(t!("dialog.ok"))
                .on_ok(move |_, _, cx| {
                    let name = input.read(cx).value().to_string();
                    if name.is_empty() {
                        return false;
                    }
                    entity.update(cx, |deck, cx| {
                        deck.apply_edit(p, edit.clone(), parent.clone(), name, cx)
                    });
                    true
                })
        });
        cx.notify();
    }
    fn apply_edit(
        &mut self,
        p: usize,
        edit: Edit,
        parent: PathBuf,
        name: String,
        cx: &mut Context<Self>,
    ) {
        match edit {
            Edit::Path => {
                let path = Path::new(&name);
                let dest = path
                    .strip_prefix("~")
                    .ok()
                    .and_then(|tail| dirs::home_dir().map(|home| home.join(tail)))
                    .unwrap_or_else(|| parent.join(path));
                self.navigate(p, dest, cx);
            }
            Edit::Group => {
                if let Some(i) = self.places.groups.iter().position(|g| g.name == name) {
                    self.pin(Some(i), cx);
                } else {
                    self.places.groups.push(Group {
                        name,
                        paths: vec![parent],
                    });
                    self.persist();
                }
            }
            _ => {
                let to = match files::child_path(&parent, &name) {
                    Ok(to) => to,
                    Err(e) => {
                        self.notice = e.to_string();
                        cx.notify();
                        return;
                    }
                };
                let change = match &edit {
                    Edit::Rename(from) => Change::Rename {
                        from: from.clone(),
                        to: to.clone(),
                    },
                    _ => Change::Contents(parent),
                };
                self.operation(
                    Some(change),
                    Some("notice.done"),
                    move || match edit {
                        Edit::File => fs::File::create_new(to).map(drop),
                        Edit::Folder => fs::create_dir(to),
                        Edit::Rename(from) if from != to => renamore::rename_exclusive(from, to),
                        _ => Ok(()),
                    },
                    cx,
                );
            }
        }
        cx.notify();
    }
}

fn rebase(path: &mut PathBuf, from: &Path, to: &Path) -> bool {
    let Ok(tail) = path.strip_prefix(from) else {
        return false;
    };
    *path = if tail.as_os_str().is_empty() {
        to.to_owned()
    } else {
        to.join(tail)
    };
    true
}
