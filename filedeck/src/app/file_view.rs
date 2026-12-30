use super::{Deck, Location, PaneIndex, Tab, TabId};
use gpui_kit::{
    Bounds, Context, Pixels, ScrollDelta, ScrollEvent, ScrollStrategy, TouchPhase, point, px, size,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewMode {
    #[default]
    List,
    Icons,
    Compact,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IconSize {
    Small,
    #[default]
    Medium,
    Large,
    ExtraLarge,
}

impl IconSize {
    pub const ALL: [Self; 4] = [Self::Small, Self::Medium, Self::Large, Self::ExtraLarge];

    pub fn edge(self) -> f32 {
        match self {
            Self::Small => 32.,
            Self::Medium => 64.,
            Self::Large => 96.,
            Self::ExtraLarge => 144.,
        }
    }

    pub fn step(self, delta: isize) -> Self {
        Self::ALL[(self as usize)
            .saturating_add_signed(delta)
            .min(Self::ALL.len() - 1)]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileView {
    pub mode: ViewMode,
    pub icon_size: IconSize,
}

// Rendering, keyboard navigation and marquee hit testing must use the same
// row heights. Keep the original padding for small fonts and grow for large ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileMetrics {
    pub list: Pixels,
    pub compact: Pixels,
    pub caption_line: Pixels,
    pub source: Pixels,
}

impl FileMetrics {
    pub fn new(extra: Pixels) -> Self {
        Self {
            list: px(28.) + extra,
            compact: px(24.) + extra,
            caption_line: px(16.) + extra,
            source: px(17.) + extra,
        }
    }
}

impl Default for FileMetrics {
    fn default() -> Self {
        Self::new(px(0.))
    }
}

// Capture the row structure once for a painted frame. GPUI stretches each
// column to fit the actual bounds before the next width measurement arrives.
#[derive(Clone, Copy)]
pub struct FileLayout {
    mode: ViewMode,
    pub columns: usize,
    pub row_height: Pixels,
}

impl FileLayout {
    pub const GUTTER: Pixels = px(8.);
    pub const CELL_PADDING: Pixels = px(3.);

    pub(super) fn new(view: FileView, width: Pixels, tagged: bool, metrics: FileMetrics) -> Self {
        let fit = |cell: Pixels| (((width - Self::GUTTER * 2.) / cell).floor() as usize).max(1);
        let (columns, height) = match view.mode {
            ViewMode::List => (1, metrics.list),
            ViewMode::Compact => (fit(px(184.)), metrics.compact + px(2.)),
            ViewMode::Icons => {
                let edge = view.icon_size.edge();
                (
                    fit(px((edge + 32.).max(80.))),
                    px(edge + 20.) + metrics.caption_line * 2.,
                )
            }
        };
        Self {
            mode: view.mode,
            columns,
            row_height: if tagged {
                height + metrics.source
            } else {
                height
            },
        }
    }

    pub fn row(self, index: usize) -> usize {
        index / self.columns
    }

    pub fn row_count(self, count: usize) -> usize {
        count.div_ceil(self.columns)
    }

    pub fn entries(self, row: usize, count: usize) -> std::ops::Range<usize> {
        let start = row * self.columns;
        start..(start + self.columns).min(count)
    }

    pub fn cell_width(self, width: Pixels) -> Pixels {
        (width - Self::GUTTER * 2.) / self.columns as f32
    }

    fn vertical_gap(self) -> Pixels {
        match self.mode {
            ViewMode::List => px(0.),
            ViewMode::Compact => px(1.),
            ViewMode::Icons => Self::CELL_PADDING,
        }
    }

    pub fn item_height(self) -> Pixels {
        self.row_height - self.vertical_gap() * 2.
    }

    pub(super) fn intersects_viewport(self, index: usize, top: Pixels, height: Pixels) -> bool {
        let y = self.row_height * self.row(index);
        y + self.row_height > top && y < top + height
    }

    pub(super) fn intersecting(
        self,
        rect: Bounds<Pixels>,
        width: Pixels,
        count: usize,
    ) -> impl Iterator<Item = usize> {
        let first = (rect.top() / self.row_height).floor() as usize;
        let end =
            ((rect.bottom() / self.row_height).floor() as usize + 1).min(self.row_count(count));
        let cell = self.cell_width(width);
        let gap = self.vertical_gap();
        let pad = Self::CELL_PADDING;
        (first..end).flat_map(move |row| {
            let y = self.row_height * row + gap;
            self.entries(row, count).filter(move |i| {
                let (x, w) = if self.mode == ViewMode::List {
                    (Self::GUTTER, width - Self::GUTTER)
                } else {
                    (
                        Self::GUTTER + cell * (*i % self.columns) + pad,
                        cell - pad * 2.,
                    )
                };
                rect.intersects(&Bounds::new(point(x, y), size(w, self.item_height())))
            })
        })
    }
}

impl Tab {
    pub fn file_layout(&self) -> FileLayout {
        FileLayout::new(
            self.view,
            self.list_width,
            matches!(self.location, Location::Tag(_)),
            self.metrics,
        )
    }

    pub fn adjacent(&self, key: &str) -> Option<usize> {
        let last = self.entries.len().checked_sub(1)?;
        let layout = self.file_layout();
        let columns = layout.columns;
        let grid = layout.mode != ViewMode::List;
        let current = self.selected.lead();
        let i = current.unwrap_or(0);
        let page = || {
            let height = self.scroll.0.borrow().base_handle.bounds().size.height;
            ((height / layout.row_height).floor() as usize).max(1) * columns
        };
        let next = match key {
            "home" => return Some(0),
            "end" => return Some(last),
            "pageup" => i.saturating_sub(page()),
            "pagedown" => (i + page()).min(last),
            "up" if i >= columns => i - columns,
            "down" if layout.row(i) < layout.row(last) => (i + columns).min(last),
            "up" | "down" => i,
            "left" if grid => i.saturating_sub(1),
            "right" if grid => (i + 1).min(last),
            _ => return None,
        };
        Some(if current.is_none() { 0 } else { next })
    }

    // Keep a visible selection in view. If the user scrolled away from it,
    // anchor the new layout to the first visible file instead.
    fn reflow(&mut self, view: FileView, width: Pixels) {
        let old = self.view;
        let before = self.file_layout();
        self.view = view;
        self.list_width = width;
        if view != old || before.columns != self.file_layout().columns {
            self.remap_scroll(before);
        }
    }

    pub(super) fn set_metrics(&mut self, metrics: FileMetrics) {
        if self.metrics != metrics {
            let before = self.file_layout();
            self.metrics = metrics;
            self.marquee = None;
            if before.row_height != self.file_layout().row_height {
                self.remap_scroll(before);
            }
        }
    }

    fn remap_scroll(&self, before: FileLayout) {
        if self.entries.is_empty() {
            return;
        }
        let after = self.file_layout();
        // The initial directory load can request a reveal before the first
        // width measurement. Re-map it before the list consumes that request.
        let mut state = self.scroll.0.borrow_mut();
        if let Some(pending) = &mut state.deferred_scroll_to_item {
            let i = self
                .selected
                .lead()
                .filter(|i| before.row(*i) == pending.item_index)
                .unwrap_or(pending.item_index * before.columns);
            pending.item_index = after.row(i);
            return;
        }
        let handle = state.base_handle.clone();
        drop(state);
        let top = -handle.offset().y;
        let first = (top / before.row_height).floor() as usize * before.columns;
        if let Some(i) = self
            .selected
            .lead()
            .filter(|i| before.intersects_viewport(*i, top, handle.bounds().size.height))
        {
            self.scroll
                .scroll_to_item(after.row(i), ScrollStrategy::Center);
        } else {
            let i = first.min(self.entries.len() - 1);
            self.scroll
                .scroll_to_item_strict(after.row(i), ScrollStrategy::Top);
        }
    }
}

// A trackpad sends many small pixel deltas for a single gesture.
fn zoom_step(total: &mut Pixels, event: &ScrollEvent) -> Option<isize> {
    if event.touch_phase != TouchPhase::Moved {
        *total = px(0.);
    }
    if matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
        return None;
    }
    let positive = match event.delta {
        ScrollDelta::Lines(lines) if lines.y != 0. => lines.y > 0.,
        ScrollDelta::Lines(_) => return None,
        ScrollDelta::Pixels(delta) => {
            if delta.y * total.as_f32() < px(0.) {
                *total = px(0.);
            }
            *total += delta.y;
            if total.abs() < px(36.) {
                return None;
            }
            *total > px(0.)
        }
    };
    *total = px(0.);
    Some(if positive { 1 } else { -1 })
}

impl Deck {
    pub(super) fn file_metrics(&self) -> FileMetrics {
        let mut metrics = FileMetrics::new(self.appearance.fonts.files.extra_height());
        if self.appearance.palette.modern {
            metrics.list += px(2.);
        }
        metrics
    }

    pub fn apply_fonts(&mut self, cx: &mut Context<Self>) {
        self.appearance.fonts = self.settings.fonts.apply(cx);
        let metrics = self.file_metrics();
        for tab in self
            .workspace
            .panes
            .iter_mut()
            .flat_map(|pane| &mut pane.tabs)
        {
            tab.set_metrics(metrics);
        }
    }

    pub fn set_view(&mut self, p: PaneIndex, view: FileView, cx: &mut Context<Self>) {
        self.workspace.focused = p;
        let tab = self.workspace.panes[p.0].tab_mut();
        tab.marquee = None;
        tab.wheel_delta = px(0.);
        tab.reflow(view, tab.list_width);
        if let Some(path) = tab.location.folder()
            && let Some(saved) = self.workspace.folder_views.get_mut(path)
        {
            *saved = view;
        }
        cx.notify();
    }

    pub fn wheel_zoom(&mut self, p: PaneIndex, event: &ScrollEvent, cx: &mut Context<Self>) {
        let tab = self.workspace[p].tab_mut();
        if tab.view.mode != ViewMode::Icons || tab.marquee.is_some() {
            return;
        }
        let Some(step) = zoom_step(&mut tab.wheel_delta, event) else {
            return;
        };
        let view = tab.view;
        let icon_size = view.icon_size.step(step);
        if icon_size != view.icon_size {
            self.set_view(p, FileView { icon_size, ..view }, cx);
        }
    }

    pub fn toggle_folder_view(&mut self, p: PaneIndex, cx: &mut Context<Self>) {
        self.workspace.focused = p;
        let tab = self.workspace.panes[p.0].tab();
        let Some(path) = tab.location.folder() else {
            return;
        };
        if self.workspace.folder_views.remove(path).is_none() {
            if path.to_str().is_some() {
                self.workspace
                    .folder_views
                    .insert(path.to_owned(), tab.view);
            } else {
                self.notice = rust_i18n::t!("view.invalid_path").into_owned();
            }
        }
        cx.notify();
    }

    pub fn measure_list(&mut self, id: TabId, width: Pixels, cx: &mut Context<Self>) {
        if let Some(tab) = self.workspace.tab_by_id(id) {
            let changed = tab.list_width != width;
            tab.reflow(tab.view, width);
            if changed && tab.view.mode != ViewMode::List {
                cx.notify();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app::Rows, files};

    #[test]
    fn wheel_steps_are_discrete_and_trackpad_direction_changes_reset_the_threshold() {
        let mut total = px(0.);
        let mut event = ScrollEvent::default();
        let pixels = |y| ScrollDelta::Pixels(gpui_kit::point(px(0.), px(y)));
        event.delta = pixels(19.);
        assert_eq!(zoom_step(&mut total, &event), None);
        assert_eq!(zoom_step(&mut total, &event), Some(1));
        event.delta = pixels(-24.);
        assert_eq!(zoom_step(&mut total, &event), None);
        event.delta = pixels(12.);
        assert_eq!(zoom_step(&mut total, &event), None);
        assert_eq!(total, px(12.));
        event.touch_phase = TouchPhase::Ended;
        assert_eq!(zoom_step(&mut total, &event), None);
        assert_eq!(total, px(0.));
        event.touch_phase = TouchPhase::Moved;
        event.delta = ScrollDelta::Lines(gpui_kit::point(0., -3.));
        assert_eq!(zoom_step(&mut total, &event), Some(-1));
    }

    #[test]
    fn compact_navigation_uses_visible_columns_and_directory_bounds() {
        let mut tab = populated_tab();
        tab.list_width = px(400.);
        tab.view.mode = ViewMode::Compact;
        assert_eq!(tab.file_layout().columns, 2);
        assert_eq!(tab.adjacent("end"), Some(10));
        tab.selected = Rows::single(9);
        assert_eq!(tab.adjacent("pagedown"), Some(10));
        assert_eq!(tab.adjacent("pageup"), Some(7));
        assert_eq!(tab.adjacent("home"), Some(0));
        assert_eq!(tab.adjacent("right"), Some(10));
        assert_eq!(tab.adjacent("down"), Some(10));
    }

    fn grid(size: IconSize) -> FileView {
        FileView {
            mode: ViewMode::Icons,
            icon_size: size,
        }
    }

    fn populated_tab() -> Tab {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..11 {
            std::fs::write(dir.path().join(format!("{i:02}.txt")), "").unwrap();
        }
        let mut tab = Tab::new(crate::app::TabId(1), dir.path().to_owned());
        tab.entries = files::list(tab.location.folder().unwrap(), tab.sort).unwrap();
        tab
    }

    #[test]
    fn sizes_fit_the_available_width_and_stop_at_both_ends() {
        assert_eq!(FileView::default().mode, ViewMode::List);
        let columns =
            |view, width| FileLayout::new(view, px(width), false, FileMetrics::default()).columns;
        assert_eq!(columns(FileView::default(), 1024.), 1);
        assert_eq!(IconSize::default(), IconSize::Medium);
        assert_eq!(IconSize::ALL.map(IconSize::edge), [32., 64., 96., 144.]);
        assert_eq!(IconSize::ALL.map(|s| columns(grid(s), 592.)), [7, 6, 4, 3]);
        assert_eq!(columns(grid(IconSize::ExtraLarge), 0.), 1);
        assert_eq!(columns(grid(IconSize::Medium), 591.), 5);
        assert_eq!(IconSize::Small.step(-1), IconSize::Small);
        assert_eq!(IconSize::Large.step(-1), IconSize::Medium);
        assert_eq!(IconSize::Medium.step(1), IconSize::Large);
        assert_eq!(IconSize::ExtraLarge.step(1), IconSize::ExtraLarge);
    }

    #[test]
    fn arrows_follow_rows_and_clamp_the_partial_last_row() {
        let mut tab = populated_tab();
        assert_eq!(tab.adjacent("left"), None);
        assert_eq!(tab.adjacent("down"), Some(0));
        tab.view = grid(IconSize::Medium);
        tab.list_width = px(400.);
        assert_eq!(tab.file_layout().columns, 4);
        tab.selected = Rows::single(3);
        assert_eq!(tab.adjacent("up"), Some(3));
        assert_eq!(tab.adjacent("right"), Some(4));
        assert_eq!(tab.adjacent("down"), Some(7));
        tab.selected = Rows::single(7);
        assert_eq!(tab.adjacent("down"), Some(10));
        tab.selected = Rows::single(8);
        assert_eq!(tab.adjacent("down"), Some(8));
        assert_eq!(tab.adjacent("up"), Some(4));
        assert_eq!(tab.adjacent("left"), Some(7));
        tab.entries.clear();
        assert_eq!(tab.adjacent("down"), None);
    }

    #[test]
    fn marquee_and_arrows_follow_painted_rows_across_a_resize() {
        let mut tab = populated_tab();
        tab.view = grid(IconSize::Medium);
        tab.selected = Rows::single(0);
        tab.entries.truncate(5);
        tab.list_width = px(303.);
        let rect = Bounds::new(point(px(15.), px(125.)), size(px(15.), px(10.)));
        // The scroll bounds resize before the next frame changes the column count.
        for (actual, expected) in [(304., 2), (303., 3), (304., 2)] {
            let frame = tab.file_layout();
            assert_eq!(frame.entries(1, tab.entries.len()).start, expected);
            assert_eq!(tab.adjacent("down"), Some(expected));
            assert_eq!(
                frame
                    .intersecting(rect, px(actual), tab.entries.len())
                    .collect::<Vec<_>>(),
                [expected]
            );
            tab.reflow(tab.view, px(actual));
        }
        let frame = tab.file_layout();
        assert_eq!(frame.entries(1, 5), 3..5);
        let blank = Bounds::new(point(px(240.), px(125.)), size(px(10.), px(10.)));
        assert!(frame.intersecting(blank, px(304.), 5).next().is_none());
    }

    #[test]
    fn larger_fonts_keep_marquee_and_navigation_aligned_in_every_view() {
        let mut tab = populated_tab();
        tab.list_width = px(400.);
        tab.selected = Rows::single(0);
        let large = FileMetrics::new(px(12.));
        for (mode, stride) in [
            (ViewMode::List, 40.),
            (ViewMode::Compact, 38.),
            (ViewMode::Icons, 140.),
        ] {
            tab.view.mode = mode;
            tab.set_metrics(large);
            let frame = tab.file_layout();
            assert_eq!(frame.row_height, px(stride));
            let hit = |y| {
                let rect = Bounds::new(point(px(15.), px(y)), size(px(1.), px(1.)));
                frame
                    .intersecting(rect, tab.list_width, tab.entries.len())
                    .next()
            };
            assert_eq!(hit(stride - 5.), Some(0));
            assert_eq!(hit(stride + 5.), tab.adjacent("down"));
            tab.set_metrics(FileMetrics::default());
            assert!(tab.file_layout().row_height < frame.row_height);
            assert_eq!(tab.selected.lead(), Some(0));
        }
        tab.location = Location::Tag(crate::tags::Tag::Blue);
        tab.set_metrics(large);
        assert_eq!(tab.file_layout().row_height, px(140.) + large.source);
    }

    #[test]
    fn tag_sources_are_selectable_but_row_gaps_are_not() {
        let mut tab = populated_tab();
        tab.location = Location::Tag(crate::tags::Tag::Blue);
        tab.list_width = px(400.);
        for (mode, stride, inset) in [
            (ViewMode::List, 45., 0.),
            (ViewMode::Compact, 43., 1.),
            (ViewMode::Icons, 133., 3.),
        ] {
            tab.view.mode = mode;
            let frame = tab.file_layout();
            assert_eq!(frame.row_height, px(stride));
            assert_eq!(frame.item_height(), px(stride - 2. * inset));
            let hit = |y| {
                let rect = Bounds::new(point(px(15.), px(y)), size(px(1.), px(1.)));
                frame
                    .intersecting(rect, tab.list_width, tab.entries.len())
                    .next()
            };
            assert_eq!(hit(stride - inset - 2.), Some(0));
            if inset > 0. {
                assert_eq!(hit(stride - 1.), None);
            }
            assert_eq!(hit(stride + inset), Some(frame.columns));
        }
    }

    #[test]
    fn list_density_change_keeps_grid_scroll_and_selection() {
        let mut tab = populated_tab();
        tab.view = grid(IconSize::Medium);
        tab.selected = Rows::single(2);
        let mut metrics = tab.metrics;
        metrics.list += px(2.);
        tab.set_metrics(metrics);
        assert_eq!(tab.selected.lead(), Some(2));
        assert!(tab.scroll.0.borrow().deferred_scroll_to_item.is_none());
        tab.view.mode = ViewMode::List;
        assert_eq!(tab.file_layout().row_height, metrics.list);
    }

    #[test]
    fn pending_reveal_survives_first_measurement_and_size_changes() {
        let mut tab = populated_tab();
        tab.view = grid(IconSize::Medium);
        tab.selected = Rows::single(7);
        tab.scroll.scroll_to_item(7, ScrollStrategy::Center);
        tab.reflow(tab.view, px(400.));
        assert_eq!(
            tab.scroll
                .0
                .borrow()
                .deferred_scroll_to_item
                .as_ref()
                .unwrap()
                .item_index,
            1
        );
        tab.reflow(grid(IconSize::Large), px(400.));
        assert_eq!(
            tab.scroll
                .0
                .borrow()
                .deferred_scroll_to_item
                .as_ref()
                .unwrap()
                .item_index,
            2
        );
    }

    #[test]
    fn reflow_tracks_the_first_visible_file_when_selection_is_offscreen() {
        let mut tab = populated_tab();
        tab.selected = Rows::single(0);
        tab.preview.select(0);
        tab.scroll
            .0
            .borrow()
            .base_handle
            .set_offset(gpui_kit::point(px(0.), -tab.metrics.list * 9.));
        tab.reflow(grid(IconSize::Medium), px(400.));
        assert_eq!(tab.file_layout().columns, 4);
        let state = tab.scroll.0.borrow();
        let pending = state.deferred_scroll_to_item.as_ref().unwrap();
        assert_eq!(pending.item_index, 2);
        assert_eq!(pending.strategy, ScrollStrategy::Top);
        assert_eq!(tab.selected.lead(), Some(0));
        assert_eq!(tab.preview.index(), Some(0));
    }
}
