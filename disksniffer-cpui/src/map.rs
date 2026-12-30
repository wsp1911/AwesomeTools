use crate::{Action, Report, context_menu};
use cpui::{Color, CursorIcon, Font, IconName, Painter, Rect, Sizing, Ui};
use disksniffer_core::tree::NULL;
use disksniffer_desktop::{
    format::format_bytes,
    layout::{LaidOutRect, pick_cell_at},
};

pub fn kind(key: &str) -> (&'static str, Color) {
    let (label, hex) = disksniffer_desktop::format::kind_style(key);
    (label, Color::hex(hex))
}

fn caption(p: &mut Painter<'_>, font: Font, pos: (f32, f32), name: &str, width: f32) {
    let ink = p.theme().foreground;
    if p.measure(font, name) <= width {
        p.text(font, pos, name, ink);
    } else if width >= 24. {
        let mut prefix = String::new();
        for c in name.chars() {
            prefix.push(c);
            if p.measure(font, &prefix) > width - 16. {
                prefix.pop();
                break;
            }
        }
        prefix.push('…');
        p.text(font, pos, prefix, ink);
    }
}

fn tile(p: &mut Painter<'_>, r: &LaidOutRect, active: bool) {
    let color = kind(&r.kind).1;
    let bg = p.theme().background;
    let ink = p.theme().foreground;
    let intensity = if r.subdivided {
        0.24
    } else if r.is_dir {
        0.34
    } else {
        0.48
    };
    let fill = bg.mix(color, intensity + if active { 0.10 } else { 0. });
    let rect = Rect::new(r.x, r.y, r.w, r.h);
    if active && r.w.min(r.h) > 5. {
        p.rounded(rect, 4., ink);
        p.rounded(
            Rect::new(r.x + 1.5, r.y + 1.5, r.w - 3., r.h - 3.),
            3.,
            fill,
        );
    } else {
        p.rounded(rect, 3., fill);
    }
    if r.h < 16. || r.w < 36. {
        return;
    }
    let header = r.subdivided || r.h < 50. || r.w < 96.;
    let font = Font::ui(if header { 11. } else { 14. }).bold();
    let pad = if header { 4. } else { 10. };
    let mut x = r.x + pad;
    let y = r.y + if header { 1. } else { pad };
    if r.is_dir && r.w > 68. {
        let size = if header { 12. } else { 16. };
        p.icon(IconName::Folder, Rect::new(x, y + 1., size, size), color);
        x += size + 4.;
    }
    let mut width = r.x + r.w - x - pad;
    let bytes = format_bytes(r.size);
    let font_size = Font::ui(if header { 11. } else { 12. });
    let measure = p.measure(font_size, &bytes);
    if header && width > measure + 72. {
        width -= measure + 10.;
        p.text(font_size, (r.x + r.w - pad - measure, y), bytes, ink);
    } else if !header && r.w > measure + 20. {
        p.text(font_size, (r.x + pad, y + 21.), bytes, ink);
    }
    caption(p, font, (x, y), &r.name, width);
}

pub fn draw(ui: &mut Ui<'_>, data: &mut Report, action: &mut Action) -> Option<u32> {
    let pointer = ui.pointer();
    let mut target = None;
    let selected = data.selected.as_ref().map(|item| item.id);
    let canvas = ui
        .canvas(Sizing::FILL, Sizing::FILL)
        .track_pointer()
        .aria_label("磁盘占用树图")
        .paint(|p| {
            let cells = data.dir.cells(p.size());
            let response = p.response();
            let rect = response.rect();
            let hovered = pointer
                .filter(|_| response.hovered())
                .and_then(|(x, y)| pick_cell_at(cells, x - rect.x, y - rect.y));
            for (i, r) in cells.iter().enumerate() {
                tile(p, r, Some(i) == hovered || selected == Some(r.id));
            }
            target = hovered.map(|i| (cells[i].id, cells[i].parent_id));
        });
    if let Some((id, parent)) = target {
        ui.set_cursor(CursorIcon::Pointer);
        if id == NULL {
            if canvas.secondary_clicked() {
                data.selected = None;
            }
            ui.tooltip(&canvas, "在列表中查看全部子项");
            if canvas.clicked() {
                *action = Action::List(parent);
            }
        } else if canvas.clicked() {
            *action = Action::Enter(id);
        } else if canvas.secondary_clicked() {
            data.selected = Some(data.tree.candidate(id));
        }
    } else if canvas.secondary_clicked() {
        data.selected = None;
    }
    if let Some(item) = &data.selected {
        context_menu(ui, &canvas, item.id, item.is_dir, action);
    }
    target.map(|t| t.0).filter(|&id| id != NULL)
}
