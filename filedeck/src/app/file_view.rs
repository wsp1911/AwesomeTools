use super::{Deck, Location, Tab};
use gpui_kit::{Context, Pixels, ScrollDelta, ScrollEvent, ScrollStrategy, TouchPhase, px};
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

impl FileView {
    pub const GUTTER: Pixels = px(8.);
    pub const CELL_PADDING: Pixels = px(3.);
    pub const LIST_ROW: Pixels = px(28.);

    pub fn columns(self, width: Pixels) -> usize {
        if self.mode == ViewMode::List {
            return 1;
        }
        let cell = if self.mode == ViewMode::Compact {
            px(184.)
        } else {
            px((self.icon_size.edge() + 32.).max(80.))
        };
        (((width - Self::GUTTER * 2.) / cell).floor() as usize).max(1)
    }

    pub fn row_height(self) -> Pixels {
        match self.mode {
            ViewMode::List => Self::LIST_ROW,
            ViewMode::Compact => px(26.),
            ViewMode::Icons => px(self.icon_size.edge() + 52.),
        }
    }
}

impl Tab {
    pub const SOURCE_HEIGHT: Pixels = px(17.);

    pub fn row_height(&self) -> Pixels {
        let height = self.view.row_height();
        if matches!(self.location, Location::Tag(_)) {
            height + Self::SOURCE_HEIGHT
        } else {
            height
        }
    }

    pub fn columns(&self) -> usize {
        self.view.columns(self.list_width)
    }

    pub fn adjacent(&self, key: &str) -> Option<usize> {
        let last = self.entries.len().checked_sub(1)?;
        let columns = self.columns();
        let grid = self.view.mode != ViewMode::List;
        let current = self.selected.lead();
        let i = current.unwrap_or(0);
        let page = || {
            let height = self.scroll.0.borrow().base_handle.bounds().size.height;
            ((height / self.row_height()).floor() as usize).max(1) * columns
        };
        let next = match key {
            "home" => return Some(0),
            "end" => return Some(last),
            "pageup" => i.saturating_sub(page()),
            "pagedown" => (i + page()).min(last),
            "up" if i >= columns => i - columns,
            "down" if i / columns < last / columns => (i + columns).min(last),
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
        let height = self.row_height();
        let columns = self.columns();
        self.view = view;
        self.list_width = width;
        if self.entries.is_empty() || (view == old && columns == self.columns()) {
            return;
        }
        // The initial directory load can request a reveal before the first
        // width measurement. Re-map it before the list consumes that request.
        let mut state = self.scroll.0.borrow_mut();
        if let Some(pending) = &mut state.deferred_scroll_to_item {
            let i = self
                .selected
                .lead()
                .filter(|i| *i / columns == pending.item_index)
                .unwrap_or(pending.item_index * columns);
            pending.item_index = i / self.columns();
            return;
        }
        let handle = state.base_handle.clone();
        drop(state);
        let top = -handle.offset().y;
        let first = (top / height).floor() as usize * columns;
        if let Some(i) = self.selected.lead().filter(|i| {
            let y = height * (*i / columns);
            y + height > top && y < top + handle.bounds().size.height
        }) {
            self.scroll
                .scroll_to_item(i / self.columns(), ScrollStrategy::Center);
        } else {
            let i = first.min(self.entries.len() - 1);
            self.scroll
                .scroll_to_item_strict(i / self.columns(), ScrollStrategy::Top);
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
    pub fn set_view(&mut self, p: usize, view: FileView, cx: &mut Context<Self>) {
        self.focused = p;
        let tab = self.panes[p].tab_mut();
        tab.marquee = None;
        tab.wheel_delta = px(0.);
        tab.reflow(view, tab.list_width);
        if let Some(path) = tab.location.folder()
            && let Some(saved) = self.folder_views.get_mut(path)
        {
            *saved = view;
        }
        cx.notify();
    }

    pub fn wheel_zoom(&mut self, p: usize, event: &ScrollEvent, cx: &mut Context<Self>) {
        let tab = self.panes[p].tab_mut();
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

    pub fn toggle_folder_view(&mut self, p: usize, cx: &mut Context<Self>) {
        self.focused = p;
        let tab = self.panes[p].tab();
        let Some(path) = tab.location.folder() else {
            return;
        };
        if self.folder_views.remove(path).is_none() {
            if path.to_str().is_some() {
                self.folder_views.insert(path.to_owned(), tab.view);
            } else {
                self.notice = rust_i18n::t!("view.invalid_path").into_owned();
            }
        }
        cx.notify();
    }

    pub fn measure_list(&mut self, id: usize, width: Pixels, cx: &mut Context<Self>) {
        if let Some(tab) = self.tab_by_id(id) {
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
        assert_eq!(tab.columns(), 2);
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
        let mut tab = Tab::new(1, dir.path().to_owned());
        tab.entries = files::list(tab.location.folder().unwrap(), tab.sort).unwrap();
        tab
    }

    #[test]
    fn sizes_fit_the_available_width_and_stop_at_both_ends() {
        assert_eq!(FileView::default().mode, ViewMode::List);
        assert_eq!(FileView::default().columns(px(1024.)), 1);
        assert_eq!(IconSize::default(), IconSize::Medium);
        assert_eq!(IconSize::ALL.map(IconSize::edge), [32., 64., 96., 144.]);
        assert_eq!(
            IconSize::ALL.map(|s| grid(s).columns(px(592.))),
            [7, 6, 4, 3]
        );
        assert_eq!(grid(IconSize::ExtraLarge).columns(px(0.)), 1);
        assert_eq!(grid(IconSize::Medium).columns(px(591.)), 5);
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
        assert_eq!(tab.columns(), 4);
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
        tab.preview_index = Some(0);
        tab.scroll
            .0
            .borrow()
            .base_handle
            .set_offset(gpui_kit::point(px(0.), -FileView::LIST_ROW * 9.));
        tab.reflow(grid(IconSize::Medium), px(400.));
        assert_eq!(tab.columns(), 4);
        let state = tab.scroll.0.borrow();
        let pending = state.deferred_scroll_to_item.as_ref().unwrap();
        assert_eq!(pending.item_index, 2);
        assert_eq!(pending.strategy, ScrollStrategy::Top);
        assert_eq!(tab.selected.lead(), Some(0));
        assert_eq!(tab.preview_index, Some(0));
    }
}
