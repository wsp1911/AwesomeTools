use super::*;
use cpui::Font;
use std::borrow::Cow;

pub(super) fn shorten<'a>(ui: &Ui<'_>, text: &'a str, width: f32, font: Font) -> Cow<'a, str> {
    let measure = |s: &str| ui.font_system().measure(font, s);
    if measure(text) <= width {
        return Cow::Borrowed(text);
    }
    // Reuse one buffer for all probes. Only cut at UTF-8 character boundaries.
    let offsets: Vec<_> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect();
    let count = offsets.len() - 1;
    let mut label = String::with_capacity(text.len() + '…'.len_utf8());
    let fit = |label: &mut String, n: usize| {
        label.clear();
        label.push_str(&text[..offsets[n.div_ceil(2)]]);
        label.push('…');
        label.push_str(&text[offsets[count - n / 2]..]);
    };
    let (mut lo, mut hi) = (0, count);
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        fit(&mut label, mid);
        if measure(&label) <= width {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    fit(&mut label, lo);
    Cow::Owned(label)
}

impl Frame<'_> {
    pub(super) fn tabs(&mut self, ui: &mut Ui<'_>, p: PaneIndex, pane: &Pane, width: f32) {
        let c = self.c;
        let active = p == self.d.workspace.focused;
        let changed = self.s.panes[p.0].active.replace(pane.tab().id) != Some(pane.tab().id);
        let font = Font::new(FontKind::Custom(0), c.nav);
        let tabs: Vec<_> = pane
            .tabs
            .iter()
            .map(|tab| {
                let name = tab.location.label();
                let w = (ui.font_system().measure(font.bold(), &name)
                    + if pane.tabs.len() > 1 { 55. } else { 44. })
                .min(180.);
                (tab, name, w)
            })
            .collect();
        let total = tabs.iter().map(|t| t.2 + 4.).sum::<f32>();
        ui.row()
            .drag_window()
            .w_fill()
            .h(c.tab_height())
            .px(8)
            .items_center()
            .gap(2)
            .bg(if c.modern { c.canvas } else { c.rail })
            .font(FontKind::Custom(0))
            .children(|ui| {
                let (_, scroll) = ui
                    .scroll()
                    .w(total.min(width - 52.).max(40.))
                    .h(30)
                    .scrollbar(cpui::Scrollbar::Never)
                    .children_with_response(|ui| {
                        ui.row().h(28).w(total).gap(4).children(|ui| {
                            for (i, (tab, name, w)) in tabs.iter().enumerate() {
                                let selected = i == pane.active;
                                let color = if selected && active {
                                    c.accent
                                } else if selected {
                                    c.ink
                                } else {
                                    c.secondary
                                };
                                let (icon, tint) = match tab.location {
                                    Location::Tag(tag) => (Icon::Tag, palette::tag_color(tag)),
                                    Location::Computer => (Icon::Monitor, c.accent),
                                    _ => (Icon::Folder, c.folder),
                                };
                                let bg = if selected {
                                    if c.modern {
                                        c.selected(active)
                                    } else if active {
                                        c.path
                                    } else {
                                        c.strip
                                    }
                                } else if c.modern {
                                    c.canvas
                                } else {
                                    c.rail
                                };
                                let (_, row) = ui
                                    .row()
                                    .w(*w)
                                    .h_fill()
                                    .px(6)
                                    .gap(6)
                                    .items_center()
                                    .rounded(if c.modern { 7 } else { 4 })
                                    .bg(bg)
                                    .hover(|s| s.bg(if selected { bg } else { c.strip }))
                                    .children_with_response(|ui| {
                                        ui.icon(icon).size(14).text_color(tint);
                                        let title = ui
                                            .text(name)
                                            .w_fill()
                                            .truncate()
                                            .text_size(c.nav)
                                            .text_color(color);
                                        if selected && active {
                                            title.font_semibold();
                                        } else {
                                            drop(title);
                                        }
                                        if pane.tabs.len() > 1
                                            && (selected || self.s.panes[p.0].hover == Some(i))
                                            && ui
                                                .icon(Icon::Close)
                                                .size(13)
                                                .text_color(c.muted)
                                                .tooltip(t!("tabs.close_named", name = name))
                                                .clicked()
                                        {
                                            self.do_it(p, Action::Close(i, CloseTabs::One));
                                        }
                                    });
                                if row.hovered() {
                                    self.s.panes[p.0].hover = Some(i);
                                } else if self.s.panes[p.0].hover == Some(i) {
                                    self.s.panes[p.0].hover = None;
                                }
                                if row.clicked() && self.next.is_none() {
                                    self.do_it(p, Action::Activate(i));
                                }
                                if row.middle_clicked() {
                                    self.do_it(p, Action::Close(i, CloseTabs::One));
                                }
                                if let Some(path) = tab.location.folder() {
                                    ui.tooltip(&row, path.display());
                                }
                                if selected && changed {
                                    ui.scroll_into_view(&row);
                                }
                                ui.drag_source(&row, || TabDrag(p, tab.id, name.clone()));
                                ui.context_menu(&row).children(|ui| self.tab_menu(ui, p, i));
                            }
                        });
                    });
                if scroll.hovered() && ui.input().scroll != 0. {
                    ui.set_scroll_offset_x(
                        &scroll,
                        (ui.scroll_offset_x(&scroll) + ui.input().scroll).max(0.),
                    );
                }
                if tool(ui, Icon::Plus, t!("tabs.new")).clicked() {
                    self.do_it(p, Action::NewTab(self.d.new_tab.clone()));
                }
            });
    }
    pub(super) fn rename(&mut self, ui: &mut Ui<'_>, p: PaneIndex) {
        let Some(edit) = &mut self.s.edit else {
            return;
        };
        self.blocked = true;
        let r = ui.text_input(&mut edit.text).w_fill().response();
        if edit.focus {
            edit.focus = false;
            ui.focus(&r);
            ui.select_text(&r, 0..edit.end);
        }
        if r.submitted() {
            if let Some(parent) = edit.path.parent() {
                match files::child_path(parent, &edit.text) {
                    Ok(to) if to != edit.path => {
                        self.next = Some((p, Action::Run(Operation::Rename(edit.path.clone(), to))))
                    }
                    Err(err) => {
                        ui.toast(err.to_string()).danger();
                        return;
                    }
                    _ => {}
                }
            }
        } else if !r.lost_focus() && !ui.take_key(Key::Escape) {
            return;
        }
        self.s.edit = None;
        ui.clear_focus();
        ui.request_repaint();
    }
    pub(super) fn address(&mut self, ui: &mut Ui<'_>, p: PaneIndex, tab: &Tab, width: f32) {
        let c = self.c;
        let active = p == self.d.workspace.focused;
        let bg = if active {
            c.path
        } else if c.modern {
            c.frame
        } else {
            c.strip
        };
        ui.row()
            .w_fill()
            .h(34. + (c.nav - 13.).max(0.))
            .px(8)
            .gap(4)
            .font(FontKind::Custom(0))
            .items_center()
            .bg(if c.modern { c.canvas } else { bg })
            .children(|ui| {
                if ui
                    .button("")
                    .icon(Icon::ArrowUp)
                    .small()
                    .ghost()
                    .disabled(tab.location.parent().is_none())
                    .tooltip(t!("folder.parent"))
                    .clicked()
                {
                    self.do_it(p, Action::Parent);
                }
                let state = &mut self.s.panes[p.0];
                let begin = std::mem::take(&mut state.focus_address);
                if begin || state.edit_address {
                    self.blocked = true;
                    if begin {
                        state.address = tab
                            .location
                            .folder()
                            .map_or(String::new(), |path| path.display().to_string());
                    }
                    let r = ui.text_input(&mut state.address).w_fill().response();
                    if begin {
                        ui.focus(&r);
                        ui.select_text(&r, 0..state.address.len());
                    }
                    state.edit_address = begin || r.focused();
                    if r.submitted() || ui.take_key(Key::Escape) {
                        if r.submitted()
                            && !state.address.is_empty()
                            && let Some(path) = tab.location.resolve_address(&state.address)
                        {
                            self.next = Some((p, Action::Go(path)));
                        }
                        ui.clear_focus();
                        state.edit_address = false;
                        ui.request_repaint();
                    }
                } else if self
                    .s
                    .edit
                    .as_ref()
                    .is_some_and(|e| e.id == tab.id && tab.location.folder() == Some(&e.path))
                {
                    self.rename(ui, p);
                } else {
                    ui.row()
                        .w_fill()
                        .h(27)
                        .px(8)
                        .gap(4)
                        .items_center()
                        .rounded(7)
                        .bg(bg)
                        .overflow_hidden()
                        .children(|ui| {
                            #[cfg(windows)]
                            if tool(ui, Icon::Monitor, t!("computer.title")).clicked() {
                                self.do_it(p, Action::Computer);
                            }
                            let available = width - if cfg!(windows) { 182. } else { 148. };
                            let font = Font::new(FontKind::Custom(0), c.nav);
                            let name = tab.location.label();
                            let mut used = 0.;
                            let mut ancestors: Vec<_> = tab
                                .location
                                .folder()
                                .and_then(Path::parent)
                                .into_iter()
                                .flat_map(Path::ancestors)
                                .collect();
                            let mut visible = 0;
                            for path in &ancestors {
                                let w = ui.font_system().measure(font, &files::label(path)) + 22.;
                                if used + w + ui.font_system().measure(font, &name).min(104.) + 32.
                                    > available
                                {
                                    break;
                                }
                                used += w;
                                visible += 1;
                            }
                            let hidden = ancestors.split_off(visible);
                            if !hidden.is_empty() {
                                let trigger = ui
                                    .icon(Icon::More)
                                    .size(16)
                                    .text_color(c.secondary)
                                    .tooltip(t!("folder.ancestors"))
                                    .response();
                                ui.dropdown_menu(&trigger).children(|ui| {
                                    for path in hidden.iter().rev() {
                                        if ui.menu_item(path.display()).clicked() {
                                            self.do_it(p, Action::Go(path.to_path_buf()));
                                        }
                                    }
                                });
                                ui.icon(Icon::ChevronRight).size(11).text_color(c.muted);
                                used += 35.;
                            }
                            for path in ancestors.iter().rev() {
                                let (_, r) = ui
                                    .row()
                                    .h_fill()
                                    .items_center()
                                    .rounded(4)
                                    .hover(|s| s.bg(c.line))
                                    .children_with_response(|ui| {
                                        ui.text(files::label(path))
                                            .text_color(c.secondary)
                                            .text_size(c.nav);
                                    });
                                if r.clicked() {
                                    self.do_it(p, Action::Go(path.to_path_buf()));
                                }
                                ui.icon(Icon::ChevronRight).size(11).text_color(c.muted);
                            }
                            let (_, r) = ui
                                .row()
                                .w_fill()
                                .h_fill()
                                .items_center()
                                .children_with_response(|ui| {
                                    ui.text(shorten(ui, &name, (available - used).max(22.), font))
                                        .font_medium()
                                        .text_color(c.ink)
                                        .text_size(c.nav)
                                        .truncate()
                                        .w_fill();
                                });
                            if let Some(path) = tab.location.folder() {
                                ui.tooltip(&r, path.display());
                            }
                            if r.clicked() {
                                self.s.panes[p.0].focus_address = true;
                                self.do_it(p, Action::Focus);
                            }
                        });
                }
                if tab.location != Location::Computer {
                    let icon = menus::modes()
                        .into_iter()
                        .find(|m| m.0 == tab.view.mode)
                        .unwrap()
                        .1;
                    let group = ui.row().items_center();
                    let group = if c.modern {
                        group.p(2).gap(1).rounded(6).bg(c.strip)
                    } else {
                        group.gap(4)
                    };
                    group.children(|ui| {
                        let trigger = tool(ui, icon, t!("view.title"));
                        ui.dropdown_menu(&trigger)
                            .children(|ui| self.modes(ui, p, tab));
                        let open = self.d.workspace[p].preview.expanded;
                        let hint = if open {
                            t!("preview.collapse")
                        } else {
                            t!("preview.expand")
                        };
                        let eye = ui.button("").small().icon(Icon::Eye).tooltip(hint);
                        if (if open { eye } else { eye.ghost() }).clicked() {
                            self.do_it(p, Action::Preview);
                        }
                    });
                }
            });
    }
    pub(super) fn status(&self, ui: &mut Ui<'_>, tab: &Tab) {
        let c = self.c;
        ui.row().w_fill().h(1).bg(c.strip).children(|_| {});
        ui.row()
            .w_fill()
            .h(27)
            .px(14)
            .items_center()
            .children(|ui| {
                if !tab.is_loading() && tab.error.is_none() {
                    let mut summary = items(tab.entries.len());
                    if !tab.selected.is_empty() {
                        summary.push_str(&format!(
                            " · {}",
                            t!("file.selected", count = tab.selected.len())
                        ));
                    }
                    ui.text(summary)
                        .text_size(11.5)
                        .text_color(c.muted)
                        .w_fill()
                        .truncate();
                    if tab.selected.len() == 1
                        && let Some(bytes) = tab.selected_entries().next().and_then(|e| e.size)
                    {
                        ui.text(files::size(bytes))
                            .text_size(11.5)
                            .text_color(c.muted);
                    }
                }
            });
    }
}

#[test]
fn file_names_borrow_when_they_fit_and_clip_at_character_boundaries() {
    struct Check;
    impl App for Check {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let font = Font::new(FontKind::Custom(1), 13.);
            let name = "报告📁-long-document-name-测试.txt";
            let measure = |s| ui.font_system().measure(font, s);
            let width = measure(name);
            assert!(matches!(shorten(ui, name, width, font), Cow::Borrowed(_)));
            let clipped = shorten(ui, name, width * 0.6, font);
            let (start, end) = clipped.split_once('…').unwrap();
            assert!(name.starts_with(start) && name.ends_with(end));
            assert!(!start.is_empty() && !end.is_empty());
            assert!(measure(&clipped) <= width * 0.6);
            assert_eq!(shorten(ui, name, 0., font), "…");
        }
    }
    let mut target = cpui::Offscreen::new(400., 200., 1.).unwrap();
    cpui::Context::new(cpui::Theme::light()).frame(&mut target, &mut Check);
}
