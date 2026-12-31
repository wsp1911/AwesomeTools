use super::*;
use files::Preview;
impl Frame<'_> {
    pub(super) fn resize(&mut self, p: PaneIndex, side: bool, size: f32) {
        let mut v = self.d.workspace[p].preview;
        if size < 48. {
            v = PreviewState::default();
        } else if side {
            v.width = Some(size);
        } else {
            v.height = Some(size);
        }
        self.sizes.push((p, v));
    }
    pub(super) fn preview(
        &mut self,
        ui: &mut Ui<'_>,
        p: PaneIndex,
        tab: &Tab,
        size: f32,
        side: bool,
    ) {
        let c = self.c;
        let entry = tab.preview.and_then(|i| tab.entries.get(i));
        let area = if side {
            ui.column().w(size).h_fill()
        } else {
            ui.column().w_fill().h(size)
        };
        area.rounded(c.radius())
            .overflow_hidden()
            .bg(c.canvas)
            .children(|ui| {
                let mut button = false;
                let (_, header) = ui
                    .row()
                    .w_fill()
                    .px(10)
                    .h(34)
                    .gap(6)
                    .items_center()
                    .bg(c.rail)
                    .children_with_response(|ui| {
                        if let Some(e) = entry {
                            let (icon, color) = c.glyph(e);
                            ui.icon(icon).size(16).text_color(color);
                            ui.text(&e.name).truncate().w_fill().tooltip(&e.name);
                            if let Some(n) = e.size {
                                ui.text(files::size(n)).muted().text_size(11.5);
                            }
                            if let Some((_, Some(Ok(Preview::Folder(list, more))))) =
                                self.s.media.previews.get(&tab.id)
                            {
                                ui.text(if *more {
                                    t!("preview.items", count = "32+").into_owned()
                                } else {
                                    items(list.len())
                                })
                                .muted()
                                .text_size(11.5);
                            }
                        } else {
                            ui.text(t!("settings.preview")).muted().w_fill();
                        }
                        if tool(
                            ui,
                            if side {
                                Icon::PanelBottom
                            } else {
                                Icon::PanelRight
                            },
                            if side {
                                t!("preview.move_bottom")
                            } else {
                                t!("preview.move_right")
                            },
                        )
                        .clicked()
                        {
                            self.do_it(p, Action::Position);
                            button = true;
                        }
                        if tool(
                            ui,
                            if side {
                                Icon::ChevronRight
                            } else {
                                Icon::ChevronDown
                            },
                            t!("preview.collapse"),
                        )
                        .clicked()
                        {
                            self.do_it(p, Action::Preview);
                            button = true;
                        }
                    });
                let key = format!("header{}", p.0);
                if header.clicked() && !button {
                    self.do_it(p, Action::Preview);
                }
                if let Some(v) = self.drag(ui, &header, &key, !side, -size) {
                    self.resize(p, side, -v);
                }
                let Some(e) = entry else {
                    ui.column()
                        .fill()
                        .items_center()
                        .justify_center()
                        .children(|ui| {
                            ui.text(t!("preview.select_item")).muted();
                        });
                    return;
                };
                let content = self.s.media.preview(tab.id, e, &self.d.jobs, &ui.waker());
                if let Some(Ok(Preview::Image(img))) = content {
                    let (w, h) = img.size();
                    let height = if side {
                        self.s.panes[p.0].height - 64.
                    } else {
                        size - 50.
                    };
                    let scale =
                        ((header.rect().w - 26.).max(1.) / w as f32).min(height.max(1.) / h as f32);
                    ui.column()
                        .fill()
                        .items_center()
                        .justify_center()
                        .children(|ui| {
                            ui.image(img).size(w as f32 * scale, h as f32 * scale);
                        });
                    return;
                }
                ui.key(&e.path, |ui| {
                    ui.scroll()
                        .fill()
                        .px(13)
                        .py(8)
                        .children(|ui| match content {
                            None => {
                                ui.text(t!("preview.loading")).muted();
                            }
                            Some(Err(err)) => {
                                ui.text(t!("preview.error", error = err)).muted();
                            }
                            Some(Ok(Preview::Text(text, more))) => {
                                if text.is_empty() {
                                    ui.text(t!("preview.empty_file")).muted();
                                }
                                ui.text(text)
                                    .w_fill()
                                    .font(FontKind::Mono)
                                    .text_size(c.preview)
                                    .selectable();
                                if *more {
                                    ui.text(t!("preview.text_limit")).muted();
                                }
                            }
                            Some(Ok(Preview::Folder(children, more))) => {
                                if children.is_empty() {
                                    ui.text(t!("preview.empty_folder")).muted();
                                }
                                for (name, dir) in children {
                                    ui.row()
                                        .w_fill()
                                        .h(24)
                                        .gap(6)
                                        .items_center()
                                        .children(|ui| {
                                            ui.icon(if *dir { Icon::Folder } else { Icon::File })
                                                .size(15)
                                                .text_color(if *dir { c.folder } else { c.doc });
                                            ui.text(name)
                                                .text_size(c.files)
                                                .font(FontKind::Custom(1))
                                                .w_fill()
                                                .truncate();
                                        });
                                }
                                if *more {
                                    ui.text(t!("preview.folder_limit")).muted();
                                }
                            }
                            _ => {
                                ui.text(t!("preview.unsupported")).muted();
                            }
                        })
                });
            });
    }
}
