use super::{Busy, Command, Explorer};
use disksniffer_core::tree::NULL;
use disksniffer_desktop::{
    format::{
        format_bytes as bytes, format_count as count, format_duration, format_percent as pct,
        kind_style,
    },
    layout::LaidOutRect,
    model::{Report, SEARCH_LIMIT},
};
use gpui_kit::{
    base::ElementExt as _,
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
        scroll::ScrollableElement,
        tooltip::Tooltip,
    },
    prelude::*,
    *,
};
use std::sync::atomic::Ordering;

const BG: u32 = 0x101728;
const BAND: u32 = 0x161f32;
const LINE: u32 = 0x293448;
const INK: u32 = 0xf1f5fb;
const MUTED: u32 = 0xa5b3c8;
const MINT: u32 = 0x54d7bd;

pub fn configure_theme(cx: &mut App) {
    component::Theme::update(cx, |theme| {
        let c = &mut theme.colors;
        c.background = rgb(BG).into();
        c.foreground = rgb(INK).into();
        c.button_primary = rgb(MINT).into();
        c.button_primary_foreground = rgb(BG).into();
        c.button_primary_hover = c.button_primary.blend(c.foreground.opacity(0.12));
        c.button_primary_active = c.button_primary.blend(c.background.opacity(0.12));
        c.ring = c.button_primary;
        c.caret = c.button_primary;
    });
}

fn row() -> Div {
    div().flex().items_center().min_w_0()
}
fn col() -> Div {
    div().flex().flex_col().min_w_0().min_h_0()
}
fn text(t: impl Into<SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px((size * 1.35).ceil()))
        .text_color(rgb(color))
        .truncate()
        .child(t.into())
}
fn icon(name: &'static str) -> Icon {
    Icon::empty().path(format!("icons/{name}.svg"))
}
fn glyph(name: &'static str, edge: f32, color: u32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(edge))
        .flex_shrink_0()
        .text_color(rgb(color))
}
fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    cmd: Command,
    cx: &Context<Explorer>,
) -> Button {
    Button::new(id)
        .ghost()
        .label(label)
        .on_click(cx.listener(move |this, _, w, cx| this.dispatch(cmd, w, cx)))
}
fn empty(title: &'static str) -> Div {
    col()
        .size_full()
        .items_center()
        .justify_center()
        .gap_3()
        .child(text(title, 15., MUTED))
}

fn menu(
    menu: PopupMenu,
    owner: &WeakEntity<Explorer>,
    id: u32,
    folder: bool,
    root: bool,
) -> PopupMenu {
    let item = |label: &'static str, name, cmd| {
        let owner = owner.clone();
        PopupMenuItem::new(label)
            .icon(icon(name))
            .on_click(move |_, w, cx| {
                let _ = owner.update(cx, |this, cx| this.dispatch(cmd, w, cx));
            })
    };
    menu.when(folder, |m| {
        m.item(item("进入文件夹", "folder", Command::Enter(id)))
            .item(item("在系统中打开", "folder-open", Command::Open(id)))
    })
    .item(item(
        "在文件管理器中定位",
        "folder-search",
        Command::Reveal(id),
    ))
    .item(item("复制完整路径", "copy", Command::Copy(id)))
    .when(!root, |m| {
        m.separator()
            .item(item("移到回收站…", "trash", Command::Trash(id)))
    })
}

fn interactive(
    el: Stateful<Div>,
    id: u32,
    folder: bool,
    root: bool,
    cx: &Context<Explorer>,
) -> AnyElement {
    let owner = cx.weak_entity();
    el.test_support()
        .cursor_pointer()
        .on_hover(cx.listener(move |this, hover: &bool, _, cx| {
            if *hover {
                this.hover = Some(id);
            } else if this.hover == Some(id) {
                this.hover = None;
            } else {
                return;
            }
            cx.notify();
        }))
        .on_click(cx.listener(move |this, _, w, cx| {
            cx.stop_propagation();
            this.dispatch(Command::Enter(id), w, cx);
        }))
        .context_menu(move |m, _, _| menu(m, &owner, id, folder, root))
        .into_any_element()
}

