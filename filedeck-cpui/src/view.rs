mod list;
mod menus;
mod navigation;
mod palette;
mod preview;
pub(crate) mod sidebar;
use super::*;
use cpui::{Align, Color, FontKind, IconName as Icon, Key, Response, Shortcut};
use filedeck_core::{
    app::{Pane, PreviewState, Tab},
    files::Entry,
};
pub use palette::Palette;
use std::collections::HashMap;

#[derive(Default)]
pub struct PaneUi {
    height: f32,
    base: Option<[f32; 4]>,
    hover: Option<usize>,
    address: String,
    edit_address: bool,
    focus_address: bool,
    shown: Option<TabId>,
    pub reveal: Option<usize>,
    pub scroll: HashMap<TabId, (usize, f32)>,
    columns: usize,
    page: usize,
    active: Option<TabId>,
    marquee: Option<list::Marquee>,
}
pub struct Edit {
    id: TabId,
    path: PathBuf,
    text: String,
    end: usize,
    focus: bool,
}
impl Edit {
    pub fn new(id: TabId, path: PathBuf, dir: bool) -> Self {
        let text = files::label(&path);
        let end = if dir {
            text.len()
        } else {
            path.file_stem()
                .and_then(|s| s.to_str())
                .map_or(text.len(), str::len)
        };
        Self {
            id,
            path,
            text,
            end,
            focus: true,
        }
    }
}
#[derive(Default)]
pub struct State {
    pub sidebar: f32,
    pub panes: [PaneUi; 4],
    pub media: media::Media,
    pub edit: Option<Edit>,
    pub apps: Option<(PathBuf, Option<open_with::Applications>)>,
    drag: Option<(String, f32, f32)>,
    hovered: Option<usize>,
}
impl State {
    pub fn new(sidebar: f32) -> Self {
        Self {
            sidebar,
            ..Default::default()
        }
    }
}
struct Frame<'a> {
    d: &'a Deck,
    s: State,
    c: Palette,
    next: Option<(PaneIndex, Action)>,
    splits: Vec<(&'static str, f32)>,
    sizes: Vec<(PaneIndex, PreviewState)>,
    blocked: bool,
}
struct TabDrag(PaneIndex, TabId, String);
struct FileDrag(Vec<PathBuf>);
fn tool(ui: &mut Ui<'_>, icon: Icon, hint: impl std::fmt::Display) -> Response {
    ui.button("")
        .small()
        .ghost()
        .icon(icon)
        .tooltip(hint)
        .response()
}
fn label(col: Column) -> std::borrow::Cow<'static, str> {
    match col {
        Column::Name => t!("column.name"),
        Column::Kind => t!("column.kind"),
        Column::Modified => t!("column.modified"),
        Column::Size => t!("column.size"),
    }
}
fn items(n: usize) -> String {
    if n == 1 {
        t!("preview.one_item").into_owned()
    } else {
        t!("preview.items", count = n).into_owned()
    }
}
impl Deck {
    pub fn view(&mut self, ui: &mut Ui<'_>, c: Palette) -> Option<(PaneIndex, Action)> {
        let s = std::mem::take(&mut self.state);
        let sidebar = s.sidebar;
        let mut frame = Frame {
            d: self,
            s,
            c,
            next: None,
            splits: vec![],
            sizes: vec![],
            blocked: self.dialog.is_some(),
        };
        frame.draw(ui);
        let Frame {
            s,
            next,
            splits,
            sizes,
            ..
        } = frame;
        self.state = s;
        if sidebar != self.state.sidebar || !splits.is_empty() || !sizes.is_empty() {
            self.dirty();
            ui.request_repaint();
        }
        for (key, r) in splits {
            self.workspace.splits.insert(key.into(), r);
        }
        for (p, size) in sizes {
            self.workspace[p].preview = size;
        }
        if self.dialog.is_some() { None } else { next }
    }
}
impl Frame<'_> {
    fn do_it(&mut self, p: PaneIndex, a: Action) {
        self.next = Some((p, a));
    }
    fn draw(&mut self, ui: &mut Ui<'_>) {
        let (w, h) = ui.window_size();
        let c = self.c;
        let p = self.d.workspace.focused;
        if !self.blocked && ui.shortcut_pressed(Shortcut::command('l')) {
            self.s.panes[p.0].focus_address = true;
        }
        if self.s.edit.is_some() && !self.blocked && ui.take_key(Key::Escape) {
            self.s.edit = None;
            ui.clear_focus();
            self.blocked = true;
        }
        let gap = c.gap();
        let cols = if matches!(self.d.workspace.layout, Layout::Side | Layout::Quad) {
            2.
        } else {
            1.
        };
        let max = (w - 300. * cols - gap * 3.).max(152.);
        let left = self.s.sidebar.clamp(152., max) - gap;
        let height = h - 2. * gap;
        ui.row().fill().bg(c.frame).p(gap).children(|ui| {
            ui.column()
                .w(left)
                .h_fill()
                .rounded(c.radius())
                .overflow_hidden()
                .bg(if c.modern { c.canvas } else { c.rail })
                .children(|ui| self.sidebar(ui));
            if let Some(size) = self.divider(ui, "sidebar", false, left + gap, 196.) {
                self.s.sidebar = size.clamp(152., max);
            }
            let width = w - left - 3. * gap;
            ui.column()
                .fill()
                .children(|ui| match self.d.workspace.layout {
                    Layout::Single => self.pane(ui, LEFT, width, height),
                    Layout::Side => self.pair(ui, "side", 0, width, height),
                    mode => {
                        let key = if mode == Layout::Stack {
                            "stack"
                        } else {
                            "quad"
                        };
                        let space = height - gap;
                        let top = self.split(key, space, 215.);
                        if mode == Layout::Stack {
                            self.pane(ui, LEFT, width, top)
                        } else {
                            self.pair(ui, "upper", 0, width, top)
                        }
                        if let Some(v) = self.divider(ui, key, true, top, space / 2.) {
                            self.splits.push((key, (v / space).clamp(0.05, 0.95)));
                        }
                        if mode == Layout::Stack {
                            self.pane(ui, PaneIndex(1), width, space - top)
                        } else {
                            self.pair(ui, "lower", 2, width, space - top)
                        }
                    }
                });
        });
        if ui.is_dragging() {
            let name = ui
                .drag_payload::<TabDrag>()
                .map(|d| d.2.clone())
                .or_else(|| {
                    ui.drag_payload::<FileDrag>().map(|d| {
                        if d.0.len() == 1 {
                            files::label(&d.0[0])
                        } else {
                            items(d.0.len())
                        }
                    })
                });
            if let Some(name) = name {
                ui.drag_preview(|ui| {
                    ui.row()
                        .p(7)
                        .rounded(5)
                        .border(1, c.accent)
                        .bg(c.rail)
                        .children(|ui| {
                            ui.text(name);
                        });
                });
            }
        }
        if !self.blocked
            && self.next.is_none()
            && self.s.edit.is_none()
            && !self
                .s
                .panes
                .iter()
                .any(|s| s.edit_address || s.focus_address)
            && !ui.is_dragging()
            && let Some(action) = self.shortcut(ui)
        {
            self.do_it(p, action);
        }
        if let Some((_, action)) = &self.next
            && !matches!(action, Action::Focus | Action::Box(_))
        {
            ui.clear_focus();
            self.s.edit = None;
            for pane in &mut self.s.panes {
                pane.edit_address = false;
                pane.focus_address = false;
            }
        }
        if !ui.input().down {
            self.s.drag = None;
        }
    }
    fn split(&self, key: &str, space: f32, min: f32) -> f32 {
        let min = min.min(space / 2.);
        (space * self.d.workspace.splits.get(key).copied().unwrap_or(0.5)).clamp(min, space - min)
    }
    fn pair(&mut self, ui: &mut Ui<'_>, key: &'static str, i: usize, width: f32, h: f32) {
        let space = width - self.c.gap();
        let left = self.split(key, space, 300.);
        ui.row().w_fill().h(h).children(|ui| {
            self.pane(ui, PaneIndex(i), left, h);
            if let Some(v) = self.divider(ui, key, false, left, space / 2.) {
                self.splits.push((key, (v / space).clamp(0.05, 0.95)));
            }
            self.pane(ui, PaneIndex(i + 1), space - left, h);
        });
    }
    fn drag(
        &mut self,
        ui: &mut Ui<'_>,
        r: &Response,
        key: &str,
        y: bool,
        value: f32,
    ) -> Option<f32> {
        let pos = ui.input().pointer.map(|a| if y { a.1 } else { a.0 })?;
        if r.hovered() && ui.input().pressed && !self.blocked {
            self.s.drag = Some((key.into(), pos, value));
        }
        if let Some((id, start, old)) = &self.s.drag
            && id == key
            && (ui.input().down || ui.input().released)
            && pos != *start
        {
            return Some(old + pos - start);
        }
        None
    }
    fn divider(
        &mut self,
        ui: &mut Ui<'_>,
        key: &str,
        y: bool,
        value: f32,
        reset: f32,
    ) -> Option<f32> {
        let c = self.c;
        let bar = ui
            .row()
            .items_center()
            .justify_center()
            .hover(|s| s.bg(c.line));
        let bar = if y {
            bar.w_fill().h(c.gap())
        } else {
            bar.w(c.gap()).h_fill()
        };
        let (_, r) = bar.children_with_response(|ui| {
            if key.starts_with("preview") {
                let (width, height) = if y {
                    (40., c.gap().min(3.))
                } else {
                    (c.gap().min(3.), 40.)
                };
                ui.row()
                    .w(width)
                    .h(height)
                    .rounded_full()
                    .bg(c.muted)
                    .children(|_| {});
            }
        });
        if r.double_clicked() {
            Some(reset)
        } else {
            self.drag(ui, &r, key, y, value)
        }
    }
    fn pane(&mut self, ui: &mut Ui<'_>, p: PaneIndex, width: f32, height: f32) {
        let c = self.c;
        let pane = &self.d.workspace[p];
        let tab = pane.tab();
        let pos = pane
            .preview_position
            .unwrap_or(self.d.settings.preview_position);
        let expanded = pane.preview.expanded && tab.location != Location::Computer;
        let side = pos == PreviewPosition::Right;
        let size = if side {
            pane.preview
                .width
                .unwrap_or(width * 0.36)
                .min((width - 226.).max(48.))
        } else {
            pane.preview
                .height
                .unwrap_or(height * 0.32)
                .min((height - 180.).max(48.))
        };
        let list_width = width - if expanded && side { size + c.gap() } else { 0. };
        ui.key(p.0, |ui| {
            let (_, panel) = ui
                .column()
                .w(width)
                .h(height)
                .rounded(c.radius())
                .overflow_hidden()
                .bg(c.canvas)
                .children_with_response(|ui| {
                    self.tabs(ui, p, pane, width);
                    self.address(ui, p, tab, width);
                    let body = if side { ui.row() } else { ui.column() };
                    body.fill().children(|ui| {
                        ui.column().fill().overflow_hidden().children(|ui| {
                            #[cfg(windows)]
                            if tab.location == Location::Computer {
                                self.computer(ui, p);
                                return;
                            }
                            self.files(ui, p, tab, list_width);
                            if c.modern {
                                self.status(ui, tab);
                            }
                        });
                        if expanded {
                            let key = format!("preview{}", p.0);
                            if let Some(v) = self.divider(
                                ui,
                                &key,
                                !side,
                                -size,
                                if side { -width * 0.36 } else { -height * 0.32 },
                            ) {
                                self.resize(p, side, -v);
                            }
                            self.preview(ui, p, tab, size, side);
                        }
                    });
                });
            if panel.clicked() && self.next.is_none() && !self.blocked {
                self.do_it(p, Action::Focus);
            }
            if let Some(TabDrag(from, id, _)) = ui.drop_target::<TabDrag>(&panel).drop() {
                self.do_it(p, Action::MoveTab(from, id));
            }
        });
    }
    fn shortcut(&self, ui: &Ui<'_>) -> Option<Action> {
        let p = self.d.workspace.focused;
        let pane = &self.d.workspace[p];
        let tab = pane.tab();
        let cmd = |key: char| ui.shortcut_pressed(Shortcut::command(key));
        let key = |k| ui.key_pressed(k);
        if cmd('t') {
            return Some(Action::NewTab(self.d.new_tab.clone()));
        }
        if cmd('w') {
            return Some(Action::Close(pane.active, CloseTabs::One));
        }
        if key(Key::F5) {
            return Some(Action::Refresh);
        }
        #[cfg(windows)]
        if tab.location == Location::Computer {
            let drives = &self.d.computer.drives;
            let index = drives
                .keys()
                .position(|&letter| Some(letter) == tab.selected_drive);
            let last = drives.len().saturating_sub(1);
            if key(Key::Escape) {
                return Some(Action::SelectDrive(None));
            }
            if key(Key::Enter) {
                let letter = tab.selected_drive.filter(|l| drives.contains_key(l))?;
                return Some(Action::Go(PathBuf::from(format!(r"{letter}:\"))));
            }
            let i = if key(Key::Down) || key(Key::Right) {
                index.map_or(0, |i| (i + 1).min(last))
            } else if key(Key::Up) || key(Key::Left) {
                index.map_or(last, |i| i.saturating_sub(1))
            } else if key(Key::Home) {
                0
            } else if key(Key::End) {
                last
            } else {
                return None;
            };
            return Some(Action::SelectDrive(drives.keys().nth(i).copied()));
        }
        for (k, mode) in [
            ('1', ViewMode::Icons),
            ('2', ViewMode::List),
            ('3', ViewMode::Compact),
        ] {
            if cmd(k) {
                return Some(Action::View(FileView { mode, ..tab.view }));
            }
        }
        if tab.view.mode == ViewMode::Icons
            && (cmd('0')
                || cmd('=')
                || cmd('+')
                || cmd('-')
                || ui.shortcut_pressed(Shortcut::command('=').shift()))
        {
            let icon_size = if cmd('0') {
                IconSize::Medium
            } else {
                tab.view.icon_size.step(if cmd('-') { -1 } else { 1 })
            };
            return Some(Action::View(FileView {
                icon_size,
                ..tab.view
            }));
        }
        if key(Key::Delete)
            || cfg!(target_os = "macos") && ui.input().command && key(Key::Backspace)
        {
            return (!tab.selected.is_empty())
                .then(|| Action::Dialog(Dialog::Trash(tab.selected_paths())));
        }
        if key(Key::Backspace) {
            return Some(Action::Parent);
        }
        if key(Key::Escape) {
            return Some(Action::Select(Select::Clear));
        }
        if key(Key::SelectAll) || cmd('a') {
            return Some(Action::Select(Select::All));
        }
        if key(Key::Copy) || cmd('c') {
            return Some(Action::Put(tab.selected_paths(), ClipboardAction::Copy));
        }
        if key(Key::Cut) || cmd('x') {
            return Some(Action::Put(tab.selected_paths(), ClipboardAction::Cut));
        }
        if cmd('v') {
            return Some(Action::Paste(tab.location.folder()?.to_path_buf()));
        }
        let lead = tab.selected.lead();
        if tab.selected.len() == 1 {
            if key(Key::Enter) {
                return lead.map(Action::Open);
            }
            if key(Key::F2) {
                let e = tab.entries.get(lead?)?;
                return Some(Action::Edit(e.path.clone(), e.dir));
            }
        }
        let last = tab.entries.len().checked_sub(1)?;
        let state = &self.s.panes[p.0];
        let cols = state.columns.max(1);
        let i = lead.unwrap_or(0);
        let end = if key(Key::Home) {
            0
        } else if key(Key::End) {
            last
        } else if key(Key::Down) {
            if lead.is_some() && i / cols < last / cols {
                (i + cols).min(last)
            } else {
                i
            }
        } else if key(Key::Up) {
            i.saturating_sub(cols)
        } else if key(Key::PageUp) {
            i.saturating_sub(state.page)
        } else if key(Key::PageDown) {
            if lead.is_none() {
                0
            } else {
                (i + state.page).min(last)
            }
        } else if tab.view.mode != ViewMode::List && key(Key::Left) {
            i.saturating_sub(1)
        } else if tab.view.mode != ViewMode::List && key(Key::Right) {
            if lead.is_none() { 0 } else { (i + 1).min(last) }
        } else {
            return None;
        };
        Some(Action::Select(if ui.input().shift {
            Select::Range {
                end,
                additive: false,
            }
        } else {
            Select::Only(end)
        }))
    }
}
