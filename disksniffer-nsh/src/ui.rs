use crate::explorer::{Explorer, Nav};
use disksniffer_core::tree::ChildInfo;
use disksniffer_desktop::{
    format::{
        format_bytes as bytes, format_count as count, format_duration, format_percent as pct,
        kind_style,
    },
    model::{Report, SEARCH_LIMIT},
};
use nsh_base::{button, input};
use nsh_core::{element::Position, prelude::*};

pub const BG: u32 = 0x101828;
pub const INK: u32 = 0xf1f5fa;
const MUTED: u32 = 0xa5b4cb;
const RAISED: u32 = 0x202e45;
const LINE: u32 = 0x2b3a51;
const ACCENT: u32 = 0x57d4bf;

fn label(content: impl Into<String>, size: f32, ink: u32) -> Text {
    text(content.into())
        .text_size(px(size))
        .text_color(rgb(ink))
        .truncate()
}

fn row() -> View {
    view().flex_row().items_center()
}

fn action(title: impl Into<String>, primary: bool, press: impl Fn() + 'static) -> impl IntoElement {
    button()
        .cursor_pointer()
        .on_press(press)
        .px_3()
        .h(px(30.))
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(px(6.))
        .bg(rgb(if primary { ACCENT } else { RAISED }))
        .hover(move |s| s.bg(rgb(if primary { 0x80e3d1 } else { 0x334760 })))
        .active(|s| s.opacity(0.7))
        .child(label(title, 13., if primary { BG } else { INK }).font_weight(FontWeight::SEMIBOLD))
}

pub fn root() -> impl IntoElement {
    let app = Explorer::new();
    #[cfg(not(test))]
    if let Some(path) = std::env::args_os().nth(1) {
        app.scan(path.to_string_lossy().into_owned());
    }
    view()
        .flex_1()
        .bg(rgb(BG))
        .on_file_drop(move |e: &FileDropEvent| {
            if let Some(uri) = e.uris.first() {
                match url::Url::parse(uri)
                    .ok()
                    .and_then(|u| u.to_file_path().ok())
                {
                    Some(path) => app.scan(path.to_string_lossy().into_owned()),
                    None => app.notice.set("请拖入一个本地文件夹".into()),
                }
            }
        })
        .child(toolbar(app))
        .child(dynamic(move || {
            app.revision.get();
            if app.busy.get() {
                return busy(app).into_element();
            }
            app.browser.with(|b| {
                if let Some(data) = b.report.as_deref() {
                    workspace(app, data, b.list).into_element()
                } else {
                    welcome(app).into_element()
                }
            })
        }))
        .child(dynamic(move || {
            let msg = app.notice.get();
            (!msg.is_empty()).then(|| {
                row()
                    .px_4()
                    .py_2()
                    .bg(rgb(RAISED))
                    .gap_2()
                    .child(label(msg, 13., INK).flex_1())
                    .child(action("关闭", false, move || {
                        app.notice.set(String::new())
                    }))
            })
        }))
}

