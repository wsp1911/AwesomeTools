//! The application icon, drawn from geometry instead of shipped as a bitmap.
//!
//! `rgba(size)` returns straight RGBA with the top row first. One source feeds three
//! places: the window icon the program sets at startup, the Windows icon resource
//! `build.rs` generates, and the PNGs `examples/icon.rs` writes for the macOS bundle.
//! The repository therefore holds no binary icon.

/// The edge length, in pixels, of the icon handed to the window.
pub const SIZE: u32 = 256;

/// Samples per axis and pixel. 4 × 4 keeps the rounded corners and the strokes smooth
/// without costing much, even at 1024 px.
const SAMPLES: u8 = 4;

/// The tile gradient, top and bottom.
const SKY: [f32; 3] = [0.294, 0.545, 0.984];
const DEEP: [f32; 3] = [0.114, 0.306, 0.847];
/// The coin, and the ink of the ¥ cut into it.
const COIN: [f32; 3] = [1.0, 1.0, 1.0];
const INK: [f32; 3] = [0.145, 0.388, 0.922];

/// The rounded square everything sits on, inset from the edges the way a desktop icon
/// is: x0, y0, x1, y1 and the corner radius, all in 0..1 of the edge.
const TILE: (f32, f32, f32, f32, f32) = (0.055, 0.055, 0.945, 0.945, 0.2);
/// The coin, centred on the tile.
const CENTRE: (f32, f32) = (0.5, 0.5);
const RADIUS: f32 = 0.305;
/// Half the width of the strokes that draw the ¥, and of the two bars across it.
const STROKE: f32 = 0.0375;
const BAR: f32 = 0.026;

/// The icon at `size` × `size`: a blue tile, a white coin on it and a ¥ on the coin.
pub fn rgba(size: u32) -> Vec<u8> {
    let mut canvas = Canvas::new(size);
    canvas.fill(
        TILE_BOUNDS,
        |x, y| rounded_rect(x, y, TILE),
        |_, y| mix(SKY, DEEP, y),
    );
    canvas.fill(
        (
            CENTRE.0 - RADIUS,
            CENTRE.1 - RADIUS,
            CENTRE.0 + RADIUS,
            CENTRE.1 + RADIUS,
        ),
        |x, y| distance((x, y), CENTRE) <= RADIUS,
        |_, _| COIN,
    );
    // The ¥: the stem, the two arms that meet it, and the two bars across it.
    let stem: (f32, f32, f32, f32) = (0.5, 0.455, 0.5, 0.695);
    let left: (f32, f32, f32, f32) = (0.365, 0.355, 0.5, 0.475);
    let right: (f32, f32, f32, f32) = (0.635, 0.355, 0.5, 0.475);
    for (ax, ay, bx, by) in [stem, left, right] {
        canvas.fill(
            (
                ax.min(bx) - STROKE,
                ay.min(by) - STROKE,
                ax.max(bx) + STROKE,
                ay.max(by) + STROKE,
            ),
            |x, y| segment(x, y, ax, ay, bx, by, STROKE),
            |_, _| INK,
        );
    }
    for centre in [0.508, 0.59] {
        let bar = (0.383, centre - BAR, 0.617, centre + BAR, BAR);
        canvas.fill(
            (bar.0, bar.1, bar.2, bar.3),
            |x, y| rounded_rect(x, y, bar),
            |_, _| INK,
        );
    }
    canvas.into_rgba()
}

/// The tile as a paint bound, so the gradient is only evaluated where it is drawn.
const TILE_BOUNDS: (f32, f32, f32, f32) = (TILE.0, TILE.1, TILE.2, TILE.3);

/// A straight-alpha canvas the shapes are painted onto, one at a time.
struct Canvas {
    size: u32,
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(size: u32) -> Canvas {
        Canvas {
            size,
            pixels: vec![[0.0; 4]; (size * size) as usize],
        }
    }

    /// Paints `inside` with `color` over the pixels in `bounds`, antialiasing the edge
    /// by supersampling. Both the shape and the colour take 0..1 coordinates, so the
    /// result does not depend on the size.
    fn fill(
        &mut self,
        bounds: (f32, f32, f32, f32),
        inside: impl Fn(f32, f32) -> bool,
        color: impl Fn(f32, f32) -> [f32; 3],
    ) {
        if self.size == 0 {
            return;
        }
        let edge = self.size as f32;
        let last = self.size - 1;
        let pixel = |at: f32| (at.clamp(0.0, 1.0) * edge) as u32;
        let (x0, y0) = (pixel(bounds.0), pixel(bounds.1));
        let (x1, y1) = (pixel(bounds.2).min(last), pixel(bounds.3).min(last));

        for y in y0..=y1 {
            for x in x0..=x1 {
                let covered = coverage(&inside, x, y, edge);
                if covered == 0.0 {
                    continue;
                }
                let tint = color((x as f32 + 0.5) / edge, (y as f32 + 0.5) / edge);
                self.blend(x, y, tint, covered);
            }
        }
    }

