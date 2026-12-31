use super::{Deck, FileLayout, PaneIndex, Rows, Select};
use gpui_kit::{Bounds, Context, Pixels, Point, px};

impl Deck {
    pub fn select(&mut self, pane_index: PaneIndex, action: Select, cx: &mut Context<Self>) {
        let Some(id) = self.workspace.select(pane_index, action) else {
            return;
        };
        let ui = self.tab_ui.get_mut(&id).unwrap();
        ui.preview.cancel_click();
        ui.marquee = None;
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

    fn rows(&self, layout: FileLayout, width: Pixels, count: usize) -> Rows {
        let mut rows = if self.additive {
            self.before.clone()
        } else {
            Rows::default()
        };
        rows.extend(layout.intersecting(self.rect(), width, count));
        rows
    }
}

impl Deck {
    pub fn begin_marquee(
        &mut self,
        pane_index: PaneIndex,
        position: Point<Pixels>,
        additive: bool,
        cx: &mut Context<Self>,
    ) {
        self.workspace.focused = pane_index;
        let tab = self.workspace[pane_index].tab_mut();
        if tab.is_loading() || tab.entries.is_empty() {
            return;
        }
        let ui = self.tab_ui.get_mut(&tab.id).unwrap();
        ui.preview.cancel_click();
        let scroll = &ui.scroll.0.borrow().base_handle;
        let start = position - scroll.bounds().origin - scroll.offset();
        let before = if additive {
            tab.selected.clone()
        } else {
            std::mem::take(&mut tab.selected)
        };
        ui.marquee = Some(Marquee {
            start,
            end: start,
            before,
            additive,
            dragging: false,
        });
        cx.notify();
    }

    pub fn extend_marquee(
        &mut self,
        pane_index: PaneIndex,
        layout: FileLayout,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let tab = self.workspace[pane_index].tab_mut();
        let ui = self.tab_ui.get_mut(&tab.id).unwrap();
        let Some(drag) = ui.marquee.as_mut() else {
            return;
        };
        let scroll = &ui.scroll.0.borrow().base_handle;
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
        tab.selected = drag.rows(layout, area.size.width, tab.entries.len());
        cx.notify();
    }

    pub fn end_marquee(&mut self, pane_index: PaneIndex, cancel: bool, cx: &mut Context<Self>) {
        let tab = self.workspace[pane_index].tab_mut();
        if let Some(drag) = self.tab_ui.get_mut(&tab.id).unwrap().marquee.take() {
            if cancel {
                tab.selected = drag.before;
            }
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FileLayout, Marquee, Rows, px};
    use crate::app::{FileView, ViewMode};
    use gpui_kit::point;

    #[test]
    fn marquee_uses_cells_in_both_directions_and_ignores_empty_slots() {
        let grid = FileView {
            mode: ViewMode::Icons,
            ..Default::default()
        };
        let grid = FileLayout::new(grid, px(400.), false, Default::default());
        let mut drag = Marquee {
            start: point(px(8.), px(0.)),
            end: point(px(180.), px(160.)),
            before: Rows::single(2),
            additive: false,
            dragging: true,
        };
        let rows = drag.rows(grid, px(400.), 5);
        assert_eq!(rows.indices(), &[0, 1, 4].into());
        std::mem::swap(&mut drag.start, &mut drag.end);
        assert_eq!(drag.rows(grid, px(400.), 5), rows);
        drag.additive = true;
        assert_eq!(drag.rows(grid, px(400.), 5).indices(), &[0, 1, 2, 4].into());
        drag.start = point(px(102.), px(4.));
        drag.end = point(px(106.), px(52.));
        assert_eq!(drag.rows(grid, px(400.), 5), drag.before);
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
            drag.rows(
                FileLayout::new(compact, px(400.), false, Default::default()),
                px(400.),
                500
            )
            .indices(),
            &[200, 202].into()
        );
        assert_eq!(
            drag.rows(
                FileLayout::new(FileView::default(), px(400.), false, Default::default()),
                px(400.),
                500
            )
            .indices(),
            &[92, 93, 94].into()
        );
    }
}