fn toolbar(app: Explorer) -> View {
    let path = input()
        .disabled(move || app.busy.get())
        .element_ref(&app.path_input)
        .value(move || app.path.get())
        .on_change(move |s: &str| app.path.set(s.to_owned()))
        .on_submit(move |s: &str| app.scan(s.to_owned()))
        .placeholder("输入文件夹路径，按回车扫描")
        .placeholder_color(rgb(MUTED))
        .text_color(rgb(INK))
        .text_size(px(14.))
        .flex_1()
        .h(px(34.))
        .px_3()
        .rounded(px(7.))
        .bg(rgb(0x0c1321))
        .border_1()
        .border_color(rgb(LINE))
        .focus(|s| s.border_color(rgb(ACCENT)));
    row()
        .gap_2()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(rgb(LINE))
        .child(
            label("DiskSniffer", 18., INK)
                .font_weight(FontWeight::BOLD)
                .mr_2(),
        )
        .child(path)
        .child(action("浏览", false, move || app.pick()))
        .child(action("扫描", true, move || {
            app.scan(app.path.get_untracked())
        }))
        .child(when(
            move || {
                app.revision.get();
                app.read(|_| ()).is_some()
            },
            move || {
                input()
                    .element_ref(&app.search_input)
                    .value(move || app.query.get())
                    .on_change(move |s: &str| {
                        app.query.set(s.to_owned());
                        if s.is_empty() && app.read(|d| d.hits.is_some()) == Some(true) {
                            app.go(Nav::Clear)
                        }
                    })
                    .on_submit(move |s: &str| app.search(s.to_owned()))
                    .placeholder("搜索全部名称，按回车")
                    .placeholder_color(rgb(MUTED))
                    .text_color(rgb(INK))
                    .text_size(px(14.))
                    .w(px(212.))
                    .h(px(34.))
                    .px_3()
                    .rounded(px(7.))
                    .bg(rgb(0x0c1321))
                    .border_1()
                    .border_color(rgb(LINE))
                    .focus(|s| s.border_color(rgb(ACCENT)))
            },
        ))
}

fn welcome(app: Explorer) -> View {
    let block = |w, h, c| view().w(px(w)).h(px(h)).rounded(px(4.)).bg(rgb(c));
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_3()
        .child(
            row()
                .gap_1()
                .mb_2()
                .child(
                    view()
                        .gap_1()
                        .child(block(52., 44., ACCENT))
                        .child(block(52., 24., 0x6faeff)),
                )
                .child(
                    view().gap_1().child(block(40., 30., 0xc99bff)).child(
                        row()
                            .gap_1()
                            .child(block(20., 38., 0xffb763))
                            .child(block(16., 38., 0xff8276)),
                    ),
                ),
        )
        .child(label("拖入文件夹，查看空间占用", 22., INK).font_weight(FontWeight::SEMIBOLD))
        .child(
            label(
                "色块越大，占用越多。点击文件夹逐层查看，右键定位文件。",
                14.,
                MUTED,
            )
            .mb_2(),
        )
        .child(action("选择文件夹", true, move || app.pick()))
}

fn busy(app: Explorer) -> View {
    let mut body = view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_4()
        .child(
            text(move || app.progress.get())
                .text_color(rgb(INK))
                .text_size(px(16.)),
        );
    if app.can_cancel() {
        body = body.child(action("停止扫描", false, move || app.stop()));
    }
    body
}

fn workspace(app: Explorer, data: &Report, is_list: bool) -> View {
    let id = data.dir.id;
    let content = if is_list || data.hits.is_some() {
        table(app, data)
    } else if data.dir.size == 0 {
        view()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .child(label("当前目录没有占用磁盘空间的项目", 15., MUTED))
            .child(action("查看列表", false, move || app.go(Nav::List(id))))
    } else {
        view().flex_1().p_2().child(crate::map::treemap(
            app,
            data.selected.as_ref().map(|c| c.id),
        ))
    };
    row()
        .items_stretch()
        .flex_1()
        .min_h(px(0.))
        .child(sidebar(app, data))
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .child(nav(app, data, is_list))
                .child(content)
                .child(footer(app)),
        )
}

