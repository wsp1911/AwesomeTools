mod address;
#[cfg(windows)]
mod computer;
#[cfg(not(windows))]
mod file_default;
mod file_gestures;
mod file_view;
mod font_editor;
mod icons;
#[cfg(target_os = "macos")]
mod integration;
mod open_with;
mod preview;
mod settings;
mod tagging;

use icons::file_mark;
pub(crate) use icons::{glyph, path_glyph};
pub(crate) use settings::SettingsNavigation;

use crate::{
    app::{
        ClipboardAction, CloseTabs, Create, Deck, EditTarget, FileLayout, FileView, IconSize,
        InlineEdit, Layout, Location, PreviewState, Select, Tab, ViewMode, can_move_to,
        session::{DEFAULT_SIDEBAR_WIDTH, MIN_OPEN_PREVIEW, MIN_SIDEBAR_WIDTH},
    },
    archive::{self, Destination, Format},
    config::{PreviewPosition, Toggle},
    files::{self, Column, Entry, Preview},
    fonts::TextFont,
    places::{DraggedEntry, Drive, PlaceAction, Section, SidebarPlace},
    theme::Palette,
};
use gpui_kit::{
    assets::IconName,
    base::{ElementExt as _, InteractiveElementExt as _, Tab as TabButton, Tabs},
    component::{
        Disableable, Icon, Selectable, Sizable, TITLE_BAR_HEIGHT, TitleBar, WindowExt,
        button::{Button, ButtonVariants},
        dialog::DialogEntrance,
        input::{Enter, Escape, Input, InputState},
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
        popover::Popover,
        progress::ProgressCircle,
        radio::RadioGroup,
        resizable::{
            HandleEdge, ResizableState, h_resizable, resizable_panel, resize_handle,
            resize_handle_appearance, v_resizable,
        },
        scroll::{ScrollableElement, ScrollableMask},
        switch::Switch,
        tooltip::Tooltip,
    },
    prelude::*,
    *,
};
use rust_i18n::t;
use std::{
    cell::{Cell, OnceCell},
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
impl PreviewState {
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
        *dimension = Some(size);
        self.expanded = true;
        self
    }
}

struct ResizeSidebar;
struct ResizePreview(usize);

// GPUI creates a payload per visible row. Snapshot paths only once a drag starts,
// after the mouse press has updated the selection.
#[derive(Default)]
struct DraggedFiles(OnceCell<Vec<PathBuf>>);

impl DraggedFiles {
    fn paths(&self) -> &[PathBuf] {
        self.0.get().map_or(&[], Vec::as_slice)
    }
}

#[derive(Clone)]
struct DraggedTab {
    pane: usize,
    id: usize,
    name: SharedString,
    colors: Palette,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        drag_preview(
            ("folder", self.colors.folder),
            self.name.clone(),
            self.colors,
        )
    }
}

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

fn group_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    Button::new(id)
        .small()
        .icon(kit_icon("plus"))
        .accessibility_label(label.clone())
        .tooltip(label)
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

impl Deck {
    fn sidebar_row_height(&self) -> Pixels {
        px(if self.palette.modern { 30. } else { 28. }) + self.fonts.navigation.extra_height()
    }

    fn section(&self, title: impl Into<SharedString>) -> Div {
        let font = &self.fonts.navigation;
        row()
            .justify_between()
            .mb(px(2.))
            .h(px(24.) + font.extra_height())
            .flex_shrink_0()
            .px(px(6.))
            .child(
                font.label(title, DETAIL_SIZE, self.palette.muted)
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD),
            )
    }
}
fn highlight_selection<T: Styled>(item: T, colors: Palette, focused: bool) -> T {
    item.bg(if focused {
        colors.focused_selection
    } else {
        colors.retained_selection
    })
}

pub(crate) struct PathMenu<'a> {
    pub(crate) owner: WeakEntity<Deck>,
    pub(crate) path: &'a Path,
}

impl PathMenu<'_> {
    pub(crate) fn copy_path(&self) -> PopupMenuItem {
        self.item(t!("menu.copy_path"), IconName::Route, |d, path, _, cx| {
            d.copy_path(&path, cx)
        })
    }

    fn properties(&self) -> PopupMenuItem {
        self.item(t!("menu.properties"), IconName::Info, Deck::show_properties)
    }

    fn search(&self, pane: usize) -> PopupMenuItem {
        self.item(
            t!("search.folder"),
            IconName::FolderSearch,
            move |deck, path, window, cx| {
                deck.open_search(pane, Some(path), window, cx);
            },
        )
    }

    fn open_in_terminal(&self) -> PopupMenuItem {
        self.item(
            t!("menu.open_in_terminal"),
            IconName::SquareTerminal,
            |d, path, _, cx| d.open_in_terminal(path, cx),
        )
    }

    fn open_menu(
        &self,
        menu: PopupMenu,
        p: usize,
        dir: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> PopupMenu {
        let icon = if dir {
            IconName::FolderOpen
        } else {
            IconName::ExternalLink
        };
        menu.item(self.item(t!("menu.open"), icon, move |d, path, _, cx| {
            d.activate(p, path, dir, cx)
        }))
        .when(dir, |menu| {
            menu.item(self.item(
                t!("menu.open_new_tab"),
                IconName::CopyPlus,
                move |deck, path, _, cx| deck.open_tab(p, path, None, cx),
            ))
        })
        .item(self.open_with_menu(dir, window, cx))
        .when(dir, |menu| {
            menu.item(self.search(p)).item(self.open_in_terminal())
        })
        .separator()
    }

    fn entry_menu(
        &self,
        mut menu: PopupMenu,
        p: usize,
        dir: bool,
        paths: Rc<Vec<PathBuf>>,
        can_extract: bool,
        tagged: bool,
    ) -> PopupMenu {
        let single = paths.len() == 1;
        let sources = paths.clone();
        menu = menu.item(
            self.item(
                t!("menu.compress"),
                IconName::FileArchive,
                move |deck, _, window, cx| {
                    deck.prompt_compress(sources.clone(), dir, window, cx);
                },
            )
            .disabled(!paths.iter().all(|path| path.parent() == self.path.parent())),
        );
        if can_extract {
            for (label, icon, destination) in [
                (
                    t!("menu.extract_folder"),
                    IconName::FolderDown,
                    Destination::Folder,
                ),
                (
                    t!("menu.extract_here"),
                    IconName::ArchiveRestore,
                    Destination::Here,
                ),
            ] {
                let paths = paths.clone();
                menu = menu.item(self.item(label, icon, move |deck, _, _, cx| {
                    deck.extract(paths.to_vec(), destination, cx);
                }));
            }
        }
        menu = menu.separator();
        for (label, icon, action) in [
            (t!("menu.copy"), IconName::Copy, ClipboardAction::Copy),
            (t!("menu.cut"), IconName::Scissors, ClipboardAction::Cut),
        ] {
            let paths = paths.clone();
            menu = menu.item(self.item(label, icon, move |d, _, _, cx| {
                d.put_files(&paths, action, cx)
            }));
        }
        menu.when(single, |menu| {
            menu.item(self.copy_path()).item(self.item(
                t!("menu.rename"),
                IconName::TextCursorInput,
                move |d, path, w, cx| d.rename_entry(p, path, w, cx),
            ))
        })
        .item(
            self.item(t!("menu.delete"), IconName::Trash, move |d, _, w, cx| {
                d.confirm_delete(paths.to_vec(), w, cx)
            }),
        )
        .when(single, |menu| {
            menu.separator()
                .when(!tagged, |menu| {
                    menu.item(self.item(
                        t!("menu.paste_current"),
                        IconName::ClipboardPaste,
                        move |d, _, _, cx| d.paste(p, cx),
                    ))
                })
                .item(self.properties())
        })
    }

    fn item(
        &self,
        label: impl Into<SharedString>,
        icon: IconName,
        action: impl Fn(&mut Deck, PathBuf, &mut Window, &mut Context<Deck>) + 'static,
    ) -> PopupMenuItem {
        let owner = self.owner.clone();
        let path = self.path.to_owned();
        PopupMenuItem::new(label)
            .icon(icon)
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |deck, cx| action(deck, path.clone(), window, cx));
            })
    }
}

