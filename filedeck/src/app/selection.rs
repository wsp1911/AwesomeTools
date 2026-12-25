use super::{Deck, FileView, Tab, ViewMode};
use gpui_kit::{Bounds, Context, Pixels, Point, point, px, size};
use std::{collections::BTreeSet, path::PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub(super) indices: BTreeSet<usize>,
    pub(super) lead: Option<usize>,
    pub(super) anchor: Option<usize>,
}

pub enum Select {
    Clear,
    All,
    Only(usize),
    // Pressing an already selected row must leave the group available to drag or right-click.
    Press(usize),
    Toggle(usize),
    Range { end: usize, additive: bool },
}

impl Rows {
    pub fn single(i: usize) -> Self {
        Self {
            indices: [i].into(),
            lead: Some(i),
            anchor: Some(i),
        }
    }

    pub fn contains(&self, i: usize) -> bool {
        self.indices.contains(&i)
    }

    pub fn len(&self) -> usize {
        self.indices.len()
    }

    pub fn lead(&self) -> Option<usize> {
        self.lead
    }

    pub(super) fn apply(&mut self, action: Select, count: usize) {
        match action {
            Select::Clear => *self = Self::default(),
            Select::All => {
                self.indices = (0..count).collect();
                self.lead = self.lead.or_else(|| self.indices.first().copied());
                self.anchor = self.lead;
            }
            Select::Press(i) if self.contains(i) => {}
            Select::Press(i) | Select::Only(i) => *self = Self::single(i),
            Select::Toggle(i) => {
                if self.indices.remove(&i) {
                    if self.lead == Some(i) {
                        self.lead = self.indices.last().copied();
                    }
                } else {
                    self.indices.insert(i);
                    self.lead = Some(i);
                }
                self.anchor = self.lead;
            }
            Select::Range { end, additive } => {
                let start = *self.anchor.get_or_insert(end);
                if !additive {
                    self.indices.clear();
                }
                self.indices.extend(start.min(end)..=start.max(end));
                self.lead = Some(end);
            }
        }
    }
}

impl Tab {
    pub fn selected_entries(&self) -> impl Iterator<Item = &crate::files::Entry> {
        self.selected
            .indices
            .iter()
            .filter_map(|&i| self.entries.get(i))
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected_entries().map(|e| e.path.clone()).collect()
    }
}

impl Deck {
    pub fn select(&mut self, p: usize, action: Select, cx: &mut Context<Self>) {
        self.focused = p;
        let tab = self.panes[p].tab_mut();
        if tab.is_loading() {
            return;
        }
        tab.pending_click = None;
        tab.marquee = None;
        tab.selected.apply(action, tab.entries.len());
        cx.notify();
    }
}

pub struct Marquee {
    start: Point<Pixels>,
    end: Point<Pixels>,
    before: Rows,
    additive: bool,
    pub dragging: bool,
}

impl Marquee {
    pub fn rect(&self) -> Bounds<Pixels> {
        Bounds::from_corners(self.start.min(&self.end), self.start.max(&self.end))
    }

    fn rows(&self, view: FileView, width: Pixels, count: usize, height: Pixels) -> Rows {
        let rect = self.rect();
        let columns = view.columns(width);
        let first = (rect.top() / height).floor() as usize;
        let end = ((rect.bottom() / height).floor() as usize + 1).min(count.div_ceil(columns));
        let cell = (width - FileView::GUTTER * 2.) / columns as f32;
        let mut rows = if self.additive {
            self.before.clone()
        } else {
            Rows::default()
        };
        let pad = FileView::CELL_PADDING;
        for i in first * columns..(end * columns).min(count) {
            let y = height * (i / columns);
            let bounds = if view.mode == ViewMode::List {
                Bounds::new(
                    point(FileView::GUTTER, y),
                    size(width - FileView::GUTTER, height),
                )
            } else {
                let x = FileView::GUTTER + cell * (i % columns);
                let gap = if view.mode == ViewMode::Icons {
                    pad
                } else {
                    px(1.)
                };
                Bounds::new(
                    point(x + pad, y + gap),
                    size(cell - pad * 2., height - gap * 2.),
                )
            };
            if rect.intersects(&bounds) {
                rows.indices.insert(i);
                rows.anchor.get_or_insert(i);
                rows.lead = Some(i);
            }
        }
        rows
    }
}

impl Deck {
    pub fn begin_marquee(
        &mut self,
        p: usize,
        position: Point<Pixels>,
        additive: bool,
        cx: &mut Context<Self>,
    ) {
        self.focused = p;
        let tab = self.panes[p].tab_mut();
        if tab.is_loading() || tab.entries.is_empty() {
            return;
        }
        tab.pending_click = None;
        let scroll = &tab.scroll.0.borrow().base_handle;
        let start = position - scroll.bounds().origin - scroll.offset();
        let before = if additive {
            tab.selected.clone()
        } else {
            std::mem::take(&mut tab.selected)
        };
        tab.marquee = Some(Marquee {
            start,
            end: start,
            before,
            additive,
            dragging: false,
        });
        cx.notify();
    }