fn sidebar(app: Explorer, data: &Report) -> View {
    let s = &data.summary;
    let mut stats = view()
        .gap_2()
        .p_4()
        .child(label("扫描总占用", 13., MUTED))
        .child(label(bytes(s.total_size), 28., INK).font_weight(FontWeight::BOLD))
        .child(label(
            format!(
                "{} 个文件 · {} 个文件夹",
                count(s.total_files),
                count(s.total_dirs)
            ),
            13.,
            INK,
        ))
        .child(label(
            format!(
                "用时 {} · {} 项无法访问",
                format_duration(s.elapsed_ms),
                s.errors
            ),
            12.,
            MUTED,
        ))
        .child(section("文件类型"));
    let mut bar = row()
        .h(px(9.))
        .rounded(px(4.))
        .overflow_hidden()
        .bg(rgb(LINE));
    for k in &s.kinds {
        bar = bar.child(
            view()
                .h_full()
                .flex_grow(k.size as f32)
                .bg(rgb(kind_style(&k.key).1)),
        );
    }
    stats = stats.child(bar);
    for k in &s.kinds {
        let (name, color) = kind_style(&k.key);
        stats = stats.child(
            row()
                .gap_2()
                .h(px(20.))
                .child(view().size(px(9.)).rounded(px(2.)).bg(rgb(color)))
                .child(label(name, 13., INK).flex_1())
                .child(label(bytes(k.size), 12., INK))
                .child(
                    label(pct(k.size, s.total_size), 12., MUTED)
                        .w(px(46.))
                        .text_right(),
                ),
        );
    }
    stats = stats.child(section("最大文件"));
    for file in &data.largest {
        let id = file.id;
        stats = stats.child(
            row()
                .gap_2()
                .h(px(24.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(RAISED)))
                .tooltip(text(file.path.clone()))
                .on_press(move || app.go(Nav::Enter(id)))
                .on_context_menu(move |e: &ContextMenuEvent| app.menu(id, e.page_position))
                .child(label("▪", 16., kind_style(&file.kind).1))
                .child(label(&file.name, 13., INK).flex_1())
                .child(label(bytes(file.size), 12., MUTED)),
        );
    }
    view()
        .w(px(248.))
        .flex_shrink_0()
        .border_r_1()
        .border_color(rgb(LINE))
        .child(scroll().flex_1().child(stats))
}

fn section(name: &str) -> Text {
    label(name, 13., INK)
        .font_weight(FontWeight::SEMIBOLD)
        .pt_3()
        .mt_1()
        .border_t_1()
        .border_color(rgb(LINE))
}

fn nav(app: Explorer, data: &Report, is_list: bool) -> View {
    let d = &data.dir;
    let id = d.id;
    let mut header = row()
        .h(px(48.))
        .px_3()
        .gap_2()
        .border_b_1()
        .border_color(rgb(LINE));
    if let Some(hits) = &data.hits {
        return header
            .child(action("返回", false, move || app.go(Nav::Clear)))
            .child(label(
                format!(
                    "搜索结果 · {} 项{}",
                    hits.len(),
                    if hits.len() == SEARCH_LIMIT {
                        "（达到显示上限）"
                    } else {
                        ""
                    }
                ),
                14.,
                INK,
            ));
    }
    if d.trail.len() > 1 {
        header = header.child(action("上一级", false, move || app.go(Nav::Up)));
    }
    let mut trail = row().flex_1().min_w(px(0.)).overflow_hidden().gap_2();
    for (i, part) in d.trail.iter().enumerate() {
        let part_id = part.id;
        if i != 0 && i + 2 < d.trail.len() {
            continue;
        }
        if i > 0 {
            trail = trail.child(label(
                if i > 1 && i + 2 == d.trail.len() {
                    "…  /"
                } else {
                    "/"
                },
                13.,
                MUTED,
            ));
        }
        let name = if i == 0 {
            std::path::Path::new(&part.path)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| part.name.clone())
        } else {
            part.name.clone()
        };
        trail = trail.child(
            view()
                .min_w(px(0.))
                .cursor_pointer()
                .tooltip(text(part.path.clone()))
                .on_press(move || app.go(Nav::Enter(part_id)))
                .child(
                    label(name, 14., if part_id == id { INK } else { ACCENT })
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        );
    }
    header
        .child(trail)
        .child(label(bytes(d.size), 13., MUTED).mr_2())
        .child(action("树图", !is_list, move || app.go(Nav::Map)))
        .child(action("列表", is_list, move || app.go(Nav::List(id))))
}

fn target(data: &Report) -> u32 {
    data.selected.as_ref().map_or(data.dir.id, |f| f.id)
}

