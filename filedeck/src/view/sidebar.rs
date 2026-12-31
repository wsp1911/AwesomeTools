use super::*;
use crate::{
    app::session::{DEFAULT_SIDEBAR_WIDTH, MIN_SIDEBAR_WIDTH},
    places::{DraggedEntry, Drive, PlaceAction, Section, SidebarPlace},
};
use gpui_kit::component::{progress::ProgressCircle, resizable::HandleEdge};

struct ResizeSidebar;
fn group_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button::new(id)
        .small()
        .icon(kit_icon("plus"))
        .accessibility_label(label.clone())
        .tooltip(label)
}
fn removal_item(owner: WeakEntity<Deck>, place: SidebarPlace) -> PopupMenuItem {
    let (label, icon) = match &place {
        SidebarPlace::Favorite(_) => (t!("sidebar.remove_favorite"), IconName::StarOff),
        SidebarPlace::Group(_) => (t!("sidebar.delete_group"), IconName::Trash),
        SidebarPlace::GroupEntry { .. } => (t!("sidebar.remove_from_group"), IconName::ListMinus),
    };
    PopupMenuItem::new(label)
        .icon(icon)
        .on_click(move |_, _, cx| {
            let _ = owner.update(cx, |deck, cx| {
                deck.update_places(cx, |places| places.edit(&place, PlaceAction::Remove))
            });
        })
}

impl Deck {
    pub(super) fn sidebar_row_height(&self) -> Pixels {
        px(if self.appearance.palette.modern {
            30.
        } else {
            28.
        }) + self.appearance.fonts.navigation.extra_height()
    }

