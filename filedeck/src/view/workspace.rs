use super::*;

use super::tabs::DraggedTab;
use gpui_kit::component::resizable::{ResizableState, h_resizable, resizable_panel, v_resizable};

impl Deck {
    fn list_wallpaper(&self, window: &Window, cx: &App) -> Option<Div> {
        let settings = self.settings.appearance.background_image.as_ref()?;
        let sidebar = self.sidebar.width.min(self.max_sidebar_width(window));
        let viewport = window.viewport_size();
        let workspace = Bounds::new(
            point(sidebar + PANEL_GAP * 0.5, PANEL_GAP * 0.5),
            size(
                viewport.width - sidebar - PANEL_GAP,
                viewport.height - PANEL_GAP,
            ),
        );
        self.appearance
            .wallpaper
            .as_ref()?
            .read(cx)
            .list_layer(workspace, settings.opacity)
    }

    fn file_status(&self, tab: &Tab) -> Div {
        let colors = self.appearance.palette;
        let count = tab.entries.len();
        let selected = tab.selected.len();
        let mut summary = if tab.is_loading() || tab.error.is_some() {
            String::new()
        } else if count == 1 {
            t!("preview.one_item").into_owned()
        } else {
            t!("preview.items", count = count).into_owned()
        };
        if selected > 0 && !summary.is_empty() {
            summary.push_str(" · ");
            summary.push_str(&t!("file.selected", count = selected));
        }
        let size = if selected == 1 && !summary.is_empty() {
            tab.selected_entries().next().and_then(|entry| entry.size)
        } else {
            None
        };
        row()
            .h(STATUS_HEIGHT)
            .flex_shrink_0()
            .px(px(14.))
            .gap(px(6.))
            .bg(colors.canvas)
            .rounded_b(PANEL_RADIUS)
            .border_t_1()
            .border_color(colors.strip)
            .font_features(TABULAR_DIGITS.clone())
            .child(text(summary, DETAIL_SIZE, colors.muted).min_w_0().flex_1())
            .when_some(size, |s, bytes| {
                s.child(text(files::size(bytes), DETAIL_SIZE, colors.muted))
            })
    }

    fn navigation_bar(
        &self,
        pane_index: PaneIndex,
        tab: &Tab,
        right_open: bool,
        cx: &Context<Self>,
    ) -> Div {
        let colors = self.appearance.palette;
        row()
            .h(px(34.) + self.appearance.fonts.navigation.extra_height())
            .flex_shrink_0()
            .px(px(8.))
            .gap(px(4.))
            .when_else(
                colors.modern,
                |s| {
                    s.bg(colors.canvas)
                        .pb(px(4.))
                        .when(right_open, |s| s.rounded_br(PANEL_RADIUS))
                },
                |s| {
                    s.bg(if pane_index == self.workspace.focused {
                        colors.focused_path
                    } else {
                        colors.strip
                    })
                },
            )
            .child(
                colors
                    .tool(("up", pane_index.0), "arrow-up", t!("folder.parent"))
                    .accessibility_label(t!("folder.parent"))
                    .when(tab.location.parent().is_none(), |s| {
                        s.disabled(true).opacity(0.45)
                    })
                    .on_click(cx.listener(move |deck, _, _, cx| deck.go_up(pane_index, cx))),
            )
            .child(self.address(pane_index, tab, cx).when(colors.modern, |s| {
                s.px(px(8.))
                    .rounded(CONTROL_RADIUS)
                    .bg(if pane_index == self.workspace.focused {
                        colors.focused_path
                    } else {
                        colors.frame()
                    })
            }))
            .when(tab.location != Location::Computer, |s| {
                s.child(self.view_buttons(pane_index, tab.view, cx))
            })
    }