fn welcome(cx: &Context<Explorer>) -> Div {
    let mark = div().relative().w(px(96.)).h(px(72.)).children(
        [
            ("code", 0., 0., 52., 44.),
            ("document", 0., 48., 52., 24.),
            ("audio", 56., 0., 40., 30.),
            ("image", 56., 34., 22., 38.),
            ("video", 82., 34., 14., 38.),
        ]
        .into_iter()
        .map(|(k, x, y, w, h)| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .rounded(px(4.))
                .bg(rgb(kind_style(k).1))
        }),
    );
    col()
        .flex_1()
        .justify_center()
        .items_center()
        .gap_4()
        .child(mark)
        .child(text("拖入文件夹，查看空间占用", 22., INK).font_weight(FontWeight::SEMIBOLD))
        .child(text(
            "色块越大，占用越多。点击文件夹逐层查看，右键定位文件。",
            14.,
            MUTED,
        ))
        .child(
            button("choose", "选择文件夹", Command::Pick, cx)
                .primary()
                .large()
                .icon(icon("folder-open")),
        )
}

fn busy(state: &Busy, cx: &Context<Explorer>) -> Div {
    let mut content = empty(state.label);
    if let Some(p) = &state.progress {
        let stats = format!(
            "{} 个文件  ·  {} 个目录  ·  {}",
            count(p.files.load(Ordering::Relaxed)),
            count(p.dirs.load(Ordering::Relaxed)),
            bytes(p.bytes.load(Ordering::Relaxed))
        );
        let path = p.current.try_lock().map(|p| p.clone()).unwrap_or_default();
        content = content
            .child(text(stats, 20., INK))
            .child(text(path, 13., MUTED).max_w(relative(0.85)))
            .child(
                button(
                    "cancel",
                    if p.is_cancelled() {
                        "正在停止…"
                    } else {
                        "停止扫描"
                    },
                    Command::Cancel,
                    cx,
                )
                .outline()
                .disabled(p.is_cancelled()),
            );
    }
    content
}

fn sidebar(data: &Report, cx: &Context<Explorer>) -> AnyElement {
    let s = &data.summary;
    let bar = row()
        .w_full()
        .h(px(9.))
        .rounded(px(4.))
        .overflow_hidden()
        .children(s.kinds.iter().map(|k| {
            div()
                .h_full()
                .w(relative(k.size as f32 / s.total_size.max(1) as f32))
                .bg(rgb(kind_style(&k.key).1))
        }));
    let mut side = col()
        .w_full()
        .p_4()
        .gap_2()
        .child(text("扫描总占用", 12., MUTED))
        .child(text(bytes(s.total_size), 30., INK).font_weight(FontWeight::SEMIBOLD))
        .child(text(
            format!(
                "{} 个文件 · {} 个文件夹",
                count(s.total_files),
                count(s.total_dirs)
            ),
            13.,
            INK,
        ))
        .child(text(
            format!(
                "用时 {} · {} 项无法访问",
                format_duration(s.elapsed_ms),
                count(s.errors)
            ),
            12.,
            MUTED,
        ))
        .child(section("文件类型"))
        .child(bar);
    for stat in &s.kinds {
        let (label, color) = kind_style(&stat.key);
        side = side.child(
            row()
                .gap_2()
                .child(div().size(px(9.)).rounded(px(2.)).bg(rgb(color)))
                .child(text(label, 13., INK).flex_1())
                .child(text(bytes(stat.size), 13., INK))
                .child(
                    text(pct(stat.size, s.total_size), 12., MUTED)
                        .w(px(47.))
                        .text_right(),
                ),
        );
    }
    side = side.child(section("最大文件"));
    for file in &data.largest {
        let path = file.path.clone();
        let entry = row()
            .id(("largest", file.id as usize))
            .h(px(26.))
            .gap_2()
            .rounded_sm()
            .hover(|e| e.bg(rgb(LINE)))
            .child(glyph("file", 14., kind_style(&file.kind).1))
            .child(text(file.name.clone(), 12., INK).min_w_0().flex_1())
            .child(text(bytes(file.size), 12., MUTED).flex_shrink_0())
            .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx));
        side = side.child(interactive(entry, file.id, false, false, cx));
    }
    div()
        .w(px(260.))
        .h_full()
        .flex_shrink_0()
        .border_r_1()
        .border_color(rgb(LINE))
        .child(side.overflow_y_scrollbar())
        .into_any_element()
}