    fn section(&self, title: impl Into<SharedString>) -> Div {
        let font = &self.appearance.fonts.navigation;
        row()
            .justify_between()
            .mb(px(2.))
            .h(px(24.) + font.extra_height())
            .flex_shrink_0()
            .px(px(6.))
            .child(
                font.label(title, DETAIL_SIZE, self.appearance.palette.muted)
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD),
            )
    }
    fn location(
        &self,
        id: ElementId,
        path: PathBuf,
        icon: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let colors = self.appearance.palette;
        let active = colors.modern && self.workspace.focused_tab().location.folder() == Some(&path);
        row()
            .id(id)
            .h(self.sidebar_row_height())
            .flex_shrink_0()
            .gap(px(9.))
            .px(px(6.))
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(colors.strip))
            .when(active, |s| s.bg(colors.focused_path))
            .child(glyph(
                icon,
                15.,
                if active {
                    colors.focus_accent
                } else {
                    colors.muted
                },
            ))
            .child(
                self.appearance
                    .fonts
                    .navigation
                    .label(files::label(&path), 13., colors.ink),
            )
            .on_click(
                cx.listener(move |d, _, _, cx| d.navigate(d.workspace.focused, path.clone(), cx)),
            )
    }

    fn visit_row(&self, id: ElementId, path: &Path, cx: &Context<Self>) -> AnyElement {
        let row = self.location(id, path.to_owned(), self.sidebar.places.icon(path), cx);
        self.with_location_menu(row, path.to_owned(), None, cx)
    }

    fn with_location_menu(
        &self,
        item: Stateful<Div>,
        path: PathBuf,
        removal: Option<SidebarPlace>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        item.context_menu(move |menu, window, _| {
            let y = window.mouse_position().y;
            let menu = menu.item(
                PathMenu {
                    owner: owner.clone(),
                    path: &path,
                }
                .item(
                    t!("sidebar.change_icon"),
                    IconName::Shapes,
                    move |deck, path, _, cx| {
                        deck.sidebar.icon_picker = Some((path, y));
                        cx.notify();
                    },
                ),
            );
            if let Some(place) = &removal {
                menu.separator()
                    .item(removal_item(owner.clone(), place.clone()))
            } else {
                menu
            }
        })
        .into_any_element()
    }

    fn section_heading(
        &self,
        visible: &[usize],
        index: usize,
        group: Option<usize>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let section = &self.sidebar.places.section_order[visible[index]];
        let title: SharedString = match section {
            Section::Drives => t!("sidebar.drives").into(),
            Section::Frequent => t!("sidebar.frequent").into(),
            Section::Recent => t!("sidebar.recent").into(),
            Section::Tags => t!("sidebar.tags").into(),
            Section::Favorites => t!("sidebar.favorites").into(),
            Section::Group(name) => name.clone().into(),
        };
        let move_button = |id, icon, label: SharedString, to: Option<usize>| {
            let current = visible[index];
            let target = to.and_then(|i| visible.get(i).map(|&target| (i, target)));
            small_tool(id, icon, label.clone())
                .tab_stop(false)
                .accessibility_label(label)
                .disabled(target.is_none())
                .on_click(cx.listener(move |deck, _, _, cx| {
                    cx.stop_propagation();
                    if let Some((to, target)) = target {
                        deck.update_places(cx, |places| places.section_order.swap(current, target));
                        deck.sidebar.scroll.scroll_to_item(to);
                    }
                }))
        };
        // Keep the hover targets in place even before the next layout pass.
        // The always-visible refresh button occupies the last 24 px.
        let right = if *section == Section::Drives { 32. } else { 8. };
        let mut actions = row()
            .id("section-actions")
            .ml_auto()
            .flex_shrink_0()
            .absolute()
            .right(px(right))
            .invisible()
            .group_hover("sidebar-heading", |s| s.relative().right_0().visible())
            .child(move_button(
                "move-up",
                "arrow-up",
                t!("sidebar.move_up").into(),
                index.checked_sub(1),
            ))
            .child(move_button(
                "move-down",
                "arrow-down",
                t!("sidebar.move_down").into(),
                Some(index + 1),
            ));
        if matches!(section, Section::Favorites | Section::Group(_)) {
            let label = if group.is_some() {
                t!("sidebar.add_to_group")
            } else {
                t!("sidebar.pin")
            };
            actions = actions.child(
                group_button("pin", label)
                    .disabled(self.workspace.focused_tab().location.folder().is_none())
                    .ghost()
                    .on_click(cx.listener(move |deck, _, _, cx| deck.pin(group, cx))),
            );
        }
        let heading = self
            .section(title)
            .mt(px(if index == 0 { 4. } else { 14. }))
            .id(format!("sidebar-heading-{section:?}"))
            .group("sidebar-heading")
            .child(actions)
            .when(*section == Section::Drives, |s| {
                s.child(
                    self.appearance
                        .palette
                        .tool("rescan", "refresh-cw", t!("sidebar.refresh_drives"))
                        .on_click(cx.listener(|d, _, _, cx| d.refresh_drives(cx))),
                )
            });
        if let Section::Group(name) = section {
            let owner = cx.weak_entity();
            let name = name.clone();
            heading
                .context_menu(move |menu, _, _| {
                    menu.item(removal_item(
                        owner.clone(),
                        SidebarPlace::Group(name.clone()),
                    ))
                })
                .into_any_element()
        } else {
            heading.into_any_element()
        }
    }

    fn sidebar_section(&self, visible: &[usize], index: usize, cx: &Context<Self>) -> Div {
        let section = &self.sidebar.places.section_order[visible[index]];
        let group = match section {
            Section::Group(name) => self
                .sidebar
                .places
                .groups
                .iter()
                .position(|g| &g.name == name),
            _ => None,
        };
        let block = column()
            .flex_shrink_0()
            .child(self.section_heading(visible, index, group, cx));
        match section {
            Section::Drives => {
                let volumes = column()
                    .id("volumes")
                    .h(self.drive_row_height() * self.sidebar.drives.len().min(4))
                    .flex_shrink_0()
                    .overflow_y_scroll()
                    .children(
                        self.sidebar
                            .drives
                            .iter()
                            .enumerate()
                            .map(|(i, drive)| self.drive_row(i, drive, cx)),
                    );
                block.child(volumes.overflow_y_scrollbar())
            }
            Section::Frequent => {
                let mut frequent = self.sidebar.places.visits.iter().collect::<Vec<_>>();
                frequent.sort_by_key(|v| std::cmp::Reverse(v.count));
                block.children(
                    frequent
                        .into_iter()
                        .take(5)
                        .enumerate()
                        .map(|(i, v)| self.visit_row(("often", i).into(), &v.path, cx)),
                )
            }
            Section::Recent => block.children(
                self.sidebar
                    .places
                    .visits
                    .iter()
                    .take(5)
                    .enumerate()
                    .map(|(i, v)| self.visit_row(("recent", i).into(), &v.path, cx)),
            ),
            Section::Tags => self.tag_rows(block, cx),
            Section::Favorites | Section::Group(_) => {
                let paths = match group {
                    Some(g) => &self.sidebar.places.groups[g].paths,
                    None => &self.sidebar.places.favorites,
                };
                block
                    .when(group.is_none() && paths.is_empty(), |s| {
                        s.child(
                            self.appearance
                                .fonts
                                .navigation
                                .label(
                                    t!("sidebar.no_favorites"),
                                    12.,
                                    self.appearance.palette.muted,
                                )
                                .flex_shrink_0()
                                .px(px(10.)),
                        )
                    })
                    .children((0..paths.len()).map(|i| self.sidebar_entry(group, i, cx)))
            }
        }
    }

    fn sidebar_entry(&self, group: Option<usize>, index: usize, cx: &Context<Self>) -> AnyElement {
        let (id, paths) = match group {
            None => (
                ElementId::from(("favorite", index)),
                &self.sidebar.places.favorites,
            ),
            Some(g) => (
                format!("group-{g}-{index}").into(),
                &self.sidebar.places.groups[g].paths,
            ),
        };
        let path = &paths[index];
        let place = match group {
            None => SidebarPlace::Favorite(path.clone()),
            Some(g) => SidebarPlace::GroupEntry {
                group: self.sidebar.places.groups[g].name.clone(),
                path: path.clone(),
            },
        };
        let icon = self.sidebar.places.icon(path);
        let mut item = self.location(id, path.clone(), icon, cx);
        if paths.len() > 1 {
            let colors = self.appearance.palette;
            let scroll = self.sidebar.scroll.clone();
            let name = SharedString::from(files::label(path));
            let grip = row()
                .id("entry-grip")
                .ml_auto()
                .flex_shrink_0()
                .absolute()
                .right(px(10.))
                .bg(colors.strip)
                .cursor(CursorStyle::OpenHand)
                .invisible()
                .group_hover("sidebar-entry", |s| s.relative().right_0().visible())
                .child(glyph("grip-vertical", 14., colors.muted));
            let entry = DraggedEntry {
                place: place.clone(),
                index,
            };
            let target = Rc::new(place.clone());
            item = item
                .relative()
                .group("sidebar-entry")
                .child(grip)
                .on_drag(entry, move |_, offset, _, cx| {
                    cx.new(|_| EntryPreview {
                        name: name.clone(),
                        icon: (icon, colors.muted),
                        colors,
                        offset,
                        scrolls: Rc::from([scroll.clone()]),
                    })
                })
                // Each row owns the gap before it. Only the last row also owns the final gap.
                .child(self.entry_drop_zone(target.clone(), index, paths.len(), cx))
                .when(index + 1 == paths.len(), |item| {
                    item.child(self.entry_drop_zone(target, index + 1, paths.len(), cx))
                });
        }
        self.with_location_menu(item, path.clone(), Some(place), cx)
    }

    fn entry_drop_zone(
        &self,
        target: Rc<SidebarPlace>,
        slot: usize,
        count: usize,
        cx: &Context<Self>,
    ) -> Div {
        let marker = target.clone();
        div()
            .absolute()
            .left_0()
            .right_0()
            .flex()
            .map(|zone| match slot {
                0 => zone.top_0().h(relative(0.5)).items_start(),
                n if n == count => zone.bottom_0().h(relative(0.5)).items_end(),
                _ => zone.top(relative(-0.5)).h_full().items_center(),
            })
            .opacity(0.)
            .drag_over::<DraggedEntry>(move |s, drag, _, _| {
                if drag.destination(&marker, slot).is_some() {
                    s.opacity(1.)
                } else {
                    s
                }
            })
            .child(div().w_full().h(px(2.)).bg(self.appearance.palette.accent))
            .on_drop(cx.listener(move |deck, drag: &DraggedEntry, _, cx| {
                if let Some(to) = drag.destination(&target, slot) {
                    deck.update_places(cx, |places| {
                        places.edit(&drag.place, PlaceAction::MoveTo(to))
                    });
                }
            }))
    }

    pub(super) fn max_sidebar_width(&self, window: &Window) -> Pixels {
        let workspace_min = self.appearance.palette.pane_min_width()
            * self.workspace.layout.columns() as f32
            + self.appearance.palette.panel_gap();
        (window.viewport_size().width - workspace_min).max(MIN_SIDEBAR_WIDTH)
    }

    fn drive_row_height(&self) -> Pixels {
        px(46.) + self.appearance.fonts.navigation.extra_height() * 2.
    }

    fn drive_row(&self, i: usize, drive: &Drive, cx: &Context<Self>) -> Stateful<Div> {
        let colors = self.appearance.palette;
        let font = &self.appearance.fonts.navigation;
        let path = drive.path.clone();
        let name: SharedString = drive
            .name
            .as_deref()
            .map(SharedString::from)
            .unwrap_or_else(|| t!("sidebar.system_volume").into());
        let low = drive.low_space();
        let (indicator, summary, detail) = if let Some(used) = drive.used_percent() {
            let free = files::size(drive.free);
            // At large navigation sizes, keep the number and unit together
            // even when there isn't room for the "free" suffix.
            let summary = if self.sidebar.width < px(65. + font.at(11.) * 7.5) {
                free.clone().into()
            } else {
                t!("sidebar.free", size = &free)
            };
            let detail = t!(
                "sidebar.drive_space",
                percent = format!("{used:.1}"),
                free = free,
                total = files::size(drive.total)
            );
            let ring = ProgressCircle::new(("drive-usage", i))
                .size(px(20.))
                .flex_shrink_0()
                .color(if low { colors.warning } else { colors.muted })
                .value(used)
                .accessibility_label(name.clone());
            (ring.into_any_element(), summary, detail)
        } else {
            let icon = glyph("hard-drive", 20., colors.muted);
            let unknown = t!("computer.unavailable");
            (icon.into_any_element(), unknown.clone(), unknown)
        };
        let tip = format!("{name}\n{detail}");
        row()
            .id(("drive", i))
            .role(Role::Link)
            .aria_label(tip.clone())
            .h(self.drive_row_height())
            .flex_shrink_0()
            .pl(px(4.))
            .pr(px(6.))
            .gap(px(6.))
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(colors.strip))
            .child(indicator)
            .child(
                column()
                    .flex_1()
                    .child(
                        font.label(name, 13., colors.ink)
                            .font_weight(FontWeight::MEDIUM)
                            .text_ellipsis_middle(),
                    )
                    .child(font.label(
                        summary,
                        11.,
                        if low {
                            colors.warning
                        } else {
                            colors.secondary
                        },
                    )),
            )
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).max_w(px(420.)).build(window, cx))
            .on_click(
                cx.listener(move |d, _, _, cx| d.navigate(d.workspace.focused, path.clone(), cx)),
            )
    }

    pub(super) fn sidebar(&self, window: &Window, cx: &Context<Self>) -> Div {
        let colors = self.appearance.palette;
        let max_width = self.max_sidebar_width(window);
        // GPUI starts the drag on the first move. A quick drag can end before
        // on_drag_move receives a second event, so apply the initial position too.
        let owner = cx.entity();
        let resize = move |deck: &mut Deck, width: Pixels, cx: &mut Context<Self>| {
            deck.sidebar.width = width.clamp(MIN_SIDEBAR_WIDTH, max_width);
            cx.notify();
        };
        let mut side = column()
            .id("locations")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.sidebar.scroll)
            .px(px(10.))
            .pb(px(16.));
        // Keep indices into the saved order so hidden sections stay in place.
        let visible: Vec<_> = self
            .sidebar
            .places
            .section_order
            .iter()
            .enumerate()
            .filter(|(_, section)| match section {
                Section::Drives => self.settings.enabled(Toggle::Drives),
                Section::Frequent => self.settings.enabled(Toggle::Frequent),
                Section::Recent => self.settings.enabled(Toggle::Recent),
                Section::Tags => {
                    self.settings.enabled(Toggle::Tags) && self.sidebar.tags.used().next().is_some()
                }
                Section::Favorites | Section::Group(_) => true,
            })
            .map(|(i, _)| i)
            .collect();
        for index in 0..visible.len() {
            side = side.child(self.sidebar_section(&visible, index, cx));
        }
        side = side.child(
            group_button("group", t!("sidebar.new_group"))
                .disabled(self.workspace.focused_tab().location.folder().is_none())
                .outline()
                .invisible()
                .group_hover("sidebar-content", |s| s.visible())
                .mt(px(18.))
                .w_full()
                .h(self.sidebar_row_height())
                .on_click(cx.listener(|d, _, w, cx| {
                    if let Some(path) = d.workspace.focused_tab().location.folder() {
                        d.prompt_create(Create::Group, path.to_owned(), w, cx);
                    }
                })),
        );
        let content = column()
            .group("sidebar-content")
            .flex_1()
            .when(cfg!(any(target_os = "macos", windows)), |side| {
                let inset = if cfg!(target_os = "macos") && !window.is_fullscreen() {
                    px(80.)
                } else {
                    px(12.)
                };
                side.child(
                    window_header(false, colors).pl(inset).child(
                        self.appearance
                            .fonts
                            .navigation
                            .label("FileDeck", 13., colors.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(side)
                    .vertical_scrollbar(&self.sidebar.scroll),
            );
        column()
            .relative()
            .w(self.sidebar.width.min(max_width))
            .flex_shrink_0()
            .when(colors.modern, |s| s.p(PANEL_GAP * 0.5))
            .on_drag_move(
                cx.listener(move |deck, event: &DragMoveEvent<ResizeSidebar>, _, cx| {
                    resize(deck, event.event.position.x - event.bounds.left(), cx);
                }),
            )
            .child(
                column()
                    .flex_1()
                    .when_else(
                        colors.modern,
                        |s| s.rounded(PANEL_RADIUS).bg(colors.canvas),
                        |s| s.bg(colors.rail),
                    )
                    .child(content)
                    .child(self.sidebar_tools(cx)),
            )
            .when_some(self.sidebar.icon_picker.as_ref(), |s, (path, y)| {
                s.child(self.sidebar_icon_picker(path, *y, cx))
            })
            .child(
                resize_handle("sidebar-edge", Axis::Horizontal)
                    .with_appearance(colors.divider())
                    .inside(HandleEdge::Trailing)
                    .on_double_click(cx.listener(|deck, _, _, cx| {
                        deck.sidebar.width = DEFAULT_SIDEBAR_WIDTH;
                        cx.notify();
                    }))
                    .on_drag(ResizeSidebar, move |_, _, window, cx| {
                        owner.update(cx, |deck, cx| resize(deck, window.mouse_position().x, cx));
                        cx.new(|_| EmptyView)
                    }),
            )
    }

    fn sidebar_tools(&self, cx: &Context<Self>) -> Div {
        let colors = self.appearance.palette;
        let current = self.workspace.layout;
        let deck = cx.entity();
        let picker = Popover::new("layout-picker")
            .anchor(Anchor::BottomLeft)
            .p(px(4.))
            .bg(colors.strip)
            .trigger(colors.tool("layout", current.icon(), current.name()))
            .content(move |_, _, cx| {
                let mut choices = row().gap(px(3.));
                for layout in [Layout::Single, Layout::Side, Layout::Stack, Layout::Quad] {
                    let deck = deck.clone();
                    choices = choices.child(
                        colors
                            .tool(layout.icon(), layout.icon(), layout.name())
                            .selected(layout == current)
                            .on_click(cx.listener(move |popover, _, window, cx| {
                                popover.dismiss(window, cx);
                                deck.update(cx, |deck, cx| {
                                    deck.set_layout(layout, cx);
                                    deck.focus.focus(window, cx);
                                });
                            })),
                    );
                }
                choices
            });
        row()
            .h(px(42.))
            .flex_shrink_0()
            .px(px(12.))
            .gap(px(4.))
            .when(colors.modern, |s| s.border_t_1().border_color(colors.strip))
            .child(
                colors
                    .tool("settings", "settings", t!("settings.title"))
                    .on_click(cx.listener(|d, _, w, cx| d.open_settings(w, cx))),
            )
            .child(picker)
            .when(colors.modern, |s| s.child(div().flex_1()))
            .child(
                colors
                    .tool("search", "search", t!("search.global"))
                    .accessibility_label(t!("search.global"))
                    .on_click(
                        cx.listener(|d, _, w, cx| d.open_search(d.workspace.focused, None, w, cx)),
                    ),
            )
    }
}
