use super::*;
use gpui_kit::component::{button::ButtonCustomVariant, menu::DropdownMenu, tooltip::Tooltip};

fn toggle(button: Button, active: bool, palette: Palette, cx: &App) -> Button {
    button.toggled(active).selected(active).when(active, |b| {
        b.custom(
            ButtonCustomVariant::new(cx)
                .foreground(palette.accent)
                .active(palette.selection),
        )
    })
}

impl IconSize {
    fn label(self) -> SharedString {
        match self {
            Self::Small => t!("view.small"),
            Self::Medium => t!("view.medium"),
            Self::Large => t!("view.large"),
            Self::ExtraLarge => t!("view.extra_large"),
        }
        .into()
    }
}

const LIST_PADDING: Pixels = px(12.);
const COLUMN_GAP: Pixels = px(8.);
const COLUMN_MIN: [Pixels; 4] = [px(52.), px(28.), px(40.), px(32.)];

// Store divider positions as fractions of the space left after the minimums.
// A divider can push its neighbors, but cannot hide a column.
fn resized_splits(widths: [Pixels; 4], divider: usize, delta: Pixels) -> [f32; 3] {
    let extra: [Pixels; 4] = std::array::from_fn(|i| (widths[i] - COLUMN_MIN[i]).max(px(0.)));
    let available = extra.iter().sum::<Pixels>().max(px(1.));
    let target = (extra[..=divider].iter().sum::<Pixels>() + delta).clamp(px(0.), available);
    std::array::from_fn(|i| {
        let position = extra[..=i].iter().sum::<Pixels>();
        let adjusted = if i < divider {
            position.min(target)
        } else if i > divider {
            position.max(target)
        } else {
            target
        };
        adjusted / available
    })
}

struct ResizeColumn {
    pane: usize,
    divider: usize,
    cells: Rc<[Cell<Bounds<Pixels>>; 4]>,
}

impl ResizeColumn {
    fn splits(&self, x: Pixels) -> [f32; 3] {
        // Use the original header bounds throughout the drag, even after a reflow.
        let widths = std::array::from_fn(|i| self.cells[i].get().size.width);
        let origin = self.cells[self.divider].get().right() + COLUMN_GAP * 0.5;
        resized_splits(widths, self.divider, x - origin)
    }
}

fn sort_columns() -> [(Column, SharedString); 4] {
    [
        (Column::Name, t!("column.name").into()),
        (Column::Kind, t!("column.kind").into()),
        (Column::Modified, t!("column.modified").into()),
        (Column::Size, t!("column.size").into()),
    ]
}

impl Deck {
    pub(super) fn view_buttons(&self, p: usize, view: FileView, cx: &Context<Self>) -> Div {
        let mut buttons = row().flex_shrink_0();
        for (mode, icon, label) in [
            (ViewMode::Icons, "layout-grid", t!("view.icons")),
            (ViewMode::List, "list", t!("view.list")),
            (ViewMode::Compact, "columns-3", t!("view.compact")),
        ] {
            buttons = buttons.child(
                toggle(
                    tool(icon, icon, label.clone()).accessibility_label(label),
                    view.mode == mode,
                    self.palette,
                    cx,
                )
                .on_click(cx.listener(move |deck, _, window, cx| {
                    deck.set_view(p, FileView { mode, ..view }, cx);
                    deck.focus.focus(window, cx);
                })),
            );
        }
        buttons
    }

