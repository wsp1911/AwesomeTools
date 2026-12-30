use super::*;
use crate::app::can_move_to;
use std::cell::OnceCell;

// GPUI creates a payload per visible row. Snapshot paths only once a drag starts,
// after the mouse press has updated the selection.
#[derive(Default)]
struct DraggedFiles(OnceCell<Vec<PathBuf>>);

impl DraggedFiles {
    fn paths(&self) -> &[PathBuf] {
        self.0.get().map_or(&[], Vec::as_slice)
    }

    fn start(&self, deck: &Deck, pane: usize, index: usize, offset: Point<Pixels>) -> EntryPreview {
        let colors = deck.palette;
        let tab = deck.panes[pane].tab();
        let paths = self.0.get_or_init(|| {
            if tab.selected.contains(index) {
                tab.selected_paths()
            } else {
                Vec::new()
            }
        });
        let scrolls = deck.panes[..deck.layout.count()]
            .iter()
            .map(|pane| pane.tab().scroll.0.borrow().base_handle.clone())
            .collect();
        let icon = tab
            .entries
            .get(index)
            .map_or(("file", colors.secondary), |entry| {
                file_mark(entry.dir, entry.extension.as_deref(), colors)
            });
        EntryPreview {
            name: match paths.as_slice() {
                [one] => files::label(one).into(),
                _ => t!("file.selected", count = paths.len()).into(),
            },
            icon,
            colors,
            offset,
            scrolls,
        }
    }
}

fn highlight_selection<T: Styled>(item: T, colors: Palette, focused: bool) -> T {
    item.bg(if focused {
        colors.focused_selection
    } else {
        colors.retained_selection
    })
}

impl Deck {
    pub(super) fn file_drop_target<E: InteractiveElement>(
        &self,
        element: E,
        dir: &Path,
        highlight: Hsla,
        cx: &Context<Self>,
    ) -> E {
        let dest = dir.to_owned();
        let target = dest.clone();
        let accent = self.palette.accent;
        element
            .drag_over::<DraggedFiles>(move |s, drag, _, _| {
                if can_move_to(drag.paths(), &target) {
                    s.bg(highlight).border_color(accent)
                } else {
                    s
                }
            })
            // A folder row consumes the drop before its enclosing list, even for a no-op.
            .on_drop(cx.listener(move |deck, drag: &DraggedFiles, _, cx| {
                deck.move_entries(drag.paths(), &dest, cx);
            }))
    }

    fn item(
        &self,
        p: usize,
        i: usize,
        tab: &Tab,
        layout: FileLayout,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let e = &tab.entries[i];
        let selected = tab.selected.contains(i);
        let colors = self.palette;
        let artwork = self.file_image(tab, i, tab.view, window.scale_factor(), cx);
        let path = e.path.clone();
        let dir = e.dir;
        let editor = self.editor.as_ref().filter(|editor| {
            editor.tab_id == tab.id
                && matches!(&editor.target, EditTarget::Entry(target) if target == &path)
        });
        let field = editor.map(|editor| self.edit_field(editor, cx));
        let item = match tab.view.mode {
            ViewMode::Compact => self.compact_item(i, e, artwork, field, tab.metrics.compact),
            ViewMode::List => self
                .list_item(p, e, selected, artwork, field)
                .id(("entry", i)),
            ViewMode::Icons => self.icon_item(i, tab, layout, artwork, field, window),
        };
        let tagged = matches!(tab.location, Location::Tag(_));
        let item = if tagged {
            column()
                .id(("tag-result", i))
                .w_full()
                .h(layout.item_height())
                .justify_center()
                .child(item)
                .child(self.tag_origin(i, e, tab))
        } else {
            item
        };
        let list = tab.view.mode == ViewMode::List;
        let item = item
            .font_family(self.fonts.files.family.clone())
            .when(colors.modern && !list, |s| s.rounded(CONTROL_RADIUS))
            .when(selected && !list, |s| {
                highlight_selection(s, colors, self.focused == p)
            });
        // Text selection in the editor must not drag or open the underlying file.
        if editor.is_some() {
            return item.into_any_element();
        }
        let item = item.when(!selected && !list, |s| s.hover(|s| s.bg(colors.strip)));
        self.bind_entry_events(item, p, i, path, dir, cx)
    }

