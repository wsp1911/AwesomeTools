use crate::{
    Action, Report,
    map::{self, kind},
};
use cpui::{Align, IconName as Icon, Rect, Response, Sizing, Ui};
use disksniffer_desktop::format::{
    format_bytes as bytes, format_count as count, format_duration, format_percent as pct,
};

pub fn context_menu(
    ui: &mut Ui<'_>,
    response: &Response,
    id: u32,
    directory: bool,
    action: &mut Action,
) {
    ui.context_menu(response).children(|ui| {
        if directory && ui.menu_item("进入文件夹").icon(Icon::Folder).clicked() {
            *action = Action::Enter(id);
        }
        if directory
            && ui
                .menu_item("在系统中打开文件夹")
                .icon(Icon::ArrowUpRight)
                .clicked()
        {
            *action = Action::Open(id);
        }
        if ui
            .menu_item("在文件管理器中定位")
            .icon(Icon::FolderOpen)
            .clicked()
        {
            *action = Action::Reveal(id);
        }
        if ui.menu_item("复制完整路径").icon(Icon::Copy).clicked() {
            *action = Action::Copy(id);
        }
        ui.menu_separator();
        if ui
            .menu_item("移到回收站…")
            .icon(Icon::Trash)
            .danger()
            .clicked()
        {
            *action = Action::Trash(id);
        }
    });
}

pub fn welcome(ui: &mut Ui<'_>) {
    ui.column()
        .fill()
        .items_center()
        .justify_center()
        .gap(16)
        .children(|ui| {
            ui.canvas(96, 72).paint(|p| {
                for (key, x, y, w, h) in [
                    ("code", 0., 0., 52., 44.),
                    ("document", 0., 48., 52., 24.),
                    ("audio", 56., 0., 40., 30.),
                    ("image", 56., 34., 22., 38.),
                    ("video", 82., 34., 14., 38.),
                ] {
                    p.rounded(Rect::new(x, y, w, h), 4., kind(key).1);
                }
            });
            ui.heading(if ui.files_hovering() {
                "松开开始扫描"
            } else {
                "拖入文件夹，查看空间占用"
            })
            .text_size(22);
            ui.text("色块越大，占用越多。点击文件夹逐层查看，右键定位文件。")
                .muted();
            if ui
                .button("选择文件夹")
                .icon(Icon::FolderOpen)
                .primary()
                .large()
                .clicked()
            {
                super::pick(ui);
            }
        });
}

fn sidebar(ui: &mut Ui<'_>, report: &Report, action: &mut Action) {
    let s = &report.summary;
    let t = ui.theme();
    ui.column()
        .w(260)
        .h_fill()
        .border(1, t.border)
        .children(|ui| {
            ui.scroll().fill().children(|ui| {
                ui.column().w_fill().p(16).gap(8).children(|ui| {
                    ui.text("扫描总占用").muted().text_sm();
                    ui.heading(bytes(s.total_size))
                        .text_size(30)
                        .tabular_nums(true);
                    ui.text(format!(
                        "{} 个文件 · {} 个文件夹",
                        count(s.total_files),
                        count(s.total_dirs)
                    ))
                    .text_sm();
                    ui.text(format!(
                        "用时 {} · {} 项无法访问",
                        format_duration(s.elapsed_ms),
                        count(s.errors)
                    ))
                    .muted()
                    .text_sm();
                    ui.separator();
                    ui.heading("文件类型").text_size(14);
                    ui.canvas(Sizing::FILL, 10).paint(|p| {
                        let mut x = 0.;
                        for k in &s.kinds {
                            let width = p.size().0 * k.size as f32 / s.total_size.max(1) as f32;
                            if width > 0. {
                                p.rect(Rect::new(x, 0., width, 10.), kind(&k.key).1);
                            }
                            x += width;
                        }
                    });
                    for k in &s.kinds {
                        let (label, color) = kind(&k.key);
                        ui.row().w_fill().gap(8).items_center().children(|ui| {
                            ui.canvas(9, 9)
                                .paint(|p| p.rounded(Rect::new(0., 0., 9., 9.), 2., color));
                            ui.text(label).w_fill();
                            ui.text(bytes(k.size)).tabular_nums(true);
                            ui.text(pct(k.size, s.total_size))
                                .text_sm()
                                .muted()
                                .w(48)
                                .text_align(Align::End);
                        });
                    }
                    ui.separator();
                    ui.heading("最大文件").text_size(14);
                    for file in &report.largest {
                        let (_, r) = ui
                            .row()
                            .w_fill()
                            .h(26)
                            .items_center()
                            .gap(8)
                            .rounded_sm()
                            .hover(|s| s.bg(t.muted))
                            .children_with_response(|ui| {
                                ui.icon(Icon::File).size(14).text_color(kind(&file.kind).1);
                                ui.text(&file.name).w_fill().truncate().text_sm();
                                ui.text(bytes(file.size))
                                    .tabular_nums(true)
                                    .text_sm()
                                    .muted();
                            });
                        ui.tooltip(&r, &file.path);
                        if r.clicked() {
                            *action = Action::Enter(file.id);
                        }
                        context_menu(ui, &r, file.id, false, action);
                    }
                });
            });
        });
}

