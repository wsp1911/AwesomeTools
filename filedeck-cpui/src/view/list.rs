use super::*;
use chrono::{DateTime, Datelike, Local};
use cpui::Font;
use filedeck_core::app::operations::can_move_to;

pub(super) struct Marquee {
    start: (f32, f32),
    original: Rows,
    add: bool,
}
const MIN: [f32; 4] = [54., 28., 40., 32.];
const FIELDS: [Column; 4] = [Column::Name, Column::Kind, Column::Modified, Column::Size];

#[derive(Clone, Copy)]
struct Grid {
    width: f32,
    row: f32,
    cols: usize,
    cells: [f32; 4],
    tagged: bool,
    year: i32,
}
impl Grid {
    fn new(pane: &Pane, width: f32, c: Palette, side: bool) -> Self {
        let tab = pane.tab();
        let extra = ((c.files - 13.).max(0.) * 1.5).ceil();
        let fit = |w: f32| (((width - 16.) / w).floor() as usize).max(1);
        let tagged = matches!(tab.location, Location::Tag(_));
        let (cols, h) = match tab.view.mode {
            ViewMode::List => (1, if c.modern { 30. } else { 28. }),
            ViewMode::Compact => (fit(184.), 26.),
            ViewMode::Icons => {
                let e = tab.view.icon_size.edge();
                (fit((e + 32.).max(80.)), e + 52. + extra)
            }
        };
        let free = (width - 48. - MIN.iter().sum::<f32>()).max(0.);
        let cells = if let Some([a, b, d]) = pane.column_splits {
            let shares = [a, b - a, d - b, 1. - d];
            std::array::from_fn(|i| MIN[i] + free * shares[i])
        } else {
            let mut x = [
                0.,
                width * 0.115,
                (150. + extra * 8.).min(width * if side { 0.32 } else { 0.44 }),
                width * 0.14,
            ];
            let mut remaining = free;
            for i in [3, 1, 2] {
                let add = (x[i] - MIN[i]).clamp(0., remaining);
                x[i] = MIN[i] + add;
                remaining -= add;
            }
            x[0] = MIN[0] + remaining;
            x
        };
        Self {
            width,
            row: h + extra + if tagged { 17. + extra } else { 0. },
            cols,
            cells,
            tagged,
            year: Local::now().year(),
        }
    }
    fn splits(self, i: usize, dx: f32) -> [f32; 3] {
        let mut sum = 0.;
        let extra: [f32; 4] = std::array::from_fn(|j| {
            sum += self.cells[j] - MIN[j];
            sum
        });
        let x = (extra[i] + dx).clamp(0., sum);
        std::array::from_fn(|j| {
            let v = if j < i {
                x.min(extra[j])
            } else if j > i {
                x.max(extra[j])
            } else {
                x
            };
            v / sum.max(1.)
        })
    }
}

