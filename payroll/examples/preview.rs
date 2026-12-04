//! Renders the window offscreen to target/preview.png, so the layout can be checked
//! without a display.

use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

use cpui::{Context, Offscreen, Theme};
use payroll::app::Payroll;
use payroll::format::month_index;
use payroll::model::{Draft, Store};

/// The month the sample data ends at, and how many months it covers.
const END: &str = "2026-12";
const MONTHS: i64 = 14;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut store = Store::new();
    let end = month_index(END).expect("a month");
    for offset in (0..MONTHS).rev() {
        let month = payroll::format::month_from_index(end - offset);
        let bonus = month.ends_with("-12");
        let gross = 3_000_000 + (offset % 4) * 25_000 + if bonus { 4_000_000 } else { 0 };
        let social = gross * 22 / 100;
        let tax = gross * 9 / 100;
        store
            .save(Draft {
                id: None,
                month,
                gross,
                social,
                tax,
                net: gross - social - tax,
                note: if bonus {
                    "含年终奖".to_string()
                } else {
                    String::new()
                },
            })
            .expect("sample record");
    }
    store.window = 12;

    let storage = PathBuf::from("/tmp/payroll-preview/payslips.json");
    for (name, theme) in [("light", Theme::light()), ("dark", Theme::dark())] {
        for (state, data) in [("", store.clone()), ("-empty", Store::new())] {
            let mut app = Payroll::from_store(data, storage.clone());
            let mut target = Offscreen::new(1080.0, 780.0, 2.0)?;
            let mut context = Context::new(theme);
            for _ in 0..3 {
                context.frame(&mut target, &mut app);
            }
            write_png(
                &format!("target/preview-{name}{state}.png"),
                target.snapshot(),
            )?;
        }
    }
    Ok(())
}

fn write_png(path: &str, snapshot: &cpui::Snapshot) -> Result<(), Box<dyn std::error::Error>> {
    let file = File::create(path)?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), snapshot.width, snapshot.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;

    let mut data = Vec::with_capacity((snapshot.width * snapshot.height * 4) as usize);
    for pixel in &snapshot.pixels {
        data.push((pixel >> 16) as u8);
        data.push((pixel >> 8) as u8);
        data.push(*pixel as u8);
        data.push((pixel >> 24) as u8);
    }
    writer.write_image_data(&data)?;
    Ok(())
}