    pub(super) fn view_menu(
        owner: &Entity<Self>,
        p: usize,
        mut menu: PopupMenu,
        include_list: bool,
        cx: &App,
    ) -> PopupMenu {
        let view = owner.read(cx).panes[p].tab().view;
        let choice = |label: SharedString, next: FileView| {
            let owner = owner.downgrade();
            PopupMenuItem::new(label)
                .checked(view == next)
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |deck, cx| {
                        deck.set_view(p, next, cx);
                        deck.focus.focus(window, cx);
                    });
                })
        };
        if include_list {
            menu = menu
                .item(choice(
                    t!("view.list").into(),
                    FileView {
                        mode: ViewMode::List,
                        ..view
                    },
                ))
                .item(choice(
                    t!("view.compact").into(),
                    FileView {
                        mode: ViewMode::Compact,
                        ..view
                    },
                ))
                .separator();
        }
        for icon_size in IconSize::ALL {
            let label = t!(
                "view.icon_size",
                size = icon_size.label(),
                pixels = icon_size.edge()
            );
            menu = menu.item(choice(
                label.into(),
                FileView {
                    mode: ViewMode::Icons,
                    icon_size,
                },
            ));
        }
        if include_list {
            let deck = owner.read(cx);
            let remembered = deck.panes[p]
                .tab()
                .location
                .folder()
                .is_some_and(|path| deck.folder_views.contains_key(path));
            let owner = owner.downgrade();
            menu = menu.separator().item(
                PopupMenuItem::new(t!("view.remember"))
                    .checked(remembered)
                    .on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |deck, cx| {
                            deck.toggle_folder_view(p, cx);
                            deck.focus.focus(window, cx);
                        });
                    }),
            );
        }
        menu
    }

    fn icon_header(&self, p: usize, tab: &Tab, cx: &Context<Self>) -> Div {
        let owner = cx.entity();
        let sort = tab.sort;
        let view = tab.view;
        let columns = sort_columns();
        let name = columns
            .iter()
            .find(|(col, _)| *col == sort.column)
            .unwrap()
            .1
            .clone();
        let field = Button::new("sort-field")
            .ghost()
            .xsmall()
            .compact()
            .label(name)
            .dropdown_caret(true)
            .accessibility_label(t!("view.sort"))
            .dropdown_menu(move |mut menu, _, _| {
                for (col, name) in &columns {
                    let col = *col;
                    let owner = owner.downgrade();
                    menu = menu.item(
                        PopupMenuItem::new(name.clone())
                            .checked(col == sort.column)
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |deck, cx| {
                                    if deck.panes[p].tab().sort.column != col {
                                        deck.sort(p, col, cx);
                                    }
                                    deck.focus.focus(window, cx);
                                });
                            }),
                    );
                }
                menu
            });
        let mut bar = row()
            .h(px(27.))
            .flex_shrink_0()
            .px(px(6.))
            .gap(px(2.))
            .bg(self.palette.rail)
            .border_y_1()
            .border_color(self.palette.line)
            .child(field)
            .child(
                tool(
                    "reverse",
                    if sort.reverse {
                        "arrow-down"
                    } else {
                        "arrow-up"
                    },
                    t!("view.reverse"),
                )
                .xsmall()
                .on_click(cx.listener(move |deck, _, _, cx| deck.sort(p, sort.column, cx))),
            )
            .child(div().flex_1().min_w_0().when(tab.selected.len() > 1, |s| {
                s.child(text(
                    t!("file.selected", count = tab.selected.len()),
                    11.,
                    self.palette.secondary,
                ))
            }));
        if view.mode == ViewMode::Compact {
            return bar;
        }
        if tab.list_width < px(340.) {
            let owner = cx.entity();
            return bar.child(
                Button::new("icon-sizes")
                    .ghost()
                    .xsmall()
                    .compact()
                    .label(view.icon_size.label())
                    .dropdown_caret(true)
                    .accessibility_label(t!("view.size"))
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                        Self::view_menu(&owner, p, menu, false, cx)
                    }),
            );
        }
        for (index, icon_size) in IconSize::ALL.into_iter().enumerate() {
            bar = bar.child(
                toggle(
                    Button::new(("size", index))
                        .ghost()
                        .xsmall()
                        .compact()
                        .label(icon_size.label())
                        .tooltip(t!(
                            "view.icon_size",
                            size = icon_size.label(),
                            pixels = icon_size.edge()
                        )),
                    icon_size == view.icon_size,
                    self.palette,
                    cx,
                )
                .on_click(cx.listener(move |deck, _, window, cx| {
                    deck.set_view(p, FileView { icon_size, ..view }, cx);
                    deck.focus.focus(window, cx);
                })),
            );
        }
        bar
    }

    fn set_column_splits(&mut self, p: usize, splits: Option<[f32; 3]>, cx: &mut Context<Self>) {
        if self.panes[p].column_splits != splits {
            self.panes[p].column_splits = splits;
            cx.notify();
        }
    }

    fn cell(&self, p: usize, col: Column) -> Div {
        let index = col as usize;
        let base = div()
            .min_w(COLUMN_MIN[index])
            .overflow_hidden()
            .when(col == Column::Size, |s| s.text_right());
        if let Some([a, b, c]) = self.panes[p].column_splits {
            let share = [a, b - a, c - b, 1. - c][index];
            return base.flex_basis(COLUMN_MIN[index]).flex_grow(share);
        }
        match col {
            Column::Name => base.flex_1(),
            Column::Kind => base.w(relative(0.115)),
            Column::Modified => base.w(px(150.)).when(
                self.settings.preview_position == PreviewPosition::Right
                    && self.panes[p].preview.expanded,
                |s| s.max_w(relative(0.32)),
            ),
            Column::Size => base.w(relative(0.14)),
        }
    }

    pub(super) fn file_headers(&self, p: usize, tab: &Tab, cx: &Context<Self>) -> Div {
        if tab.view.mode != ViewMode::List {
            return self.icon_header(p, tab, cx);
        }
        let colors = self.palette;
        let cells = Rc::new(std::array::from_fn(|_| Cell::new(Bounds::default())));
        let mut heads = row()
            .h(px(27.))
            .flex_shrink_0()
            .px(LIST_PADDING)
            .on_drag_move(
                cx.listener(move |deck, event: &DragMoveEvent<ResizeColumn>, _, cx| {
                    let drag = event.drag(cx);
                    if drag.pane == p {
                        deck.set_column_splits(p, Some(drag.splits(event.event.position.x)), cx);
                    }
                }),
            )
            .bg(colors.rail)
            .border_y_1()
            .border_color(colors.line);
        for (index, (col, name)) in sort_columns().into_iter().enumerate() {
            let selected = col == tab.sort.column;
            let name = if col == Column::Name && tab.selected.len() > 1 {
                t!("file.selected", count = tab.selected.len()).into()
            } else {
                name
            };
            let measured = cells.clone();
            heads = heads.child(
                self.cell(p, col)
                    .id(("sort", index))
                    .relative()
                    .on_prepaint(move |bounds, _, _| measured[index].set(bounds))
                    .cursor_pointer()
                    .hover(|s| s.bg(colors.strip))
                    .child(
                        row()
                            .gap(px(4.))
                            .when(col == Column::Size, |s| s.justify_end())
                            .child(text(
                                name,
                                11.,
                                if selected {
                                    colors.accent
                                } else {
                                    colors.secondary
                                },
                            ))
                            .when(selected, |s| {
                                s.child(glyph(
                                    if tab.sort.reverse {
                                        "arrow-down"
                                    } else {
                                        "arrow-up"
                                    },
                                    10.,
                                    colors.accent,
                                ))
                            }),
                    )
                    .on_click(cx.listener(move |d, _, _, cx| d.sort(p, col, cx))),
            );
            if col != Column::Size {
                let owner = cx.entity();
                let drag = ResizeColumn {
                    pane: p,
                    divider: index,
                    cells: cells.clone(),
                };
                heads = heads.child(
                    row()
                        .id(("column-divider", index))
                        .group("column-divider")
                        .cursor_col_resize()
                        .w(COLUMN_GAP)
                        .flex_shrink_0()
                        .h_full()
                        .justify_center()
                        .child(
                            div()
                                .w(px(1.))
                                .h(px(15.))
                                .group_hover("column-divider", |s| s.bg(colors.accent)),
                        )
                        .on_double_click(cx.listener(move |deck, _, _, cx| {
                            deck.set_column_splits(p, None, cx);
                        }))
                        .on_drag(drag, move |drag, _, window, cx| {
                            owner.update(cx, |deck, cx| {
                                deck.set_column_splits(
                                    p,
                                    Some(drag.splits(window.mouse_position().x)),
                                    cx,
                                )
                            });
                            cx.new(|_| EmptyView)
                        }),
                );
            }
        }
        heads
    }

    pub(super) fn file_image(
        &self,
        tab: &Tab,
        i: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let entry = &tab.entries[i];
        let (icon, color) = mark(entry, self.palette);
        let edge = if tab.view.mode == ViewMode::Icons {
            tab.view.icon_size.edge()
        } else {
            17.
        };
        let fallback = || glyph(icon, edge, color).into_any_element();
        let Some(key) = crate::app::ImageKey::new(entry, tab.view, window.scale_factor()) else {
            return fallback();
        };
        if let Some(cached) = self.images.get(&key) {
            return cached.map_or_else(fallback, |image| {
                img(image)
                    .size(px(edge))
                    .flex_shrink_0()
                    .object_fit(ObjectFit::Contain)
                    .into_any_element()
            });
        }
        let id = tab.id;
        let owner = cx.weak_entity();
        div()
            .relative()
            .size(px(edge))
            .flex_shrink_0()
            .child(fallback())
            .on_prepaint(move |bounds, window, cx| {
                if bounds.intersects(&window.content_mask().bounds) {
                    let _ = owner.update(cx, |deck, cx| deck.request_image(id, i, key, cx));
                }
            })
            .into_any_element()
    }

    pub(super) fn list_item(&self, p: usize, e: &Entry, icon: AnyElement) -> Div {
        let colors = self.palette;
        let age = e.modified.map(files::modified);
        let modified = if let Some((age, tone, date)) = age {
            row()
                .gap(px(6.))
                .child(
                    row()
                        .w(px(40.))
                        .h(px(18.))
                        .flex_shrink_0()
                        .justify_center()
                        .rounded(px(3.))
                        .bg(colors.age[tone])
                        .child(text(age, 11., colors.ink)),
                )
                .child(text(date, 11., colors.secondary))
        } else {
            text("—", 12., colors.muted)
        };
        row()
            .w_full()
            .h(FileView::LIST_ROW)
            .pl(LIST_PADDING - FileView::GUTTER)
            .pr(LIST_PADDING)
            .gap(COLUMN_GAP)
            .border_b_1()
            .border_color(colors.row_line)
            .child(
                self.cell(p, Column::Name)
                    .child(row().gap(px(8.)).child(icon).child(text(
                        e.name.clone(),
                        13.,
                        colors.ink,
                    ))),
            )
            .child(self.cell(p, Column::Kind).child(text(
                if e.dir {
                    t!("file.folder")
                } else if let Some(extension) = &e.extension {
                    extension.as_str().into()
                } else {
                    t!("file.generic")
                },
                11.,
                colors.secondary,
            )))
            .child(self.cell(p, Column::Modified).child(modified))
            .child(self.cell(p, Column::Size).child(text(
                e.size.map(files::size).unwrap_or_else(|| "—".into()),
                11.,
                colors.secondary,
            )))
    }

    pub(super) fn compact_item(&self, i: usize, entry: &Entry, icon: AnyElement) -> Stateful<Div> {
        let name = SharedString::from(entry.name.clone());
        row()
            .id(("entry", i))
            .w_full()
            .min_w_0()
            .h(px(24.))
            .rounded(px(3.))
            .gap(px(6.))
            .px(px(4.))
            .child(icon)
            .child(
                text(name.clone(), 12., self.palette.ink)
                    .min_w_0()
                    .text_ellipsis_middle(),
            )
            .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
    }

    pub(super) fn icon_item(
        i: usize,
        tab: &Tab,
        icon: AnyElement,
        window: &Window,
        cx: &App,
    ) -> Stateful<Div> {
        let name = SharedString::from(tab.entries[i].name.clone());
        let width = (tab.list_width - FileView::GUTTER * 2.) / tab.columns() as f32;
        // GPUI's middle ellipsis is single-line. Wrap once, then truncate the
        // second line in the middle so the extension remains visible.
        let mut wrapper = cx
            .text_system()
            .line_wrapper(window.text_style().font(), px(12.));
        let split = wrapper
            .wrap_line(
                &[LineFragment::text(&name)],
                (width - px(12.)).max(px(1.)),
                IndentAdjustment::NoIndent,
            )
            .next()
            .map_or(name.len(), |boundary| boundary.ix);
        let (first, rest) = name.split_at(split);
        let line = |s: &str| {
            div()
                .w_full()
                .truncate()
                .text_ellipsis_middle()
                .child(s.to_owned())
        };
        column()
            .id(("entry", i))
            .w_full()
            .items_center()
            .rounded(px(5.))
            .py(px(5.))
            .gap(px(4.))
            .child(icon)
            .child(
                column()
                    .w_full()
                    .h(px(32.))
                    .px(px(3.))
                    .text_center()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .child(line(first))
                    .when(!rest.is_empty(), |s| s.child(line(rest))),
            )
            .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{COLUMN_MIN, resized_splits};
    use gpui_kit::px;

    #[test]
    fn dragging_a_divider_first_redistributes_the_two_adjacent_columns() {
        let widths = COLUMN_MIN.map(|min| min + px(50.));
        assert_eq!(resized_splits(widths, 0, px(25.)), [0.375, 0.5, 0.75]);
        assert_eq!(resized_splits(widths, 1, px(-25.)), [0.25, 0.375, 0.75]);
        assert_eq!(resized_splits(widths, 2, px(25.)), [0.25, 0.5, 0.875]);
    }

    #[test]
    fn dragging_past_minimums_pushes_other_dividers_without_crossing() {
        let widths = COLUMN_MIN.map(|min| min + px(50.));
        assert_eq!(resized_splits(widths, 0, px(75.)), [0.625, 0.625, 0.75]);
        assert_eq!(resized_splits(widths, 2, px(-75.)), [0.25, 0.375, 0.375]);
        assert_eq!(resized_splits(widths, 0, px(500.)), [1.; 3]);
        assert_eq!(resized_splits(widths, 2, px(-500.)), [0.; 3]);
    }
}
