#[cfg(windows)]
mod computer;
#[cfg(not(windows))]
mod file_default;
mod file_gestures;
mod file_view;
mod font_editor;
#[cfg(target_os = "macos")]
mod integration;
mod open_with;
mod settings;
mod tagging;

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

const TAB_ROW_HEIGHT: Pixels = px(35.);
const MIN_PANE_WIDTH: f32 = 300.;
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
        .text_size(rems(n / 16.))
        .text_color(color)
        .truncate()
        .child(value.into())
}
impl TextFont {
    pub(crate) fn label(&self, value: impl Into<SharedString>, base: f32, color: Hsla) -> Div {
        text(value, base, color)
            .font_family(self.family.clone())
            .text_size(px(self.at(base)))
    }
}

impl Deck {
    fn sidebar_row_height(&self) -> Pixels {
        px(29.) + self.fonts.navigation.extra_height()
    }

    fn section(&self, title: impl Into<SharedString>) -> Div {
        let font = &self.fonts.navigation;
        row()
            .justify_between()
            .mt(px(18.))
            .mb(px(5.))
            .h(px(24.) + font.extra_height())
            .flex_shrink_0()
            .px(px(8.))
            .child(
                font.label(title, 12., self.palette.muted)
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD),
            )
    }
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

fn highlight_selection<T: Styled + ParentElement>(
    item: T,
    colors: Palette,
    focused: bool,
    inset: Pixels,
) -> T {
    if !focused {
        return item.bg(colors.retained_selection);
    }
    item.bg(colors.focused_selection).relative().child(
        div()
            .absolute()
            .left_0()
            .top(inset)
            .bottom(inset)
            .w(px(3.))
            .bg(colors.focus_accent),
    )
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
        row()
            .id(id)
            .h(self.sidebar_row_height())
            .flex_shrink_0()
            .gap(px(8.))
            .px(px(10.))
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(colors.strip))
            .child(glyph(icon, 14., colors.muted))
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
            tool(id, icon, label.clone())
                .xsmall()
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
            .bg(self.palette.rail)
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
            .id(format!("sidebar-heading-{section:?}"))
            .group("sidebar-heading")
            .child(actions)
            .when(*section == Section::Drives, |s| {
                s.child(
                    tool("rescan", "refresh-cw", t!("sidebar.refresh_drives"))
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
        let workspace_min = px(self.layout.columns() as f32 * MIN_PANE_WIDTH);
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
                .size(px(21.))
                .flex_shrink_0()
                .color(if low { colors.warning } else { colors.muted })
                .value(used)
                .accessibility_label(name.clone());
            (ring.into_any_element(), summary, detail)
        } else {
            let icon = glyph("hard-drive", 21., colors.muted);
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
            .px(px(8.))
            .gap(px(8.))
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
                    window_header(false, colors)
                        .pl(inset)
                        .border_b_1()
                        .border_color(colors.line)
                        .child(
                            self.fonts
                                .navigation
                                .label("FileDeck", 14., colors.ink)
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
            .bg(colors.rail)
            .on_drag_move(
                cx.listener(move |deck, event: &DragMoveEvent<ResizeSidebar>, _, cx| {
                    resize(deck, event.event.position.x - event.bounds.left(), cx);
                }),
            )
            .child(content)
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
                        fields.push((t!("column.modified"), files::modified(time).2));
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
        let (icon, _) = mark(e, colors);
        let artwork = self.file_image(tab, i, window, cx);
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
        let item = item
            .font_family(self.fonts.files.family.clone())
            .when(selected && tab.view.mode != ViewMode::List, |s| {
                highlight_selection(s, colors, self.focused == p, px(4.))
            });
        // Text selection in the editor must not drag or open the underlying file.
        if editor.is_some() {
            return item.into_any_element();
        }
        item.when(!selected, |s| s.hover(|s| s.bg(colors.strip)))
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
                        .font_family(self.fonts.preview.family.clone())
                        .text_size(px(f32::from(self.fonts.preview.size)))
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
                            .child(self.fonts.files.label(name.clone(), 12., colors.secondary)),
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

    fn address(&self, p: usize, tab: &Tab, cx: &Context<Self>) -> Stateful<Div> {
        let colors = self.palette;
        let font = &self.fonts.navigation;
        let focused = p == self.focused;
        let current = |name: String, size| {
            font.label(name, size, colors.ink).when(focused, |s| {
                s.text_color(colors.focus_accent)
                    .font_weight(FontWeight::SEMIBOLD)
            })
        };
        if let Some(editor) = &self.editor
            && editor.tab_id == tab.id
            && !matches!(editor.target, EditTarget::Entry(_))
        {
            return row()
                .id(("edit-address", tab.id))
                .h_full()
                .flex_1()
                .min_w_0()
                .when(matches!(editor.target, EditTarget::Folder), |s| {
                    s.gap(px(4.)).child(glyph("folder-pen", 14., colors.folder))
                })
                .child(self.edit_field(editor, cx));
        }
        if let Location::Tag(tag) = tab.location {
            return row()
                .id(("address", p))
                .h_full()
                .flex_1()
                .min_w_0()
                .gap(px(7.))
                .cursor_text()
                .child(tag.dot(11.))
                .child(current(tab.location.label(), 13.))
                .on_click(cx.listener(move |d, _, w, cx| d.edit_address(p, w, cx)));
        }
        let folder = tab.location.folder();
        let address = row()
            .id(("address", p))
            .relative()
            .h_full()
            .flex_1()
            .min_w_0()
            .pr(px(6.))
            .cursor_text()
            .on_click(cx.listener(move |d, _, w, cx| d.edit_address(p, w, cx)))
            .when(cfg!(windows), |s| {
                // Keep the same footprint when This PC changes from the current location to a link.
                let computer = row()
                    .id(("computer", p))
                    .flex_shrink_0()
                    .h_full()
                    .gap(px(4.))
                    .px(px(3.))
                    .font_family(font.family.clone())
                    .text_size(px(font.at(12.)))
                    .text_color(colors.ink)
                    .when(focused && folder.is_none(), |s| {
                        s.text_color(colors.focus_accent)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .whitespace_nowrap()
                    .child(glyph("monitor", 13., colors.muted))
                    .child(t!("computer.title").into_owned())
                    .when(folder.is_some(), |link| {
                        link.role(Role::Link)
                            .aria_label(t!("computer.title"))
                            .cursor_pointer()
                            .text_color(colors.secondary)
                            .hover(|s| s.bg(colors.rail).text_color(colors.accent))
                            .on_click(cx.listener(move |deck, _, _, cx| {
                                cx.stop_propagation();
                                deck.go_to(p, Location::Computer, cx);
                            }))
                    });
                s.child(computer).when(folder.is_some(), |s| {
                    s.child(glyph("chevron-right", 10., colors.muted))
                })
            });
        let Some(folder) = folder else {
            return address;
        };
        let ancestors: Vec<_> = folder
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
                        .font_family(font.family.clone())
                        .text_size(px(font.at(12.)))
                        .whitespace_nowrap()
                        .child(label)
                        .on_click(cx.listener(move |d, _, _, cx| {
                            cx.stop_propagation();
                            d.navigate(p, target.clone(), cx);
                        })),
                )
                .child(glyph("chevron-right", 10., colors.muted));
        }
        let address_font = font.clone();
        let scroll = tab.address_scroll.clone();
        let path = folder.to_owned();
        let tab_id = tab.id;
        address
            // Run before the scroll area lays out its visible children. Wheel scrolling
            // stays under the user's control until the address or available width changes.
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let layout =
                            window.use_keyed_state(("path-layout", tab_id), cx, |_, _| None);
                        let next = Some((path, bounds.size.width, address_font));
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
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .child(
                        parents
                            .relative()
                            .overflow_x_scroll()
                            .track_scroll(&tab.address_scroll)
                            .child(ScrollableMask::vertical_wheel(&tab.address_scroll)),
                    )
                    .child(
                        current(files::label(folder), 12.)
                            .text_ellipsis_start()
                            .px(px(3.))
                            .max_w(relative(0.6))
                            .flex_shrink_0(),
                    ),
            )
    }

    fn tab_strip(&self, p: usize, cx: &Context<Self>) -> Div {
        let colors = self.palette;
        let font = &self.fonts.navigation;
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
                let name = t.location.label();
                let content = row()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .min_w_0()
                    .gap(px(6.))
                    .child(match t.location {
                        Location::Computer => glyph("monitor", 14., colors.accent),
                        Location::Tag(tag) => glyph("tag", 14., tag.color()),
                        Location::Path(_) => glyph("folder", 14., colors.folder),
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(font.family.clone())
                            .text_size(px(font.at(14.)))
                            .line_height(px(20.) + font.extra_height())
                            .truncate()
                            .child(name.clone()),
                    )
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
                    .focus_visible(|s| s.border_1().border_color(colors.muted))
                    .text_color(if selected {
                        colors.ink
                    } else {
                        colors.secondary
                    })
                    .when(selected && active, |s| {
                        s.text_color(colors.focus_accent)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!selected, |s| s.hover(|s| s.text_color(colors.ink)))
                    .child(content)
                    .when(selected, |tab| {
                        tab.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left_0()
                                .right_0()
                                .h(px(if active { 2. } else { 1. }))
                                .bg(if active {
                                    colors.focus_accent
                                } else {
                                    colors.muted
                                }),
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
                        // Paint through the marquee gutter without extending the row hit area.
                        let focused = p == d.focused;
                        return div()
                            .w_full()
                            .pl(FileLayout::GUTTER)
                            .when(tab.selected.contains(entries.start), |row| {
                                highlight_selection(row, colors, focused, px(0.))
                            })
                            .child(d.item(p, entries.start, tab, layout, window, cx));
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

    fn pane(&self, p: usize, cx: &Context<Self>) -> Stateful<Div> {
        let colors = self.palette;
        let tab = self.panes[p].tab();
        let pane = column()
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
                    .h(px(31.) + self.fonts.navigation.extra_height())
                    .flex_shrink_0()
                    .px(px(6.))
                    .gap(px(5.))
                    .bg(if p == self.focused {
                        colors.focused_path
                    } else {
                        colors.strip
                    })
                    .child(
                        tool(("up", p), "arrow-up", t!("folder.parent"))
                            .accessibility_label(t!("folder.parent"))
                            .disabled(tab.location.parent().is_none())
                            .on_click(cx.listener(move |d, _, _, cx| d.go_up(p, cx))),
                    )
                    .child(self.address(p, tab, cx))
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
                    .id(("computer", tab_id))
                    .context_menu(move |menu, _, _| menu.item(Self::refresh_item(&owner, tab_id))),
            );
            #[cfg(not(windows))]
            return pane;
        };
        let area = Rc::new(Cell::new(Bounds::default()));
        let right = self.settings.preview_position == PreviewPosition::Right;
        let measure = cx.weak_entity();
        let width = tab.list_width;
        let layout = tab.file_layout();
        let list = div()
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
            .min_h(MIN_LIST_HEIGHT)
            .when(right, |s| {
                s.min_w(MIN_LIST_WIDTH).child(self.file_headers(p, tab, cx))
            })
            .child(list);
        pane.when(!right, |s| s.child(self.file_headers(p, tab, cx)))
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
