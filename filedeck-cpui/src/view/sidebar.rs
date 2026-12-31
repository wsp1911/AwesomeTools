use super::*;
use places::{DraggedEntry, Section};
pub(crate) fn place_icon(name: &str) -> Icon {
    match name {
        "house" => Icon::Home,
        "monitor" => Icon::Monitor,
        "download" => Icon::Download,
        "file-text" => Icon::FileText,
        "image" => Icon::Image,
        "music" => Icon::Music,
        "clapperboard" => Icon::Film,
        "hard-drive" => Icon::HardDrive,
        "cloud" => Icon::Cloud,
        "archive" => Icon::Archive,
        "book-open" => Icon::FileOpen,
        "code-xml" => Icon::Code,
        "terminal" => Icon::Terminal,
        "git-branch" => Icon::GitBranch,
        "layers" => Icon::Layers,
        "box" => Icon::Cube,
        "database" => Icon::Database,
        "briefcase" => Icon::Package,
        "camera" => Icon::Camera,
        "pen-tool" => Icon::PenTool,
        "gamepad-2" => Icon::Play,
        "heart" => Icon::Heart,
        "star" => Icon::Star,
        _ => Icon::Folder,
    }
}
fn layout_icon(layout: Layout) -> Icon {
    match layout {
        Layout::Single => Icon::SingleColumn,
        Layout::Side => Icon::SplitView,
        Layout::Stack => Icon::PanelBottom,
        Layout::Quad => Icon::Table,
    }
}
impl Frame<'_> {
    pub(super) fn sidebar(&mut self, ui: &mut Ui<'_>) {
        let c = self.c;
        let d = self.d;
        let p = d.workspace.focused;
        let folder = d.workspace.focused_tab().location.folder();
        if cfg!(any(target_os = "macos", windows)) {
            let inset = if cfg!(target_os = "macos") { 80. } else { 12. };
            ui.row()
                .w_fill()
                .h(c.tab_height())
                .items_center()
                .pl(inset)
                .drag_window()
                .children(|ui| {
                    ui.text("FileDeck")
                        .font_semibold()
                        .text_size(c.nav)
                        .font(FontKind::Custom(0));
                });
        }
        let visible: Vec<_> = d
            .places
            .section_order
            .iter()
            .enumerate()
            .filter(|(_, section)| match section {
                Section::Drives => d.settings.enabled(Toggle::Drives),
                Section::Frequent => d.settings.enabled(Toggle::Frequent),
                Section::Recent => d.settings.enabled(Toggle::Recent),
                Section::Tags => d.settings.enabled(Toggle::Tags) && d.tags.used().next().is_some(),
                _ => true,
            })
            .collect();
        let over = ui
            .input()
            .pointer
            .is_some_and(|(x, y)| x < self.s.sidebar && y < d.size.height - 45.);
        let (_, area) = ui
            .scroll()
            .fill()
            .font(FontKind::Custom(0))
            .text_size(c.nav)
            .children_with_response(|ui| {
                ui.column().w_fill().px(10).py(9).gap(13).children(|ui| {
                    for (i, &(index, section)) in visible.iter().enumerate() {
                        ui.key(index, |ui| {
                            ui.column().w_fill().children(|ui| {
                                let title = match section {
                                    Section::Drives => t!("sidebar.drives"),
                                    Section::Recent => t!("sidebar.recent"),
                                    Section::Frequent => t!("sidebar.frequent"),
                                    Section::Tags => t!("sidebar.tags"),
                                    Section::Favorites => t!("sidebar.favorites"),
                                    Section::Group(name) => name.as_str().into(),
                                };
                                let group = d.places.groups.iter().position(
                                    |g| matches!(section,Section::Group(n) if n==&g.name),
                                );
                                let (_, head) = ui
                                    .row()
                                    .w_fill()
                                    .h(26. + (c.nav - 13.).max(0.))
                                    .items_center()
                                    .children_with_response(|ui| {
                                        ui.text(title)
                                            .text_size(c.nav - 1.)
                                            .font_medium()
                                            .text_color(c.muted)
                                            .truncate()
                                            .w_fill();
                                        if self.s.hovered == Some(index) {
                                            if i > 0
                                                && tool(ui, Icon::ArrowUp, t!("sidebar.move_up"))
                                                    .clicked()
                                            {
                                                self.do_it(
                                                    p,
                                                    Action::Swap(index, visible[i - 1].0),
                                                );
                                            }
                                            if i + 1 < visible.len()
                                                && tool(
                                                    ui,
                                                    Icon::ArrowDown,
                                                    t!("sidebar.move_down"),
                                                )
                                                .clicked()
                                            {
                                                self.do_it(
                                                    p,
                                                    Action::Swap(index, visible[i + 1].0),
                                                );
                                            }
                                            if matches!(
                                                section,
                                                Section::Favorites | Section::Group(_)
                                            ) && let Some(path) = folder
                                                && tool(
                                                    ui,
                                                    Icon::Plus,
                                                    if group.is_some() {
                                                        t!("sidebar.add_to_group")
                                                    } else {
                                                        t!("sidebar.pin")
                                                    },
                                                )
                                                .clicked()
                                            {
                                                self.do_it(p, Action::Pin(group, path.into()));
                                            }
                                        }
                                        if *section == Section::Drives
                                            && tool(ui, Icon::Refresh, t!("sidebar.refresh_drives"))
                                                .clicked()
                                        {
                                            self.do_it(p, Action::Drives);
                                        }
                                    });
                                let hover = ui
                                    .input()
                                    .pointer
                                    .is_some_and(|(x, y)| contains(&head, x, y));
                                if hover && self.s.hovered != Some(index) {
                                    self.s.hovered = Some(index);
                                    ui.request_repaint();
                                }
                                if !hover && self.s.hovered == Some(index) {
                                    self.s.hovered = None;
                                    ui.request_repaint();
                                }
                                if let Section::Group(name) = section {
                                    ui.context_menu(&head).children(|ui| {
                                        if ui.menu_item(t!("sidebar.delete_group")).clicked() {
                                            self.do_it(
                                                p,
                                                Action::Place(
                                                    SidebarPlace::Group(name.clone()),
                                                    PlaceAction::Remove,
                                                ),
                                            );
                                        }
                                    });
                                }
                                match section {
                                    Section::Drives => {
                                        if d.drives.len() > 4 {
                                            ui.scroll()
                                                .w_fill()
                                                .h(184)
                                                .children(|ui| self.drives(ui, p));
                                        } else {
                                            self.drives(ui, p);
                                        }
                                    }
                                    Section::Frequent | Section::Recent => {
                                        let mut visits: Vec<_> = d.places.visits.iter().collect();
                                        if *section == Section::Frequent {
                                            visits.sort_by_key(|v| std::cmp::Reverse(v.count));
                                        }
                                        for visit in visits.into_iter().take(5) {
                                            self.place(ui, p, &visit.path, None);
                                        }
                                    }
                                    Section::Favorites => {
                                        if d.places.favorites.is_empty() {
                                            ui.text(t!("sidebar.no_favorites"))
                                                .text_size(c.nav - 1.)
                                                .muted();
                                        }
                                        for (j, path) in d.places.favorites.iter().enumerate() {
                                            self.place(
                                                ui,
                                                p,
                                                path,
                                                Some((j, SidebarPlace::Favorite(path.clone()))),
                                            );
                                        }
                                    }
                                    Section::Group(name) => {
                                        if let Some(g) = group {
                                            for (j, path) in
                                                d.places.groups[g].paths.iter().enumerate()
                                            {
                                                self.place(
                                                    ui,
                                                    p,
                                                    path,
                                                    Some((
                                                        j,
                                                        SidebarPlace::GroupEntry {
                                                            group: name.clone(),
                                                            path: path.clone(),
                                                        },
                                                    )),
                                                );
                                            }
                                        }
                                    }
                                    Section::Tags => {
                                        for (tag, n) in d.tags.used() {
                                            let (_, r) = ui
                                                .row()
                                                .w_fill()
                                                .h(30)
                                                .px(6)
                                                .gap(9)
                                                .items_center()
                                                .rounded(6)
                                                .hover(|s| s.bg(c.strip))
                                                .children_with_response(|ui| {
                                                    ui.row()
                                                        .w(9)
                                                        .h(9)
                                                        .rounded_full()
                                                        .bg(palette::tag_color(tag))
                                                        .children(|_| {});
                                                    ui.text(tag.label()).w_fill();
                                                    ui.text(n).text_size(11).muted();
                                                });
                                            if r.clicked() {
                                                self.do_it(p, Action::Tag(tag));
                                            }
                                            ui.context_menu(&r).children(|ui| {
                                                if ui.menu_item(t!("tags.clear_tag")).clicked() {
                                                    self.do_it(p, Action::Clear(tag));
                                                }
                                            });
                                        }
                                    }
                                }
                            })
                        });
                    }
                    if over
                        && ui
                            .button("")
                            .w_fill()
                            .icon(Icon::Plus)
                            .outline()
                            .disabled(folder.is_none())
                            .tooltip(t!("sidebar.new_group"))
                            .clicked()
                        && let Some(path) = folder
                    {
                        self.do_it(p, Action::Dialog(Dialog::group(path)));
                    }
                });
            });
        if ui.drag_payload::<DraggedEntry>().is_some()
            && let Some((x, y)) = ui.input().pointer
            && contains(&area, x, y)
        {
            let rect = area.rect();
            if y < rect.y + 18. || y > rect.y + rect.h - 18. {
                ui.set_scroll_offset(
                    &area,
                    (ui.scroll_offset(&area) + if y < rect.y + 18. { -12. } else { 12. }).max(0.),
                );
                ui.request_repaint();
            }
        }
        ui.row().w_fill().h(1).bg(c.strip).children(|_| {});
        ui.row()
            .w_fill()
            .h(42)
            .px(12)
            .gap(4)
            .items_center()
            .children(|ui| {
                if tool(ui, Icon::Settings, t!("settings.title")).clicked() {
                    self.do_it(p, Action::Settings);
                }
                let layout = d.workspace.layout;
                let trigger = tool(ui, layout_icon(layout), layout.name());
                ui.popover(&trigger).side(cpui::Side::Top).children(|ui| {
                    ui.row().gap(3).children(|ui| {
                        for l in [Layout::Single, Layout::Side, Layout::Stack, Layout::Quad] {
                            let b = ui.button("").small().icon(layout_icon(l)).tooltip(l.name());
                            if (if layout == l { b } else { b.ghost() }).clicked() {
                                self.do_it(p, Action::Layout(l));
                                ui.close_popover();
                            }
                        }
                    });
                });
                if c.modern {
                    ui.spacer();
                }
                if tool(ui, Icon::Search, t!("search.global")).clicked() {
                    self.do_it(p, Action::Search(None));
                }
            });
    }
    fn place(
        &mut self,
        ui: &mut Ui<'_>,
        p: PaneIndex,
        path: &Path,
        slot: Option<(usize, SidebarPlace)>,
    ) {
        let c = self.c;
        let active = self.d.workspace[p].tab().location.folder() == Some(path);
        let h = if c.modern { 30. } else { 28. } + (c.nav - 13.).max(0.);
        let (_, r) = ui
            .row()
            .w_fill()
            .h(h)
            .px(5)
            .gap(7)
            .items_center()
            .rounded(6)
            .bg(if active {
                c.focused
            } else {
                Color { a: 0., ..c.canvas }
            })
            .hover(|s| s.bg(c.strip))
            .children_with_response(|ui| {
                ui.icon(place_icon(self.d.places.icon(path)))
                    .size(15)
                    .text_color(c.folder);
                ui.text(files::label(path))
                    .w_fill()
                    .text_size(c.nav)
                    .truncate();
            });
        ui.tooltip(&r, path.display());
        if r.clicked() {
            self.do_it(p, Action::Go(path.into()));
        }
        if let Some((index, place)) = &slot {
            ui.drag_source(&r, || DraggedEntry {
                place: place.clone(),
                index: *index,
            });
            let bottom = ui
                .input()
                .pointer
                .is_some_and(|(_, y)| y > r.rect().y + h / 2.);
            let insert = index + usize::from(bottom);
            let mut target = ui.drop_target::<DraggedEntry>(&r);
            let hover = target.hovered();
            if let Some(drag) = target.drop()
                && let Some(to) = drag.destination(place, insert)
            {
                self.do_it(p, Action::Place(drag.place, PlaceAction::MoveTo(to)));
            }
            if hover {
                let rect = r.rect();
                ui.overlay(cpui::Place::At(
                    rect.x,
                    rect.y + if bottom { h - 2. } else { 0. },
                ))
                .w(rect.w)
                .h(2)
                .bg(c.accent)
                .children(|_| {});
            }
        }
        ui.context_menu(&r).children(|ui| {
            if ui.menu_item(t!("sidebar.change_icon")).clicked() {
                self.do_it(
                    p,
                    Action::Dialog(Dialog::Icon(path.into(), r.rect().y + r.rect().h / 2.)),
                );
            }
            if let Some((_, place)) = slot
                && ui
                    .menu_item(if matches!(place, SidebarPlace::Favorite(_)) {
                        t!("sidebar.remove_favorite")
                    } else {
                        t!("sidebar.remove_from_group")
                    })
                    .clicked()
            {
                self.do_it(p, Action::Place(place, PlaceAction::Remove));
            }
        });
    }
    fn drives(&mut self, ui: &mut Ui<'_>, p: PaneIndex) {
        let c = self.c;
        for drive in &self.d.drives {
            let name = drive.name.clone().unwrap_or_else(|| {
                if cfg!(target_os = "macos") && drive.path == Path::new("/") {
                    t!("sidebar.system_volume").into_owned()
                } else {
                    files::label(&drive.path)
                }
            });
            let color = if drive.low_space() {
                c.warning
            } else {
                c.muted
            };
            let free = files::size(drive.free);
            let total = files::size(drive.total);
            let percent = drive.used_percent();
            let (_, r) = ui
                .row()
                .w_fill()
                .h(46)
                .px(4)
                .gap(6)
                .items_center()
                .rounded(6)
                .hover(|s| s.bg(c.strip))
                .children_with_response(|ui| {
                    if let Some(v) = percent {
                        ui.canvas(20, 20).paint(|p| {
                            p.circle((10., 10.), 8., 2., c.line);
                            let pt = |a: f32| (10. + 8. * a.sin(), 10. - 8. * a.cos());
                            let angle = std::f32::consts::TAU * v / 100. / 48.;
                            for i in 0..48 {
                                p.line(pt(i as f32 * angle), pt((i + 1) as f32 * angle), 2., color);
                            }
                        });
                    } else {
                        ui.icon(Icon::HardDrive).size(20).text_color(color);
                    }
                    ui.column().w_fill().children(|ui| {
                        ui.text(&name)
                            .text_size(c.nav)
                            .font_medium()
                            .w_fill()
                            .truncate();
                        let info = if percent.is_none() {
                            t!("computer.unavailable")
                        } else {
                            t!("sidebar.free", size = free)
                        };
                        ui.text(info).text_size(c.nav - 2.).text_color(color);
                    });
                });
            if let Some(v) = percent {
                ui.tooltip(
                    &r,
                    format!(
                        "{}\n{}",
                        name,
                        t!(
                            "sidebar.drive_space",
                            percent = v.round(),
                            free = free,
                            total = total
                        )
                    ),
                );
            }
            if r.clicked() {
                self.do_it(p, Action::Go(drive.path.clone()));
            }
        }
    }
    #[cfg(windows)]
    pub(super) fn computer(&mut self, ui: &mut Ui<'_>, p: PaneIndex) {
        let tab = self.d.workspace[p].tab();
        let c = self.c;
        let drives = &self.d.computer.drives;
        let (_, area) = ui.column().fill().children_with_response(|ui| {
            ui.row()
                .w_fill()
                .h(34)
                .px(16)
                .items_center()
                .children(|ui| {
                    ui.text(t!("computer.drives", count = drives.len())).muted();
                });
            if drives.is_empty() {
                ui.text(t!("computer.empty")).muted();
                return;
            }
            let reveal = drives
                .keys()
                .position(|&letter| tab.selected_drive == Some(letter));
            let list = ui
                .list(drives.len())
                .row_height(82. + (c.files - 13.).max(0.) * 2.)
                .fill()
                .show(|ui, i| {
                    let (&letter, v) = drives.iter().nth(i).unwrap();
                    let selected = tab.selected_drive == Some(letter);
                    let bg = if selected {
                        c.selected(self.d.workspace.focused == p)
                    } else {
                        c.canvas
                    };
                    let (_, row) = ui
                        .row()
                        .fill()
                        .px(18)
                        .gap(14)
                        .items_center()
                        .bg(bg)
                        .hover(|s| s.bg(if selected { bg } else { c.strip }))
                        .children_with_response(|ui| {
                            ui.icon(Icon::HardDrive).size(27).text_color(c.accent);
                            ui.column()
                                .w_fill()
                                .gap(5)
                                .font(FontKind::Custom(1))
                                .children(|ui| {
                                    ui.text(format!(
                                        "{letter}:   {}",
                                        v.label.as_deref().unwrap_or_default()
                                    ))
                                    .text_size(c.files + 1.)
                                    .font_medium();
                                    if let Some((free, total)) = v.space {
                                        let used = 1. - free.min(total) as f32 / total as f32;
                                        ui.row().w_fill().h(5).rounded_full().bg(c.line).children(
                                            |ui| {
                                                ui.row()
                                                    .w(cpui::Sizing::Percent(used))
                                                    .h_fill()
                                                    .rounded_full()
                                                    .bg(if used >= 0.9 {
                                                        c.warning
                                                    } else {
                                                        c.accent
                                                    })
                                                    .children(|_| {});
                                            },
                                        );
                                        ui.text(t!(
                                            "computer.space",
                                            free = files::size(free),
                                            total = files::size(total)
                                        ))
                                        .text_size(c.files - 1.)
                                        .muted();
                                    } else {
                                        ui.text(if v.pending.is_some() {
                                            t!("computer.loading")
                                        } else {
                                            t!("computer.unavailable")
                                        })
                                        .muted();
                                    }
                                });
                            ui.icon(Icon::ChevronRight).size(14).text_color(c.muted);
                        });
                    if row.clicked() {
                        self.do_it(p, Action::Go(PathBuf::from(format!(r"{letter}:\"))));
                    }
                });
            if let Some(i) = reveal
                && [
                    Key::Up,
                    Key::Left,
                    Key::Down,
                    Key::Right,
                    Key::Home,
                    Key::End,
                ]
                .into_iter()
                .any(|k| ui.key_pressed(k))
            {
                ui.scroll_to_row(&list, i);
            }
        });
        ui.context_menu(&area)
            .children(|ui| self.blank_menu(ui, p, tab));
    }
}
fn contains(r: &Response, x: f32, y: f32) -> bool {
    let b = r.rect();
    x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + b.h
}