fn short(name: &str) -> String {
    if name.chars().count() > 12 {
        format!("{}…", name.chars().take(11).collect::<String>())
    } else {
        name.to_owned()
    }
}

fn navigation(ui: &mut Ui<'_>, data: &Report, list: bool, action: &mut Action) {
    let t = ui.theme();
    let d = &data.dir;
    ui.row()
        .w_fill()
        .h(48)
        .px(12)
        .gap(4)
        .items_center()
        .border(1, t.border)
        .children(|ui| {
            if let Some(hits) = &data.hits {
                if ui
                    .button("返回")
                    .icon(Icon::ChevronLeft)
                    .ghost()
                    .small()
                    .clicked()
                {
                    *action = Action::Back;
                }
                let suffix = if hits.len() == super::SEARCH_LIMIT {
                    "（最多显示 500 项）"
                } else {
                    ""
                };
                ui.text(format!("搜索结果 · {} 项{suffix}", hits.len()))
                    .font_semibold();
                return;
            }
            if ui
                .button("上一级")
                .icon(Icon::ArrowUp)
                .icon_only()
                .ghost()
                .small()
                .disabled(d.trail.len() == 1)
                .tooltip("上一级  Backspace")
                .clicked()
            {
                *action = Action::Back;
            }
            let depth = d.trail.len();
            let keep = if ui.window_size().0 < 1120. { 1 } else { 2 };
            for (i, part) in d.trail.iter().enumerate() {
                if i == 0 && depth > keep {
                    if ui
                        .button("根目录")
                        .icon(Icon::HardDrive)
                        .icon_only()
                        .small()
                        .ghost()
                        .tooltip(&part.path)
                        .clicked()
                    {
                        *action = Action::Enter(part.id);
                    }
                    if depth > keep + 1 {
                        ui.text("…").muted();
                    }
                    continue;
                }
                if i + keep < depth {
                    continue;
                }
                if i > 0 {
                    ui.icon(Icon::ChevronRight)
                        .size(12)
                        .text_color(t.muted_foreground);
                }
                let name = std::path::Path::new(&part.name)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&part.name);
                if ui
                    .button(short(name))
                    .ghost()
                    .small()
                    .tooltip(&part.path)
                    .clicked()
                {
                    *action = Action::Enter(part.id);
                }
            }
            ui.text(bytes(d.size)).muted().text_sm().w_fill().truncate();
            for (label, mode) in [("树图", false), ("列表", true)] {
                let button = ui.button(label).small();
                let button = if mode == list {
                    button.outline()
                } else {
                    button.ghost()
                };
                if button.clicked() {
                    *action = if mode {
                        Action::List(d.id)
                    } else {
                        Action::Map
                    };
                }
            }
        });
}

