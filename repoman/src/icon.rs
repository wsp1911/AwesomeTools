//! The application icon, drawn from geometry instead of shipped as a bitmap.
//!
//! `rgba(size)` returns straight RGBA with the top row first. One source feeds the window
//! icon the program sets at startup, the Windows icon resource `build.rs` generates, and
//! the PNGs `examples/icon.rs` writes for the macOS bundle. The repository therefore holds
//! no binary icon.

/// The edge length, in pixels, of the icon handed to the window.
pub const SIZE: u32 = 256;

/// Samples per axis and pixel, so the rounded corners and the round dots stay smooth.
const SAMPLES: u8 = 4;

/// The tile gradient, top and bottom.
const SKY: [f32; 3] = [0.290, 0.549, 0.980];
const DEEP: [f32; 3] = [0.106, 0.290, 0.808];
/// The branch mark.
const MARK: [f32; 3] = [1.0, 1.0, 1.0];

/// The rounded square everything sits on: x0, y0, x1, y1 and the corner radius, all in
/// 0..1 of the edge.
const TILE: (f32, f32, f32, f32, f32) = (0.055, 0.055, 0.945, 0.945, 0.2);
/// Half the width of the strokes that draw the branch, and the radius of its commits.
const STROKE: f32 = 0.030;
const DOT: f32 = 0.072;

/// The three commits: two on the trunk and one on the branch.
const TRUNK_TOP: (f32, f32) = (0.36, 0.29);
const TRUNK_BOTTOM: (f32, f32) = (0.36, 0.71);
const BRANCH_TIP: (f32, f32) = (0.66, 0.47);

/// The icon at `size` × `size`: a blue tile with a white branch of three commits on it.
pub fn rgba(size: u32) -> Vec<u8> {
    let mut canvas = Canvas::new(size);
    canvas.fill(
        (TILE.0, TILE.1, TILE.2, TILE.3),
        |x, y| rounded_rect(x, y, TILE),
        |_, y| mix(SKY, DEEP, y),
    );
    // The trunk from the first commit to the last, then the branch out to its own commit.
    let trunk = (TRUNK_TOP.0, TRUNK_TOP.1, TRUNK_BOTTOM.0, TRUNK_BOTTOM.1);
    canvas.fill(
        (
            trunk.0 - STROKE,
            trunk.1 - STROKE,
            trunk.2 + STROKE,
            trunk.3 + STROKE,
        ),
        |x, y| segment(x, y, trunk.0, trunk.1, trunk.2, trunk.3, STROKE),
        |_, _| MARK,
    );
    let branch = (TRUNK_TOP.0, BRANCH_TIP.1, BRANCH_TIP.0, BRANCH_TIP.1);
    canvas.fill(
        (
            branch.0 - STROKE,
            branch.1 - STROKE,
            branch.2 + STROKE,
            branch.3 + STROKE,
        ),
        |x, y| segment(x, y, branch.0, branch.1, branch.2, branch.3, STROKE),
        |_, _| MARK,
    );
    for (x, y) in [TRUNK_TOP, TRUNK_BOTTOM, BRANCH_TIP] {
        canvas.fill(
            (x - DOT, y - DOT, x + DOT, y + DOT),
            |px, py| distance((px, py), (x, y)) <= DOT,
            |_, _| MARK,
        );
    }
    canvas.into_rgba()
}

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

    /// Paints `inside` with `color` over the pixels in `bounds`, antialiasing the edge by
    /// supersampling. Both the shape and the colour take 0..1 coordinates, so the result
    /// does not depend on the size.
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

    /// Source-over, in straight alpha: the tile is opaque but its corners are not, and the
    /// mark only covers part of the pixels it touches.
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
    // Clamping to the inner rectangle gives the nearest point of the shape's spine, so the
    // corners follow from its distance alone.
    let spine_x = x.clamp(x0 + radius, x1 - radius);
    let spine_y = y.clamp(y0 + radius, y1 - radius);
    distance((x, y), (spine_x, spine_y)) <= radius
}

/// Whether `(x, y)` is within `half` of the segment from `(ax, ay)` to `(bx, by)`, with
/// round caps.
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
    fn the_tile_is_blue_and_the_commits_are_white() {
        let [red, green, blue, _] = pixel(64, 32, 6);
        assert!(blue > red && blue > green, "tile {red} {green} {blue}");
        let [red, green, blue, alpha] = pixel(64, 23, 19);
        assert_eq!(alpha, 255, "the top commit is inside the tile");
        assert!(
            red > 200 && green > 200 && blue > 200,
            "commit {red} {green} {blue}"
        );
    }

    #[test]
    fn the_branch_leaves_the_trunk_between_the_commits() {
        // Halfway from the trunk to the branch tip, the line is white on blue.
        let [red, green, blue, _] = pixel(64, 32, 30);
        assert!(
            red > 200 && green > 200 && blue > 200,
            "line {red} {green} {blue}"
        );
        // Above the branch, on the trunk, it is the tile again.
        let [red, _, blue, _] = pixel(64, 23, 12);
        assert!(blue > red, "tile {red} {blue}");
    }

    #[test]
    fn the_window_icon_bitmap_is_accepted() {
        // The same call main.rs makes when it hands the icon to the window.
        assert!(cpui::Bitmap::from_rgba(SIZE, SIZE, rgba(SIZE)).is_some());
    }
}