    fn bind_entry_events(
        &self,
        item: Stateful<Div>,
        p: usize,
        i: usize,
        path: PathBuf,
        dir: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        let deck = cx.entity();
        let colors = self.palette;
        item.on_drag(DraggedFiles::default(), move |drag, offset, _, cx| {
            cx.new(|cx| drag.start(deck.read(cx), p, i, offset))
        })
        .when(dir, |row| {
            self.file_drop_target(row, &path, colors.accent.opacity(0.25), cx)
        })
        .on_any_mouse_down(cx.listener(move |d, event: &MouseDownEvent, w, cx| {
            let additive = event.modifiers.secondary(cx);
            let action = match event.button {
                MouseButton::Right => Select::Press(i),
                MouseButton::Left => {
                    // Keep the list background from clearing a row selection.
                    cx.stop_propagation();
                    if event.modifiers.shift {
                        Select::Range { end: i, additive }
                    } else if additive {
                        Select::Toggle(i)
                    } else {
                        Select::Press(i)
                    }
                }
                _ => return,
            };
            d.focus.focus(w, cx);
            d.select(p, action, cx);
        }))
        .on_click(cx.listener({
            let path = path.clone();
            move |d, event: &ClickEvent, _, cx| {
                let ClickEvent::Mouse(click) = event else {
                    return;
                };
                if click.down.modifiers.shift || click.down.modifiers.secondary(cx) {
                    return;
                }
                // A drag consumes the press, so only a completed click collapses a group.
                d.select(p, Select::Only(i), cx);
                match event.click_count() {
                    1 => d.preview_after_click(p, i, cx),
                    2 => d.activate(p, path.clone(), dir, cx),
                    _ => {}
                }
            }
        }))
        .context_menu(move |menu, window, cx| {
            PathMenu {
                owner: owner.clone(),
                path: &path,
            }
            .for_entry(menu, p, i, dir, window, cx)
        })
        .into_any_element()
    }

    // Keep the full-width hover target and the marquee gutter independent
    // of the inset selection background.
    fn list_row(&self, p: usize, tab: &Tab, i: usize) -> Stateful<Div> {
        let colors = self.palette;
        let focused = p == self.focused;
        let selected = tab.selected.contains(i);
        let row = div().id(("list-row", i)).w_full().pl(FileLayout::GUTTER);
        if !colors.modern {
            return row.when_else(
                selected,
                |s| highlight_selection(s, colors, focused),
                |s| s.hover(|s| s.bg(colors.strip)),
            );
        }

        let background = div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(PANEL_GAP)
            .right(PANEL_GAP)
            .when(!selected || i == 0 || !tab.selected.contains(i - 1), |s| {
                s.rounded_t(CONTROL_RADIUS)
            })
            .when(!selected || !tab.selected.contains(i + 1), |s| {
                s.rounded_b(CONTROL_RADIUS)
            })
            .when_else(
                selected,
                |s| highlight_selection(s, colors, focused),
                |s| s.group_hover("file-row", |s| s.bg(colors.strip)),
            );
        row.relative().group("file-row").child(background)
    }

    pub(super) fn file_list(
        &self,
        p: usize,
        tab: &Tab,
        layout: FileLayout,
        cx: &Context<Self>,
    ) -> AnyElement {
        let colors = self.palette;
        let message = if tab.is_loading() {
            Some(("loader", t!("folder.loading").into()))
        } else if let Some(e) = &tab.error {
            Some(("circle-alert", t!("folder.error", error = e).into_owned()))
        } else if tab.entries.is_empty() && matches!(tab.location, Location::Tag(_)) {
            Some(("tag", t!("tags.empty").into()))
        } else if tab.entries.is_empty() {
            Some(("folder-open", t!("folder.empty").into()))
        } else {
            None
        };
        if let Some((icon, label)) = message {
            return column()
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(glyph(icon, 24., colors.muted))
                .child(text(label, 13., colors.secondary))
                .into_any_element();
        }
        let owner = cx.entity();
        let row_count = layout.row_count(tab.entries.len());
        let row_height = layout.row_height;
        uniform_list(("files", tab.id), row_count, move |range, window, cx| {
            owner.update(cx, |d, cx| {
                let tab = d.panes[p].tab();
                let render_row = |line: usize| {
                    let entries = layout.entries(line, tab.entries.len());
                    if tab.view.mode == ViewMode::List {
                        return d
                            .list_row(p, tab, entries.start)
                            .child(d.item(p, entries.start, tab, layout, window, cx))
                            .into_any_element();
                    }
                    row()
                        .w_full()
                        .px(FileLayout::GUTTER)
                        .h(row_height)
                        .children(entries.map(|i| {
                            div()
                                .w(relative(1. / layout.columns as f32))
                                .min_w_0()
                                .px(FileLayout::CELL_PADDING)
                                .child(d.item(p, i, tab, layout, window, cx))
                        }))
                        .into_any_element()
                };
                // GPUI excludes bottom padding from the visible range. Let the next
                // row paint into that space until we reach the end of the directory.
                let next = range.end;
                range
                    .map(|line| {
                        let row = render_row(line);
                        if line + 1 == next && next < row_count {
                            div()
                                .w_full()
                                .h(row_height)
                                .child(row)
                                .child(render_row(next))
                                .into_any_element()
                        } else {
                            row
                        }
                    })
                    .collect::<Vec<_>>()
            })
        })
        .track_scroll(&tab.scroll)
        // Keep room for the folder menu without scaling it with the icons.
        .pb(row_height.min(px(28.)))
        .size_full()
        .into_any_element()
    }
}
