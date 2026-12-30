use super::*;

impl Deck {
    fn preview_contents(&self, tab: &Tab) -> impl IntoElement {
        let colors = self.appearance.palette;
        let body = match tab.preview.result() {
            None if tab.preview.index().is_none() => {
                text(t!("preview.select_item"), 12., colors.muted)
            }
            None => text(t!("preview.loading"), 12., colors.muted),
            Some(Err(error)) => text(t!("preview.error", error = error), 12., colors.error),
            Some(Ok(Preview::Unsupported)) => text(t!("preview.unsupported"), 12., colors.muted),
            Some(Ok(Preview::Image(image))) => div()
                .size_full()
                .flex()
                .justify_center()
                .items_center()
                .child(
                    img(image.clone())
                        .when(colors.modern, |s| s.rounded(CONTROL_RADIUS))
                        .size_full()
                        .min_h_0()
                        .max_h_full()
                        .object_fit(ObjectFit::Contain),
                ),
            Some(Ok(Preview::Text(s, clipped))) => column()
                .child(if s.is_empty() {
                    text(t!("preview.empty_file"), 12., colors.muted)
                } else {
                    div()
                        .font_family(self.appearance.fonts.preview.family.clone())
                        .text_size(px(f32::from(self.appearance.fonts.preview.size)))
                        .text_color(colors.secondary)
                        .child(s.clone())
                })
                .when(*clipped, |s| {
                    s.child(text(t!("preview.text_limit"), 11., colors.muted))
                }),
            Some(Ok(Preview::Folder(children, more))) => {
                let mut contents = column().gap(px(4.));
                if children.is_empty() {
                    contents = contents.child(text(t!("preview.empty_folder"), 12., colors.muted));
                }
                for (name, dir) in children {
                    contents = contents.child(
                        row()
                            .gap(px(8.))
                            .child(path_glyph(Path::new(name), *dir, 15., colors))
                            .child(self.appearance.fonts.files.label(
                                name.clone(),
                                12.,
                                colors.secondary,
                            )),
                    );
                }
                contents.when(*more, |s| {
                    s.child(text(t!("preview.folder_limit"), 11., colors.muted))
                })
            }
        };
        div()
            .id(("preview", tab.id.0))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .map(|s| match tab.preview.result() {
                Some(Ok(Preview::Image(_))) => s.flex().overflow_hidden(),
                _ => s.overflow_y_scroll(),
            })
            .pt(px(8.))
            .px(px(13.))
            .pb(px(8.))
            .child(body)
    }

    pub(super) fn resize_preview(
        &mut self,
        p: PaneIndex,
        bounds: Bounds<Pixels>,
        mouse: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let preview = self.workspace[p].preview.resized(
            self.preview_position(p),
            bounds,
            mouse,
            self.workspace.preview_grab,
            self.appearance.palette.modern,
        );
        self.set_preview(p, preview, cx);
    }