    fn file_area(
        &self,
        pane_index: PaneIndex,
        tab: &Tab,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = self.appearance.palette;
        let owner = cx.entity();
        let tab_id = tab.id;
        let measure = cx.weak_entity();
        let width = self.tab_ui[&tab.id].list_width;
        let layout = self.tab_ui[&tab.id].file_layout(tab);
        div()
            .when(colors.modern, |s| {
                s.bg(colors.canvas)
                    .children(self.list_wallpaper(window, cx))
            })
            .id(("file-list", tab.id.0))
            .relative()
            .flex_1()
            .min_h(MIN_LIST_HEIGHT)
            .overflow_hidden()
            .when_some(
                tab.location
                    .folder()
                    .filter(|_| !tab.is_loading() && tab.error.is_none()),
                |list, path| self.file_drop_target(list, path, colors.accent.opacity(0.08), cx),
            )
            .child(self.file_list(pane_index, tab, layout, cx))
            .child(self.file_gestures(pane_index, tab, layout, cx))
            .on_prepaint(move |bounds, window, _| {
                let measured = bounds.size.width;
                if measured > px(0.) && measured != width {
                    window.on_next_frame(move |_, cx| {
                        let _ =
                            measure.update(cx, |deck, cx| deck.measure_list(tab_id, measured, cx));
                    });
                }
            })
            .when(!tab.is_loading() && !tab.entries.is_empty(), |el| {
                el.vertical_scrollbar(&self.tab_ui[&tab.id].scroll)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |deck, event: &MouseDownEvent, window, cx| {
                    deck.focus.focus(window, cx);
                    deck.begin_marquee(
                        pane_index,
                        event.position,
                        event.modifiers.secondary(cx) || event.modifiers.shift,
                        cx,
                    );
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |deck, _, window, cx| {
                    deck.workspace.focused = pane_index;
                    deck.focus.focus(window, cx);
                    cx.notify();
                }),
            )
            .context_menu(move |menu, window, cx| {
                let menu = menu.item(Self::refresh_item(&owner, tab_id));
                let Some(path) = owner.read(cx).workspace[pane_index]
                    .tab()
                    .location
                    .folder()
                    .map(Path::to_owned)
                else {
                    return Self::view_menu(&owner, pane_index, menu.separator(), true, cx);
                };
                let picker = owner.clone();
                let menu = menu
                    .submenu_with_icon(
                        Some(kit_icon("layout-grid")),
                        t!("view.title"),
                        window,
                        cx,
                        move |menu, _, cx| Self::view_menu(&picker, pane_index, menu, true, cx),
                    )
                    .separator();
                Self::folder_menu(&owner, pane_index, tab_id, &path, menu, window, cx)
            })
    }

    fn pane(&self, pane_index: PaneIndex, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let colors = self.appearance.palette;
        let tab = self.workspace[pane_index].tab();
        let right = self.preview_position(pane_index) == PreviewPosition::Right;
        let right_open = right
            && self.workspace[pane_index].preview.expanded
            && tab.location != Location::Computer;
        let pane = column()
            .id(("pane", pane_index.0))
            .size_full()
            .when(colors.modern, |s| s.p(PANEL_GAP * 0.5))
            .overflow_hidden()
            .can_drop(move |value, _, _| {
                value
                    .downcast_ref::<DraggedTab>()
                    .is_some_and(|drag| drag.pane != pane_index)
            })
            .drag_over::<DraggedTab>(move |s, _, _, _| s.border_2().border_color(colors.accent))
            .on_drop(cx.listener(move |deck, drag: &DraggedTab, w, cx| {
                deck.move_tab(drag.pane, pane_index, drag.id, cx);
                deck.focus.focus(w, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |deck, _, w, cx| {
                    deck.workspace.focused = pane_index;
                    deck.focus.focus(w, cx);
                    cx.notify();
                }),
            )
            .child(self.tab_strip(pane_index, window, cx))
            .child(self.navigation_bar(pane_index, tab, right_open, cx));
        if tab.location == Location::Computer {
            #[cfg(windows)]
            let (owner, tab_id) = (cx.entity(), tab.id);
            #[cfg(windows)]
            return pane.child(
                self.computer_view(pane_index, tab, cx)
                    .when(colors.modern, |s| {
                        s.bg(colors.canvas).rounded_b(PANEL_RADIUS)
                    })
                    .id(("computer", tab_id.0))
                    .context_menu(move |menu, _, _| menu.item(Self::refresh_item(&owner, tab_id))),
            );
            #[cfg(not(windows))]
            return pane;
        };
        let area = Rc::new(Cell::new(Bounds::default()));
        let list = column()
            .flex_1()
            .min_h(MIN_LIST_HEIGHT + if colors.modern { STATUS_HEIGHT } else { px(0.) })
            .when(right, |s| {
                s.min_w(MIN_LIST_WIDTH)
                    .child(self.file_headers(pane_index, tab, cx))
            })
            .child(self.file_area(pane_index, tab, window, cx))
            .when(colors.modern, |s| s.child(self.file_status(tab)));
        pane.when(!right, |s| s.child(self.file_headers(pane_index, tab, cx)))
            .child(
                column()
                    .relative()
                    .flex_1()
                    .when(right, |s| s.flex_row())
                    .gap(colors.panel_gap())
                    .child(list)
                    .on_drag_move(cx.listener(
                        move |deck, event: &DragMoveEvent<ResizePreview>, _, cx| {
                            if event.drag(cx).0 == pane_index {
                                deck.resize_preview(
                                    pane_index,
                                    event.bounds,
                                    event.event.position,
                                    cx,
                                );
                            }
                        },
                    ))
                    .when(self.workspace[pane_index].preview.expanded, |s| {
                        s.child(self.preview(pane_index, tab, area.clone(), cx))
                    })
                    .on_prepaint(move |bounds, _, _| area.set(bounds)),
            )
    }

    fn split(
        &self,
        id: &'static str,
        axis: Axis,
        [first, second]: [AnyElement; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport = window.viewport_size();
        let gap = self.appearance.palette.panel_gap();
        let (group, available, min) = match axis {
            Axis::Horizontal => {
                let width = viewport.width - self.sidebar.width.min(self.max_sidebar_width(window));
                (
                    h_resizable(id),
                    width - gap,
                    self.appearance.palette.pane_min_width(),
                )
            }
            Axis::Vertical => (
                v_resizable(id),
                viewport.height - gap,
                if self.appearance.palette.modern {
                    px(250.)
                        + self.appearance.fonts.files.extra_height()
                        + self.appearance.fonts.navigation.extra_height()
                } else {
                    px(215.)
                },
            ),
        };
        let panel = |child| resizable_panel().size_range(min..px(10000.)).child(child);
        let first = panel(first).when_some(self.workspace.splits.get(id), |panel, ratio| {
            panel.size((available * *ratio).clamp(min, (available - min).max(min)))
        });
        let state = window.use_keyed_state((id, 0usize), cx, |_, _| ResizableState::default());
        let appearance = self.appearance.palette.divider();
        let owner = cx.entity();
        group
            .with_state(&state)
            .with_handle_appearance(Rc::new(move |handle, window, cx| {
                let state = state.clone();
                let owner = owner.clone();
                // Cover the whole grab area while leaving drag handling to the group.
                Some(
                    div()
                        .id("center-split")
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(appearance(handle, window, cx)?)
                        .on_double_click(move |_, window, cx| {
                            state.update(cx, |s, cx| {
                                s.resize_panel(0, s.container_size() * 0.5, window, cx);
                            });
                            owner.update(cx, |deck, cx| {
                                deck.workspace.splits.insert(id.to_owned(), 0.5);
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                )
            }))
            .child(first)
            .child(panel(second))
            .on_resize(
                cx.listener(move |deck, state: &Entity<ResizableState>, _, cx| {
                    if let &[a, b] = state.read(cx).sizes().as_slice()
                        && a > px(0.)
                        && b > px(0.)
                    {
                        deck.workspace.splits.insert(id.to_owned(), a / (a + b));
                        cx.notify();
                    }
                }),
            )
            .into_any_element()
    }

    pub(super) fn workspace(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pair = |pane_index| {
            [pane_index, pane_index + 1]
                .map(|i| self.pane(PaneIndex(i), window, cx).into_any_element())
        };
        match self.workspace.layout {
            Layout::Single => self.pane(PaneIndex(0), window, cx).into_any_element(),
            Layout::Side => self.split("side", Axis::Horizontal, pair(0), window, cx),
            Layout::Stack => self.split("stack", Axis::Vertical, pair(0), window, cx),
            Layout::Quad => {
                let [upper, lower] = [pair(0), pair(2)];
                let upper = self.split("upper", Axis::Horizontal, upper, window, cx);
                let lower = self.split("lower", Axis::Horizontal, lower, window, cx);
                self.split("quad", Axis::Vertical, [upper, lower], window, cx)
            }
        }
    }
}
