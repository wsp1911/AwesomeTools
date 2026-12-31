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

    fn start(
        &self,
        deck: &Deck,
        pane: PaneIndex,
        index: usize,
        offset: Point<Pixels>,
    ) -> EntryPreview {
        let colors = deck.appearance.palette;
        let tab = deck.workspace[pane].tab();
        let paths = self.0.get_or_init(|| {
            if tab.selected.contains(index) {
                tab.selected_paths()
            } else {
                Vec::new()
            }
        });
        let scrolls = deck
            .workspace
            .visible()
            .iter()
            .map(|pane| {
                deck.tab_ui[&pane.tab().id]
                    .scroll
                    .0
                    .borrow()
                    .base_handle
                    .clone()
            })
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
        let accent = self.appearance.palette.accent;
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
        pane_index: PaneIndex,
        entry_index: usize,
        tab: &Tab,
        layout: FileLayout,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let entry = &tab.entries[entry_index];
        let selected = tab.selected.contains(entry_index);
        let colors = self.appearance.palette;
        let artwork = self.file_image(tab, entry_index, tab.view, window.scale_factor(), cx);
        let path = entry.path.clone();
        let dir = entry.dir;
        let editor = self.editor.as_ref().filter(|editor| {
            editor.tab_id == tab.id
                && matches!(&editor.target, EditTarget::Entry(target) if target == &path)
        });
        let field = editor.map(|editor| self.edit_field(editor, cx));
        let item = match tab.view.mode {
            ViewMode::Compact => self.compact_item(
                entry_index,
                entry,
                artwork,
                field,
                self.tab_ui[&tab.id].metrics.compact,
            ),
            ViewMode::List => self
                .list_item(pane_index, entry, selected, artwork, field)
                .id(("entry", entry_index)),
            ViewMode::Icons => self.icon_item(entry_index, tab, layout, artwork, field, window),
        };
        let tagged = matches!(tab.location, Location::Tag(_));
        let item = if tagged {
            column()
                .id(("tag-result", entry_index))
                .w_full()
                .h(layout.item_height())
                .justify_center()
                .child(item)
                .child(self.tag_origin(entry_index, entry, tab))
        } else {
            item
        };
        let list = tab.view.mode == ViewMode::List;
        let item = item
            .font_family(self.appearance.fonts.files.family.clone())
            .when(colors.modern && !list, |s| s.rounded(CONTROL_RADIUS))
            .when(selected && !list, |s| {
                highlight_selection(s, colors, self.workspace.focused == pane_index)
            });
        // Text selection in the editor must not drag or open the underlying file.
        if editor.is_some() {
            return item.into_any_element();
        }
        let item = item.when(!selected && !list, |s| s.hover(|s| s.bg(colors.strip)));
        self.bind_entry_events(item, pane_index, entry_index, path, dir, cx)
    }

    fn bind_entry_events(
        &self,
        item: Stateful<Div>,
        pane_index: PaneIndex,
        entry_index: usize,
        path: PathBuf,
        dir: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        let deck = cx.entity();
        let colors = self.appearance.palette;
        item.on_drag(DraggedFiles::default(), move |drag, offset, _, cx| {
            cx.new(|cx| drag.start(deck.read(cx), pane_index, entry_index, offset))
        })
        .when(dir, |row| {
            self.file_drop_target(row, &path, colors.accent.opacity(0.25), cx)
        })
        .on_any_mouse_down(cx.listener(move |deck, event: &MouseDownEvent, w, cx| {
            let additive = event.modifiers.secondary(cx);
            let action = match event.button {
                MouseButton::Right => Select::Press(entry_index),
                MouseButton::Left => {
                    // Keep the list background from clearing a row selection.
                    cx.stop_propagation();
                    if event.modifiers.shift {
                        Select::Range {
                            end: entry_index,
                            additive,
                        }
                    } else if additive {
                        Select::Toggle(entry_index)
                    } else {
                        Select::Press(entry_index)
                    }
                }
                _ => return,
            };
            deck.focus.focus(w, cx);
            deck.select(pane_index, action, cx);
        }))
        .on_click(cx.listener({
            let path = path.clone();
            move |deck, event: &ClickEvent, _, cx| {
                let ClickEvent::Mouse(click) = event else {
                    return;
                };
                if click.down.modifiers.shift || click.down.modifiers.secondary(cx) {
                    return;
                }
                // A drag consumes the press, so only a completed click collapses a group.
                deck.select(pane_index, Select::Only(entry_index), cx);
                match event.click_count() {
                    1 => deck.preview_after_click(pane_index, entry_index, cx),
                    2 => deck.activate(pane_index, path.clone(), dir, cx),
                    _ => {}
                }
            }
        }))
        .context_menu(move |menu, window, cx| {
            PathMenu {
                owner: owner.clone(),
                path: &path,
            }
            .for_entry(menu, pane_index, entry_index, dir, window, cx)
        })
        .into_any_element()
    }

    // Keep the full-width hover target and the marquee gutter independent
    // of the inset selection background.
    fn list_row(&self, pane_index: PaneIndex, tab: &Tab, entry_index: usize) -> Stateful<Div> {
        let colors = self.appearance.palette;
        let focused = pane_index == self.workspace.focused;
        let selected = tab.selected.contains(entry_index);
        let row = div()
            .id(("list-row", entry_index))
            .w_full()
            .pl(FileLayout::GUTTER);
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
            .when(
                !selected || entry_index == 0 || !tab.selected.contains(entry_index - 1),
                |s| s.rounded_t(CONTROL_RADIUS),
            )
            .when(!selected || !tab.selected.contains(entry_index + 1), |s| {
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
        pane_index: PaneIndex,
        tab: &Tab,
        layout: FileLayout,
        cx: &Context<Self>,
    ) -> AnyElement {
        let colors = self.appearance.palette;
        let message = if tab.is_loading() {
            Some(("loader", t!("folder.loading").into()))
        } else if let Some(entry) = &tab.error {
            Some((
                "circle-alert",
                t!("folder.error", error = entry).into_owned(),
            ))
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
        uniform_list(("files", tab.id.0), row_count, move |range, window, cx| {
            owner.update(cx, |deck, cx| {
                let tab = deck.workspace[pane_index].tab();
                let render_row = |line: usize| {
                    let entries = layout.entries(line, tab.entries.len());
                    if tab.view.mode == ViewMode::List {
                        return deck
                            .list_row(pane_index, tab, entries.start)
                            .child(deck.item(pane_index, entries.start, tab, layout, window, cx))
                            .into_any_element();
                    }
                    row()
                        .w_full()
                        .px(FileLayout::GUTTER)
                        .h(row_height)
                        .children(entries.map(|entry_index| {
                            div()
                                .w(relative(1. / layout.columns as f32))
                                .min_w_0()
                                .px(FileLayout::CELL_PADDING)
                                .child(deck.item(pane_index, entry_index, tab, layout, window, cx))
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
        .track_scroll(&self.tab_ui[&tab.id].scroll)
        // Keep room for the folder menu without scaling it with the icons.
        .pb(row_height.min(px(28.)))
        .size_full()
        .into_any_element()
    }
}