fn section(label: &'static str) -> Div {
    div()
        .mt_2()
        .pt_3()
        .border_t_1()
        .border_color(rgb(LINE))
        .child(text(label, 14., INK).font_weight(FontWeight::SEMIBOLD))
}

fn navigation(data: &Report, list: bool, width: Pixels, cx: &Context<Explorer>) -> Div {
    let dir = &data.dir;
    let mut nav = row()
        .h(px(48.))
        .flex_shrink_0()
        .px_3()
        .gap_1()
        .border_b_1()
        .border_color(rgb(LINE));
    if let Some(hits) = &data.hits {
        let suffix = if hits.len() == SEARCH_LIMIT {
            "（最多显示 500 项）"
        } else {
            ""
        };
        return nav
            .child(
                button("return", "返回", Command::Back, cx)
                    .small()
                    .icon(icon("chevron-left")),
            )
            .child(text(
                format!("搜索结果 · {} 项{suffix}", hits.len()),
                14.,
                INK,
            ));
    }
    nav = nav.child(
        Button::new("up")
            .ghost()
            .small()
            .icon(icon("arrow-up"))
            .tooltip("上一级  Backspace")
            .disabled(dir.trail.len() == 1)
            .on_click(cx.listener(|this, _, w, cx| this.dispatch(Command::Back, w, cx))),
    );
    let keep = if width < px(1100.) { 1 } else { 2 };
    for (idx, entry) in dir.trail.iter().enumerate() {
        let id = entry.id;
        if idx + keep < dir.trail.len() {
            if idx == 0 {
                nav = nav.child(
                    Button::new("root")
                        .ghost()
                        .small()
                        .icon(icon("hard-drive"))
                        .tooltip(entry.path.clone())
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.dispatch(Command::Enter(id), w, cx)
                        })),
                );
                if dir.trail.len() > keep + 1 {
                    nav = nav.child(text("…", 12., MUTED));
                }
            }
            continue;
        }
        let name = std::path::Path::new(&entry.name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&entry.name);
        let short = if name.chars().count() > 12 {
            format!("{}…", name.chars().take(11).collect::<String>())
        } else {
            name.to_owned()
        };
        if idx > 0 {
            nav = nav.child(glyph("chevron-right", 13., MUTED));
        }
        nav = nav.child(
            button(("crumb", idx), short, Command::Enter(id), cx)
                .small()
                .tooltip(entry.path.clone()),
        );
    }
    nav.child(text(bytes(dir.size), 12., MUTED).flex_1())
        .child(
            button("map", "树图", Command::Map, cx)
                .small()
                .icon(icon("layout-grid"))
                .when(!list, |e| e.primary()),
        )
        .child(
            button("list", "列表", Command::List(dir.id), cx)
                .small()
                .icon(icon("list"))
                .when(list, |e| e.primary()),
        )
}

fn tile(
    cell: &LaidOutRect,
    index: usize,
    selected: Option<u32>,
    cx: &Context<Explorer>,
) -> AnyElement {
    let r = cell;
    let active = selected == Some(r.id);
    let compact = r.subdivided || r.h < 54. || r.w < 102.;
    let accent: Hsla = rgb(kind_style(&r.kind).1).into();
    let intensity = if r.subdivided {
        0.21
    } else if r.is_dir {
        0.32
    } else {
        0.47
    };
    let shade = |factor| rgb(BG).blend(rgb(kind_style(&r.kind).1).opacity(factor));
    let highlight = shade(intensity + 0.12);
    let mut tile = col()
        .absolute()
        .left(px(r.x))
        .top(px(r.y))
        .w(px(r.w))
        .h(px(r.h))
        .rounded(px(3.))
        .overflow_hidden()
        .bg(shade(intensity))
        .when(active, |d| d.border_2().border_color(rgb(INK)));
    if r.w >= 40. && r.h >= 16. {
        let mut title = row().w_full().gap_1();
        if r.is_dir && r.w >= 65. {
            title = title.child(glyph(
                "folder",
                if compact { 12. } else { 16. },
                kind_style(&r.kind).1,
            ));
        }
        let name = text(r.name.clone(), if compact { 11. } else { 14. }, INK)
            .flex_1()
            .min_w_0()
            .font_weight(FontWeight::SEMIBOLD);
        title = title.child(name);
        if compact && r.w >= 145. {
            title = title.child(text(bytes(r.size), 11., INK).flex_shrink_0());
        }
        tile = if compact {
            tile.px(px(4.)).child(title.h(px(16.)))
        } else {
            tile.p_2()
                .gap_1()
                .child(title)
                .child(text(bytes(r.size), 12., INK))
        };
    }
    let tile = tile
        .id(("tile", index))
        .hover(move |s| s.bg(highlight).border_1().border_color(accent));
    if r.id == NULL {
        let parent = r.parent_id;
        return tile
            .cursor_pointer()
            .on_click(
                cx.listener(move |this, _, w, cx| this.dispatch(Command::List(parent), w, cx)),
            )
            .into_any_element();
    }
    interactive(tile, r.id, r.is_dir, false, cx)
}