fn footer(app: Explorer) -> View {
    row()
        .border_t_1()
        .border_color(rgb(LINE))
        .h(px(46.))
        .px_3()
        .gap_2()
        .child(
            text(move || {
                let hover = app.hover.get();
                app.read(|d| {
                    let id = hover.unwrap_or_else(|| target(d));
                    format!(
                        "{}   ·   {}",
                        bytes(d.tree.size_of(id)),
                        d.tree.path_string(id)
                    )
                })
                .unwrap_or_default()
            })
            .text_color(rgb(MUTED))
            .text_size(px(13.))
            .truncate()
            .flex_1(),
        )
        .child(action("定位", false, move || {
            if let Some(id) = app.read(target) {
                app.reveal(id, false)
            }
        }))
        .child(action("复制路径", false, move || {
            if let Some(id) = app.read(target) {
                app.copy(id)
            }
        }))
}

fn entries(data: &Report) -> &[ChildInfo] {
    data.dir.list.as_deref().unwrap_or(&data.dir.rows)
}

fn table(app: Explorer, data: &Report) -> View {
    let is_search = data.hits.is_some();
    let len = data
        .hits
        .as_ref()
        .map_or_else(|| entries(data).len(), Vec::len);
    let first = data
        .jump
        .and_then(|id| entries(data).iter().position(|x| x.id == id))
        .unwrap_or(0);
    let mut table = view().flex_1().min_h(px(0.)).child(
        row()
            .h(px(34.))
            .bg(rgb(RAISED))
            .px_4()
            .gap_3()
            .child(label(format!("名称  ·  {} 项", count(len as u64)), 12., MUTED).flex_1())
            .child(label("磁盘占用 ↓", 12., MUTED).text_right().w(px(100.)))
            .child(
                label(
                    if is_search {
                        "占扫描总量"
                    } else {
                        "占当前目录"
                    },
                    12.,
                    MUTED,
                )
                .text_right()
                .w(px(84.)),
            ),
    );
    if len == 0 {
        table = table.child(
            label(
                if is_search {
                    "没有匹配的非零占用项目"
                } else {
                    "这个文件夹是空的"
                },
                14.,
                MUTED,
            )
            .m_4(),
        )
    } else {
        table = table.child(
            list(len, move |at: Position| {
                dynamic(move || {
                    let i = at.index();
                    app.read(|d| entry(app, d, i)).flatten()
                })
            })
            .estimated_item_size(px(36.))
            .initial_scroll_index(first)
            .flex_1(),
        );
    }
    table
}

fn entry(app: Explorer, data: &Report, i: usize) -> Option<View> {
    let (id, name, kind, folder, size, total) = if let Some(hits) = &data.hits {
        let c = hits.get(i)?;
        (
            c.id,
            &c.path,
            &c.kind,
            c.is_dir,
            c.size,
            data.summary.total_size,
        )
    } else {
        let c = entries(data).get(i)?;
        (c.id, &c.name, &c.kind, c.is_dir, c.size, data.dir.size)
    };
    let active = data.selected.as_ref().is_some_and(|c| c.id == id);
    Some(
        row()
            .h(px(36.))
            .gap_3()
            .px_4()
            .cursor_pointer()
            .bg(rgb(if active { 0x184445 } else { BG }))
            .hover(|s| s.bg(rgb(RAISED)))
            .on_press(move || app.go(Nav::Enter(id)))
            .on_mouse_enter(move |_: &MouseEvent| app.hover.set(Some(id)))
            .on_mouse_leave(move |_: &MouseEvent| app.hover.set(None))
            .on_context_menu(move |e: &ContextMenuEvent| app.menu(id, e.page_position))
            .child(label(if folder { "▸" } else { "▪" }, 16., kind_style(kind).1).w(px(13.)))
            .child(label(name, 14., if active { ACCENT } else { INK }).flex_1())
            .child(label(bytes(size), 13., INK).text_right().w(px(100.)))
            .child(label(pct(size, total), 13., MUTED).text_right().w(px(84.))),
    )
}
