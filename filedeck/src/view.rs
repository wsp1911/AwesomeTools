#[cfg(not(windows))]
mod file_default;
#[cfg(target_os = "macos")]
mod integration;
mod open_with;

use crate::{
    app::{
        ClipboardAction, CloseTabs, Deck, Edit, Layout, PreviewState, Select, Tab, can_move_to,
        session::{DEFAULT_SIDEBAR_WIDTH, MIN_OPEN_PREVIEW, MIN_SIDEBAR_WIDTH},
    },
    archive::{self, Destination, Format},
    config::{Language, PreviewHandleOpacity, PreviewPosition, Settings, Toggle},
    files::{self, Column, Entry, Preview},
    places::{DraggedEntry, PlaceAction, SidebarPlace},
    search::SearchThreads,
    theme::Palette,
    theme_editor::{ThemeEditor, opacity_slider},
    wallpaper::Wallpaper,
};
use gpui_kit::{
    assets::IconName,
    base::{ElementExt as _, InteractiveElementExt as _, Tab as TabButton, Tabs},
    component::{
        Disableable, Icon, Selectable, Sizable, TITLE_BAR_HEIGHT, TitleBar, WindowExt,
        button::{Button, ButtonVariants},
        input::{Input, InputState, NumberInput},
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
        popover::Popover,
        radio::RadioGroup,
        resizable::{
            HandleEdge, ResizableState, h_resizable, resizable_panel, resize_handle,
            resize_handle_appearance, v_resizable,
        },
        scroll::{ScrollableElement, ScrollableMask},
        switch::Switch,
    },
    prelude::*,
    *,
};
use rust_i18n::t;
use std::{
    cell::{Cell, OnceCell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
};

const TAB_ROW_HEIGHT: Pixels = px(35.);
const MIN_PANE_WIDTH: f32 = 300.;
const SIDEBAR_ROW_HEIGHT: Pixels = px(29.);
const MIN_LIST_HEIGHT: Pixels = px(34.);
const MIN_LIST_WIDTH: Pixels = px(220.);
const PREVIEW_BAR: Pixels = px(12.);
const PREVIEW_HANDLE_LENGTH: Pixels = px(68.);
const PREVIEW_HANDLE_THICKNESS: Pixels = px(22.);

impl PreviewState {
    fn resized(
        mut self,
        position: PreviewPosition,
        bounds: Bounds<Pixels>,
        mouse: Point<Pixels>,
    ) -> Self {
        let (distance, limit, dimension) = match position {
            PreviewPosition::Bottom => (
                bounds.bottom() - mouse.y,
                bounds.size.height - MIN_LIST_HEIGHT,
                &mut self.height,
            ),
            PreviewPosition::Right => (
                bounds.right() - mouse.x,
                bounds.size.width - MIN_LIST_WIDTH,
                &mut self.width,
            ),
        };
        let size = (distance + PREVIEW_BAR * 0.5).min(limit);
        if size < MIN_OPEN_PREVIEW {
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
        drag_preview("folder", self.name.clone(), self.colors)
    }
}

fn drag_preview(icon: &'static str, name: SharedString, colors: Palette) -> Div {
    row()
        .h(px(30.))
        .max_w(px(180.))
        .px(px(8.))
        .gap(px(6.))
        .rounded_sm()
        .border_1()
        .border_color(colors.accent)
        .bg(colors.rail)
        .child(glyph(icon, 14., colors.folder))
        .child(text(name, 13., colors.ink))
}

struct EntryPreview {
    name: SharedString,
    icon: &'static str,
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
            let bounds = scroll.bounds();
            let edge = px(28.).min(bounds.size.height / 2.);
            let top = (edge - (mouse.y - bounds.top())).max(px(0.));
            let bottom = (edge - (bounds.bottom() - mouse.y)).max(px(0.));
            let offset = scroll.offset();
            let y = (offset.y + (top - bottom) * 0.25).clamp(-scroll.max_offset().y, px(0.));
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
        .h(TAB_ROW_HEIGHT)
        .pl_0()
        .bg(colors.rail)
        .border_0()
}

pub(crate) fn column() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
pub(crate) fn glyph(name: &'static str, n: f32, color: Hsla) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(n))
        .flex_shrink_0()
        .text_color(color)
}
fn kit_icon(name: &'static str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}
fn tool(id: impl Into<ElementId>, icon: &'static str, tip: impl Into<SharedString>) -> Button {
    Button::new(id)
        .ghost()
        .small()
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
        .text_size(px(n))
        .text_color(color)
        .truncate()
        .child(value.into())
}
fn section(title: impl Into<SharedString>, colors: Palette) -> Div {
    row()
        .justify_between()
        .mt(px(18.))
        .mb(px(5.))
        .h(px(24.))
        .flex_shrink_0()
        .px(px(8.))
        .child(text(title, 12., colors.muted).font_weight(FontWeight::SEMIBOLD))
}
fn mark(entry: &Entry, colors: Palette) -> (&'static str, Hsla) {
    if entry.dir {
        return ("folder", colors.folder);
    }
    match entry.extension.as_deref().unwrap_or_default() {
        "RS" | "JS" | "TS" | "PY" | "HTML" | "CSS" | "JSON" | "TOML" | "YAML" | "SH" => {
            ("file-code", colors.code)
        }
        ext if crate::image_preview::supported(ext) => ("file-image", colors.image),
        "ZIP" | "GZ" | "TAR" | "TGZ" | "7Z" => ("file-archive", colors.folder),
        "MD" | "TXT" | "RTF" => ("file-text", colors.document),
        _ => ("file", colors.secondary),
    }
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
        paths: Vec<PathBuf>,
        can_extract: bool,
    ) -> PopupMenu {
        let single = paths.len() == 1;
        let paths = Rc::new(paths);
        let sources = paths.clone();
        menu = menu.item(self.item(
            t!("menu.compress"),
            IconName::FileArchive,
            move |deck, _, window, cx| {
                deck.prompt_compress(sources.clone(), dir, window, cx);
            },
        ));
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
                move |d, path, w, cx| d.prompt(p, Edit::Rename(path), w, cx),
            ))
        })
        .item(
            self.item(t!("menu.delete"), IconName::Trash, move |d, _, w, cx| {
                d.confirm_delete(paths.to_vec(), w, cx)
            }),
        )
        .when(single, |menu| {
            menu.separator()
                .item(self.item(
                    t!("menu.paste_current"),
                    IconName::ClipboardPaste,
                    move |d, _, _, cx| d.paste(p, cx),
                ))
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
        row()
            .id(id)
            .h(SIDEBAR_ROW_HEIGHT)
            .flex_shrink_0()
            .gap(px(8.))
            .px(px(10.))
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(colors.strip))
            .child(glyph(icon, 14., colors.muted))
            .child(text(files::label(&path), 13., colors.ink))
            .on_click(cx.listener(move |d, _, _, cx| d.navigate(d.focused, path.clone(), cx)))
    }

    fn group_heading(&self, name: &str, index: usize, cx: &Context<Self>) -> AnyElement {
        let place = SidebarPlace::Group(name.to_owned());
        let move_button = |id, icon, label: SharedString, action, disabled| {
            let place = place.clone();
            tool(id, icon, label.clone())
                .xsmall()
                .tab_stop(false)
                .accessibility_label(label)
                .disabled(disabled)
                .on_click(cx.listener(move |deck, _, _, cx| {
                    cx.stop_propagation();
                    deck.edit_place(&place, action, cx);
                }))
        };
        // Keep the controls on the right even when hover changes between layout and paint.
        let actions = row()
            .id("place-actions")
            .ml_auto()
            .flex_shrink_0()
            .absolute()
            .right(px(8.))
            .bg(self.palette.rail)
            .invisible()
            .group_hover("sidebar-place", |s| s.relative().right_0().visible())
            .child(move_button(
                "move-up",
                "arrow-up",
                t!("sidebar.move_up").into(),
                PlaceAction::MoveTo(index.saturating_sub(1)),
                index == 0,
            ))
            .child(move_button(
                "move-down",
                "arrow-down",
                t!("sidebar.move_down").into(),
                PlaceAction::MoveTo(index + 1),
                index + 1 == self.places.groups.len(),
            ))
            .child(
                group_button("add-group", t!("sidebar.add_to_group"))
                    .ghost()
                    .on_click(cx.listener(move |deck, _, _, cx| deck.pin(Some(index), cx))),
            );
        let heading = section(name.to_owned(), self.palette)
            .id(("group-heading", index))
            .group("sidebar-place")
            .child(actions);
        self.with_removal_menu(heading, place, cx)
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
                        icon,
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
                    deck.edit_place(&drag.place, PlaceAction::MoveTo(to), cx);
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
                            deck.edit_place(&place, PlaceAction::Remove, cx)
                        });
                    }),
            )
        })
        .into_any_element()
    }

    fn max_sidebar_width(&self, window: &Window) -> Pixels {
        let workspace_min = px(self.layout.columns() as f32 * MIN_PANE_WIDTH);
        (window.viewport_size().width - workspace_min).max(MIN_SIDEBAR_WIDTH)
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
        if self.settings.enabled(Toggle::Drives) {
            side = side.child(
                section(t!("sidebar.drives"), colors).child(
                    tool("rescan", "refresh-cw", t!("sidebar.refresh_drives"))
                        .on_click(cx.listener(|d, _, _, cx| d.refresh_drives(cx))),
                ),
            );
            let mut volumes = column()
                .id("volumes")
                .max_h(px(210.))
                .flex_shrink_0()
                .overflow_y_scroll();
            for (i, drive) in self.drives.iter().enumerate() {
                let path = drive.path.clone();
                let used = 1. - drive.free as f32 / drive.total.max(1) as f32;
                let block = column()
                    .id(("drive", i))
                    .when(drive.total > 0, |s| s.h(px(70.)))
                    .flex_shrink_0()
                    .px(px(10.))
                    .py(px(8.))
                    .gap(px(6.))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(colors.strip))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(glyph("hard-drive", 16., colors.accent))
                            .child(
                                text(
                                    drive
                                        .name
                                        .as_deref()
                                        .map(SharedString::from)
                                        .unwrap_or_else(|| t!("sidebar.system_volume").into()),
                                    13.,
                                    colors.ink,
                                )
                                .font_weight(FontWeight::MEDIUM),
                            ),
                    )
                    .when(drive.total > 0, |s| {
                        s.child(
                            div()
                                .ml(px(24.))
                                .h(px(3.))
                                .rounded_full()
                                .bg(colors.line)
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(used.clamp(0., 1.)))
                                        .rounded_full()
                                        .bg(colors.accent),
                                ),
                        )
                        .child(
                            text(
                                t!("sidebar.free", size = files::size(drive.free)),
                                11.,
                                colors.muted,
                            )
                            .ml(px(24.)),
                        )
                    })
                    .on_click(
                        cx.listener(move |d, _, _, cx| d.navigate(d.focused, path.clone(), cx)),
                    );
                volumes = volumes.child(block);
            }
            side = side.child(volumes.overflow_y_scrollbar());
        }
        if self.settings.enabled(Toggle::Frequent) {
            let mut frequent = self.places.visits.iter().collect::<Vec<_>>();
            frequent.sort_by_key(|v| std::cmp::Reverse(v.count));
            side = side.child(section(t!("sidebar.frequent"), colors));
            for (i, v) in frequent.into_iter().take(5).enumerate() {
                side = side.child(self.location(("often", i).into(), v.path.clone(), "folder", cx));
            }
        }
        if self.settings.enabled(Toggle::Recent) {
            side = side.child(section(t!("sidebar.recent"), colors));
            for (i, v) in self.places.visits.iter().take(5).enumerate() {
                side = side.child(self.location(("recent", i).into(), v.path.clone(), "clock", cx));
            }
        }
        side = side.child(
            section(t!("sidebar.favorites"), colors)
                .group("pin-heading")
                .child(
                    group_button("pin", t!("sidebar.pin"))
                        .ghost()
                        .opacity(0.)
                        .group_hover("pin-heading", |s| s.opacity(1.))
                        .on_click(cx.listener(|d, _, _, cx| d.pin(None, cx))),
                ),
        );
        if self.places.favorites.is_empty() {
            side = side.child(text(t!("sidebar.no_favorites"), 12., colors.muted).px(px(10.)));
        }
        for i in 0..self.places.favorites.len() {
            side = side.child(self.sidebar_entry(None, i, cx));
        }
        for (g, group) in self.places.groups.iter().enumerate() {
            side = side.child(self.group_heading(&group.name, g, cx));
            for i in 0..group.paths.len() {
                side = side.child(self.sidebar_entry(Some(g), i, cx));
            }
        }
        side = side.child(
            group_button("group", t!("sidebar.new_group"))
                .outline()
                .invisible()
                .group_hover("sidebar", |s| s.visible())
                .mt(px(18.))
                .w_full()
                .h(SIDEBAR_ROW_HEIGHT)
                .on_click(cx.listener(|d, _, w, cx| d.prompt(d.focused, Edit::Group, w, cx))),
        );
        column()
            .group("sidebar")
            .relative()
            .w(self.sidebar_width.min(max_width))
            .flex_shrink_0()
            .bg(colors.rail)
            .on_drag_move(
                cx.listener(move |deck, event: &DragMoveEvent<ResizeSidebar>, _, cx| {
                    resize(deck, event.event.position.x - event.bounds.left(), cx);
                }),
            )
            .when(cfg!(any(target_os = "macos", windows)), |side| {
                let inset = if cfg!(target_os = "macos") && !window.is_fullscreen() {
                    px(80.)
                } else {
                    px(12.)
                };
                side.child(
                    window_header(false, colors)
                        .pl(inset)
                        .border_b_1()
                        .border_color(colors.line)
                        .child(text("FileDeck", 14., colors.ink).font_weight(FontWeight::SEMIBOLD)),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(side)
                    .vertical_scrollbar(&self.sidebar_scroll),
            )
            .child(self.sidebar_tools(cx))
            .child(
                resize_handle("sidebar-edge", Axis::Horizontal)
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
            .trigger(tool("layout", current.icon(), current.name()))
            .content(move |_, _, cx| {
                let mut choices = row().gap(px(3.));
                for layout in [Layout::Single, Layout::Side, Layout::Stack, Layout::Quad] {
                    let deck = deck.clone();
                    choices = choices.child(
                        tool(layout.icon(), layout.icon(), layout.name())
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
            .border_t_1()
            .border_color(colors.line)
            .child(
                tool("settings", "settings", t!("settings.title"))
                    .on_click(cx.listener(|d, _, w, cx| d.open_settings(w, cx))),
            )
            .child(picker)
            .child(
                tool("search", "search", t!("search.global"))
                    .accessibility_label(t!("search.global"))
                    .on_click(cx.listener(|d, _, w, cx| d.open_search(d.focused, None, w, cx))),
            )
    }

    fn open_settings(&self, window: &mut Window, cx: &mut Context<Self>) {
        let colors = self.palette;
        let input = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(self.settings.path_text().to_owned(), window, cx);
            input
        });
        let default_threads = SearchThreads::default().get();
        let threads = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .min(1.)
                .max(f64::from(SearchThreads::MAX))
                .step(1.)
                .validate(|value, _| value.bytes().all(|b| b.is_ascii_digit()));
            input.set_value(self.settings.search_threads.get().to_string(), window, cx);
            input
        });
        let folder_name = files::label(&self.panes[self.focused].tab().path);
        let theme_editor = cx.new(|cx| {
            ThemeEditor::new(
                self.settings.appearance.clone(),
                self.wallpaper.clone(),
                folder_name,
                window,
                cx,
            )
        });
        let preview_position = Rc::new(Cell::new(self.settings.preview_position));
        let handle_opacity = self.preview_handle_opacity.clone();
        let language = Rc::new(Cell::new(self.settings.language));
        let disabled = Rc::new(RefCell::new(self.settings.disabled.clone()));
        #[cfg(target_os = "macos")]
        let integration = Rc::new(integration::Integration::load(self.changing_defaults));
        let error = Rc::new(RefCell::new(String::new()));
        let owner = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, cx| {
            let draft = language.clone();
            let languages = row()
                .justify_between()
                .gap(px(16.))
                .child(
                    text(t!("settings.language"), 13., colors.ink).font_weight(FontWeight::MEDIUM),
                )
                .child(
                    RadioGroup::horizontal("language")
                        .children(Language::ALL.map(Language::native_name))
                        .selected_index(Language::ALL.iter().position(|lang| *lang == draft.get()))
                        .on_change(move |index, window, _| {
                            draft.set(Language::ALL[*index]);
                            window.refresh();
                        }),
                );
            let draft = preview_position.clone();
            let positions = [PreviewPosition::Bottom, PreviewPosition::Right];
            let preview = row()
                .justify_between()
                .gap(px(16.))
                .child(
                    text(t!("settings.preview_position"), 13., colors.ink)
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    RadioGroup::horizontal("preview-position")
                        .children(
                            [t!("settings.preview_bottom"), t!("settings.preview_right")]
                                .map(SharedString::from),
                        )
                        .selected_index(positions.iter().position(|pos| *pos == draft.get()))
                        .on_change(move |index, window, _| {
                            draft.set(positions[*index]);
                            window.refresh();
                        }),
                );
            let percent = handle_opacity.read(cx).value().start();
            let opacity = row()
                .gap(px(12.))
                .child(
                    text(t!("settings.handle_opacity"), 13., colors.ink)
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(opacity_slider(
                    &handle_opacity,
                    t!("settings.handle_opacity").into(),
                    cx,
                ))
                .child(
                    text(format!("{percent:.0}%"), 12., colors.ink)
                        .w(px(36.))
                        .text_right(),
                );
            let reset = |id: &'static str, field: &Entity<InputState>, value: String| {
                let field = field.clone();
                Button::new(id)
                    .ghost()
                    .small()
                    .label(t!("settings.reset"))
                    .on_click(move |_, w, cx| {
                        field.update(cx, |input, cx| input.set_value(value.clone(), w, cx))
                    })
            };
            let field = column()
                .gap(px(7.))
                .child(
                    row()
                        .justify_between()
                        .child(
                            text(t!("settings.new_tab_path"), 13., colors.ink)
                                .font_weight(FontWeight::MEDIUM),
                        )
                        .child(reset(
                            "reset-new-tab-path",
                            &input,
                            crate::config::HOME.into(),
                        )),
                )
                .child(Input::new(&input))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(colors.muted)
                        .child(SharedString::from(t!("settings.path_hint"))),
                );
            let toggle = |option: Toggle| {
                let disabled = disabled.clone();
                let checked = !disabled.borrow().contains(&option);
                Switch::new(option.key())
                    .small()
                    .checked(checked)
                    .label(SharedString::from(option.label()))
                    .on_change(move |on, window, _| {
                        if *on {
                            disabled.borrow_mut().remove(&option);
                        } else {
                            disabled.borrow_mut().insert(option);
                        }
                        window.refresh();
                    })
            };
            let group = |title: SharedString| {
                column()
                    .mt(px(12.))
                    .pt(px(12.))
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(colors.line)
                    .child(text(title, 13., colors.ink).font_weight(FontWeight::MEDIUM))
            };
            let search = group(t!("settings.search").into())
                .child(
                    row()
                        .gap(px(8.))
                        .child(text(t!("settings.threads"), 13., colors.ink).flex_1())
                        .child(
                            row().w(px(112.)).child(
                                NumberInput::new(&threads)
                                    .small()
                                    .accessibility_label(t!("settings.threads")),
                            ),
                        )
                        .child(reset(
                            "reset-search-threads",
                            &threads,
                            default_threads.to_string(),
                        )),
                )
                .child(text(
                    t!("settings.threads_hint", max = SearchThreads::MAX),
                    12.,
                    colors.muted,
                ));
            #[cfg(target_os = "macos")]
            let search = search.child(toggle(Toggle::Spotlight));
            let sections = group(t!("settings.sidebar").into())
                .children([Toggle::Drives, Toggle::Frequent, Toggle::Recent].map(toggle));
            #[cfg(target_os = "macos")]
            let integration = integration.clone();
            let language = language.clone();
            let preview_position = preview_position.clone();
            let disabled = disabled.clone();
            let message = error.borrow().clone();
            let (owner, input, error) = (owner.clone(), input.clone(), error.clone());
            let theme_editor = theme_editor.clone();
            let threads = threads.clone();
            let restore_owner = owner.clone();
            let dialog = dialog
                .confirm()
                .width(px(510.))
                .title(SharedString::from(t!("settings.title")))
                .child(theme_editor.clone())
                .child(languages)
                .child(preview)
                .child(opacity)
                .child(field)
                .child(search)
                .child(sections);
            #[cfg(target_os = "macos")]
            let dialog =
                dialog.child(integration.section(group(t!("settings.integration").into()), colors));
            dialog
                .when(!message.is_empty(), |s| {
                    s.child(text(message, 12., colors.error))
                })
                .ok_text(t!("dialog.save"))
                .cancel_text(t!("dialog.cancel"))
                .on_close(move |_, window, cx| {
                    // End the live preview with the saved value, including on cancel.
                    let deck = restore_owner.read(cx);
                    let saved = deck.settings.preview_handle_opacity.percent();
                    let slider = deck.preview_handle_opacity.clone();
                    slider.update(cx, |state, cx| state.set_value(saved, window, cx));
                })
                .on_ok(move |_, window, cx| {
                    let value = input.read(cx).value();
                    let Some(search_threads) = threads
                        .read(cx)
                        .value()
                        .parse()
                        .ok()
                        .and_then(SearchThreads::new)
                    else {
                        *error.borrow_mut() =
                            t!("settings.threads_invalid", max = SearchThreads::MAX).into_owned();
                        threads.focus_handle(cx).focus(window, cx);
                        window.refresh();
                        return false;
                    };
                    let Some(appearance) = theme_editor.read(cx).appearance(cx) else {
                        return false;
                    };
                    match owner.update(cx, |deck, cx| {
                        let drives_visible = deck.settings.enabled(Toggle::Drives);
                        let previous = deck.settings.appearance.clone();
                        deck.settings.save(Settings {
                            new_tab_path: Some(value.to_string()),
                            disabled: disabled.borrow().clone(),
                            language: language.get(),
                            preview_position: preview_position.get(),
                            preview_handle_opacity: PreviewHandleOpacity::new(
                                deck.preview_handle_opacity.read(cx).value().start().round() as u8,
                            )
                            .unwrap_or_default(),
                            search_threads,
                            appearance,
                        })?;
                        deck.wallpaper = Wallpaper::for_settings(
                            deck.settings.appearance.background_image.as_ref(),
                            theme_editor.read(cx).wallpaper.clone(),
                            cx,
                        );
                        if previous.choice != deck.settings.appearance.choice
                            || previous.custom != deck.settings.appearance.custom
                        {
                            deck.palette = deck.settings.appearance.palette();
                            deck.palette.apply(cx);
                        }
                        deck.settings.language.apply();
                        #[cfg(target_os = "macos")]
                        integration.save(deck, cx);
                        window.refresh();
                        if !drives_visible && deck.settings.enabled(Toggle::Drives) {
                            deck.refresh_drives(cx);
                        }
                        cx.notify();
                        Ok::<_, std::io::Error>(())
                    }) {
                        Ok(()) => true,
                        Err(e) => {
                            *error.borrow_mut() = e.to_string();
                            window.refresh();
                            false
                        }
                    }
                })
        });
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
                        fields.push((t!("column.modified"), files::modified(time).2));
                    }
                    let colors = deck.palette;
                    window.open_alert_dialog(cx, move |dialog, _, _| {
                        dialog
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

    fn cell(&self, p: usize, col: Column) -> Div {
        let base = div().min_w_0().overflow_hidden();
        match col {
            Column::Name => base.flex_1(),
            Column::Kind => base.w(relative(0.115)),
            // Keep the file name readable when a side preview narrows the list.
            Column::Modified => base.w(px(150.)).flex_shrink_0().when(
                self.settings.preview_position == PreviewPosition::Right
                    && self.panes[p].preview.expanded,
                |s| s.max_w(relative(0.32)),
            ),
            Column::Size => base.w(relative(0.14)).text_right(),
        }
    }

    fn item(
        &self,
        p: usize,
        i: usize,
        e: &Entry,
        selected: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let colors = self.palette;
        let (icon, tint) = mark(e, colors);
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
        let path = e.path.clone();
        let dir = e.dir;
        let owner = cx.weak_entity();
        let deck = cx.entity();
        row()
            .id(("entry", i))
            .w_full()
            .h(px(28.))
            .px(px(12.))
            .gap(px(6.))
            .border_b_1()
            .border_color(colors.row_line)
            .when(selected, |s| s.bg(colors.selection))
            .when(!selected, |s| s.hover(|s| s.bg(colors.strip)))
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
            .child(self.cell(p, Column::Name).child(
                row().gap(px(8.)).child(glyph(icon, 17., tint)).child(text(
                    e.name.clone(),
                    13.,
                    colors.ink,
                )),
            ))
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
                target.entry_menu(menu, p, dir, paths, can_extract)
            })
            .into_any_element()
    }

    fn preview_contents(&self, tab: &Tab) -> impl IntoElement {
        let colors = self.palette;
        let body = match &tab.preview {
            None if tab.preview_index.is_none() => {
                text(t!("preview.select_item"), 12., colors.muted)
            }
            None => text(t!("preview.loading"), 12., colors.muted),
            Some(Err(error)) => text(t!("preview.error", error = error), 12., colors.error),
            Some(Ok(Preview::Unsupported)) => text(t!("preview.unsupported"), 12., colors.muted),
            Some(Ok(Preview::Image(image))) => div()
                .size_full()
                .flex()
                .justify_center()
                .items_center()
                .child(
                    img(image.clone())
                        .size_full()
                        .min_h_0()
                        .max_h_full()
                        .object_fit(ObjectFit::Contain),
                ),
            Some(Ok(Preview::Text(s, clipped))) => column()
                .child(if s.is_empty() {
                    text(t!("preview.empty_file"), 12., colors.muted)
                } else {
                    div()
                        .font_family("monospace")
                        .text_size(px(12.))
                        .text_color(colors.secondary)
                        .child(s.clone())
                })
                .when(*clipped, |s| {
                    s.child(text(t!("preview.text_limit"), 11., colors.muted))
                }),
            Some(Ok(Preview::Folder(children, more))) => {
                let mut contents = column().gap(px(4.));
                if children.is_empty() {
                    contents = contents.child(text(t!("preview.empty_folder"), 12., colors.muted));
                }
                for (name, dir) in children {
                    contents = contents.child(
                        row()
                            .gap(px(8.))
                            .child(glyph(
                                if *dir { "folder" } else { "file" },
                                13.,
                                if *dir { colors.folder } else { colors.muted },
                            ))
                            .child(text(name.clone(), 12., colors.secondary)),
                    );
                }
                contents.when(*more, |s| {
                    s.child(text(t!("preview.folder_limit"), 11., colors.muted))
                })
            }
        };
        div()
            .id(("preview", tab.id))
            .flex_1()
            .min_w_0()
            .min_h_0()
            .map(|s| match tab.preview {
                Some(Ok(Preview::Image(_))) => s.flex().overflow_hidden(),
                _ => s.overflow_y_scroll(),
            })
            .when(
                self.settings.preview_position == PreviewPosition::Right,
                |s| s.pt(px(8.)),
            )
            .px(px(13.))
            .pb(px(8.))
            .child(body)
    }

    fn resize_preview(
        &mut self,
        p: usize,
        bounds: Bounds<Pixels>,
        mouse: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let preview = self.panes[p]
            .preview
            .resized(self.settings.preview_position, bounds, mouse);
        self.set_preview(p, preview, cx);
    }

    fn preview(
        &self,
        p: usize,
        tab: &Tab,
        area: Rc<Cell<Bounds<Pixels>>>,
        cx: &Context<Self>,
    ) -> Div {
        let owner = cx.entity();
        let colors = self.palette;
        let preview = self.panes[p].preview;
        let position = self.settings.preview_position;
        let bar = row()
            .id(("preview-edge", p))
            .role(Role::Button)
            .focusable()
            .aria_expanded(preview.expanded)
            .flex_shrink_0()
            .justify_center()
            .cursor(match position {
                PreviewPosition::Bottom => CursorStyle::ResizeUpDown,
                PreviewPosition::Right => CursorStyle::ResizeLeftRight,
            })
            .aria_label(if preview.expanded {
                t!("preview.collapse")
            } else {
                t!("preview.expand")
            })
            .child(glyph(
                match (position, preview.expanded) {
                    (PreviewPosition::Bottom, false) => "chevron-up",
                    (PreviewPosition::Bottom, true) => "chevron-down",
                    (PreviewPosition::Right, false) => "chevron-left",
                    (PreviewPosition::Right, true) => "chevron-right",
                },
                if preview.expanded { 12. } else { 16. },
                colors.secondary,
            ))
            .on_drag(ResizePreview(p), move |_, _, window, cx| {
                owner.update(cx, |deck, cx| {
                    deck.resize_preview(p, area.get(), window.mouse_position(), cx)
                });
                cx.new(|_| EmptyView)
            })
            .on_click(cx.listener(move |d, _, _, cx| {
                d.set_preview(
                    p,
                    PreviewState {
                        expanded: !preview.expanded,
                        ..Default::default()
                    },
                    cx,
                );
            }));
        if !preview.expanded {
            // Only the handle intercepts clicks. The rest of the list stays interactive.
            let opacity = self.preview_handle_opacity.read(cx).value().start() / 100.;
            let handle = bar
                .block_mouse_except_scroll()
                .rounded_full()
                .bg(colors.strip.opacity(opacity))
                .border_1()
                .border_color(colors.line)
                .shadow_sm()
                .hover(|s| {
                    s.bg(colors.selection)
                        .border_color(colors.accent.opacity(0.6))
                })
                .focus(|s| s.bg(colors.selection))
                .focus_visible(|s| s.border_color(colors.accent));
            let overlay = column().absolute();
            return match position {
                PreviewPosition::Bottom => overlay
                    .bottom(px(6.))
                    .left_0()
                    .w_full()
                    .items_center()
                    .child(handle.w(PREVIEW_HANDLE_LENGTH).h(PREVIEW_HANDLE_THICKNESS)),
                PreviewPosition::Right => overlay
                    .right(px(12.))
                    .top_0()
                    .h_full()
                    .justify_center()
                    .child(handle.w(PREVIEW_HANDLE_THICKNESS).h(PREVIEW_HANDLE_LENGTH)),
            };
        }

        let bar = bar.border_color(colors.line).hover(|s| s.bg(colors.strip));
        column()
            .bg(colors.rail)
            .map(|s| match position {
                PreviewPosition::Bottom => s
                    .min_h(MIN_OPEN_PREVIEW)
                    .map(|s| match preview.height {
                        Some(h) => s.h(h),
                        None => s.h(relative(0.38)).max_h(px(210.)),
                    })
                    .child(bar.h(PREVIEW_BAR).w_full().border_t_1()),
                PreviewPosition::Right => s
                    .flex_row()
                    .min_w(MIN_OPEN_PREVIEW)
                    .map(|s| match preview.width {
                        Some(w) => s.w(w),
                        None => s.w(relative(0.38)).max_w(px(420.)),
                    })
                    .child(bar.w(PREVIEW_BAR).h_full().border_l_1()),
            })
            .child(self.preview_contents(tab))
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
        let path = tab.path.clone();
        Self::folder_menu(owner, p, &path, menu.separator(), window, cx)
    }

    fn folder_menu(
        owner: &Entity<Self>,
        p: usize,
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
                move |d, path, w, cx| d.prompt_in(p, Edit::File, path, w, cx),
            ))
            .item(target.item(
                t!("menu.new_folder"),
                IconName::FolderPlus,
                move |d, path, w, cx| d.prompt_in(p, Edit::Folder, path, w, cx),
            ))
            .item(
                target
                    .item(
                        t!("menu.rename_folder"),
                        IconName::FolderPen,
                        move |d, path, w, cx| {
                            if let Some(parent) = path.parent().map(|dir| dir.to_owned()) {
                                d.prompt_in(p, Edit::Rename(path), parent, w, cx);
                            }
                        },
                    )
                    .disabled(path.parent().is_none()),
            )
            .item(target.properties())
    }

    fn address(&self, p: usize, tab: &Tab, cx: &Context<Self>) -> Stateful<Div> {
        let colors = self.palette;
        let ancestors: Vec<_> = tab
            .path
            .ancestors()
            .skip(1)
            .filter(|path| !path.as_os_str().is_empty())
            .collect();
        let mut parents = row()
            .id(("path-parents", tab.id))
            .w_auto()
            .h_full()
            .min_w_0()
            .flex_initial();
        let last_chevron = (2 * ancestors.len()).checked_sub(1);
        for (i, path) in ancestors.into_iter().rev().enumerate() {
            let label = files::label(path);
            let target = path.to_owned();
            parents = parents
                .child(
                    row()
                        .id(("ancestor", i))
                        .role(Role::Link)
                        .aria_label(label.clone())
                        .h_full()
                        .px(px(3.))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .text_color(colors.secondary)
                        .hover(|s| s.bg(colors.rail).text_color(colors.accent))
                        .text_size(px(12.))
                        .whitespace_nowrap()
                        .child(label)
                        .on_click(cx.listener(move |d, _, _, cx| {
                            cx.stop_propagation();
                            d.navigate(p, target.clone(), cx);
                        })),
                )
                .child(glyph("chevron-right", 10., colors.muted));
        }
        let scroll = tab.address_scroll.clone();
        let path = tab.path.clone();
        let tab_id = tab.id;
        row()
            .id(("address", p))
            .relative()
            .h_full()
            .flex_1()
            .min_w_0()
            .pr(px(6.))
            .cursor_text()
            // Run before the scroll area lays out its visible children. Wheel scrolling
            // stays under the user's control until the address or available width changes.
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let layout =
                            window.use_keyed_state(("path-layout", tab_id), cx, |_, _| None);
                        let next = Some((path, bounds.size.width));
                        if layout.read(cx) != &next {
                            if let Some(index) = last_chevron {
                                scroll.scroll_to_item(index);
                            }
                            layout.update(cx, |previous, _| *previous = next);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .child(div().mr(px(4.)).child(glyph("route", 13., colors.muted)))
            .child(
                parents
                    .relative()
                    .overflow_x_scroll()
                    .track_scroll(&tab.address_scroll)
                    .child(ScrollableMask::vertical_wheel(&tab.address_scroll)),
            )
            .child(
                text(files::label(&tab.path), 12., colors.ink)
                    .text_ellipsis_start()
                    .px(px(3.))
                    .max_w(relative(0.6))
                    .flex_shrink_0(),
            )
            .on_click(cx.listener(move |d, _, w, cx| d.prompt(p, Edit::Path, w, cx)))
    }

    fn tab_strip(&self, p: usize, cx: &Context<Self>) -> Div {
        let colors = self.palette;
        let pane = &self.panes[p];
        let active = p == self.focused;
        let current = pane.active;
        const MAX_TAB_WIDTH: Pixels = px(180.);
        const TAB_GAP: Pixels = px(12.);
        let count = pane.tabs.len() as f32;
        let strip_width = MAX_TAB_WIDTH * count + TAB_GAP * (count - 1.);
        let top_right = self.layout.columns() - 1;
        let strip = row()
            .id(("tab-scroll", p))
            .size_full()
            .gap(TAB_GAP)
            .overflow_x_scroll()
            .lock_scroll_axis()
            .track_scroll(&pane.tab_scroll)
            .children(pane.tabs.iter().enumerate().map(|(index, t)| {
                let selected = index == current;
                let name = files::label(&t.path);
                let content = row()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .min_w_0()
                    .gap(px(6.))
                    .child(glyph("folder", 14., colors.folder))
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .when(pane.tabs.len() > 1, |row| {
                        let close = tool(("close-tab", t.id), "x", t!("tabs.close"))
                            .xsmall()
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
                                .bg(colors.rail)
                                .invisible()
                                .group_hover("file-tab", |s| s.visible())
                                .child(close),
                        )
                    });
                let owner = cx.entity();
                TabButton::new(("file-tab", t.id))
                    .group("file-tab")
                    .selected(selected)
                    .accessibility_label(name.clone())
                    .set_position(index + 1, pane.tabs.len())
                    .relative()
                    .h_full()
                    .flex_basis(px(72.))
                    .min_w(px(72.))
                    .max_w(MAX_TAB_WIDTH)
                    .flex_grow(1.)
                    .cursor_pointer()
                    .text_sm()
                    .focus_visible(|s| s.border_1().border_color(colors.muted))
                    .text_color(if selected {
                        colors.ink
                    } else {
                        colors.secondary
                    })
                    .hover(|s| s.text_color(colors.ink))
                    .child(content)
                    .when(selected, |tab| {
                        tab.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .h(px(if active { 2. } else { 1. }))
                                .bg(if active { colors.accent } else { colors.muted }),
                        )
                    })
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.panes[p].tab_scroll.scroll_to_item(index);
                        d.select_tab(p, index, cx);
                    }))
                    .when(self.layout.count() > 1, |tab| {
                        tab.on_drag(
                            DraggedTab {
                                pane: p,
                                id: t.id,
                                name: name.into(),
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
            .w(strip_width)
            .min_w_0()
            .h(px(30.))
            .overflow_hidden()
            .child(strip)
            .child(ScrollableMask::vertical_wheel(&pane.tab_scroll));
        let plus = tool(("new-tab", p), "plus", t!("tabs.new"))
            .on_click(cx.listener(move |d, _, _, cx| d.new_tab(p, cx)));
        row()
            .h(TAB_ROW_HEIGHT)
            .flex_shrink_0()
            .min_w_0()
            .bg(colors.rail)
            .pl(px(6.))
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

    fn column_headers(&self, p: usize, tab: &Tab, cx: &Context<Self>) -> Div {
        let colors = self.palette;
        let mut heads = row()
            .h(px(27.))
            .flex_shrink_0()
            .px(px(12.))
            .gap(px(6.))
            .bg(colors.rail)
            .border_y_1()
            .border_color(colors.line);
        for (index, (col, name)) in [
            (Column::Name, t!("column.name")),
            (Column::Kind, t!("column.kind")),
            (Column::Modified, t!("column.modified")),
            (Column::Size, t!("column.size")),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = col == tab.sort.column;
            let name = if col == Column::Name && tab.selected.len() > 1 {
                t!("file.selected", count = tab.selected.len())
            } else {
                name
            };
            heads = heads.child(
                self.cell(p, col)
                    .id(("sort", index))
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
        }
        heads
    }

    fn file_list(&self, p: usize, tab: &Tab, cx: &Context<Self>) -> AnyElement {
        let colors = self.palette;
        let message = if tab.loading {
            Some(("loader", t!("folder.loading").into()))
        } else if let Some(e) = &tab.error {
            Some(("circle-alert", t!("folder.error", error = e).into_owned()))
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
        // Scroll one blank row past the last entry for the pane's folder menu.
        let row_count = tab.entries.len() + 1;
        uniform_list(("files", tab.id), row_count, move |range, _, cx| {
            owner.update(cx, |d, cx| {
                let tab = d.panes[p].tab();
                range
                    .map(|i| match tab.entries.get(i) {
                        Some(e) => d.item(p, i, e, tab.selected.contains(i), cx),
                        None => div().size_full().into_any_element(),
                    })
                    .collect::<Vec<_>>()
            })
        })
        .track_scroll(&tab.scroll)
        .size_full()
        .into_any_element()
    }

    fn pane(&self, p: usize, cx: &Context<Self>) -> Stateful<Div> {
        let colors = self.palette;
        let tab = self.panes[p].tab();
        let owner = cx.entity();
        let parent = tab.path.parent().map(|it| it.to_owned());
        let area = Rc::new(Cell::new(Bounds::default()));
        let right = self.settings.preview_position == PreviewPosition::Right;
        let list = div()
            .id(("file-list", tab.id))
            .relative()
            .flex_1()
            .min_h(MIN_LIST_HEIGHT)
            .overflow_hidden()
            .when(!tab.loading && tab.error.is_none(), |list| {
                self.file_drop_target(list, &tab.path, colors.accent.opacity(0.08), cx)
            })
            .child(self.file_list(p, tab, cx))
            .when(!tab.loading && !tab.entries.is_empty(), |el| {
                el.vertical_scrollbar(&tab.scroll)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |deck, _, _, cx| {
                    deck.select(p, Select::Clear, cx);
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
                let path = owner.read(cx).panes[p].tab().path.clone();
                Self::folder_menu(&owner, p, &path, menu, window, cx)
            });
        let list = column()
            .flex_1()
            .min_h(MIN_LIST_HEIGHT)
            .when(right, |s| {
                s.min_w(MIN_LIST_WIDTH)
                    .child(self.column_headers(p, tab, cx))
            })
            .child(list);
        column()
            .id(("pane", p))
            .size_full()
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
            .child(self.tab_strip(p, cx))
            .child(
                row()
                    .h(px(31.))
                    .flex_shrink_0()
                    .px(px(6.))
                    .gap(px(5.))
                    .bg(colors.strip)
                    .child(
                        tool(("up", p), "arrow-up", t!("folder.parent")).on_click(cx.listener(
                            move |d, _, _, cx| {
                                if let Some(path) = &parent {
                                    d.navigate(p, path.clone(), cx);
                                }
                            },
                        )),
                    )
                    .child(self.address(p, tab, cx))
                    .child(
                        tool(("refresh", p), "refresh-cw", t!("folder.refresh"))
                            .on_click(cx.listener(move |d, _, _, cx| d.refresh(p, cx))),
                    ),
            )
            .when(!right, |s| s.child(self.column_headers(p, tab, cx)))
            .child(
                column()
                    .relative()
                    .flex_1()
                    .when(right, |s| s.flex_row())
                    .child(list)
                    .on_drag_move(cx.listener(
                        move |deck, event: &DragMoveEvent<ResizePreview>, _, cx| {
                            if event.drag(cx).0 == p {
                                deck.resize_preview(p, event.bounds, event.event.position, cx);
                            }
                        },
                    ))
                    .child(self.preview(p, tab, area.clone(), cx))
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
        let (group, available, min) = match axis {
            Axis::Horizontal => {
                let width = viewport.width - self.sidebar_width.min(self.max_sidebar_width(window));
                (h_resizable(id), width, px(MIN_PANE_WIDTH))
            }
            Axis::Vertical => (v_resizable(id), viewport.height, px(215.)),
        };
        let panel = |child| resizable_panel().size_range(min..px(10000.)).child(child);
        let first = panel(first).when_some(self.splits.get(id), |panel, ratio| {
            panel.size((available * *ratio).clamp(min, (available - min).max(min)))
        });
        let state = window.use_keyed_state((id, 0usize), cx, |_, _| ResizableState::default());
        let appearance = resize_handle_appearance();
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
        let pair = |p, cx: &Context<Self>| [p, p + 1].map(|i| self.pane(i, cx).into_any_element());
        match self.layout {
            Layout::Single => self.pane(0, cx).into_any_element(),
            Layout::Side => self.split("side", Axis::Horizontal, pair(0, cx), window, cx),
            Layout::Stack => self.split("stack", Axis::Vertical, pair(0, cx), window, cx),
            Layout::Quad => {
                let upper = self.split("upper", Axis::Horizontal, pair(0, cx), window, cx);
                let lower = self.split("lower", Axis::Horizontal, pair(2, cx), window, cx);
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
            (false, "escape") if cx.stop_active_drag(window) => {}
            (true, "t") => self.new_tab(p, cx),
            (true, "w") => self.close_tabs(p, self.panes[p].active, CloseTabs::One, cx),
            (true, "l") => self.prompt(p, Edit::Path, window, cx),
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
                    self.prompt(p, Edit::Rename(e.path.clone()), window, cx);
                }
            }
            (false, "enter") => {
                if let Some(e) = entry {
                    self.activate(p, e.path.clone(), e.dir, cx);
                }
            }
            (false, "backspace") => {
                if let Some(path) = tab.path.parent() {
                    self.navigate(p, path.to_owned(), cx);
                }
            }
            (false, "f5") => self.refresh(p, cx),
            (false, "up" | "down") if !tab.loading && !tab.entries.is_empty() => {
                let i = tab
                    .selected
                    .lead()
                    .map(|v| {
                        if k.key == "up" {
                            v.saturating_sub(1)
                        } else {
                            (v + 1).min(tab.entries.len() - 1)
                        }
                    })
                    .unwrap_or(0);
                tab.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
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
        if !self.notice.is_empty() {
            let notice = std::mem::take(&mut self.notice);
            window.defer(cx, move |window, cx| window.push_notification(notice, cx));
        }
        row()
            .items_stretch()
            .size_full()
            .bg(colors.canvas)
            .text_color(colors.ink)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(self.sidebar(window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .children(
                        self.wallpaper
                            .as_ref()
                            .zip(self.settings.appearance.background_image.as_ref())
                            .and_then(|(wallpaper, settings)| {
                                wallpaper.read(cx).layer(settings.opacity)
                            }),
                    )
                    .child(self.workspace(window, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{MIN_LIST_WIDTH, PreviewPosition, PreviewState};
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn preview_drag_sizes_each_axis_independently_and_preserves_list_space() {
        let bounds = Bounds::new(point(px(200.), px(100.)), size(px(600.), px(400.)));
        let bottom = PreviewState::default().resized(
            PreviewPosition::Bottom,
            bounds,
            point(px(790.), px(350.)),
        );
        assert!(bottom.expanded);
        assert_eq!(bottom.height, Some(px(156.)));
        assert_eq!(bottom.width, None);

        let right = bottom.resized(PreviewPosition::Right, bounds, point(px(550.), px(498.)));
        assert_eq!(right.width, Some(px(256.)));
        assert_eq!(right.height, bottom.height);

        let max = right.resized(PreviewPosition::Right, bounds, bounds.origin);
        assert_eq!(max.width, Some(bounds.size.width - MIN_LIST_WIDTH));
        for position in [PreviewPosition::Bottom, PreviewPosition::Right] {
            assert!(
                !max.resized(position, bounds, bounds.bottom_right())
                    .expanded
            );
        }
    }
}