    fn preview_edge(
        &self,
        id: &'static str,
        p: PaneIndex,
        area: Rc<Cell<Bounds<Pixels>>>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let right = self.preview_position(p) == PreviewPosition::Right;
        let owner = cx.entity();
        let origin = Rc::new(Cell::new(Point::<Pixels>::default()));
        let measured = origin.clone();
        row()
            .id((id, p.0))
            .on_prepaint(move |bounds, _, _| measured.set(bounds.origin))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |deck, event: &MouseDownEvent, _, _| {
                    // Keep the divider under the original grab point as the pane redraws.
                    deck.workspace.preview_grab = event.position - origin.get();
                }),
            )
            .role(Role::Button)
            .focusable()
            .flex_shrink_0()
            .justify_center()
            .cursor(if right {
                CursorStyle::ResizeLeftRight
            } else {
                CursorStyle::ResizeUpDown
            })
            .aria_label(t!("preview.collapse"))
            .on_drag(ResizePreview(p), move |_, _, window, cx| {
                owner.update(cx, |deck, cx| {
                    deck.resize_preview(p, area.get(), window.mouse_position(), cx)
                });
                cx.new(|_| EmptyView)
            })
            .on_click(cx.listener(move |deck, _, _, cx| {
                deck.set_preview(p, PreviewState::default(), cx);
            }))
    }

    fn preview_summary(&self, tab: &Tab, cx: &Context<Self>) -> Stateful<Div> {
        let colors = self.appearance.palette;
        let summary = row()
            .id(("preview-name", tab.id.0))
            .overflow_hidden()
            .min_w_0()
            .flex_1()
            .gap(px(7.))
            .pl(px(12.));
        let Some((i, entry)) = tab
            .preview
            .index()
            .and_then(|i| tab.entries.get(i).map(|entry| (i, entry)))
        else {
            return summary
                .child(glyph("eye", 15., colors.secondary))
                .child(text(t!("settings.preview"), 12., colors.secondary));
        };
        let detail = match tab.preview.result() {
            Some(Ok(Preview::Folder(children, more))) => {
                let count = children.len();
                Some(
                    if *more {
                        t!("preview.items", count = format!("{count}+"))
                    } else if count == 1 {
                        t!("preview.one_item")
                    } else {
                        t!("preview.items", count = count)
                    }
                    .into_owned(),
                )
            }
            _ => entry.size.map(files::size),
        };
        let name = entry.name.clone();
        summary
            .child(self.file_image(tab, i, FileView::default(), 1., cx))
            .child(
                text(name.clone(), 12., colors.ink)
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .text_ellipsis_middle(),
            )
            .when_some(detail, |s, value| {
                s.child(
                    text(value, DETAIL_SIZE, colors.muted)
                        .font_features(TABULAR_DIGITS.clone())
                        .flex_shrink_0(),
                )
            })
            .child(div().flex_1())
            .tooltip(move |window, cx| Tooltip::new(name.clone()).max_w(px(480.)).build(window, cx))
    }

    pub(super) fn preview(
        &self,
        p: PaneIndex,
        tab: &Tab,
        area: Rc<Cell<Bounds<Pixels>>>,
        cx: &Context<Self>,
    ) -> Div {
        let colors = self.appearance.palette;
        let preview = self.workspace[p].preview;
        let right = self.preview_position(p) == PreviewPosition::Right;
        let (next, icon, label, arrow) = if right {
            (
                PreviewPosition::Bottom,
                "panel-bottom",
                t!("preview.move_bottom"),
                "chevron-right",
            )
        } else {
            (
                PreviewPosition::Right,
                "panel-right",
                t!("preview.move_right"),
                "chevron-down",
            )
        };
        let controls = row()
            .flex_shrink_0()
            .pr(px(8.))
            .gap(px(4.))
            .child(
                colors
                    .tool(("preview-position", p.0), icon, label.clone())
                    .accessibility_label(label)
                    .on_click(cx.listener(move |deck, _, _, cx| {
                        deck.workspace[p].preview_position =
                            (deck.settings.preview_position != next).then_some(next);
                        cx.notify();
                    })),
            )
            .child(
                colors
                    .tool(("preview-close", p.0), arrow, t!("preview.collapse"))
                    .accessibility_label(t!("preview.collapse"))
                    .on_click(cx.listener(move |deck, _, _, cx| {
                        deck.set_preview(p, PreviewState::default(), cx);
                    })),
            );
        let grip = div()
            .rounded_full()
            .bg(colors
                .muted
                .opacity(if colors.modern { 0.20 } else { 0.55 }))
            .group_hover("preview-resize", |s| s.bg(colors.focus_accent));

        let title = row()
            .h(px(30.))
            .flex_shrink_0()
            .when_else(
                colors.modern,
                |s| s.h(px(34.)),
                |s| s.bg(colors.rail).border_b_1().border_color(colors.line),
            )
            .child(
                self.preview_edge("preview-title", p, area.clone(), cx)
                    .focus_visible(|s| s.bg(colors.selection))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.preview_summary(tab, cx)),
            )
            .child(controls);
        let body = column().flex_1().h_full().bg(colors.canvas);
        if right {
            row()
                .relative()
                .min_w(px(MIN_PANE_WIDTH) - MIN_LIST_WIDTH)
                .when(colors.modern, |s| s.pt(PANEL_GAP).bg(colors.frame()))
                .overflow_hidden()
                .map(|s| match preview.width {
                    Some(w) => s.w(w),
                    None => s.w(relative(0.38)).max_w(px(420.)),
                })
                .child(
                    body.when_else(
                        colors.modern,
                        |s| s.rounded(PANEL_RADIUS),
                        |s| s.border_l_1().border_color(colors.line),
                    )
                    .child(title)
                    .child(self.preview_contents(tab)),
                )
                .child(
                    self.preview_edge("preview-edge", p, area, cx)
                        .group("preview-resize")
                        .focus_visible(|s| s.bg(colors.selection))
                        .absolute()
                        .left_0()
                        .top_0()
                        .w(px(10.))
                        .h_full()
                        .justify_start()
                        .child(grip.w(px(3.)).h(px(32.))),
                )
        } else {
            column()
                .min_h(px(68.))
                .when(colors.modern, |s| s.rounded(PANEL_RADIUS))
                .overflow_hidden()
                .bg(colors.canvas)
                .map(|s| match preview.height {
                    Some(h) => s.h(h),
                    None => s.h(relative(0.38)).max_h(px(210.)),
                })
                .child(
                    title.group("preview-resize").relative().child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w_full()
                            .when(!colors.modern, |s| s.border_t_1().border_color(colors.line))
                            .flex()
                            .justify_center()
                            .child(grip.w(px(32.)).h(px(3.))),
                    ),
                )
                .child(self.preview_contents(tab))
        }
    }
}
