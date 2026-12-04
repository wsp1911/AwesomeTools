//! Writes the icon out as PNGs: a target/Payroll.iconset/ folder in the layout macOS
//! wants for `iconutil`, plus target/icon.png so the drawing can be looked at without a
//! bundle.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

use payroll::icon;

/// The files an .iconset holds: points, scale and the name Apple expects.
const FILES: [(u32, u32, &str); 10] = [
    (16, 1, "icon_16x16.png"),
    (16, 2, "icon_16x16@2x.png"),
    (32, 1, "icon_32x32.png"),
    (32, 2, "icon_32x32@2x.png"),
    (128, 1, "icon_128x128.png"),
    (128, 2, "icon_128x128@2x.png"),
    (256, 1, "icon_256x256.png"),
    (256, 2, "icon_256x256@2x.png"),
    (512, 1, "icon_512x512.png"),
    (512, 2, "icon_512x512@2x.png"),
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // iconutil only accepts a directory whose name ends in ".iconset".
    let dir = Path::new("target/Payroll.iconset");
    fs::create_dir_all(dir)?;

    // Two files share a pixel size when one is the @2x of the other's neighbour.
    let mut drawn: HashMap<u32, Vec<u8>> = HashMap::new();
    for (points, scale, name) in FILES {
        let pixels = points * scale;
        let rgba = match drawn.get(&pixels) {
            Some(rgba) => rgba.clone(),
            None => icon::rgba(pixels),
        };
        write_png(&dir.join(name), pixels, &rgba)?;
        drawn.entry(pixels).or_insert(rgba);
    }

    let preview = icon::rgba(512);
    write_png(Path::new("target/icon.png"), 512, &preview)?;
    println!(
        "wrote target/Payroll.iconset ({} files) and target/icon.png",
        FILES.len()
    );
    Ok(())
}

/// Encodes one square of straight RGBA as a PNG.
fn write_png(path: &Path, size: u32, rgba: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let file = File::create(path)?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), size, size);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;
    Ok(())
}