impl Frame<'_> {
    fn header(&mut self, ui: &mut Ui<'_>, p: PaneIndex, tab: &Tab, g: Grid) {
        let c = self.c;
        let selection = (!c.modern && tab.selected.len() > 1)
            .then(|| t!("file.selected", count = tab.selected.len()));
        let arrow = if tab.sort.reverse {
            Icon::ArrowDown
        } else {
            Icon::ArrowUp
        };
        ui.row()
            .w_fill()
            .h(26. + (c.files - 13.).max(0.))
            .px(12)
            .items_center()
            .bg(if c.modern { c.canvas } else { c.rail })
            .children(|ui| {
                if tab.view.mode == ViewMode::List {
                    for (i, col) in FIELDS.into_iter().enumerate() {
                        let cell = ui
                            .row()
                            .w(g.cells[i])
                            .h_fill()
                            .gap(3)
                            .items_center()
                            .overflow_hidden()
                            .hover(|s| s.bg(c.strip));
                        let cell = if col == Column::Size {
                            cell.justify_end()
                        } else {
                            cell
                        };
                        let (_, r) = cell.children_with_response(|ui| {
                            let name = if col == Column::Name {
                                selection.clone().unwrap_or_else(|| label(col))
                            } else {
                                label(col)
                            };
                            ui.text(name)
                                .text_size(c.files - 1.)
                                .text_color(c.muted)
                                .font_medium()
                                .truncate();
                            if col == tab.sort.column {
                                ui.icon(arrow).size(12).text_color(c.accent);
                            }
                        });
                        if r.clicked() {
                            self.do_it(p, Action::Sort(col));
                        }
                        if i < 3 {
                            let (_, divider) = ui
                                .row()
                                .w(8)
                                .h_fill()
                                .justify_center()
                                .items_center()
                                .hover(|s| s.bg(c.line))
                                .children_with_response(|_| {});
                            let key = format!("col{}-{i}", p.0);
                            if divider.double_clicked() {
                                self.do_it(p, Action::Columns(None));
                            } else if let Some(delta) = self.drag(ui, &divider, &key, false, 0.) {
                                let base = *self.s.panes[p.0].base.get_or_insert(g.cells);
                                self.do_it(
                                    p,
                                    Action::Columns(Some(
                                        Grid { cells: base, ..g }.splits(i, delta),
                                    )),
                                );
                            }
                        }
                    }
                    if !ui.input().down {
                        self.s.panes[p.0].base = None;
                    }
                } else {
                    let button = ui
                        .button(label(tab.sort.column))
                        .small()
                        .ghost()
                        .icon(Icon::ChevronDown)
                        .tooltip(t!("view.sort"))
                        .response();
                    ui.dropdown_menu(&button).children(|ui| {
                        for col in FIELDS {
                            if ui
                                .menu_item(label(col))
                                .checked(col == tab.sort.column)
                                .clicked()
                                && col != tab.sort.column
                            {
                                self.do_it(p, Action::Sort(col));
                            }
                        }
                    });
                    if tool(ui, arrow, t!("view.reverse")).clicked() {
                        self.do_it(p, Action::Sort(tab.sort.column));
                    }
                    if let Some(title) = selection {
                        ui.text(title).muted().text_size(11);
                    }
                    ui.spacer();
                    if tab.view.mode == ViewMode::Icons {
                        let names = [
                            t!("view.small"),
                            t!("view.medium"),
                            t!("view.large"),
                            t!("view.extra_large"),
                        ];
                        if g.width < 480. {
                            let trigger = ui
                                .button(&names[tab.view.icon_size as usize])
                                .small()
                                .ghost()
                                .icon(Icon::ChevronDown)
                                .tooltip(t!("view.size"))
                                .response();
                            ui.dropdown_menu(&trigger)
                                .children(|ui| self.icon_sizes(ui, p, tab));
                        } else {
                            for (size, name) in IconSize::ALL.into_iter().zip(names) {
                                let b = ui.button(name).small();
                                if (if tab.view.icon_size == size {
                                    b
                                } else {
                                    b.ghost()
                                })
                                .clicked()
                                {
                                    self.do_it(
                                        p,
                                        Action::View(FileView {
                                            icon_size: size,
                                            ..tab.view
                                        }),
                                    );
                                }
                            }
                        }
                    }
                }
            });
        ui.row().w_fill().h(1).bg(c.strip).children(|_| {});
    }
    pub(super) fn files(&mut self, ui: &mut Ui<'_>, p: PaneIndex, tab: &Tab, width: f32) {
        let c = self.c;
        let pane = &self.d.workspace[p];
        let side = pane.preview.expanded
            && pane
                .preview_position
                .unwrap_or(self.d.settings.preview_position)
                == PreviewPosition::Right;
        let g = Grid::new(pane, width, c, side);
        ui.column()
            .fill()
            .font(FontKind::Custom(1))
            .text_size(c.files)
            .children(|ui| {
                self.header(ui, p, tab, g);
                let (_, area) = ui
                    .stack()
                    .fill()
                    .overflow_hidden()
                    .children_with_response(|ui| {
                        if let Some((_, Some(image))) = &self.s.media.wallpaper
                            && let Some(bg) = &self.d.settings.appearance.background_image
                        {
                            ui.row()
                                .fill()
                                .opacity(bg.opacity as f32 / 100.)
                                .items_center()
                                .justify_center()
                                .children(|ui| {
                                    let (w, h) = image.size();
                                    let scale =
                                        (width / w as f32).max(self.s.panes[p.0].height / h as f32);
                                    ui.image(image).size(w as f32 * scale, h as f32 * scale);
                                });
                        }
                        if tab.entries.is_empty() || tab.is_loading() {
                            ui.column()
                                .fill()
                                .p(16)
                                .justify_center()
                                .items_center()
                                .children(|ui| {
                                    let text = if let Some(err) = &tab.error {
                                        t!("folder.error", error = err)
                                    } else if tab.is_loading() {
                                        t!("folder.loading")
                                    } else if g.tagged {
                                        t!("tags.empty")
                                    } else {
                                        t!("folder.empty")
                                    };
                                    ui.text(text).text_color(c.muted);
                                });
                        } else {
                            ui.key(
                                (
                                    tab.id,
                                    tab.location.folder(),
                                    tab.view.mode as usize,
                                    g.row as usize,
                                ),
                                |ui| self.rows(ui, p, tab, g),
                            );
                        }
                    });
                self.s.panes[p.0].height = area.rect().h;
                if tab.entries.is_empty() || tab.is_loading() {
                    if area.clicked() {
                        self.do_it(p, Action::Focus);
                    }
                    ui.context_menu(&area)
                        .children(|ui| self.blank_menu(ui, p, tab));
                    if let Some(path) = tab.location.folder() {
                        self.drop_files(ui, p, &area, path);
                    }
                    self.s.panes[p.0].shown = None;
                }
            });
    }
    fn rows(&mut self, ui: &mut Ui<'_>, p: PaneIndex, tab: &Tab, g: Grid) {
        let count = tab.entries.len().div_ceil(g.cols);
        let mut hit = false;
        let list = ui.list(count + 1).fill();
        let list = if tab.view.mode == ViewMode::Icons {
            list.estimated_row_height(g.row)
        } else {
            list.row_height(g.row)
        };
        let list = list.show(|ui, row| {
            if row == count {
                ui.row().w_fill().h(28).children(|_| {});
                return;
            }
            let gutter = if tab.view.mode == ViewMode::List {
                0
            } else {
                8
            };
            ui.row().w_fill().h(g.row).px(gutter).children(|ui| {
                for j in 0..g.cols {
                    let i = row * g.cols + j;
                    if i < tab.entries.len() {
                        hit |= self.cell(ui, p, tab, i, g);
                    } else {
                        ui.row().fill().children(|_| {});
                    }
                }
            });
        });
        let state = &mut self.s.panes[p.0];
        let old_cols = std::mem::replace(&mut state.columns, g.cols);
        state.page = ((list.rect().h / g.row).floor() as usize).max(1) * g.cols;
        let switched = state.shown.replace(tab.id) != Some(tab.id) || old_cols != g.cols;
        if let Some(i) = state.reveal.take() {
            ui.scroll_to_row(&list, i / g.cols);
        } else if switched {
            if let Some(&(top, offset)) = state.scroll.get(&tab.id) {
                ui.set_top_row(&list, (top / g.cols).min(count - 1), offset.min(g.row));
            }
        } else {
            let (top, y) = ui.top_row(&list);
            state.scroll.insert(tab.id, (top * g.cols, y));
        }
        if list.hovered()
            && tab.view.mode == ViewMode::Icons
            && ui.input().command
            && ui.input().scroll != 0.
        {
            let step = if ui.input().scroll > 0. { -1 } else { 1 };
            self.next = Some((
                p,
                Action::View(FileView {
                    icon_size: tab.view.icon_size.step(step),
                    ..tab.view
                }),
            ));
        }
        if !hit
            && list.hovered()
            && ui.input().pressed
            && !self.blocked
            && let Some((x, y)) = ui.input().pointer
        {
            state.marquee = Some(Marquee {
                start: (x, y + ui.scroll_offset(&list)),
                original: tab.selected.clone(),
                add: ui.input().command || ui.input().shift,
            });
        }
        if state.marquee.is_some() || ui.drag_payload::<FileDrag>().is_some() {
            let rect = list.rect();
            if let Some((x, y)) = ui.input().pointer
                && x >= rect.x
                && x <= rect.x + rect.w
                && y >= rect.y
                && y <= rect.y + rect.h
                && ui.input().down
            {
                let diff = if y < rect.y + 18. {
                    -12.
                } else if y > rect.y + rect.h - 18. {
                    12.
                } else {
                    0.
                };
                if diff != 0. {
                    ui.set_scroll_offset(&list, (ui.scroll_offset(&list) + diff).max(0.));
                    ui.request_repaint();
                }
            }
            if let Some(m) = state.marquee.take() {
                self.blocked = true;
                if ui.take_key(Key::Escape) {
                    self.next = Some((p, Action::Box(m.original)));
                } else if let Some((x, y)) = ui.input().pointer {
                    let offset = ui.scroll_offset(&list);
                    let (x0, y0) = m.start;
                    let (l, r) = (x.min(x0).max(rect.x), x.max(x0).min(rect.x + rect.w));
                    let (t, b) = ((y + offset).min(y0), (y + offset).max(y0));
                    let mut rows = if m.add {
                        m.original.clone()
                    } else {
                        Rows::default()
                    };
                    if r - l > 3. || b - t > 3. {
                        let start = (((t - rect.y) / g.row).floor() as usize).min(count);
                        let end = (((b - rect.y) / g.row).floor() as usize + 1).min(count);
                        let step = (rect.w - 16.) / g.cols as f32;
                        rows.extend(
                            (start * g.cols..(end * g.cols).min(tab.entries.len())).filter(|&i| {
                                let left = rect.x + 8. + (i % g.cols) as f32 * step;
                                r >= left && l < left + step
                            }),
                        );
                        let top = (t - offset).max(rect.y);
                        let bottom = (b - offset).min(rect.y + rect.h);
                        if bottom > top && r > l {
                            ui.overlay(cpui::Place::At(l, top))
                                .w(r - l)
                                .h(bottom - top)
                                .bg(self.c.focused)
                                .border(1, self.c.accent)
                                .opacity(0.55)
                                .children(|_| {});
                        }
                    }
                    self.next = Some((p, Action::Box(rows)));
                    if ui.input().down {
                        state.marquee = Some(m);
                    }
                }
            }
        }
        if !hit && list.secondary_clicked() {
            self.do_it(p, Action::Focus);
        }
        if !hit || !ui.input().secondary {
            ui.context_menu(&list)
                .children(|ui| self.blank_menu(ui, p, tab));
        }
        if let Some(path) = tab.location.folder() {
            self.drop_files(ui, p, &list, path);
        }
    }
    fn drop_files(&mut self, ui: &mut Ui<'_>, p: PaneIndex, row: &Response, path: &Path) {
        if let Some(FileDrag(paths)) = ui.drop_target::<FileDrag>(row).drop()
            && can_move_to(&paths, path)
        {
            self.do_it(
                p,
                Action::Run(Operation::Batch(paths, Batch::Move(path.into()))),
            );
        }
    }
    fn cell(&mut self, ui: &mut Ui<'_>, p: PaneIndex, tab: &Tab, i: usize, g: Grid) -> bool {
        let e = &tab.entries[i];
        let c = self.c;
        let selected = tab.selected.contains(i);
        let active = self.d.workspace.focused == p;
        let bg = if selected {
            c.selected(active)
        } else {
            Color { a: 0., ..c.canvas }
        };
        let mode = tab.view.mode;
        let (_, r) = ui
            .column()
            .fill()
            .bg(bg)
            .rounded(if mode == ViewMode::List { 0 } else { 5 })
            .hover(|s| s.bg(if selected { bg } else { c.strip }))
            .overflow_hidden()
            .justify_center()
            .children_with_response(|ui| {
                let (icon, tint) = c.glyph(e);
                let app = if cfg!(target_os = "macos") {
                    e.dir
                        && e.path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
                } else if cfg!(windows) {
                    matches!(e.extension.as_deref(), Some("EXE" | "LNK"))
                } else {
                    matches!(e.extension.as_deref(), Some("DESKTOP" | "APPIMAGE"))
                };
                if mode == ViewMode::Icons {
                    let edge = tab.view.icon_size.edge();
                    ui.row()
                        .w_fill()
                        .h(edge + 5.)
                        .items_center()
                        .justify_center()
                        .children(|ui| {
                            if e.dir && !app {
                                ui.image(self.s.media.folder(edge, tint)).size(edge, edge);
                            } else if let Some(bitmap) =
                                self.s.media.thumbnail(e, edge, &self.d.jobs, &ui.waker())
                            {
                                let (w, h) = bitmap.size();
                                let scale = edge / w.max(h) as f32;
                                ui.image(bitmap).size(w as f32 * scale, h as f32 * scale);
                            } else {
                                ui.icon(icon).size(edge).text_color(tint);
                            }
                            ui.row()
                                .absolute()
                                .bottom(2)
                                .right(6)
                                .gap(2)
                                .children(|ui| self.dots(ui, e));
                        });
                    ui.row()
                        .w_fill()
                        .px(4)
                        .items_center()
                        .justify_center()
                        .children(|ui| {
                            self.name(ui, p, tab, e, true, (g.width - 16.) / g.cols as f32 - 8.);
                        });
                } else {
                    let list = mode == ViewMode::List;
                    ui.row()
                        .w_fill()
                        .px(if list { 12 } else { 4 })
                        .gap(8)
                        .items_center()
                        .children(|ui| {
                            let area = if list {
                                ui.row().w(g.cells[0])
                            } else {
                                ui.row().w_fill()
                            };
                            area.items_center().gap(7).overflow_hidden().children(|ui| {
                                if app
                                    && let Some(bitmap) =
                                        self.s.media.thumbnail(e, 20., &self.d.jobs, &ui.waker())
                                {
                                    ui.image(bitmap).size(17, 17);
                                } else if e.dir {
                                    ui.image(self.s.media.folder(17., tint)).size(17, 17);
                                } else {
                                    ui.icon(icon).size(17).text_color(tint);
                                }
                                self.name(
                                    ui,
                                    p,
                                    tab,
                                    e,
                                    false,
                                    if list {
                                        g.cells[0] - 26.
                                    } else {
                                        (g.width - 16.) / g.cols as f32 - 36.
                                    },
                                );
                                self.dots(ui, e);
                            });
                            if list {
                                self.details(ui, e, g, selected && active);
                            }
                        });
                }
                if g.tagged
                    && let Some(parent) = e.path.parent()
                {
                    let origin = if e.unavailable {
                        t!("tags.unavailable", path = parent.display()).into_owned()
                    } else {
                        parent.display().to_string()
                    };
                    ui.row().px(12).w_fill().children(|ui| {
                        ui.text(&origin)
                            .w_fill()
                            .text_size(c.files - 2.)
                            .text_color(c.muted)
                            .truncate()
                            .tooltip(&origin);
                    });
                }
            });
        let gutter = tab.view.mode == ViewMode::List
            && ui.input().pointer.is_some_and(|a| a.0 < r.rect().x + 9.);
        if e.dir {
            self.drop_files(ui, p, &r, &e.path);
        }
        if !gutter {
            ui.drag_source(&r, || {
                FileDrag(if selected {
                    tab.selected_paths()
                } else {
                    vec![e.path.clone()]
                })
            });
            if r.double_clicked() {
                self.do_it(p, Action::Open(i));
            } else if r.clicked() || r.secondary_clicked() {
                let select = if r.secondary_clicked() {
                    Select::Press(i)
                } else if ui.input().shift {
                    Select::Range {
                        end: i,
                        additive: ui.input().command,
                    }
                } else if ui.input().command {
                    Select::Toggle(i)
                } else {
                    Select::Only(i)
                };
                self.do_it(p, Action::Select(select));
            }
        }
        ui.context_menu(&r)
            .children(|ui| self.entry_menu(ui, p, tab, i));
        r.hovered() && !gutter
    }
    fn name(
        &mut self,
        ui: &mut Ui<'_>,
        p: PaneIndex,
        tab: &Tab,
        e: &Entry,
        center: bool,
        width: f32,
    ) {
        if self
            .s
            .edit
            .as_ref()
            .is_some_and(|edit| edit.id == tab.id && edit.path == e.path)
        {
            self.rename(ui, p);
            return;
        }
        let font = Font::new(FontKind::Custom(1), self.c.files);
        if center {
            let clipped = ui.font_system().measure(font, &e.name) > width * 2.;
            let title = ui
                .text(&e.name)
                .text_color(self.c.ink)
                .w_fill()
                .line_clamp(2)
                .text_align(Align::Center);
            if clipped {
                title.tooltip(&e.name);
            }
            return;
        }
        let name = navigation::shorten(ui, &e.name, width, font);
        let title = ui.text(&name).text_color(self.c.ink).w_fill().truncate();
        if name != e.name {
            title.tooltip(&e.name);
        }
    }
    fn dots(&self, ui: &mut Ui<'_>, e: &Entry) {
        for tag in self.d.tags.for_path(&e.path) {
            ui.row()
                .w(6)
                .h(6)
                .rounded_full()
                .bg(palette::tag_color(tag))
                .children(|_| {});
        }
    }
    fn details(&self, ui: &mut Ui<'_>, e: &Entry, g: Grid, focused: bool) {
        let c = self.c;
        let size = c.files - 1.5;
        let ink = if focused { c.ink } else { c.meta };
        let kind = if e.dir {
            t!("file.folder")
        } else if let Some(ext) = &e.extension {
            ext.as_str().into()
        } else {
            t!("file.generic")
        };
        ui.text(&kind)
            .w(g.cells[1])
            .text_size(size)
            .text_color(ink)
            .truncate()
            .tooltip(&kind);
        let modified = e.modified.map(|time| (time, files::age(time)));
        let (_, date) = ui
            .row()
            .w(g.cells[2])
            .overflow_hidden()
            .gap(6)
            .items_center()
            .children_with_response(|ui| {
                if let Some((time, (age, tone))) = &modified {
                    let local = DateTime::<Local>::from(*time).naive_local();
                    let stamp = files::list_date(local, g.year);
                    let extra = ((c.files - 13.).max(0.) * 1.5).ceil();
                    ui.row()
                        .w(40. + extra * 2.)
                        .h(18. + extra)
                        .rounded(3)
                        .bg(if focused { c.focused } else { c.age[*tone] })
                        .items_center()
                        .justify_center()
                        .children(|ui| {
                            ui.text(age).text_size(c.files - 2.).text_color(c.ink);
                        });
                    ui.text(stamp)
                        .text_size(size)
                        .text_color(ink)
                        .tabular_nums(true)
                        .truncate()
                        .w_fill();
                }
            });
        if let Some((time, (age, _))) = modified {
            ui.tooltip(&date, format_args!("{age}  {}", files::full_date(time)));
        }
        let text = if e.dir {
            String::new()
        } else {
            e.size.map(files::size).unwrap_or_else(|| "—".into())
        };
        ui.text(&text)
            .w(g.cells[3])
            .text_align(Align::End)
            .truncate()
            .text_color(ink)
            .text_size(size)
            .tabular_nums(true)
            .tooltip(&text);
    }
}
