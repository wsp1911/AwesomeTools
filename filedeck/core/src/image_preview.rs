use image::{DynamicImage, ImageDecoder, ImageError, ImageReader, Limits, RgbaImage};
use resvg::{tiny_skia, usvg};
use rust_i18n::t;
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    sync::LazyLock,
};

const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_EDGE: u32 = 1536;

pub fn supported(extension: &str) -> bool {
    [
        "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "ico", "svg",
    ]
    .iter()
    .any(|ext| extension.eq_ignore_ascii_case(ext))
}

fn too_large() -> io::Error {
    io::Error::other(t!("preview.image_too_large"))
}

fn invalid_image() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, t!("preview.invalid_image"))
}

pub fn load(path: &Path, file_bytes: u64) -> io::Result<RgbaImage> {
    load_sized(path, file_bytes, MAX_EDGE)
}

pub fn load_sized(path: &Path, file_bytes: u64, max_edge: u32) -> io::Result<RgbaImage> {
    if file_bytes > MAX_FILE_BYTES {
        return Err(too_large());
    }
    let pixels = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
    {
        svg(path, max_edge)?
    } else {
        raster(ImageReader::open(path)?, max_edge).map_err(|error| match error {
            ImageError::Limits(_) => too_large(),
            ImageError::IoError(err) => err,
            _ => invalid_image(),
        })?
    };
    Ok(pixels)
}

fn raster(
    mut reader: ImageReader<io::BufReader<File>>,
    max_edge: u32,
) -> image::ImageResult<RgbaImage> {
    let mut limits = Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder()?;
    limits.reserve(decoder.total_bytes())?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    if image.width().max(image.height()) > max_edge {
        image = image.thumbnail(max_edge, max_edge);
    }
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

fn svg(path: &Path, max_edge: u32) -> io::Result<RgbaImage> {
    static OPTIONS: LazyLock<usvg::Options> = LazyLock::new(|| {
        let mut options = usvg::Options::default();
        options.fontdb_mut().load_system_fonts();
        options.image_href_resolver.resolve_string = Box::new(|_, _| None);
        options
    });
    let mut source = String::new();
    File::open(path)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_string(&mut source)?;
    if source.len() as u64 > MAX_FILE_BYTES {
        return Err(too_large());
    }
    let tree = usvg::Tree::from_str(&source, &OPTIONS).map_err(|_| invalid_image())?;
    let size = tree.size();
    let scale = max_edge as f32 / size.width().max(size.height());
    let width = (size.width() * scale).round().max(1.) as u32;
    let height = (size.height() * scale).round().max(1.) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).ok_or_else(invalid_image)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut pixels = RgbaImage::from_raw(width, height, pixmap.take()).ok_or_else(invalid_image)?;
    unpremultiply(&mut pixels);
    Ok(pixels)
}

/// Convert premultiplied RGBA from system graphics and SVGs to straight RGBA.
pub(crate) fn unpremultiply(pixels: &mut RgbaImage) {
    for pixel in pixels.pixels_mut() {
        let alpha = pixel[3];
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel.0[..3] {
                *channel = (u16::from(*channel) * 255 / u16::from(alpha)).min(255) as u8;
            }
        }
    }
}
