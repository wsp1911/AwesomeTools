use chrono::{DateTime, Local};
use rust_i18n::t;
use std::{
    cmp::Ordering,
    ffi::OsStr,
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

pub fn label(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    sort_name: String,
    pub dir: bool,
    pub extension: Option<String>,
    pub modified: Option<SystemTime>,
    pub size: Option<u64>,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub enum Column {
    #[default]
    Name,
    Kind,
    Modified,
    Size,
}

#[derive(Clone, Copy, Default)]
pub struct Sort {
    pub column: Column,
    pub reverse: bool,
}

impl Sort {
    pub fn choose(&mut self, column: Column) {
        self.reverse = if self.column == column {
            !self.reverse
        } else {
            matches!(column, Column::Modified | Column::Size)
        };
        self.column = column;
    }

    pub fn apply(self, entries: &mut [Entry]) {
        entries.sort_unstable_by(|a, b| {
            b.dir.cmp(&a.dir).then_with(|| {
                let order = match self.column {
                    Column::Name => Ordering::Equal,
                    Column::Kind => a.extension.cmp(&b.extension),
                    Column::Modified => a.modified.cmp(&b.modified),
                    Column::Size => a.size.cmp(&b.size),
                }
                .then_with(|| a.sort_name.cmp(&b.sort_name))
                .then_with(|| a.path.cmp(&b.path));
                if self.reverse { order.reverse() } else { order }
            })
        });
    }
}

pub fn list(path: &Path, sort: Sort) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in fs::read_dir(path)? {
        let item = item?;
        let path = item.path();
        let meta = fs::metadata(&path).ok();
        let dir = meta.as_ref().is_some_and(|m| m.is_dir());
        let extension = path
            .extension()
            .filter(|ext| !dir && !ext.is_empty())
            .map(|ext| ext.to_string_lossy().to_uppercase());
        let name = label(&path);
        entries.push(Entry {
            sort_name: name.to_lowercase(),
            name,
            path,
            dir,
            extension,
            size: meta.as_ref().filter(|m| m.is_file()).map(|m| m.len()),
            modified: meta.and_then(|m| m.modified().ok()),
        });
    }
    sort.apply(&mut entries);
    Ok(entries)
}

pub fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if value < 1024. || unit == "TiB" {
            return if unit == "B" {
                format!("{bytes} B")
            } else {
                format!("{value:.1} {unit}")
            };
        }
        value /= 1024.;
    }
    unreachable!()
}

pub fn modified(time: SystemTime) -> (String, usize, String) {
    let seconds = time.elapsed().map(|d| d.as_secs()).unwrap_or(0);
    let (age, tone) = match seconds {
        0..60 => (t!("age.now").into(), 0),
        60..3600 => (t!("age.minutes", n = seconds / 60).into_owned(), 0),
        3600..86400 => (t!("age.hours", n = seconds / 3600).into_owned(), 1),
        86400..604800 => (t!("age.days", n = seconds / 86400).into_owned(), 2),
        604800..2592000 => (t!("age.days", n = seconds / 86400).into_owned(), 3),
        2592000..31536000 => (t!("age.months", n = seconds / 2592000).into_owned(), 4),
        _ => (t!("age.years", n = seconds / 31536000).into_owned(), 5),
    };
    (
        age,
        tone,
        DateTime::<Local>::from(time)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
    )
}

pub enum Preview {
    Folder(Vec<(String, bool)>, bool),
    Text(String, bool),
    Image(std::sync::Arc<gpui_kit::RenderImage>),
    Unsupported,
}

pub fn preview(path: &Path) -> io::Result<Preview> {
    let meta = fs::metadata(path)?;
    if meta.is_dir() {
        let mut children = Vec::new();
        let mut iter = fs::read_dir(path)?;
        for item in iter.by_ref().take(32) {
            let item = item?;
            children.push((
                item.file_name().to_string_lossy().into_owned(),
                item.file_type()?.is_dir(),
            ));
        }
        children.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        return Ok(Preview::Folder(children, iter.next().is_some()));
    }
    if !meta.is_file() {
        return Ok(Preview::Unsupported);
    }
    if let Some(ext) = path.extension().and_then(OsStr::to_str)
        && crate::image_preview::supported(ext)
    {
        return crate::image_preview::load(path, meta.len()).map(Preview::Image);
    }
    const LIMIT: usize = 16 * 1024;
    let mut bytes = Vec::new();
    File::open(path)?
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)?;
    let clipped = bytes.len() > LIMIT;
    bytes.truncate(LIMIT);
    if bytes.contains(&0) {
        return Ok(Preview::Unsupported);
    }
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(e) if clipped && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap()
        }
        Err(_) => return Ok(Preview::Unsupported),
    };
    if text.chars().any(|c| c.is_control() && !c.is_whitespace()) {
        return Ok(Preview::Unsupported);
    }
    Ok(Preview::Text(text.to_owned(), clipped))
}

