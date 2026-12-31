use std::{env, fs, path::PathBuf};

use image::codecs::ico::{IcoEncoder, IcoFrame};
use resvg::{tiny_skia, usvg};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS")? != "windows" {
        return Ok(());
    }

    println!("cargo:rerun-if-changed=../filedeck/assets/filedeck.svg");
    let svg = fs::read("../filedeck/assets/filedeck.svg")?;
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default())?;
    // Fit the artwork including its shadow, leaving 0.5% clearance on each side.
    let bounds = tree.root().abs_stroke_bounding_box();
    let extent = bounds.width().max(bounds.height());
    let center_x = bounds.x() + bounds.width() / 2.0;
    let center_y = bounds.y() + bounds.height() / 2.0;
    let mut frames = Vec::new();
    for size in [16, 20, 24, 32, 40, 48, 64, 96, 128, 256] {
        let mut pixels = tiny_skia::Pixmap::new(size, size).expect("valid icon size");
        let half = size as f32 / 2.0;
        let scale = size as f32 * 0.99 / extent;
        let transform = tiny_skia::Transform::from_scale(scale, scale)
            .post_translate(half - center_x * scale, half - center_y * scale);
        resvg::render(&tree, transform, &mut pixels.as_mut());
        frames.push(IcoFrame::with_encoded(
            pixels.encode_png()?,
            size,
            size,
            image::ExtendedColorType::Rgba8,
        )?);
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let icon = fs::File::create(out.join("filedeck.ico"))?;
    IcoEncoder::new(icon).encode_images(&frames)?;

    // Use resource ID 1 for the executable icon, also loaded by GPUI.
    let script = out.join("filedeck.rc");
    fs::write(&script, "1 ICON \"filedeck.ico\"\n")?;
    embed_resource::compile(&script, embed_resource::ParamsIncludeDirs([&out]))
        .manifest_required()
        .expect("embed the FileDeck application icon");
    Ok(())
}