fn rows(ui: &mut Ui<'_>, data: &mut Report, action: &mut Action) -> Option<u32> {
    let t = ui.theme();
    let hits = data.hits.as_deref();
    let dir = &data.dir;
    let items = dir.list.as_ref().unwrap_or(&dir.rows);
    let len = hits.map_or(items.len(), |h| h.len());
    let total = if hits.is_some() {
        data.summary.total_size
    } else {
        dir.size
    };
    let mut hover = None;
    if len == 0 {
        ui.column()
            .fill()
            .items_center()
            .justify_center()
            .children(|ui| {
                ui.text(if hits.is_some() {
                    "没有匹配的非零占用项目"
                } else {
                    "这个文件夹是空的"
                })
                .muted();
            });
        return None;
    }
    ui.row()
        .w_fill()
        .px(16)
        .h(36)
        .items_center()
        .gap(12)
        .bg_muted()
        .children(|ui| {
            ui.text("名称").w_fill().muted().text_sm();
            ui.text("磁盘占用 ↓")
                .w(96)
                .text_align(Align::End)
                .muted()
                .text_sm();
            ui.text(if hits.is_some() {
                "占扫描总量"
            } else {
                "占当前目录"
            })
            .w(128)
            .text_align(Align::End)
            .muted()
            .text_sm();
        });
    ui.key((dir.id, hits.is_some()), |ui| {
        let list = ui
            .list(len)
            .row_height(if hits.is_some() { 54 } else { 36 })
            .fill()
            .show(|ui, i| {
                let (id, name, size, directory, key) = if let Some(h) = hits {
                    let c = &h[i];
                    (c.id, &c.name, c.size, c.is_dir, &c.kind)
                } else {
                    let c = &items[i];
                    (c.id, &c.name, c.size, c.is_dir, &c.kind)
                };
                let color = kind(key).1;
                let selected = data.selected.as_ref().is_some_and(|s| s.id == id);
                let bg = if selected {
                    t.background.mix(t.accent, 0.16)
                } else {
                    t.background
                };
                let (_, row) = ui
                    .row()
                    .fill()
                    .px(16)
                    .gap(12)
                    .items_center()
                    .bg(bg)
                    .hover(|s| s.bg(t.muted))
                    .children_with_response(|ui| {
                        ui.icon(if directory { Icon::Folder } else { Icon::File })
                            .size(16)
                            .text_color(color);
                        ui.column().w_fill().gap(2).children(|ui| {
                            ui.text(name).w_fill().truncate();
                            if let Some(h) = hits {
                                ui.text(&h[i].parent_path)
                                    .muted()
                                    .text_sm()
                                    .w_fill()
                                    .truncate();
                            }
                        });
                        ui.text(bytes(size))
                            .w(96)
                            .tabular_nums(true)
                            .text_align(Align::End);
                        ui.canvas(64, 6).paint(|p| {
                            p.rounded(Rect::new(0., 0., 64., 6.), 3., t.border);
                            p.rounded(
                                Rect::new(0., 0., 64. * size as f32 / total.max(1) as f32, 6.),
                                3.,
                                color,
                            );
                        });
                        ui.text(pct(size, total))
                            .w(52)
                            .text_align(Align::End)
                            .muted()
                            .text_sm();
                    });
                if row.hovered() {
                    hover = Some(id);
                }
                if row.clicked() {
                    *action = Action::Enter(id);
                }
                context_menu(ui, &row, id, directory, action);
            });
        if hits.is_none()
            && let Some(id) = data.jump.take()
            && let Some(index) = items.iter().position(|c| c.id == id)
        {
            ui.scroll_to_row(&list, index);
        }
    });
    hover
}

pub fn workspace(ui: &mut Ui<'_>, data: &mut Report, list: bool, action: &mut Action) {
    let t = ui.theme();
    ui.row().fill().children(|ui| {
        sidebar(ui, data, action);
        ui.column().fill().children(|ui| {
            navigation(ui, data, list, action);
            let id = if list || data.hits.is_some() {
                rows(ui, data, action)
            } else if data.dir.size == 0 {
                ui.column()
                    .fill()
                    .items_center()
                    .justify_center()
                    .gap(12)
                    .children(|ui| {
                        ui.text("当前目录没有占用磁盘空间的项目").muted();
                        if ui.button("查看列表").outline().clicked() {
                            *action = Action::List(data.dir.id);
                        }
                    });
                None
            } else {
                ui.column()
                    .fill()
                    .p(8)
                    .children(|ui| map::draw(ui, data, action))
            };
            ui.row()
                .w_fill()
                .h(46)
                .px(12)
                .gap(8)
                .items_center()
                .border(1, t.border)
                .children(|ui| {
                    let hover = id.map(|id| data.tree.candidate(id));
                    let item = hover.as_ref().or(data.selected.as_ref());
                    let path = item
                        .map(|i| &i.path)
                        .unwrap_or(&data.dir.trail.last().unwrap().path);
                    let r = ui.text(path).truncate().w_fill().text_sm().response();
                    ui.tooltip(&r, path);
                    if let Some(item) = item {
                        ui.text(bytes(item.size))
                            .tabular_nums(true)
                            .text_sm()
                            .muted();
                    } else {
                        ui.text(format!("{} 项", count(data.dir.count as u64)))
                            .text_sm()
                            .muted();
                    }
                    let id = data.selected.as_ref().map_or(data.dir.id, |c| c.id);
                    if ui
                        .button("定位")
                        .small()
                        .ghost()
                        .icon(Icon::FolderOpen)
                        .clicked()
                    {
                        *action = Action::Reveal(id);
                    }
                    if ui
                        .button("复制路径")
                        .small()
                        .ghost()
                        .icon(Icon::Copy)
                        .clicked()
                    {
                        *action = Action::Copy(id);
                    }
                });
        });
    });
}