pub fn child_path(parent: &Path, name: &str) -> io::Result<PathBuf> {
    let mut components = Path::new(name).components();
    if let (Some(Component::Normal(part)), None) = (components.next(), components.next())
        && part == OsStr::new(name)
    {
        return Ok(parent.join(part));
    }
    Err(io::Error::other(t!("error.file_name")))
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(from)?;
    if meta.is_symlink() {
        let target = fs::read_link(from)?;
        #[cfg(unix)]
        return std::os::unix::fs::symlink(target, to);
        #[cfg(windows)]
        {
            use std::os::windows::fs::{FileTypeExt, symlink_dir, symlink_file};
            return if meta.file_type().is_symlink_dir() {
                symlink_dir(target, to)
            } else {
                symlink_file(target, to)
            };
        }
    }
    if meta.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        fs::set_permissions(to, meta.permissions())?;
    } else if meta.is_file() {
        fs::copy(from, to)?;
    } else {
        return Err(io::Error::other(t!("error.special_file")));
    }
    Ok(())
}

pub fn paste(from: &Path, dest: &Path) -> io::Result<()> {
    let name = from
        .file_name()
        .ok_or_else(|| io::Error::other(t!("error.volume")))?;
    let target = dest.join(name);
    if target.symlink_metadata().is_ok() {
        return Err(io::Error::other(
            t!("error.target_exists", path = target.display()).into_owned(),
        ));
    }
    if from.symlink_metadata()?.is_dir() && dest.canonicalize()?.starts_with(from.canonicalize()?) {
        return Err(io::Error::other(t!("error.copy_into_self")));
    }
    let staging = tempfile::Builder::new()
        .prefix(".filedeck-copy-")
        .tempdir_in(dest)?;
    let staged = staging.path().join("item");
    copy_tree(from, &staged)?;
    renamore::rename_exclusive(staged, target)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copy_protects_source_descendants_and_existing_files() {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("src");
        let dst = temp.path().join("dst");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        fs::write(src.join("a"), "first").unwrap();
        assert!(paste(&src, &src).is_err());
        paste(&src, &dst).unwrap();
        fs::write(src.join("a"), "updated").unwrap();
        assert!(paste(&src, &dst).is_err());
        assert_eq!(fs::read(dst.join("src/a")).unwrap(), b"first");
        assert!(child_path(&dst, "../escape").is_err());
    }

    #[test]
    fn raster_preview_scales_to_fit_and_preserves_color_and_alpha() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.PNG");
        image::RgbaImage::from_pixel(2048, 128, image::Rgba([255, 0, 0, 128]))
            .save(&path)
            .unwrap();
        let Preview::Image(image) = preview(&path).unwrap() else {
            panic!("expected image preview");
        };
        let size = image.size(0);
        assert_eq!((size.width.0, size.height.0), (1536, 96));
        assert_eq!(&image.as_bytes(0).unwrap()[..4], &[0, 0, 255, 128]);
    }

    #[test]
    fn svg_previews_as_an_image_with_its_original_aspect_ratio() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("art.svg");
        fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 1"><rect width="2" height="1" fill="red"/></svg>"#).unwrap();
        let Preview::Image(image) = preview(&path).unwrap() else {
            panic!("expected SVG preview");
        };
        assert_eq!(image.size(0).width.0, 2 * image.size(0).height.0);
        assert_eq!(&image.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
    }

    #[test]
    fn invalid_or_oversized_images_report_errors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo.jpg");
        fs::write(&path, "broken image").unwrap();
        assert!(preview(&path).is_err());

        let path = dir.path().join("large.png");
        image::RgbaImage::new(1, 1).save(&path).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(64 * 1024 * 1024 + 1)
            .unwrap();
        assert!(preview(&path).is_err());
    }

    #[test]
    fn preview_utf8_cut_at_limit_and_binary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data");
        fs::write(&path, "文".repeat(6000)).unwrap();
        assert!(matches!(preview(&path).unwrap(), Preview::Text(_, true)));
        fs::write(&path, [1, 0, 2]).unwrap();
        assert!(matches!(preview(&path).unwrap(), Preview::Unsupported));
    }
}