    pub fn extend_marquee(&mut self, p: usize, position: Point<Pixels>, cx: &mut Context<Self>) {
        let tab = self.panes[p].tab_mut();
        let height = tab.row_height();
        let Some(drag) = tab.marquee.as_mut() else {
            return;
        };
        let scroll = &tab.scroll.0.borrow().base_handle;
        let area = scroll.bounds();
        let end =
            position.clamp(&area.origin, &area.bottom_right()) - area.origin - scroll.offset();
        if !drag.dragging
            && (end.x - drag.start.x)
                .abs()
                .max((end.y - drag.start.y).abs())
                < px(3.)
        {
            return;
        }
        drag.dragging = true;
        drag.end = end;
        tab.selected = drag.rows(tab.view, area.size.width, tab.entries.len(), height);
        cx.notify();
    }

    pub fn end_marquee(&mut self, p: usize, cancel: bool, cx: &mut Context<Self>) {
        let tab = self.panes[p].tab_mut();
        if let Some(drag) = tab.marquee.take() {
            if cancel {
                tab.selected = drag.before;
            }
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FileView, Marquee, Rows, Select::*, ViewMode, point, px};

    #[test]
    fn marquee_uses_cells_in_both_directions_and_ignores_empty_slots() {
        let grid = FileView {
            mode: ViewMode::Icons,
            ..Default::default()
        };
        let mut drag = Marquee {
            start: point(px(8.), px(0.)),
            end: point(px(180.), px(160.)),
            before: Rows::single(2),
            additive: false,
            dragging: true,
        };
        let rows = drag.rows(grid, px(400.), 5, grid.row_height());
        assert_eq!(rows.indices, [0, 1, 4].into());
        std::mem::swap(&mut drag.start, &mut drag.end);
        assert_eq!(drag.rows(grid, px(400.), 5, grid.row_height()), rows);
        drag.additive = true;
        assert_eq!(
            drag.rows(grid, px(400.), 5, grid.row_height()).indices,
            [0, 1, 2, 4].into()
        );
        drag.start = point(px(102.), px(4.));
        drag.end = point(px(106.), px(52.));
        assert_eq!(drag.rows(grid, px(400.), 5, grid.row_height()), drag.before);
    }

    #[test]
    fn compact_and_list_marquees_work_far_below_the_first_page() {
        let drag = Marquee {
            start: point(px(15.), px(2603.)),
            end: point(px(80.), px(2650.)),
            before: Rows::default(),
            additive: false,
            dragging: true,
        };
        let compact = FileView {
            mode: ViewMode::Compact,
            ..Default::default()
        };
        assert_eq!(
            drag.rows(compact, px(400.), 500, compact.row_height())
                .indices,
            [200, 202].into()
        );
        assert_eq!(
            drag.rows(
                FileView::default(),
                px(400.),
                500,
                FileView::default().row_height()
            )
            .indices,
            [92, 93, 94].into()
        );
    }

    #[test]
    fn press_preserves_group_until_click_and_unselected_press_replaces_it() {
        let mut rows = Rows::single(1);
        rows.apply(Toggle(3), 6);
        rows.apply(Press(1), 6);
        assert_eq!(rows.indices, [1, 3].into());
        rows.apply(Only(1), 6);
        assert_eq!(rows, Rows::single(1));
        rows.apply(Toggle(4), 6);
        rows.apply(Press(2), 6);
        assert_eq!(rows, Rows::single(2));
    }

    #[test]
    fn ranges_reverse_shrink_and_extend_from_a_fixed_anchor() {
        let mut rows = Rows::single(3);
        for (end, expected) in [(1, vec![1, 2, 3]), (2, vec![2, 3]), (4, vec![3, 4])] {
            rows.apply(
                Range {
                    end,
                    additive: false,
                },
                6,
            );
            assert_eq!(rows.indices, expected.into_iter().collect());
            assert_eq!(rows.lead(), Some(end));
        }
        rows.apply(Toggle(0), 6);
        rows.apply(
            Range {
                end: 1,
                additive: true,
            },
            6,
        );
        assert_eq!(rows.indices, [0, 1, 3, 4].into());
    }

    #[test]
    fn toggling_and_clearing_never_leave_a_stale_lead() {
        let mut rows = Rows::default();
        rows.apply(All, 3);
        rows.apply(Toggle(0), 3);
        assert_eq!(rows.lead(), Some(2));
        rows.apply(Toggle(1), 3);
        rows.apply(Toggle(2), 3);
        assert_eq!(rows, Rows::default());
        rows.apply(
            Range {
                end: 1,
                additive: false,
            },
            3,
        );
        assert_eq!(rows, Rows::single(1));
        rows.apply(Clear, 3);
        assert_eq!(rows, Rows::default());
    }
}