    /// Source-over, in straight alpha: the tile is opaque but its corners are not, and
    /// the coin and the ¥ only cover part of the pixels they touch.
    fn blend(&mut self, x: u32, y: u32, tint: [f32; 3], source: f32) {
        let pixel = &mut self.pixels[(y * self.size + x) as usize];
        let under = pixel[3] * (1.0 - source);
        let alpha = source + under;
        if alpha <= 0.0 {
            return;
        }
        for channel in 0..3 {
            pixel[channel] = (tint[channel] * source + pixel[channel] * under) / alpha;
        }
        pixel[3] = alpha;
    }

    fn into_rgba(self) -> Vec<u8> {
        let Canvas { pixels, .. } = self;
        let mut out = Vec::with_capacity(pixels.len() * 4);
        for [red, green, blue, alpha] in pixels {
            out.extend_from_slice(&[channel(red), channel(green), channel(blue), channel(alpha)]);
        }
        out
    }
}

/// How much of pixel `(x, y)` the shape covers, as 0..1.
fn coverage(inside: &impl Fn(f32, f32) -> bool, x: u32, y: u32, edge: f32) -> f32 {
    let step = 1.0 / f32::from(SAMPLES);
    let mut hits = 0;
    for sy in 0..SAMPLES {
        for sx in 0..SAMPLES {
            let px = (x as f32 + (f32::from(sx) + 0.5) * step) / edge;
            let py = (y as f32 + (f32::from(sy) + 0.5) * step) / edge;
            hits += u8::from(inside(px, py));
        }
    }
    f32::from(hits) / f32::from(SAMPLES * SAMPLES)
}

/// A straight-alpha channel as a byte.
fn channel(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// `top` at `t` = 0 and `bottom` at `t` = 1.
fn mix(top: [f32; 3], bottom: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|channel| top[channel] + (bottom[channel] - top[channel]) * t)
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// Whether `(x, y)` is inside the rounded rectangle `rect`: x0, y0, x1, y1, radius.
fn rounded_rect(x: f32, y: f32, rect: (f32, f32, f32, f32, f32)) -> bool {
    let (x0, y0, x1, y1, radius) = rect;
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    // Clamping to the inner rectangle gives the nearest point of the shape's spine, so
    // the corners follow from its distance alone.
    let spine_x = x.clamp(x0 + radius, x1 - radius);
    let spine_y = y.clamp(y0 + radius, y1 - radius);
    distance((x, y), (spine_x, spine_y)) <= radius
}

/// Whether `(x, y)` is within `half` of the segment from `(ax, ay)` to `(bx, by)`. The
/// caps are round, which is what the strokes of the ¥ want.
fn segment(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32, half: f32) -> bool {
    let (dx, dy) = (bx - ax, by - ay);
    let length = dx * dx + dy * dy;
    let t = if length == 0.0 {
        0.0
    } else {
        (((x - ax) * dx + (y - ay) * dy) / length).clamp(0.0, 1.0)
    };
    distance((x, y), (ax + t * dx, ay + t * dy)) <= half
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pixel `(x, y)` of the icon at `size`, as RGBA.
    fn pixel(size: u32, x: u32, y: u32) -> [u8; 4] {
        let rgba = rgba(size);
        assert_eq!(rgba.len(), (size * size * 4) as usize);
        let start = ((y * size + x) * 4) as usize;
        [
            rgba[start],
            rgba[start + 1],
            rgba[start + 2],
            rgba[start + 3],
        ]
    }

    #[test]
    fn sizes_match_the_pixels_asked_for() {
        for size in [1, 16, 64, 256] {
            assert_eq!(rgba(size).len(), (size * size * 4) as usize, "size {size}");
        }
    }

    #[test]
    fn the_corners_are_clear_and_the_tile_is_opaque() {
        let [_, _, _, corner] = pixel(64, 0, 0);
        assert_eq!(corner, 0, "the inset tile leaves the corners clear");
        let [_, _, _, bottom] = pixel(64, 63, 63);
        assert_eq!(bottom, 0);
        let [_, _, _, top] = pixel(64, 32, 4);
        assert_eq!(top, 255, "the tile reaches its own bounds");
    }

    #[test]
    fn the_tile_is_blue_and_the_coin_white() {
        let [red, green, blue, _] = pixel(64, 32, 6);
        assert!(blue > red && blue > green, "tile {red} {green} {blue}");
        // Inside the coin, left of the ¥.
        let [red, green, blue, alpha] = pixel(64, 16, 32);
        assert_eq!(alpha, 255);
        assert!(
            red > 240 && green > 240 && blue > 240,
            "coin {red} {green} {blue}"
        );
    }

    #[test]
    fn the_window_icon_bitmap_is_accepted() {
        // The same call main.rs makes when it hands the icon to the window.
        assert!(cpui::Bitmap::from_rgba(SIZE, SIZE, rgba(SIZE)).is_some());
    }

    #[test]
    fn the_mark_is_darker_than_the_coin() {
        // The middle bar of the ¥ runs across the centre of the coin.
        let [red, green, blue, _] = pixel(64, 32, 33);
        assert!(blue > 150 && red < 120, "mark {red} {green} {blue}");
    }
}
