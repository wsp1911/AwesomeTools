use crate::{
    explorer::{Explorer, Nav},
    ui::{BG, INK},
};
use disksniffer_desktop::{
    format::{format_bytes, kind_style},
    layout::{AGGREGATED_ID, LaidOutRect, pick_cell_at},
};
use nsh_core::prelude::*;

fn rect(r: &LaidOutRect) -> Bounds<Points> {
    Bounds::new(point(px(r.x), px(r.y)), size(px(r.w), px(r.h)))
}

fn tile(mut p: Painter, r: &LaidOutRect, selected: bool) -> Painter {
    let tint = rgb(kind_style(&r.kind).1);
    let opacity = if r.subdivided {
        0.2
    } else if r.is_dir {
        0.32
    } else {
        0.46
    };
    p = p
        .fill_color(rgb(BG).blend(tint.opacity(opacity)))
        .fill_rect(r.x, r.y, r.w, r.h);
    if r.w > 34. && r.h >= 16. {
        let compact = r.subdivided || r.h < 54. || r.w < 96.;
        let inset = if compact { 4. } else { 8. };
        let (x, y) = (r.x + inset, r.y + if compact { 12. } else { 21. });
        let show_inline = compact && r.w > 155.;
        let width = r.w - 2. * inset - if show_inline { 64. } else { 0. };
        p = p
            .save()
            .begin_path()
            .rect(rect(r))
            .clip()
            .fill_color(rgb(INK))
            .font(if compact {
                "600 11px system-ui"
            } else {
                "600 14px system-ui"
            })
            .fill_text_max_width(&caption(&r.name, width, compact), x, y, px(width));
        if !compact || show_inline {
            let (sx, sy) = if compact {
                (r.x + r.w - 62., y)
            } else {
                (x, y + 19.)
            };
            p = p
                .font("12px system-ui")
                .fill_color(rgb(0xdde7f2))
                .fill_text(&format_bytes(r.size), sx, sy);
        }
        p = p.restore();
    }
    if selected {
        p = p.stroke_color(rgb(INK)).line_width(2.).stroke_rect(rect(r));
    }
    p
}

fn caption(name: &str, width: f32, compact: bool) -> String {
    let limit = (width / if compact { 6. } else { 8. }) as usize;
    let mut used = 0;
    for (i, c) in name.char_indices() {
        used += if c.is_ascii() { 1 } else { 2 };
        if used > limit {
            return format!("{}…", &name[..i]);
        }
    }
    name.to_owned()
}
// The index can already have folded a tail into a row before layout.
pub(crate) fn aggregate_parent(cell: &LaidOutRect) -> Option<u32> {
    (cell.id == AGGREGATED_ID || cell.aggregated).then_some(cell.parent_id)
}

pub fn treemap(app: Explorer, selected: Option<u32>) -> View {
    let dimensions = signal((0.0f32, 0.0f32));
    let hovered = signal(None::<usize>);
    let hit = move |pos: Point<Points>| {
        app.browser.with(|b| {
            let cells = b.report.as_mut()?.dir.cells(dimensions.get_untracked());
            let i = pick_cell_at(cells, pos.x.0, pos.y.0)?;
            let cell = &cells[i];
            Some((i, cell.id, aggregate_parent(cell)))
        })
    };
    // Keep the static map intact when only the pointer highlight moves.
    let map = canvas(move || {
        let dims = dimensions.get();
        app.browser.with(|b| {
            let mut p = Painter::new();
            if let Some(data) = b.report.as_mut() {
                for cell in data.dir.cells(dims) {
                    p = tile(p, cell, selected == Some(cell.id));
                }
            }
            p
        })
    })
    .flex_1()
    .pointer_events(PointerEvents::None);
    let highlight = canvas(move || {
        let dims = dimensions.get();
        let index = hovered.get();
        app.browser.with(|b| {
            let mut p = Painter::new();
            if let Some(data) = b.report.as_mut()
                && let Some(i) = index
                && let Some(r) = data.dir.cells(dims).get(i)
            {
                p = p
                    .fill_color(rgb(INK).opacity(0.09))
                    .fill_rect(r.x, r.y, r.w, r.h)
                    .stroke_color(rgb(INK))
                    .line_width(1.5)
                    .stroke_rect(rect(r));
            }
            p
        })
    })
    .absolute()
    .inset_0()
    .pointer_events(PointerEvents::None);
    view()
        .flex_1()
        .overflow_hidden()
        .cursor_pointer()
        .on_layout(move |bounds: &Bounds<Points>| {
            dimensions.set((bounds.size.width.0, bounds.size.height.0));
            hovered.set(None);
        })
        .on_mouse_move(move |e: &MouseEvent| {
            let cell = hit(e.position);
            hovered.set(cell.map(|t| t.0));
            app.hover
                .set(cell.map(|(_, id, parent)| parent.unwrap_or(id)));
        })
        .on_mouse_leave(move |_: &MouseEvent| {
            hovered.set(None);
            app.hover.set(None);
        })
        .on_press(move |e: &PressEvent| {
            if let Some((_, id, parent)) = hit(e.position) {
                app.go(parent.map_or(Nav::Enter(id), Nav::List));
            }
        })
        .on_context_menu(move |e: &ContextMenuEvent| {
            if let Some((_, id, None)) = hit(e.position) {
                app.menu(id, e.page_position);
            }
        })
        .child(map)
        .child(highlight)
}
