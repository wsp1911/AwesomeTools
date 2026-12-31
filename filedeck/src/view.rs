mod address;
#[cfg(windows)]
mod computer;
mod dialogs;
mod entry;
#[cfg(not(windows))]
mod file_default;
mod file_gestures;
mod file_view;
mod font_editor;
mod icons;
#[cfg(target_os = "macos")]
mod integration;
mod menus;
mod open_with;
mod preview;
mod settings;
mod shortcuts;
mod sidebar;
mod sidebar_icons;
mod tabs;
mod tagging;
use tagging::TagExt;
mod workspace;

use icons::file_mark;
pub(crate) use icons::{glyph, path_glyph};
pub(crate) use menus::PathMenu;
pub(crate) use settings::SettingsNavigation;

use crate::{
    app::{
        ClipboardAction, CloseTabs, Create, Deck, EditTarget, FileLayout, FileView, IconSize,
        InlineEdit, Layout, Location, PaneIndex, PreviewState, Select, Tab, TabId, ViewMode,
        session::MIN_OPEN_PREVIEW,
    },
    config::{PreviewPosition, Toggle},
    files::{self, Column, Entry, Preview},
    fonts::TextFont,
    theme::Palette,
};
use gpui_kit::{
    assets::IconName,
    base::{ElementExt as _, InteractiveElementExt as _},
    component::{
        Disableable, Icon, Selectable, Sizable, TITLE_BAR_HEIGHT, TitleBar, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogEntrance,
        input::{Enter, Escape, Input, InputState},
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
        popover::Popover,
        radio::RadioGroup,
        resizable::{resize_handle, resize_handle_appearance},
        scroll::{ScrollableElement, ScrollableMask},
        switch::Switch,
        tooltip::Tooltip,
    },
    prelude::*,
    *,
};
use rust_i18n::t;
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
};

pub(crate) const PANEL_GAP: Pixels = px(6.);
pub(crate) const PANEL_RADIUS: Pixels = px(11.);
const CONTROL_RADIUS: Pixels = px(7.);
const STATUS_HEIGHT: Pixels = px(28.);
const DETAIL_SIZE: f32 = 11.5;
static TABULAR_DIGITS: std::sync::LazyLock<FontFeatures> =
    std::sync::LazyLock::new(|| FontFeatures(vec![("tnum".into(), 1)].into()));
const MIN_PANE_WIDTH: f32 = 300.;
const MIN_LIST_HEIGHT: Pixels = px(34.);
const MIN_LIST_WIDTH: Pixels = px(220.);
trait PreviewResize {
    fn resized(
        self,
        position: PreviewPosition,
        bounds: Bounds<Pixels>,
        mouse: Point<Pixels>,
        grab: Point<Pixels>,
        modern: bool,
    ) -> Self;
}
impl PreviewResize for PreviewState {
    fn resized(
        mut self,
        position: PreviewPosition,
        bounds: Bounds<Pixels>,
        mouse: Point<Pixels>,
        grab: Point<Pixels>,
        modern: bool,
    ) -> Self {
        let gap = if modern { PANEL_GAP } else { px(0.) };
        let footer = if modern { STATUS_HEIGHT } else { px(0.) };
        let (distance, offset, limit, dimension) = match position {
            PreviewPosition::Bottom => (
                bounds.bottom() - mouse.y,
                grab.y,
                bounds.size.height - MIN_LIST_HEIGHT - footer - gap,
                &mut self.height,
            ),
            PreviewPosition::Right => (
                bounds.right() - mouse.x,
                grab.x,
                bounds.size.width - MIN_LIST_WIDTH - gap,
                &mut self.width,
            ),
        };
        let size = (distance + offset).min(limit);
        // The pointer can reach the outer edge before the divider when dragging the title.
        if distance < px(8.) || size < MIN_OPEN_PREVIEW {
            return Self::default();
        }
        *dimension = Some(size.into());
        self.expanded = true;
        self
    }
}

struct ResizePreview(PaneIndex);