fn treemap(data: &mut Report, measured: Size<Pixels>, cx: &Context<Explorer>) -> Div {
    let owner = cx.weak_entity();
    let selected = data.selected.as_ref().map(|item| item.id);
    let cells = data
        .dir
        .cells((measured.width.into(), measured.height.into()));
    let map = div()
        .id("treemap")
        .relative()
        .size_full()
        .overflow_hidden()
        .children(
            cells
                .iter()
                .enumerate()
                .map(|(i, r)| tile(r, i, selected, cx)),
        )
        .on_prepaint(move |bounds, w, _| {
            if bounds.size != measured {
                w.on_next_frame(move |_, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        this.map_size = bounds.size;
                        cx.notify();
                    });
                });
            }
        });
    div().flex_1().min_h_0().p_2().child(map)
}

fn list_row(data: &Report, i: usize, cx: &Context<Explorer>) -> Option<AnyElement> {
    let (id, name, size, folder, key, parent, total) = match &data.hits {
        Some(hits) => {
            let c = hits.get(i)?;
            (
                c.id,
                &c.name,
                c.size,
                c.is_dir,
                &c.kind,
                Some(&c.parent_path),
                data.summary.total_size,
            )
        }
        None => {
            let c = data.dir.list.as_ref().unwrap_or(&data.dir.rows).get(i)?;
            (
                c.id,
                &c.name,
                c.size,
                c.is_dir,
                &c.kind,
                None,
                data.dir.size,
            )
        }
    };
    let color = kind_style(key).1;
    let selected = data.selected.as_ref().is_some_and(|s| s.id == id);
    let name_block = col()
        .flex_1()
        .gap_0p5()
        .child(text(name.clone(), 14., INK))
        .when_some(parent, |d, path| d.child(text(path.clone(), 12., MUTED)));
    let el = row()
        .id(("entry", i))
        .w_full()
        .h(px(if parent.is_some() { 54. } else { 36. }))
        .px_4()
        .gap_3()
        .when(selected, |d| d.bg(rgb(0x1e4448)))
        .hover(|d| d.bg(rgb(LINE)))
        .child(glyph(if folder { "folder" } else { "file" }, 16., color))
        .child(name_block)
        .child(text(bytes(size), 13., INK).w(px(96.)).text_right())
        .child(
            div()
                .w(px(64.))
                .h(px(6.))
                .rounded_full()
                .bg(rgb(LINE))
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative(size as f32 / total.max(1) as f32))
                        .bg(rgb(color)),
                ),
        )
        .child(text(pct(size, total), 12., MUTED).w(px(52.)).text_right());
    Some(interactive(el, id, folder, id == data.tree.root, cx))
}