impl Layout {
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
    fn location(
        &self,
        id: ElementId,
        path: PathBuf,
        icon: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let colors = self.palette;
        let active =
            colors.modern && self.panes[self.focused].tab().location.folder() == Some(&path);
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
                self.fonts
                    .navigation
                    .label(files::label(&path), 13., colors.ink),
            )
            .on_click(cx.listener(move |d, _, _, cx| d.navigate(d.focused, path.clone(), cx)))
    }

    fn section_heading(
        &self,
        visible: &[usize],
        index: usize,
        group: Option<usize>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let section = &self.places.section_order[visible[index]];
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
                        deck.sidebar_scroll.scroll_to_item(to);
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
                    .disabled(self.panes[self.focused].tab().location.folder().is_none())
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
                    self.palette
                        .tool("rescan", "refresh-cw", t!("sidebar.refresh_drives"))
                        .on_click(cx.listener(|d, _, _, cx| d.refresh_drives(cx))),
                )
            });
        if let Section::Group(name) = section {
            self.with_removal_menu(heading, SidebarPlace::Group(name.clone()), cx)
        } else {
            heading.into_any_element()
        }
    }

    fn sidebar_section(&self, visible: &[usize], index: usize, cx: &Context<Self>) -> Div {
        let section = &self.places.section_order[visible[index]];
        let group = match section {
            Section::Group(name) => self.places.groups.iter().position(|g| &g.name == name),
            _ => None,
        };
        let block = column()
            .flex_shrink_0()
            .child(self.section_heading(visible, index, group, cx));
        match section {
            Section::Drives => {
                let volumes = column()
                    .id("volumes")
                    .h(self.drive_row_height() * self.drives.len().min(4))
                    .flex_shrink_0()
                    .overflow_y_scroll()
                    .children(
                        self.drives
                            .iter()
                            .enumerate()
                            .map(|(i, drive)| self.drive_row(i, drive, cx)),
                    );
                block.child(volumes.overflow_y_scrollbar())
            }
            Section::Frequent => {
                let mut frequent = self.places.visits.iter().collect::<Vec<_>>();
                frequent.sort_by_key(|v| std::cmp::Reverse(v.count));
                block.children(
                    frequent.into_iter().take(5).enumerate().map(|(i, v)| {
                        self.location(("often", i).into(), v.path.clone(), "folder", cx)
                    }),
                )
            }
            Section::Recent => {
                block.children(
                    self.places.visits.iter().take(5).enumerate().map(|(i, v)| {
                        self.location(("recent", i).into(), v.path.clone(), "clock", cx)
                    }),
                )
            }
            Section::Tags => self.tag_rows(block, cx),
            Section::Favorites | Section::Group(_) => {
                let paths = match group {
                    Some(g) => &self.places.groups[g].paths,
                    None => &self.places.favorites,
                };
                block
                    .when(group.is_none() && paths.is_empty(), |s| {
                        s.child(
                            self.fonts
                                .navigation
                                .label(t!("sidebar.no_favorites"), 12., self.palette.muted)
                                .flex_shrink_0()
                                .px(px(10.)),
                        )
                    })
                    .children((0..paths.len()).map(|i| self.sidebar_entry(group, i, cx)))
            }
        }
    }

    fn sidebar_entry(&self, group: Option<usize>, index: usize, cx: &Context<Self>) -> AnyElement {
        let (id, icon, paths) = match group {
            None => (
                ElementId::from(("star", index)),
                "star",
                &self.places.favorites,
            ),
            Some(g) => (
                format!("group-{g}-{index}").into(),
                "folder",
                &self.places.groups[g].paths,
            ),
        };
        let path = &paths[index];
        let place = match group {
            None => SidebarPlace::Favorite(path.clone()),
            Some(g) => SidebarPlace::GroupEntry {
                group: self.places.groups[g].name.clone(),
                path: path.clone(),
            },
        };
        let mut item = self.location(id, path.clone(), icon, cx);
        if paths.len() > 1 {
            let colors = self.palette;
            let scroll = self.sidebar_scroll.clone();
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
        self.with_removal_menu(item, place, cx)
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
            .child(div().w_full().h(px(2.)).bg(self.palette.accent))
            .on_drop(cx.listener(move |deck, drag: &DraggedEntry, _, cx| {
                if let Some(to) = drag.destination(&target, slot) {
                    deck.update_places(cx, |places| {
                        places.edit(&drag.place, PlaceAction::MoveTo(to))
                    });
                }
            }))
    }

    fn with_removal_menu(
        &self,
        item: Stateful<Div>,
        place: SidebarPlace,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (label, icon) = match &place {
            SidebarPlace::Favorite(_) => (t!("sidebar.remove_favorite"), IconName::StarOff),
            SidebarPlace::Group(_) => (t!("sidebar.delete_group"), IconName::Trash),
            SidebarPlace::GroupEntry { .. } => {
                (t!("sidebar.remove_from_group"), IconName::ListMinus)
            }
        };
        let owner = cx.weak_entity();
        item.context_menu(move |menu, _, _| {
            let (owner, place) = (owner.clone(), place.clone());
            menu.item(
                PopupMenuItem::new(label.clone())
                    .icon(icon)
                    .on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |deck, cx| {
                            deck.update_places(cx, |places| {
                                places.edit(&place, PlaceAction::Remove)
                            })
                        });
                    }),
            )
        })
        .into_any_element()
    }

    fn max_sidebar_width(&self, window: &Window) -> Pixels {
        let workspace_min =
            self.palette.pane_min_width() * self.layout.columns() as f32 + self.palette.panel_gap();
        (window.viewport_size().width - workspace_min).max(MIN_SIDEBAR_WIDTH)
    }

    fn drive_row_height(&self) -> Pixels {
        px(46.) + self.fonts.navigation.extra_height() * 2.
    }

    fn drive_row(&self, i: usize, drive: &Drive, cx: &Context<Self>) -> Stateful<Div> {
        let colors = self.palette;
        let font = &self.fonts.navigation;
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
            let summary = if self.sidebar_width < px(65. + font.at(11.) * 7.5) {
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
            .on_click(cx.listener(move |d, _, _, cx| d.navigate(d.focused, path.clone(), cx)))
    }

    fn sidebar(&self, window: &Window, cx: &Context<Self>) -> Div {
        let colors = self.palette;
        let max_width = self.max_sidebar_width(window);
        // GPUI starts the drag on the first move. A quick drag can end before
        // on_drag_move receives a second event, so apply the initial position too.
        let owner = cx.entity();
        let resize = move |deck: &mut Deck, width: Pixels, cx: &mut Context<Self>| {
            deck.sidebar_width = width.clamp(MIN_SIDEBAR_WIDTH, max_width);
            cx.notify();
        };
        let mut side = column()
            .id("locations")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll)
            .px(px(10.))
            .pb(px(16.));
        // Keep indices into the saved order so hidden sections stay in place.
        let visible: Vec<_> = self
            .places
            .section_order
            .iter()
            .enumerate()
            .filter(|(_, section)| match section {
                Section::Drives => self.settings.enabled(Toggle::Drives),
                Section::Frequent => self.settings.enabled(Toggle::Frequent),
                Section::Recent => self.settings.enabled(Toggle::Recent),
                Section::Tags => {
                    self.settings.enabled(Toggle::Tags) && self.tags.used().next().is_some()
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
                .disabled(self.panes[self.focused].tab().location.folder().is_none())
                .outline()
                .invisible()
                .group_hover("sidebar-content", |s| s.visible())
                .mt(px(18.))
                .w_full()
                .h(self.sidebar_row_height())
                .on_click(cx.listener(|d, _, w, cx| {
                    if let Some(path) = d.panes[d.focused].tab().location.folder() {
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
                        self.fonts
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
                    .vertical_scrollbar(&self.sidebar_scroll),
            );
        column()
            .relative()
            .w(self.sidebar_width.min(max_width))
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
            .child(
                resize_handle("sidebar-edge", Axis::Horizontal)
                    .with_appearance(colors.divider())
                    .inside(HandleEdge::Trailing)
                    .on_double_click(cx.listener(|deck, _, _, cx| {
                        deck.sidebar_width = DEFAULT_SIDEBAR_WIDTH;
                        cx.notify();
                    }))
                    .on_drag(ResizeSidebar, move |_, _, window, cx| {
                        owner.update(cx, |deck, cx| resize(deck, window.mouse_position().x, cx));
                        cx.new(|_| EmptyView)
                    }),
            )
    }

    fn sidebar_tools(&self, cx: &Context<Self>) -> Div {
        let colors = self.palette;
        let current = self.layout;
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
                    .on_click(cx.listener(|d, _, w, cx| d.open_search(d.focused, None, w, cx))),
            )
    }

    fn prompt_compress(
        &self,
        paths: Rc<Vec<PathBuf>>,
        dir: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = match paths.as_slice() {
            [path] if dir => files::label(path),
            [path] => path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            _ => t!("dialog.archive_name").into_owned(),
        };
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(name, window, cx);
            state.select_all(window, cx);
            state
        });
        let owner = cx.entity();
        let first = Cell::new(true);
        let selected = Rc::new(Cell::new(0));
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            let (owner, paths, input) = (owner.clone(), paths.clone(), input.clone());
            let format = Format::ALL[selected.get()];
            let selected = selected.clone();
            dialog
                .entrance(DialogEntrance::None)
                .confirm()
                .title(SharedString::from(t!("dialog.compress")))
                .child(
                    column()
                        .gap(px(12.))
                        .child(
                            row()
                                .gap(px(6.))
                                .child(div().flex_1().min_w_0().child(Input::new(&input)))
                                .child(format!(".{}", format.extension())),
                        )
                        .child(
                            RadioGroup::horizontal("archive-format")
                                .children(["ZIP", "7z", "TAR.GZ", "TAR"])
                                .selected_index(Some(selected.get()))
                                .on_change(move |index, window, _| {
                                    selected.set(*index);
                                    window.refresh();
                                }),
                        ),
                )
                .cancel_text(t!("dialog.cancel"))
                .ok_text(t!("dialog.compress_ok"))
                .on_ok(move |_, _, cx| {
                    let name = input.read(cx).value().to_string();
                    if name.trim().is_empty() {
                        return false;
                    }
                    owner.update(cx, |deck, cx| {
                        deck.compress(paths.to_vec(), name, format, cx)
                    });
                    true
                })
        });
    }

    fn show_properties(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let work = cx.background_spawn(async move {
            let metadata = path.symlink_metadata();
            (path, metadata)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (path, result) = work.await;
            let _ =
                this.update_in(cx, |deck, window, cx| {
                    let metadata = match result {
                        Ok(metadata) => metadata,
                        Err(error) => {
                            deck.notice = t!("notice.operation_failed", error = error).into_owned();
                            cx.notify();
                            return;
                        }
                    };
                    let kind = if metadata.is_symlink() {
                        t!("file.symlink")
                    } else if metadata.is_dir() {
                        t!("file.folder")
                    } else if metadata.is_file() {
                        t!("file.generic")
                    } else {
                        t!("file.special")
                    };
                    let mut fields = vec![
                        (t!("column.name"), files::label(&path)),
                        (t!("properties.path"), path.display().to_string()),
                        (t!("column.kind"), kind.into_owned()),
                    ];
                    if metadata.is_file() {
                        fields.push((t!("column.size"), files::size(metadata.len())));
                    }
                    if let Ok(time) = metadata.modified() {
                        fields.push((t!("column.modified"), files::full_date(time)));
                    }
                    let colors = deck.palette;
                    window.open_alert_dialog(cx, move |dialog, _, _| {
                        dialog
                            .entrance(DialogEntrance::None)
                            .title(SharedString::from(t!("menu.properties")))
                            .child(column().gap(px(8.)).children(fields.iter().map(
                                |(key, value)| {
                                    row()
                                        .items_start()
                                        .gap(px(12.))
                                        .child(
                                            text(key.clone(), 13., colors.muted)
                                                .w(px(80.))
                                                .flex_shrink_0(),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_color(colors.ink)
                                                .child(value.clone()),
                                        )
                                },
                            )))
                            .ok_text(t!("dialog.ok"))
                    });
                });
        })
        .detach();
    }

    fn file_drop_target<E: InteractiveElement>(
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
        let owner = cx.weak_entity();
        let deck = cx.entity();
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
        item.when(!selected && !list, |s| s.hover(|s| s.bg(colors.strip)))
            .on_drag(DraggedFiles::default(), move |drag, offset, _, cx| {
                let deck = deck.read(cx);
                let tab = deck.panes[p].tab();
                let paths = drag.0.get_or_init(|| {
                    if tab.selected.contains(i) {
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
                    .get(i)
                    .map_or(("file", colors.secondary), |entry| {
                        file_mark(entry.dir, entry.extension.as_deref(), colors)
                    });
                cx.new(|_| EntryPreview {
                    name: match paths.as_slice() {
                        [one] => files::label(one).into(),
                        _ => t!("file.selected", count = paths.len()).into(),
                    },
                    icon,
                    colors,
                    offset,
                    scrolls,
                })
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
                let Some(deck) = owner.upgrade() else {
                    return menu;
                };
                let tab = deck.read(cx).panes[p].tab();
                let (paths, can_extract) = if tab.selected.contains(i) {
                    (
                        tab.selected_paths(),
                        tab.selected_entries()
                            .all(|e| !e.dir && archive::supported(&e.path)),
                    )
                } else {
                    (vec![path.clone()], !dir && archive::supported(&path))
                };
                let target = PathMenu {
                    owner: owner.clone(),
                    path: &path,
                };
                let menu = menu.when(paths.len() == 1, |menu| {
                    target.open_menu(menu, p, dir, window, cx)
                });
                let menu = menu.when(tagged && paths.len() == 1, |menu| {
                    menu.item(target.item(
                        t!("tags.reveal"),
                        IconName::FolderOpen,
                        move |d, path, _, cx| {
                            if let Some(parent) = path.parent() {
                                d.open_tab(p, parent.to_owned(), path.file_name(), cx);
                            }
                        },
                    ))
                });
                let paths = Rc::new(paths);
                let menu = Self::tag_menu(owner.clone(), paths.clone(), menu, window, cx);
                target.entry_menu(menu.separator(), p, dir, paths, can_extract, tagged)
            })
            .into_any_element()
    }

    fn refresh_item(owner: &Entity<Self>, tab_id: usize) -> PopupMenuItem {
        let owner = owner.downgrade();
        PopupMenuItem::new(t!("menu.refresh"))
            .icon(kit_icon("refresh-cw"))
            .on_click(move |_, _, cx| {
                let _ = owner.update(cx, |deck, cx| deck.refresh_tab(tab_id, cx));
            })
    }

    fn tab_menu(
        owner: &Entity<Self>,
        p: usize,
        index: usize,
        mut menu: PopupMenu,
        window: &mut Window,
        cx: &mut App,
    ) -> PopupMenu {
        let pane = &owner.read(cx).panes[p];
        let Some(tab) = pane.tabs.get(index) else {
            return menu;
        };
        let id = tab.id;
        let deck = owner.clone();
        menu = menu.item(Self::refresh_item(owner, id));
        menu = menu.item(
            PopupMenuItem::new(t!("tabs.duplicate"))
                .icon(IconName::CopyPlus)
                .on_click(move |_, _, cx| {
                    deck.update(cx, |deck, cx| deck.duplicate_tab(p, id, cx));
                }),
        );
        for (name, icon, scope, enabled) in [
            (
                t!("tabs.close"),
                IconName::X,
                CloseTabs::One,
                pane.tabs.len() > 1,
            ),
            (
                t!("tabs.close_others"),
                IconName::CopyX,
                CloseTabs::Others,
                pane.tabs.len() > 1,
            ),
            (
                t!("tabs.close_right"),
                IconName::PanelRightClose,
                CloseTabs::Right,
                index + 1 < pane.tabs.len(),
            ),
        ] {
            let owner = owner.clone();
            menu = menu.item(
                PopupMenuItem::new(name)
                    .icon(icon)
                    .disabled(!enabled)
                    .on_click(move |_, _, cx| {
                        owner.update(cx, |deck, cx| {
                            if let Some(index) =
                                deck.panes[p].tabs.iter().position(|tab| tab.id == id)
                            {
                                deck.close_tabs(p, index, scope, cx);
                            }
                        });
                    }),
            );
        }
        match tab.location.folder().map(Path::to_owned) {
            Some(path) => Self::folder_menu(owner, p, id, &path, menu.separator(), window, cx),
            None => menu,
        }
    }

    fn folder_menu(
        owner: &Entity<Self>,
        p: usize,
        tab_id: usize,
        path: &Path,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut App,
    ) -> PopupMenu {
        let target = PathMenu {
            owner: owner.downgrade(),
            path,
        };
        menu.item(target.open_with_menu(true, window, cx))
            .item(target.search(p))
            .item(target.open_in_terminal())
            .item(
                target.item(t!("menu.copy_folder"), IconName::Copy, |d, path, _, cx| {
                    d.put_files(&[path], ClipboardAction::Copy, cx)
                }),
            )
            .item(target.copy_path())
            .item(target.item(
                t!("menu.paste_here"),
                IconName::ClipboardPaste,
                |d, path, _, cx| d.paste_into(path, cx),
            ))
            .separator()
            .item(target.item(
                t!("menu.new_file"),
                IconName::FilePlus,
                move |d, path, w, cx| d.prompt_create(Create::File, path, w, cx),
            ))
            .item(target.item(
                t!("menu.new_folder"),
                IconName::FolderPlus,
                move |d, path, w, cx| d.prompt_create(Create::Folder, path, w, cx),
            ))
            .item(
                target
                    .item(
                        t!("menu.rename_folder"),
                        IconName::FolderPen,
                        move |d, path, w, cx| d.rename_folder(p, tab_id, path, w, cx),
                    )
                    .disabled(path.parent().is_none()),
            )
            .item(target.properties())
    }

    fn edit_field(&self, editor: &InlineEdit, cx: &Context<Self>) -> Div {
        let (label, height, size, font) = match editor.target {
            EditTarget::Address => (t!("dialog.go_to"), 25., 13., &self.fonts.navigation),
            EditTarget::Folder => (t!("menu.rename_folder"), 25., 13., &self.fonts.navigation),
            EditTarget::Entry(_) => {
                let list = self.panes[self.focused].tab().view.mode == ViewMode::List;
                (
                    t!("dialog.rename"),
                    22.,
                    if list { 13. } else { 12. },
                    &self.fonts.files,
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

    fn tab_strip(&self, p: usize, window: &Window, cx: &Context<Self>) -> Div {
        let colors = self.palette;
        let font = &self.fonts.navigation;
        let pane = &self.panes[p];
        let active = p == self.focused;
        let current = pane.active;
        // The context menu inherits the tab button's line height. Its 1em default clips descenders.
        let menu_line_height = window.text_style().line_height;
        let current_bg = match (colors.modern, active) {
            (true, true) => colors.focused_selection,
            (true, false) => colors.retained_selection,
            (false, true) => colors.focused_path,
            (false, false) => colors.strip,
        };
        let top_right = self.layout.columns() - 1;
        let strip = row()
            .id(("tab-scroll", p))
            .h_full()
            .gap(px(4.))
            .overflow_x_scroll()
            .lock_scroll_axis()
            .track_scroll(&pane.tab_scroll)
            .children(pane.tabs.iter().enumerate().map(|(index, t)| {
                let selected = index == current;
                let name: SharedString = t.location.label().into();
                // Reserve the wider setting so changing focus leaves adjacent tabs in place.
                let width = |weight| font.label_width(&name, 13., weight, window);
                let label_width = width(FontWeight::NORMAL).max(width(FontWeight::SEMIBOLD));
                let content = row()
                    .relative()
                    .h_full()
                    .pl(px(6.))
                    .pr(px(if pane.tabs.len() > 1 { 23. } else { 16. }))
                    .min_w_0()
                    .gap(px(8.))
                    .child(match t.location {
                        Location::Computer => glyph("monitor", 14., colors.accent),
                        Location::Tag(tag) => glyph("tag", 14., tag.color()),
                        Location::Path(_) => glyph("folder", 14., colors.folder),
                    })
                    .child(
                        div()
                            .w(label_width)
                            .min_w_0()
                            .font_family(font.family.clone())
                            .text_size(px(font.at(13.)))
                            .line_height(px(20.) + font.extra_height())
                            .when(selected && active, |s| {
                                s.text_color(colors.focus_accent)
                                    .font_weight(FontWeight::SEMIBOLD)
                            })
                            .truncate()
                            .child(name.clone()),
                    )
                    .when(pane.tabs.len() > 1, |row| {
                        let close = small_tool(("close-tab", t.id), "x", t!("tabs.close"))
                            .tab_stop(false)
                            .accessibility_label(t!("tabs.close_named", name = name))
                            .on_click(cx.listener(move |deck, _, _, cx| {
                                cx.stop_propagation();
                                deck.close_tabs(p, index, CloseTabs::One, cx);
                            }));
                        row.child(
                            div()
                                .absolute()
                                .right_0()
                                .rounded_sm()
                                .bg(if selected { current_bg } else { colors.rail })
                                .when(!colors.modern || !selected, |s| {
                                    s.invisible().group_hover("file-tab", |s| s.visible())
                                })
                                .child(close),
                        )
                    });
                let owner = cx.entity();
                TabButton::new(("file-tab", t.id))
                    .group("file-tab")
                    .line_height(menu_line_height)
                    .selected(selected)
                    .accessibility_label(name.clone())
                    .set_position(index + 1, pane.tabs.len())
                    .h_full()
                    .flex_shrink_0()
                    .max_w(px(180.))
                    .when_else(
                        colors.modern,
                        |s| s.rounded(CONTROL_RADIUS),
                        |s| s.rounded_t(px(6.)),
                    )
                    .when(selected, |s| s.bg(current_bg))
                    .cursor_pointer()
                    .focus_visible(|s| s.border_1().border_color(colors.muted))
                    .text_color(if selected {
                        colors.ink
                    } else {
                        colors.secondary
                    })
                    .when(!selected, |s| {
                        s.hover(|s| {
                            let s = s.text_color(colors.ink);
                            if colors.modern { s.bg(colors.strip) } else { s }
                        })
                    })
                    .child(content)
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.panes[p].tab_scroll.scroll_to_item(index);
                        d.select_tab(p, index, cx);
                    }))
                    .when(self.layout.count() > 1, |tab| {
                        tab.on_drag(
                            DraggedTab {
                                pane: p,
                                id: t.id,
                                name,
                                colors,
                            },
                            |drag, _, _, cx| cx.new(|_| drag.clone()),
                        )
                    })
                    .context_menu(move |menu, window, cx| {
                        Self::tab_menu(&owner, p, index, menu, window, cx)
                    })
            }));
        let tabs = Tabs::new(("tabs", p))
            .relative()
            .when(!colors.modern, |s| s.self_end())
            .min_w_0()
            .h(px(if colors.modern { 28. } else { 30. }))
            .overflow_hidden()
            .child(strip)
            .child(ScrollableMask::vertical_wheel(&pane.tab_scroll));
        let plus = colors
            .tool(("new-tab", p), "plus", t!("tabs.new"))
            .on_click(cx.listener(move |d, _, _, cx| d.new_tab(p, cx)));
        row()
            .h(colors.tab_height())
            .flex_shrink_0()
            .min_w_0()
            .when_else(
                colors.modern,
                |s| s.rounded_t(PANEL_RADIUS).bg(colors.canvas),
                |s| s.bg(colors.rail),
            )
            .pl(px(8.))
            .child(tabs)
            .child(div().flex_shrink_0().px(px(2.)).child(plus))
            .when(
                cfg!(any(target_os = "macos", windows)) && p <= top_right,
                |row| {
                    let controls = cfg!(windows) && p == top_right;
                    row.child(
                        div()
                            .flex_1()
                            .min_w(if controls {
                                TITLE_BAR_HEIGHT * 3.
                            } else {
                                px(0.)
                            })
                            .overflow_hidden()
                            .child(window_header(controls, colors)),
                    )
                },
            )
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

    fn file_list(&self, p: usize, tab: &Tab, layout: FileLayout, cx: &Context<Self>) -> AnyElement {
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

    fn list_wallpaper(&self, window: &Window, cx: &App) -> Option<Div> {
        let settings = self.settings.appearance.background_image.as_ref()?;
        let sidebar = self.sidebar_width.min(self.max_sidebar_width(window));
        let viewport = window.viewport_size();
        let workspace = Bounds::new(
            point(sidebar + PANEL_GAP * 0.5, PANEL_GAP * 0.5),
            size(
                viewport.width - sidebar - PANEL_GAP,
                viewport.height - PANEL_GAP,
            ),
        );
        self.wallpaper
            .as_ref()?
            .read(cx)
            .list_layer(workspace, settings.opacity)
    }

    fn file_status(&self, tab: &Tab) -> Div {
        let colors = self.palette;
        let count = tab.entries.len();
        let selected = tab.selected.len();
        let mut summary = if tab.is_loading() || tab.error.is_some() {
            String::new()
        } else if count == 1 {
            t!("preview.one_item").into_owned()
        } else {
            t!("preview.items", count = count).into_owned()
        };
        if selected > 0 && !summary.is_empty() {
            summary.push_str(" · ");
            summary.push_str(&t!("file.selected", count = selected));
        }
        let size = if selected == 1 && !summary.is_empty() {
            tab.selected_entries().next().and_then(|entry| entry.size)
        } else {
            None
        };
        row()
            .h(STATUS_HEIGHT)
            .flex_shrink_0()
            .px(px(14.))
            .gap(px(6.))
            .bg(colors.canvas)
            .rounded_b(PANEL_RADIUS)
            .border_t_1()
            .border_color(colors.strip)
            .font_features(TABULAR_DIGITS.clone())
            .child(text(summary, DETAIL_SIZE, colors.muted).min_w_0().flex_1())
            .when_some(size, |s, bytes| {
                s.child(text(files::size(bytes), DETAIL_SIZE, colors.muted))
            })
    }

    fn pane(&self, p: usize, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let colors = self.palette;
        let tab = self.panes[p].tab();
        let right = self.preview_position(p) == PreviewPosition::Right;
        let right_open =
            right && self.panes[p].preview.expanded && tab.location != Location::Computer;
        let pane = column()
            .id(("pane", p))
            .size_full()
            .when(colors.modern, |s| s.p(PANEL_GAP * 0.5))
            .overflow_hidden()
            .can_drop(move |value, _, _| {
                value
                    .downcast_ref::<DraggedTab>()
                    .is_some_and(|drag| drag.pane != p)
            })
            .drag_over::<DraggedTab>(move |s, _, _, _| s.border_2().border_color(colors.accent))
            .on_drop(cx.listener(move |deck, drag: &DraggedTab, w, cx| {
                deck.move_tab(drag.pane, p, drag.id, cx);
                deck.focus.focus(w, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |d, _, w, cx| {
                    d.focused = p;
                    d.focus.focus(w, cx);
                    cx.notify();
                }),
            )
            .child(self.tab_strip(p, window, cx))
            .child(
                row()
                    .h(px(34.) + self.fonts.navigation.extra_height())
                    .flex_shrink_0()
                    .px(px(8.))
                    .gap(px(4.))
                    .when_else(
                        colors.modern,
                        |s| {
                            s.bg(colors.canvas)
                                .pb(px(4.))
                                .when(right_open, |s| s.rounded_br(PANEL_RADIUS))
                        },
                        |s| {
                            s.bg(if p == self.focused {
                                colors.focused_path
                            } else {
                                colors.strip
                            })
                        },
                    )
                    .child(
                        colors
                            .tool(("up", p), "arrow-up", t!("folder.parent"))
                            .accessibility_label(t!("folder.parent"))
                            .when(tab.location.parent().is_none(), |s| {
                                s.disabled(true).opacity(0.45)
                            })
                            .on_click(cx.listener(move |d, _, _, cx| d.go_up(p, cx))),
                    )
                    .child(self.address(p, tab, cx).when(colors.modern, |s| {
                        s.px(px(8.))
                            .rounded(CONTROL_RADIUS)
                            .bg(if p == self.focused {
                                colors.focused_path
                            } else {
                                colors.frame()
                            })
                    }))
                    .when(tab.location != Location::Computer, |s| {
                        s.child(self.view_buttons(p, tab.view, cx))
                    }),
            );
        let owner = cx.entity();
        let tab_id = tab.id;
        if tab.location == Location::Computer {
            #[cfg(windows)]
            return pane.child(
                self.computer_view(p, tab, cx)
                    .when(colors.modern, |s| {
                        s.bg(colors.canvas).rounded_b(PANEL_RADIUS)
                    })
                    .id(("computer", tab_id))
                    .context_menu(move |menu, _, _| menu.item(Self::refresh_item(&owner, tab_id))),
            );
            #[cfg(not(windows))]
            return pane;
        };
        let area = Rc::new(Cell::new(Bounds::default()));
        let measure = cx.weak_entity();
        let width = tab.list_width;
        let layout = tab.file_layout();
        let list = div()
            .when(colors.modern, |s| {
                s.bg(colors.canvas)
                    .children(self.list_wallpaper(window, cx))
            })
            .id(("file-list", tab.id))
            .relative()
            .flex_1()
            .min_h(MIN_LIST_HEIGHT)
            .overflow_hidden()
            .when_some(
                tab.location
                    .folder()
                    .filter(|_| !tab.is_loading() && tab.error.is_none()),
                |list, path| self.file_drop_target(list, path, colors.accent.opacity(0.08), cx),
            )
            .child(self.file_list(p, tab, layout, cx))
            .child(self.file_gestures(p, tab, layout, cx))
            .on_prepaint(move |bounds, window, _| {
                let measured = bounds.size.width;
                if measured > px(0.) && measured != width {
                    window.on_next_frame(move |_, cx| {
                        let _ =
                            measure.update(cx, |deck, cx| deck.measure_list(tab_id, measured, cx));
                    });
                }
            })
            .when(!tab.is_loading() && !tab.entries.is_empty(), |el| {
                el.vertical_scrollbar(&tab.scroll)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |deck, event: &MouseDownEvent, window, cx| {
                    deck.focus.focus(window, cx);
                    deck.begin_marquee(
                        p,
                        event.position,
                        event.modifiers.secondary(cx) || event.modifiers.shift,
                        cx,
                    );
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |deck, _, window, cx| {
                    deck.focused = p;
                    deck.focus.focus(window, cx);
                    cx.notify();
                }),
            )
            .context_menu(move |menu, window, cx| {
                let menu = menu.item(Self::refresh_item(&owner, tab_id));
                let Some(path) = owner.read(cx).panes[p]
                    .tab()
                    .location
                    .folder()
                    .map(Path::to_owned)
                else {
                    return Self::view_menu(&owner, p, menu.separator(), true, cx);
                };
                let picker = owner.clone();
                let menu = menu
                    .submenu_with_icon(
                        Some(kit_icon("layout-grid")),
                        t!("view.title"),
                        window,
                        cx,
                        move |menu, _, cx| Self::view_menu(&picker, p, menu, true, cx),
                    )
                    .separator();
                Self::folder_menu(&owner, p, tab_id, &path, menu, window, cx)
            });
        let list = column()
            .flex_1()
            .min_h(MIN_LIST_HEIGHT + if colors.modern { STATUS_HEIGHT } else { px(0.) })
            .when(right, |s| {
                s.min_w(MIN_LIST_WIDTH).child(self.file_headers(p, tab, cx))
            })
            .child(list)
            .when(colors.modern, |s| s.child(self.file_status(tab)));
        pane.when(!right, |s| s.child(self.file_headers(p, tab, cx)))
            .child(
                column()
                    .relative()
                    .flex_1()
                    .when(right, |s| s.flex_row())
                    .gap(colors.panel_gap())
                    .child(list)
                    .on_drag_move(cx.listener(
                        move |deck, event: &DragMoveEvent<ResizePreview>, _, cx| {
                            if event.drag(cx).0 == p {
                                deck.resize_preview(p, event.bounds, event.event.position, cx);
                            }
                        },
                    ))
                    .when(self.panes[p].preview.expanded, |s| {
                        s.child(self.preview(p, tab, area.clone(), cx))
                    })
                    .on_prepaint(move |bounds, _, _| area.set(bounds)),
            )
    }

    fn split(
        &self,
        id: &'static str,
        axis: Axis,
        [first, second]: [AnyElement; 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport = window.viewport_size();
        let gap = self.palette.panel_gap();
        let (group, available, min) = match axis {
            Axis::Horizontal => {
                let width = viewport.width - self.sidebar_width.min(self.max_sidebar_width(window));
                (h_resizable(id), width - gap, self.palette.pane_min_width())
            }
            Axis::Vertical => (
                v_resizable(id),
                viewport.height - gap,
                if self.palette.modern {
                    px(250.)
                        + self.fonts.files.extra_height()
                        + self.fonts.navigation.extra_height()
                } else {
                    px(215.)
                },
            ),
        };
        let panel = |child| resizable_panel().size_range(min..px(10000.)).child(child);
        let first = panel(first).when_some(self.splits.get(id), |panel, ratio| {
            panel.size((available * *ratio).clamp(min, (available - min).max(min)))
        });
        let state = window.use_keyed_state((id, 0usize), cx, |_, _| ResizableState::default());
        let appearance = self.palette.divider();
        let owner = cx.entity();
        group
            .with_state(&state)
            .with_handle_appearance(Rc::new(move |handle, window, cx| {
                let state = state.clone();
                let owner = owner.clone();
                // Cover the whole grab area while leaving drag handling to the group.
                Some(
                    div()
                        .id("center-split")
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(appearance(handle, window, cx)?)
                        .on_double_click(move |_, window, cx| {
                            state.update(cx, |s, cx| {
                                s.resize_panel(0, s.container_size() * 0.5, window, cx);
                            });
                            owner.update(cx, |deck, cx| {
                                deck.splits.insert(id.to_owned(), 0.5);
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                )
            }))
            .child(first)
            .child(panel(second))
            .on_resize(
                cx.listener(move |deck, state: &Entity<ResizableState>, _, cx| {
                    if let &[a, b] = state.read(cx).sizes().as_slice()
                        && a > px(0.)
                        && b > px(0.)
                    {
                        deck.splits.insert(id.to_owned(), a / (a + b));
                        cx.notify();
                    }
                }),
            )
            .into_any_element()
    }

    fn workspace(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pair = |p| [p, p + 1].map(|i| self.pane(i, window, cx).into_any_element());
        match self.layout {
            Layout::Single => self.pane(0, window, cx).into_any_element(),
            Layout::Side => self.split("side", Axis::Horizontal, pair(0), window, cx),
            Layout::Stack => self.split("stack", Axis::Vertical, pair(0), window, cx),
            Layout::Quad => {
                let [upper, lower] = [pair(0), pair(2)];
                let upper = self.split("upper", Axis::Horizontal, upper, window, cx);
                let lower = self.split("lower", Axis::Horizontal, lower, window, cx);
                self.split("quad", Axis::Vertical, [upper, lower], window, cx)
            }
        }
    }
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.focus.is_focused(window) {
            return;
        }
        let k = &event.keystroke;
        let primary = k.modifiers.secondary(cx);
        let p = self.focused;
        let tab = self.panes[p].tab();
        let entry = tab
            .selected
            .lead()
            .filter(|_| tab.selected.len() == 1)
            .and_then(|i| tab.entries.get(i));
        match (primary, k.key.as_str()) {
            (false, "escape") if tab.marquee.is_some() => self.end_marquee(p, true, cx),
            (false, "escape") if cx.stop_active_drag(window) => {}
            (true, "t") => self.new_tab(p, cx),
            (true, "w") => self.close_tabs(p, self.panes[p].active, CloseTabs::One, cx),
            (true, "l") => self.edit_address(p, window, cx),
            (false, "f5") => self.refresh_tab(tab.id, cx),
            #[cfg(windows)]
            (false, key) if tab.location == Location::Computer => {
                if !self.drive_key(p, key, cx) {
                    return;
                }
            }
            (_, _) if tab.location == Location::Computer => return,
            (true, "1" | "2" | "3") => {
                let mode = match k.key.as_str() {
                    "1" => ViewMode::Icons,
                    "2" => ViewMode::List,
                    _ => ViewMode::Compact,
                };
                self.set_view(p, FileView { mode, ..tab.view }, cx);
            }
            (true, "+" | "=" | "-" | "0") if tab.view.mode == ViewMode::Icons => {
                let icon_size = match k.key.as_str() {
                    "0" => IconSize::default(),
                    "-" => tab.view.icon_size.step(-1),
                    _ => tab.view.icon_size.step(1),
                };
                self.set_view(
                    p,
                    FileView {
                        icon_size,
                        ..tab.view
                    },
                    cx,
                );
            }
            (true, "v") => self.paste(p, cx),
            (true, "a") => self.select(p, Select::All, cx),
            (true, "c" | "x") => {
                let action = if k.key == "x" {
                    ClipboardAction::Cut
                } else {
                    ClipboardAction::Copy
                };
                self.put_files(&tab.selected_paths(), action, cx);
            }
            (false, "delete") => self.confirm_delete(tab.selected_paths(), window, cx),
            (true, "backspace" | "delete") if cfg!(target_os = "macos") => {
                self.confirm_delete(tab.selected_paths(), window, cx)
            }
            (false, "escape") => self.select(p, Select::Clear, cx),
            (false, "f2") => {
                if let Some(e) = entry {
                    self.rename_entry(p, e.path.clone(), window, cx);
                }
            }
            (false, "enter") => {
                if let Some(e) = entry {
                    self.activate(p, e.path.clone(), e.dir, cx);
                }
            }
            (false, "backspace") => self.go_up(p, cx),
            (false, "up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown")
                if !tab.is_loading() =>
            {
                let Some(i) = tab.adjacent(&k.key) else {
                    return;
                };
                tab.scroll
                    .scroll_to_item(tab.file_layout().row(i), ScrollStrategy::Nearest);
                self.select(
                    p,
                    if k.modifiers.shift {
                        Select::Range {
                            end: i,
                            additive: false,
                        }
                    } else {
                        Select::Only(i)
                    },
                    cx,
                );
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Deck {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.palette;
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
                            self.wallpaper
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
        MIN_LIST_HEIGHT, MIN_LIST_WIDTH, PANEL_GAP, PreviewPosition, PreviewState, STATUS_HEIGHT,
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
        assert_eq!(bottom.height, Some(px(150.)));
        assert_eq!(bottom.width, None);

        let right = bottom.resized(
            PreviewPosition::Right,
            bounds,
            point(px(630.), px(498.)),
            point(px(80.), px(3.)),
            false,
        );
        assert_eq!(right.width, Some(px(250.)));
        assert_eq!(right.height, bottom.height);

        let max = right.resized(
            PreviewPosition::Right,
            bounds,
            bounds.origin,
            Default::default(),
            false,
        );
        assert_eq!(max.width, Some(bounds.size.width - MIN_LIST_WIDTH));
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
            Some(bounds.size.width - MIN_LIST_WIDTH - PANEL_GAP)
        );
        assert_eq!(
            expand(PreviewPosition::Bottom).height,
            Some(bounds.size.height - MIN_LIST_HEIGHT - STATUS_HEIGHT - PANEL_GAP)
        );
    }
}