fn drag_preview((icon, color): (&'static str, Hsla), name: SharedString, colors: Palette) -> Div {
    row()
        .h(px(30.))
        .max_w(px(180.))
        .px(px(8.))
        .gap(px(6.))
        .rounded_sm()
        .border_1()
        .border_color(colors.accent)
        .bg(colors.rail)
        .child(glyph(icon, 14., color))
        .child(text(name, 13., colors.ink))
}

struct EntryPreview {
    name: SharedString,
    icon: (&'static str, Hsla),
    colors: Palette,
    offset: Point<Pixels>,
    scrolls: Rc<[ScrollHandle]>,
}

impl Render for EntryPreview {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let scrolls = self.scrolls.clone();
        // Keep scrolling while the pointer rests at an edge, even without mouse moves.
        window.on_next_frame(move |window, cx| {
            let mouse = window.mouse_position();
            if !cx.has_active_drag() {
                return;
            }
            if cx.active_drag_cursor_style() != Some(CursorStyle::ClosedHand) {
                cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
            }
            let Some(scroll) = scrolls.iter().find(|s| s.bounds().contains(&mouse)) else {
                return;
            };
            let offset = scroll.offset();
            let y = file_gestures::edge_scroll(scroll, mouse.y);
            if y != offset.y {
                scroll.set_offset(point(offset.x, y));
                window.refresh();
            }
        });
        // GPUI anchors the preview to the grabbed row. Leave the drop target visible.
        drag_preview(self.icon, self.name.clone(), self.colors)
            .relative()
            .left(self.offset.x + px(10.))
            .top(self.offset.y + px(10.))
    }
}

fn highlight_selection<T: Styled>(item: T, colors: Palette, focused: bool) -> T {
    item.bg(if focused {
        colors.focused_selection
    } else {
        colors.retained_selection
    })
}

pub(crate) fn row() -> Div {
    div().flex().items_center()
}
fn window_header(controls: bool, colors: Palette) -> TitleBar {
    TitleBar::new()
        .window_controls(controls)
        .h(colors.tab_height())
        .pl_0()
        .bg(if colors.modern {
            transparent_black()
        } else {
            colors.rail
        })
        .border_0()
}

pub(crate) fn column() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
fn kit_icon(name: &'static str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}
impl Palette {
    fn panel_gap(self) -> Pixels {
        if self.modern { PANEL_GAP } else { px(0.) }
    }

    fn tab_height(self) -> Pixels {
        if self.modern { px(40.) } else { px(36.) }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn traffic_light_position(self) -> Point<Pixels> {
        // AppKit positions the 14 pt buttons from the window origin, outside both half gutters.
        let inset = self.panel_gap();
        point(inset + px(9.), inset + (self.tab_height() - px(14.)) * 0.5)
    }

    fn pane_min_width(self) -> Pixels {
        // Allow for the two half gutters and an open side preview.
        px(MIN_PANE_WIDTH) + self.panel_gap() * 2.
    }

    fn divider(self) -> gpui_kit::base::ResizeHandleRenderer {
        let standard = resize_handle_appearance();
        if !self.modern {
            return standard;
        }
        Rc::new(move |handle, window, cx| {
            if handle.state() == gpui_kit::base::ResizeHandleState::Idle {
                Some(div().into_any_element())
            } else {
                standard(handle, window, cx)
            }
        })
    }

    fn tool(
        self,
        id: impl Into<ElementId>,
        icon: &'static str,
        tip: impl Into<SharedString>,
    ) -> Button {
        // Keep the standard 24 px button target around the 15 px artwork.
        Button::new(id)
            .ghost()
            .small()
            .icon(kit_icon(icon).min_w(px(15.)).min_h(px(15.)))
            .text_color(self.secondary)
            .tooltip(tip)
    }
}

fn small_tool(
    id: impl Into<ElementId>,
    icon: &'static str,
    tip: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .icon(kit_icon(icon))
        .tooltip(tip)
}

pub(crate) fn text(value: impl Into<SharedString>, n: f32, color: Hsla) -> Div {
    div()
        .text_size(rems(n / 16.))
        .text_color(color)
        .truncate()
        .child(value.into())
}
impl TextFont {
    fn label_width(
        &self,
        label: &SharedString,
        base: f32,
        weight: FontWeight,
        window: &Window,
    ) -> Pixels {
        let mut run = window.text_style().to_run(label.len());
        run.font.family = self.family.clone();
        run.font.weight = weight;
        window
            .text_system()
            .layout_line(label, px(self.at(base)), &[run], None)
            .width
            .ceil()
    }

    pub(crate) fn label(&self, value: impl Into<SharedString>, base: f32, color: Hsla) -> Div {
        text(value, base, color)
            .font_family(self.family.clone())
            .text_size(px(self.at(base)))
    }
}

trait LayoutExt {
    fn columns(self) -> usize;
    fn icon(self) -> &'static str;
}
impl LayoutExt for Layout {
    fn columns(self) -> usize {
        match self {
            Self::Side | Self::Quad => 2,
            Self::Single | Self::Stack => 1,
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Single => "square",
            Self::Side => "columns-2",
            Self::Stack => "rows-2",
            Self::Quad => "layout-grid",
        }
    }
}
impl Deck {
    fn edit_field(&self, editor: &InlineEdit, cx: &Context<Self>) -> Div {
        let (label, height, size, font) = match editor.target {
            EditTarget::Address => (
                t!("dialog.go_to"),
                25.,
                13.,
                &self.appearance.fonts.navigation,
            ),
            EditTarget::Folder => (
                t!("menu.rename_folder"),
                25.,
                13.,
                &self.appearance.fonts.navigation,
            ),
            EditTarget::Entry(_) => {
                let list = self.workspace.focused_tab().view.mode == ViewMode::List;
                (
                    t!("dialog.rename"),
                    22.,
                    if list { 13. } else { 12. },
                    &self.appearance.fonts.files,
                )
            }
        };
        div()
            .flex_1()
            .min_w_0()
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|deck, _, window, cx| deck.cancel_edit(window, cx)))
            .on_action(cx.listener(|deck, _: &Enter, window, cx| deck.submit_edit(window, cx)))
            .on_action(cx.listener(|deck, _: &Escape, window, cx| deck.cancel_edit(window, cx)))
            .child(
                Input::new(&editor.input)
                    .aria_label(label)
                    .xsmall()
                    .rounded(px(4.))
                    .font_family(font.family.clone())
                    .text_size(px(font.at(size)))
                    // Input::h only sets the height of multiline inputs.
                    .min_h(px(height) + font.extra_height())
                    .max_h(px(height) + font.extra_height()),
            )
    }
}
impl Render for Deck {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.appearance.palette;
        self.check_edit(window, cx);
        if !self.notice.is_empty() {
            let notice = std::mem::take(&mut self.notice);
            window.defer(cx, move |window, cx| window.push_notification(notice, cx));
        }
        row()
            .items_stretch()
            .size_full()
            .bg(colors.frame())
            .when(colors.modern, |s| s.p(PANEL_GAP * 0.5))
            .text_color(colors.ink)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(self.sidebar(window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .when(!colors.modern, |s| {
                        s.children(
                            self.appearance
                                .wallpaper
                                .as_ref()
                                .zip(self.settings.appearance.background_image.as_ref())
                                .and_then(|(wallpaper, settings)| {
                                    wallpaper.read(cx).layer(settings.opacity)
                                }),
                        )
                    })
                    .child(self.workspace(window, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MIN_LIST_HEIGHT, MIN_LIST_WIDTH, PANEL_GAP, PreviewPosition, PreviewResize, PreviewState,
        STATUS_HEIGHT,
    };
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn preview_drag_sizes_each_axis_independently_and_preserves_list_space() {
        let bounds = Bounds::new(point(px(200.), px(100.)), size(px(600.), px(400.)));
        let bottom = PreviewState::default().resized(
            PreviewPosition::Bottom,
            bounds,
            point(px(790.), px(352.)),
            point(px(10.), px(2.)),
            false,
        );
        assert!(bottom.expanded);
        assert_eq!(bottom.height, Some(150.));
        assert_eq!(bottom.width, None);

        let right = bottom.resized(
            PreviewPosition::Right,
            bounds,
            point(px(630.), px(498.)),
            point(px(80.), px(3.)),
            false,
        );
        assert_eq!(right.width, Some(250.));
        assert_eq!(right.height, bottom.height);

        let max = right.resized(
            PreviewPosition::Right,
            bounds,
            bounds.origin,
            Default::default(),
            false,
        );
        assert_eq!(max.width, Some((bounds.size.width - MIN_LIST_WIDTH).into()));
        for position in [PreviewPosition::Bottom, PreviewPosition::Right] {
            assert!(
                !max.resized(
                    position,
                    bounds,
                    bounds.bottom_right(),
                    point(px(80.), px(15.)),
                    false,
                )
                .expanded
            );
        }
    }

    #[test]
    fn modern_preview_reserves_the_gutter_and_file_status() {
        let bounds = Bounds::new(point(px(72.), px(110.)), size(px(420.), px(220.)));
        let expand = |position| {
            PreviewState::default().resized(
                position,
                bounds,
                bounds.origin,
                Default::default(),
                true,
            )
        };
        assert_eq!(
            expand(PreviewPosition::Right).width,
            Some((bounds.size.width - MIN_LIST_WIDTH - PANEL_GAP).into())
        );
        assert_eq!(
            expand(PreviewPosition::Bottom).height,
            Some((bounds.size.height - MIN_LIST_HEIGHT - STATUS_HEIGHT - PANEL_GAP).into())
        );
    }
}