fn rows(data: &Report, scroll: &UniformListScrollHandle, cx: &Context<Explorer>) -> Div {
    let len = data.hits.as_ref().map_or(data.dir.count, Vec::len);
    if len == 0 {
        return empty(if data.hits.is_some() {
            "没有匹配的非零占用项目"
        } else {
            "这个文件夹是空的"
        })
        .flex_1();
    }
    let header = row()
        .h(px(36.))
        .flex_shrink_0()
        .bg(rgb(BAND))
        .gap_3()
        .px_4()
        .child(text("名称", 12., MUTED).flex_1())
        .child(text("磁盘占用 ↓", 12., MUTED).w(px(96.)).text_right())
        .child(
            text(
                if data.hits.is_some() {
                    "占扫描总量"
                } else {
                    "占当前目录"
                },
                12.,
                MUTED,
            )
            .w(px(128.))
            .text_right(),
        );
    let view = cx.entity();
    let list = uniform_list("entries", len, move |range, _, cx| {
        view.update(cx, |this, cx| {
            let Some(data) = this.data.as_deref() else {
                return Vec::new();
            };
            range.filter_map(|i| list_row(data, i, cx)).collect()
        })
    })
    .track_scroll(scroll)
    .size_full();
    col().flex_1().child(header).child(
        div()
            .relative()
            .min_h_0()
            .flex_1()
            .child(list)
            .vertical_scrollbar(scroll),
    )
}

fn footer(data: &Report, hover: Option<u32>, cx: &Context<Explorer>) -> Div {
    let hovered = hover.map(|id| data.tree.candidate(id));
    let target = hovered.as_ref().or(data.selected.as_ref());
    let dir = &data.dir;
    let (path, detail) = match target {
        Some(item) => (item.path.clone(), bytes(item.size)),
        None => (
            dir.trail.last().unwrap().path.clone(),
            format!("{} 项", count(dir.count as u64)),
        ),
    };
    let id = data.selected.as_ref().map_or(dir.id, |c| c.id);
    row()
        .h(px(46.))
        .flex_shrink_0()
        .px_3()
        .gap_2()
        .border_t_1()
        .border_color(rgb(LINE))
        .child(
            text(path.clone(), 12., INK)
                .flex_1()
                .min_w_0()
                .id("status-path")
                .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx)),
        )
        .child(text(detail, 12., MUTED).flex_shrink_0())
        .child(
            button("reveal", "定位", Command::Reveal(id), cx)
                .small()
                .icon(icon("folder-open")),
        )
        .child(
            button("copy", "复制路径", Command::Copy(id), cx)
                .small()
                .icon(icon("copy")),
        )
}

impl Explorer {
    fn toolbar(&self, cx: &Context<Self>) -> Div {
        row()
            .h(px(60.))
            .flex_shrink_0()
            .px_4()
            .gap_2()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(glyph("hard-drive", 22., MINT))
            .child(
                text("DiskSniffer", 17., INK)
                    .font_weight(FontWeight::BOLD)
                    .mr_2(),
            )
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.path)
                        .id("path")
                        .aria_label("扫描目录")
                        .cleanable(true),
                ),
            )
            .child(
                button("browse", "浏览", Command::Pick, cx)
                    .outline()
                    .icon(icon("folder-open")),
            )
            .child(button("scan", "扫描", Command::Scan, cx).primary())
            .when(self.data.is_some(), |bar| {
                bar.child(
                    div().w(px(230.)).child(
                        Input::new(&self.query)
                            .id("query")
                            .aria_label("全树搜索")
                            .prefix(glyph("search", 15., MUTED))
                            .cleanable(true),
                    ),
                )
            })
    }
}

impl Render for Explorer {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = col()
            .id("explorer")
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(INK))
            .text_size(px(14.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::keyboard))
            .on_drop(cx.listener(|this, files: &ExternalPaths, w, cx| {
                if let Some(path) = files.paths().first() {
                    this.scan(path.to_string_lossy().into_owned(), w, cx);
                }
            }));
        if let Some(state) = &self.busy {
            return root.child(busy(state, cx));
        }
        let root = root.child(self.toolbar(cx));
        let Some(data) = &mut self.data else {
            return root.child(welcome(cx));
        };
        let content = if self.list || data.hits.is_some() {
            rows(data, &self.scroll, cx)
        } else if data.dir.size == 0 {
            empty("当前目录没有占用磁盘空间的项目")
                .flex_1()
                .child(button("empty-list", "查看列表", Command::List(data.dir.id), cx).outline())
        } else {
            treemap(data, self.map_size, cx)
        };
        root.child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(sidebar(data, cx))
                .child(
                    col()
                        .flex_1()
                        .child(navigation(data, self.list, w.viewport_size().width, cx))
                        .child(content)
                        .child(footer(data, self.hover, cx)),
                ),
        )
    }
}
