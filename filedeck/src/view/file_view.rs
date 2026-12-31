use super::*;
use chrono::{DateTime, Datelike, Local};
use gpui_kit::component::{
    Side, button::ButtonCustomVariant, menu::DropdownMenu, tooltip::Tooltip,
};

trait ViewModeExt {
    fn icon(self) -> &'static str;
    fn label(self) -> SharedString;
}
impl ViewModeExt for ViewMode {
    fn icon(self) -> &'static str {
        match self {
            Self::Icons => "layout-grid",
            Self::List => "list",
            Self::Compact => "columns-3",
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::Icons => t!("view.icons"),
            Self::List => t!("view.list"),
            Self::Compact => t!("view.compact"),
        }
        .into()
    }
}

trait IconSizeExt {
    fn label(self) -> SharedString;
}
impl IconSizeExt for IconSize {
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
// The name cell must fit a 17 px icon, two 7 px gaps and 23 px of tag dots.
const COLUMN_MIN: [Pixels; 4] = [px(54.), px(28.), px(40.), px(32.)];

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
    pane: PaneIndex,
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

struct CellText {
    full: SharedString,
    layout: TextLayout,
}

fn tracked_text(value: impl Into<SharedString>) -> (StyledText, CellText) {
    let full = value.into();
    let label = StyledText::new(full.clone());
    let layout = label.layout().clone();
    (label, CellText { full, layout })
}

fn cell_text(value: impl Into<SharedString>, size: f32, color: Hsla) -> (Div, CellText) {
    let (label, tip) = tracked_text(value);
    let content = div()
        .min_w_0()
        .text_size(px(size))
        .text_color(color)
        .truncate()
        .child(label);
    (content, tip)
}

impl CellText {
    fn tooltip(self) -> impl Fn(&mut Window, &mut App) -> AnyView {
        joined_tooltip([self], "")
    }
}

fn joined_tooltip<const N: usize>(
    parts: [CellText; N],
    separator: &'static str,
) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |window, cx| {
        // Read GPUI's final text only on hover, after icons and badges have taken their space.
        if parts
            .iter()
            .all(|part| part.layout.text() == part.full.as_ref())
        {
            return cx.new(|_| EmptyView).into();
        }
        let full = parts
            .each_ref()
            .map(|part| part.full.as_ref())
            .join(separator);
        Tooltip::new(full).max_w(px(480.)).build(window, cx)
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
    fn view_toggle(&self, p: PaneIndex, button: Button, selected: bool, cx: &App) -> Button {
        let colors = self.appearance.palette;
        let (foreground, background) = if self.workspace.focused == p {
            (colors.focus_accent, colors.selection)
        } else {
            (colors.secondary, colors.line)
        };
        button
            .toggled(selected)
            .selected(selected)
            .when(selected, |b| {
                b.custom(
                    ButtonCustomVariant::new(cx)
                        .foreground(foreground)
                        .active(background),
                )
            })
    }

    pub(super) fn view_buttons(&self, p: PaneIndex, view: FileView, cx: &Context<Self>) -> Div {
        let owner = cx.entity();
        let switcher = self
            .appearance
            .palette
            .tool(("view-mode", p.0), view.mode.icon(), t!("view.title"))
            .accessibility_label(view.mode.label())
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                let view = owner.read(cx).workspace[p].tab().view;
                let mut menu = menu.min_w(px(144.)).check_side(Side::Right);
                for mode in [ViewMode::Icons, ViewMode::List, ViewMode::Compact] {
                    menu = menu.item(
                        Self::view_choice(&owner, p, mode.label(), FileView { mode, ..view }, cx)
                            .icon(kit_icon(mode.icon())),
                    );
                }
                menu
            });
        let expanded = self.workspace[p].preview.expanded;
        let label = if expanded {
            t!("preview.collapse")
        } else {
            t!("preview.expand")
        };
        let preview = self
            .appearance
            .palette
            .tool(("toggle-preview", p.0), "eye", label.clone())
            .accessibility_label(label)
            .toggled(expanded)
            .when(self.appearance.palette.modern && expanded, |b| {
                self.view_toggle(p, b, true, cx)
            });
        row()
            .flex_shrink_0()
            .gap(px(4.))
            .when(self.appearance.palette.modern, |s| {
                s.p(px(2.))
                    .gap(px(1.))
                    .rounded(CONTROL_RADIUS)
                    .bg(self.appearance.palette.strip)
            })
            .child(switcher)
            .child(preview.on_click(cx.listener(move |deck, _, window, cx| {
                deck.set_preview(
                    p,
                    PreviewState {
                        expanded: !expanded,
                        ..Default::default()
                    },
                    cx,
                );
                deck.focus.focus(window, cx);
            })))
    }

    fn view_choice(
        owner: &Entity<Self>,
        p: PaneIndex,
        label: SharedString,
        next: FileView,
        cx: &App,
    ) -> PopupMenuItem {
        let checked = owner.read(cx).workspace[p].tab().view == next;
        let owner = owner.downgrade();
        PopupMenuItem::new(label)
            .checked(checked)
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |deck, cx| {
                    deck.set_view(p, next, cx);
                    deck.focus.focus(window, cx);
                });
            })
    }

    pub(super) fn view_menu(
        owner: &Entity<Self>,
        p: PaneIndex,
        mut menu: PopupMenu,
        include_list: bool,
        cx: &App,
    ) -> PopupMenu {
        let view = owner.read(cx).workspace[p].tab().view;
        if include_list {
            for mode in [ViewMode::List, ViewMode::Compact] {
                menu = menu.item(Self::view_choice(
                    owner,
                    p,
                    mode.label(),
                    FileView { mode, ..view },
                    cx,
                ));
            }
            menu = menu.separator();
        }
        for icon_size in IconSize::ALL {
            let label = t!(
                "view.icon_size",
                size = icon_size.label(),
                pixels = icon_size.edge()
            );
            menu = menu.item(Self::view_choice(
                owner,
                p,
                label.into(),
                FileView {
                    mode: ViewMode::Icons,
                    icon_size,
                },
                cx,
            ));
        }
        if include_list
            && owner.read(cx).workspace[p]
                .tab()
                .location
                .folder()
                .is_some()
        {
            let deck = owner.read(cx);
            let remembered = deck.workspace[p]
                .tab()
                .location
                .folder()
                .is_some_and(|path| deck.workspace.folder_views.contains_key(path));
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

    fn icon_header(&self, p: PaneIndex, tab: &Tab, cx: &Context<Self>) -> Div {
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
                                    if deck.workspace[p].tab().sort.column != col {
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
            .h(px(26.) + self.appearance.fonts.files.extra_height())
            .flex_shrink_0()
            .px(px(6.))
            .gap(px(2.))
            .when_else(
                self.appearance.palette.modern,
                |s| s.bg(self.appearance.palette.canvas),
                |s| {
                    s.bg(self.appearance.palette.rail)
                        .border_y_1()
                        .border_color(self.appearance.palette.line)
                },
            )
            .child(field)
            .child(
                small_tool(
                    "reverse",
                    if sort.reverse {
                        "arrow-down"
                    } else {
                        "arrow-up"
                    },
                    t!("view.reverse"),
                )
                .text_color(self.appearance.palette.secondary)
                .on_click(cx.listener(move |deck, _, _, cx| deck.sort(p, sort.column, cx))),
            )
            .child(div().flex_1().min_w_0().when(
                !self.appearance.palette.modern && tab.selected.len() > 1,
                |s| {
                    s.child(text(
                        t!("file.selected", count = tab.selected.len()),
                        11.,
                        self.appearance.palette.secondary,
                    ))
                },
            ));
        if view.mode == ViewMode::Compact {
            return bar;
        }
        if self.tab_ui[&tab.id].list_width < px(340.) {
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
                self.view_toggle(
                    p,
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

    fn set_column_splits(
        &mut self,
        p: PaneIndex,
        splits: Option<[f32; 3]>,
        cx: &mut Context<Self>,
    ) {
        if self.workspace[p].column_splits != splits {
            self.workspace[p].column_splits = splits;
            cx.notify();
        }
    }

    fn cell(&self, p: PaneIndex, col: Column) -> Div {
        let index = col as usize;
        let base = div()
            .min_w(COLUMN_MIN[index])
            .overflow_hidden()
            .when(col == Column::Size, |s| s.text_right());
        if let Some([a, b, c]) = self.workspace[p].column_splits {
            let share = [a, b - a, c - b, 1. - c][index];
            return base.flex_basis(COLUMN_MIN[index]).flex_grow(share);
        }
        match col {
            Column::Name => base.flex_1(),
            Column::Kind => base.w(relative(0.115)),
            // Leave room for the age badge and a timestamp including the year.
            Column::Modified => {
                let side_preview = self.preview_position(p) == PreviewPosition::Right
                    && self.workspace[p].preview.expanded;
                base.w(px(150.) + self.appearance.fonts.files.extra_height() * 8.)
                    .max_w(relative(if side_preview { 0.32 } else { 0.44 }))
            }
            Column::Size => base.w(relative(0.14)),
        }
    }

    pub(super) fn file_headers(&self, p: PaneIndex, tab: &Tab, cx: &Context<Self>) -> Div {
        if tab.view.mode != ViewMode::List {
            return self.icon_header(p, tab, cx);
        }
        let colors = self.appearance.palette;
        let cells = Rc::new(std::array::from_fn(|_| Cell::new(Bounds::default())));
        let mut heads = row()
            .font_family(self.appearance.fonts.files.family.clone())
            .font_weight(FontWeight::MEDIUM)
            .h(px(26.) + self.appearance.fonts.files.extra_height())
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
            .border_b_1()
            .when_else(
                colors.modern,
                |s| s.bg(colors.canvas).border_color(colors.strip),
                |s| s.bg(colors.rail).border_color(colors.line),
            );
        for (index, (col, name)) in sort_columns().into_iter().enumerate() {
            let selected = col == tab.sort.column;
            let name = if !colors.modern && col == Column::Name && tab.selected.len() > 1 {
                t!("file.selected", count = tab.selected.len()).into()
            } else {
                name
            };
            let color = if selected && p == self.workspace.focused {
                colors.focus_accent
            } else {
                colors.secondary
            };
            let (label, tip) = cell_text(name, self.appearance.fonts.files.at(DETAIL_SIZE), color);
            let measured = cells.clone();
            heads = heads.child(
                self.cell(p, col)
                    .id(("sort", index))
                    .relative()
                    .on_prepaint(move |bounds, _, _| measured[index].set(bounds))
                    .cursor_pointer()
                    .hover(|s| s.bg(colors.strip))
                    .tooltip(tip.tooltip())
                    .child(
                        row()
                            .gap(px(4.))
                            .when(col == Column::Size, |s| s.justify_end())
                            .child(label)
                            .when(selected, |s| {
                                s.child(glyph(
                                    if tab.sort.reverse {
                                        "arrow-down"
                                    } else {
                                        "arrow-up"
                                    },
                                    10.,
                                    color,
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
        view: FileView,
        scale: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let entry = &tab.entries[i];
        let (icon, color) = file_mark(
            entry.dir,
            entry.extension.as_deref(),
            self.appearance.palette,
        );
        let edge = if view.mode == ViewMode::Icons {
            view.icon_size.edge()
        } else {
            17.
        };
        let fallback = || glyph(icon, edge, color).into_any_element();
        let Some(key) = crate::app::ImageKey::new(entry, view, scale) else {
            return fallback();
        };
        if let Some(cached) = self.images.get(&key) {
            return cached.map_or_else(fallback, |image| {
                img(image)
                    .size(px(edge))
                    .flex_shrink_0()
                    .when(self.appearance.palette.modern && key.is_thumbnail(), |s| {
                        s.rounded(px(5.))
                    })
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

    pub(super) fn tag_origin(&self, i: usize, entry: &Entry, tab: &Tab) -> Stateful<Div> {
        let parent = entry.path.parent().unwrap_or(&entry.path).to_string_lossy();
        let label = if entry.unavailable {
            t!("tags.unavailable", path = parent).into_owned()
        } else {
            parent.into_owned()
        };
        let (label, tip) = cell_text(
            label,
            self.appearance.fonts.files.at(DETAIL_SIZE),
            self.appearance.palette.muted,
        );
        row()
            .id(("tag-origin", i))
            .w_full()
            .h(self.tab_ui[&tab.id].metrics.source)
            .px(px(4.))
            .when(tab.view.mode == ViewMode::Icons, |s| s.justify_center())
            .when(entry.unavailable, |s| {
                s.gap(px(3.)).child(glyph(
                    "circle-alert",
                    self.appearance.fonts.files.at(12.),
                    self.appearance.palette.secondary,
                ))
            })
            .child(label.text_ellipsis_start())
            .tooltip(tip.tooltip())
    }

    pub(super) fn list_item(
        &self,
        p: PaneIndex,
        e: &Entry,
        selected: bool,
        icon: AnyElement,
        editor: Option<Div>,
    ) -> Div {
        let colors = self.appearance.palette;
        let focused_selection = selected && p == self.workspace.focused;
        let detail = if focused_selection {
            colors.ink
        } else {
            colors.metadata
        };
        let font = &self.appearance.fonts.files;
        let cell = |col| {
            self.cell(p, col)
                .id(("list-cell", col as usize))
                .h_full()
                .flex()
                .flex_col()
                .justify_center()
        };
        let (name, name_tip) = cell_text(e.name.clone(), font.at(13.), colors.ink);
        let kind = if e.dir {
            t!("file.folder")
        } else if let Some(extension) = &e.extension {
            extension.as_str().into()
        } else {
            t!("file.generic")
        };
        let (kind, kind_tip) = cell_text(kind, font.at(DETAIL_SIZE), detail);
        let size = cell(Column::Size).when(!e.dir, |cell| {
            let (size, tip) = cell_text(
                e.size.map(files::size).unwrap_or_else(|| "—".into()),
                font.at(DETAIL_SIZE),
                if focused_selection {
                    colors.ink
                } else {
                    colors.secondary
                },
            );
            cell.tooltip(tip.tooltip())
                .child(size.font_features(TABULAR_DIGITS.clone()))
        });
        let modified = cell(Column::Modified);
        let modified = if let Some(time) = e.modified {
            let (age, tone) = files::age(time);
            let badge = font.label(age, 11., colors.ink);
            let local = DateTime::<Local>::from(time).naive_local();
            let date = files::list_date(local, Local::now().year());
            modified
                .tooltip(move |window, cx| {
                    let (age, _) = files::age(time);
                    Tooltip::new(format!("{age}  {}", files::full_date(time))).build(window, cx)
                })
                .child(
                    row()
                        .gap(px(6.))
                        .child(
                            row()
                                .w(px(40.) + font.extra_height() * 2.)
                                .h(px(18.) + font.extra_height())
                                .flex_shrink_0()
                                .justify_center()
                                .rounded(px(3.))
                                .when(!focused_selection, |s| s.bg(colors.age[tone]))
                                .child(badge),
                        )
                        .child(
                            font.label(date, DETAIL_SIZE, detail)
                                .font_features(TABULAR_DIGITS.clone())
                                .min_w_0(),
                        ),
                )
        } else {
            modified.child(font.label("—", 12., colors.muted))
        };
        row()
            .w_full()
            .h(self.tab_ui[&self.workspace[p].tab().id].metrics.list)
            .pl(LIST_PADDING - FileLayout::GUTTER)
            .pr(LIST_PADDING)
            .gap(COLUMN_GAP)
            .child(
                cell(Column::Name)
                    .when(editor.is_none(), |cell| cell.tooltip(name_tip.tooltip()))
                    .child(
                        row()
                            .gap(px(7.))
                            .child(icon)
                            .child(editor.unwrap_or_else(|| {
                                name.when(focused_selection, |s| s.font_weight(FontWeight::MEDIUM))
                            }))
                            .children(self.tag_dots(&e.path)),
                    ),
            )
            .child(cell(Column::Kind).tooltip(kind_tip.tooltip()).child(kind))
            .child(modified)
            .child(size)
    }

    pub(super) fn compact_item(
        &self,
        i: usize,
        entry: &Entry,
        icon: AnyElement,
        editor: Option<Div>,
        height: Pixels,
    ) -> Stateful<Div> {
        let (name, tip) = cell_text(
            entry.name.clone(),
            self.appearance.fonts.files.at(12.),
            self.appearance.palette.ink,
        );
        row()
            .id(("entry", i))
            .w_full()
            .min_w_0()
            .h(height)
            .rounded(px(3.))
            .gap(px(6.))
            .px(px(4.))
            .child(icon)
            .when(editor.is_none(), |item| item.tooltip(tip.tooltip()))
            .child(editor.unwrap_or_else(|| name.text_ellipsis_middle()))
            .children(self.tag_dots(&entry.path))
    }

    pub(super) fn icon_item(
        &self,
        i: usize,
        tab: &Tab,
        layout: FileLayout,
        icon: AnyElement,
        editor: Option<Div>,
        window: &Window,
    ) -> Stateful<Div> {
        let icon = div().relative().child(icon).children(
            self.tag_dots(&tab.entries[i].path)
                .map(|dots| dots.absolute().bottom_0().right_0()),
        );
        let item = column()
            .id(("entry", i))
            .w_full()
            .items_center()
            .rounded(px(5.))
            .py(px(5.))
            .gap(px(4.))
            .child(icon);
        let line_height = self.tab_ui[&tab.id].metrics.caption_line;
        let size = px(self.appearance.fonts.files.at(12.));
        if let Some(field) = editor {
            return item.child(
                row()
                    .w_full()
                    .h(line_height * 2.)
                    .items_start()
                    .child(field),
            );
        }
        let name = tab.entries[i].name.as_str();
        let width = layout.cell_width(self.tab_ui[&tab.id].list_width);
        // GPUI's middle ellipsis is single-line. Wrap once, then truncate the
        // second line in the middle so the extension remains visible.
        let mut wrapper = window
            .text_system()
            .line_wrapper(font(self.appearance.fonts.files.family.clone()), size);
        let split = wrapper
            .wrap_line(
                &[LineFragment::text(name)],
                (width - px(12.)).max(px(1.)),
                IndentAdjustment::NoIndent,
            )
            .next()
            .map_or(name.len(), |boundary| boundary.ix);
        let (first, rest) = name.split_at(split);
        let line = |s: &str| {
            let (label, tip) = tracked_text(s.to_owned());
            (
                div()
                    .w_full()
                    .truncate()
                    .text_ellipsis_middle()
                    .child(label),
                tip,
            )
        };
        let (first, first_tip) = line(first);
        let caption = column()
            .w_full()
            .h(
                if rest.is_empty() && matches!(tab.location, Location::Tag(_)) {
                    line_height
                } else {
                    line_height * 2.
                },
            )
            .px(px(3.))
            .text_center()
            .text_size(size)
            .line_height(line_height)
            .child(first);
        if rest.is_empty() {
            item.child(caption).tooltip(first_tip.tooltip())
        } else {
            let (second, second_tip) = line(rest);
            // A soft wrap adds no characters to the original filename.
            item.child(caption.child(second))
                .tooltip(joined_tooltip([first_tip, second_tip], ""))
        }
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
