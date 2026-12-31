use chrono::{DateTime, Datelike, Local, NaiveDateTime};
use rust_i18n::t;
use serde::{Deserialize, Serialize};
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
    pub unavailable: bool,
    pub extension: Option<String>,
    pub modified: Option<SystemTime>,
    pub size: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Column {
    #[default]
    Name,
    Kind,
    Modified,
    Size,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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

impl Entry {
    fn from_path(path: PathBuf) -> Self {
        let name = label(&path);
        let meta = fs::metadata(&path).ok();
        let dir = meta.as_ref().is_some_and(|m| m.is_dir());
        let extension = path
            .extension()
            .filter(|ext| !dir && !ext.is_empty())
            .map(|ext| ext.to_string_lossy().to_uppercase());
        Self {
            sort_name: name.to_lowercase(),
            name,
            path,
            dir,
            unavailable: meta.is_none(),
            extension,
            size: meta.as_ref().filter(|m| m.is_file()).map(|m| m.len()),
            modified: meta.and_then(|m| m.modified().ok()),
        }
    }
}

pub fn list(path: &Path, sort: Sort) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in fs::read_dir(path)? {
        entries.push(Entry::from_path(item?.path()));
    }
    sort.apply(&mut entries);
    Ok(entries)
}

pub fn tagged(paths: Vec<PathBuf>, sort: Sort) -> Vec<Entry> {
    let mut entries: Vec<_> = paths.into_iter().map(Entry::from_path).collect();
    sort.apply(&mut entries);
    entries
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

pub fn full_date(time: SystemTime) -> String {
    DateTime::<Local>::from(time)
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

pub fn list_date(local: NaiveDateTime, current_year: i32) -> String {
    let format = if local.year() == current_year {
        "%m-%d %H:%M"
    } else {
        "%Y-%m-%d %H:%M"
    };
    local.format(format).to_string()
}

pub fn age(time: SystemTime) -> (String, usize) {
    let seconds = time.elapsed().map(|d| d.as_secs()).unwrap_or(0);
    match seconds {
        0..60 => (t!("age.now").into(), 0),
        60..3600 => (t!("age.minutes", n = seconds / 60).into_owned(), 0),
        3600..86400 => (t!("age.hours", n = seconds / 3600).into_owned(), 1),
        86400..604800 => (t!("age.days", n = seconds / 86400).into_owned(), 2),
        604800..2592000 => (t!("age.days", n = seconds / 86400).into_owned(), 3),
        2592000..31536000 => (t!("age.months", n = seconds / 2592000).into_owned(), 4),
        _ => (t!("age.years", n = seconds / 31536000).into_owned(), 5),
    }
}

pub enum Preview<I = image::RgbaImage> {
    Folder(Vec<(String, bool)>, bool),
    Text(String, bool),
    Image(I),
    Unsupported,
}

impl<I> Preview<I> {
    pub fn map_image<T>(self, convert: impl FnOnce(I) -> T) -> Preview<T> {
        match self {
            Self::Image(image) => Preview::Image(convert(image)),
            Self::Text(text, more) => Preview::Text(text, more),
            Self::Folder(children, more) => Preview::Folder(children, more),
            Self::Unsupported => Preview::Unsupported,
        }
    }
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
        // Two source names can collide on a case-insensitive destination. Avoid
        // overwriting a staged sibling or following a link created earlier.
        if to.symlink_metadata().is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::copy(from, to)?;
    } else {
        return Err(io::Error::other(t!("error.special_file")));
    }
    Ok(())
}

fn stage_copy(from: &Path, dest: &Path) -> io::Result<(tempfile::TempDir, PathBuf)> {
    let staging = tempfile::Builder::new()
        .prefix(".filedeck-copy-")
        .tempdir_in(dest)?;
    let staged = staging.path().join("item");
    copy_tree(from, &staged)?;
    Ok((staging, staged))
}

// Check the entire group before the first rename. A missing source is an
// individual failure, just like a name conflict, and is handled by move_entry.
pub fn check_move_destination(paths: &[PathBuf], dest: &Path) -> io::Result<()> {
    let dest = dest.canonicalize()?;
    let mut parents = std::collections::HashSet::new();
    for path in paths {
        if let Some(parent) = path.parent()
            && parents.insert(parent)
            && parent.canonicalize().is_ok_and(|p| p == dest)
        {
            return Err(io::Error::other(t!("error.move_same_folder")));
        }
        // Move a symlink as an entry, without following its target.
        if path.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            check_directory_move(path, &dest)?;
        }
    }
    Ok(())
}

fn check_directory_move(from: &Path, resolved_dest: &Path) -> io::Result<()> {
    if resolved_dest.starts_with(from.canonicalize()?) {
        return Err(io::Error::other(t!("error.move_into_self")));
    }
    Ok(())
}

pub fn move_entry(from: &Path, to: &Path) -> io::Result<()> {
    let dest = to.parent().ok_or(io::ErrorKind::InvalidInput)?;
    // The destination may have changed since the batch check.
    if from.symlink_metadata()?.is_dir() {
        check_directory_move(from, &dest.canonicalize()?)?;
    }
    // Avoid staging a large cross-volume copy for an already occupied name.
    // Both renames still enforce exclusivity if a conflicting item appears later.
    if to.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            t!("error.move_conflict", name = label(to)),
        ));
    }
    match renamore::rename_exclusive(from, to) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            // Publish a complete copy before retiring the source. Never merge folders.
            let (_staging, staged) = stage_copy(from, dest)?;
            renamore::rename_exclusive(staged, to)?;
            crate::platform::move_to_trash(from)
                .map_err(|e| io::Error::other(t!("error.move_source", error = e)))
        }
        result => result,
    }
}

pub fn paste(from: &Path, dest: &Path) -> io::Result<()> {
    if from.file_name().is_none() {
        return Err(io::Error::other(t!("error.volume")));
    }
    let is_dir = from.symlink_metadata()?.is_dir();
    if is_dir && dest.canonicalize()?.starts_with(from.canonicalize()?) {
        return Err(io::Error::other(t!("error.copy_into_self")));
    }
    let (_staging, staged) = stage_copy(from, dest)?;
    publish_copy(&staged, dest, from, is_dir)
}

pub fn publish_copy(staged: &Path, dest: &Path, source: &Path, is_dir: bool) -> io::Result<()> {
    let stem = if is_dir {
        source.file_name()
    } else {
        source.file_stem()
    };
    let extension = if is_dir { None } else { source.extension() };
    publish_unique(
        staged,
        dest,
        stem.ok_or(io::ErrorKind::InvalidInput)?,
        extension,
    )
}

// Only publish complete staged items. An exclusive rename handles concurrent
// operations choosing the same name without overwriting or merging directories.
pub fn publish_unique(
    staged: &Path,
    dest: &Path,
    stem: &OsStr,
    extension: Option<&OsStr>,
) -> io::Result<()> {
    let mut number = 0u64;
    loop {
        let mut name = stem.to_owned();
        if number != 0 {
            name.push(format!(" ({number})"));
        }
        if let Some(ext) = extension {
            name.push(".");
            name.push(ext);
        }
        let target = dest.join(name);
        match renamore::rename_exclusive(staged, &target) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            // Some filesystems report a type mismatch or access error for an occupied name.
            Err(_) if target.symlink_metadata().is_ok() => {}
            Err(e) => return Err(e),
        }
        number += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_dates_omit_only_the_current_year() {
        let timestamp = |year, month, day| {
            chrono::NaiveDate::from_ymd_opt(year, month, day)
                .unwrap()
                .and_hms_opt(9, 5, 0)
                .unwrap()
        };
        assert_eq!(list_date(timestamp(2026, 1, 1), 2026), "01-01 09:05");
        assert_eq!(list_date(timestamp(2026, 12, 31), 2026), "12-31 09:05");
        assert_eq!(list_date(timestamp(2025, 12, 31), 2026), "2025-12-31 09:05");
        assert_eq!(list_date(timestamp(2027, 1, 1), 2026), "2027-01-01 09:05");
    }

    #[test]
    fn moving_files_and_folders_keeps_names_and_contents() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("资料");
        let dest = root.path().join("dest");
        fs::create_dir(&folder).unwrap();
        fs::create_dir(&dest).unwrap();
        let file = root.path().join("report.txt");
        fs::write(&file, "report").unwrap();
        move_entry(&file, &folder.join("report.txt")).unwrap();
        assert!(!file.exists());
        move_entry(&folder, &dest.join("资料")).unwrap();
        assert!(!folder.exists());
        assert_eq!(fs::read(dest.join("资料/report.txt")).unwrap(), b"report");
    }

    #[test]
    fn moving_never_overwrites_or_merges() {
        let root = tempfile::tempdir().unwrap();
        let dest = root.path().join("dest");
        fs::create_dir(&dest).unwrap();
        let file = root.path().join("a");
        let existing = dest.join("a");
        fs::write(&file, "source").unwrap();
        fs::write(&existing, "target").unwrap();
        assert_eq!(
            move_entry(&file, &existing).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(file).unwrap(), b"source");
        assert_eq!(fs::read(existing).unwrap(), b"target");

        let folder = root.path().join("folder");
        fs::create_dir(&folder).unwrap();
        fs::create_dir(dest.join("folder")).unwrap();
        fs::write(folder.join("child"), "source").unwrap();
        assert!(move_entry(&folder, &dest.join("folder")).is_err());
        assert!(folder.join("child").exists());
        assert!(!dest.join("folder/child").exists());
    }

    #[test]
    fn staging_rejects_colliding_file_names() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("file");
        let staged = root.path().join("staged");
        fs::write(&file, "first").unwrap();
        copy_tree(&file, &staged).unwrap();
        fs::write(&file, "second").unwrap();
        assert!(copy_tree(&file, &staged).is_err());
        assert_eq!(fs::read(staged).unwrap(), b"first");
    }

    #[test]
    fn moving_a_folder_rejects_itself_and_descendants() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("folder");
        fs::create_dir_all(folder.join("child")).unwrap();
        assert!(move_entry(&folder, &folder.join("folder")).is_err());
        assert!(move_entry(&folder, &folder.join("child/folder")).is_err());
        #[cfg(unix)]
        {
            let alias = root.path().join("alias");
            std::os::unix::fs::symlink(folder.join("child"), &alias).unwrap();
            assert!(move_entry(&folder, &alias.join("folder")).is_err());
        }
        assert!(folder.join("child").is_dir());
    }

    #[test]
    fn copying_a_folder_preserves_existing_copies_and_rejects_descendants() {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("src.d");
        let dst = temp.path().join("dst");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        fs::write(src.join("a"), "first").unwrap();
        assert!(paste(&src, &src).is_err());
        fs::create_dir(src.join("sub")).unwrap();
        assert!(paste(&src, &src.join("sub")).is_err());
        paste(&src, &dst).unwrap();
        fs::write(src.join("a"), "updated").unwrap();
        paste(&src, &dst).unwrap();
        assert_eq!(fs::read(dst.join("src.d/a")).unwrap(), b"first");
        assert_eq!(fs::read(dst.join("src.d (1)/a")).unwrap(), b"updated");
        assert!(child_path(&dst, "../escape").is_err());
    }

    #[test]
    fn concurrent_pastes_skip_occupied_names_and_preserve_extensions() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("report.txt");
        fs::write(&src, "report").unwrap();
        fs::create_dir(dir.path().join("report (1).txt")).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| paste(&src, dir.path()).unwrap());
            }
        });
        for n in 2..=4 {
            assert_eq!(
                fs::read(dir.path().join(format!("report ({n}).txt"))).unwrap(),
                b"report"
            );
        }
        for name in [".env", "README"] {
            fs::write(dir.path().join(name), name).unwrap();
            paste(&dir.path().join(name), dir.path()).unwrap();
            assert_eq!(
                fs::read(dir.path().join(format!("{name} (1)"))).unwrap(),
                name.as_bytes()
            );
        }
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
        assert_eq!(image.dimensions(), (1536, 96));
        assert_eq!(&image.as_raw()[..4], &[255, 0, 0, 128]);
    }

    #[test]
    fn svg_previews_as_an_image_with_its_original_aspect_ratio() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("art.svg");
        fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 1"><rect width="2" height="1" fill="red"/></svg>"#).unwrap();
        let Preview::Image(image) = preview(&path).unwrap() else {
            panic!("expected SVG preview");
        };
        assert_eq!(image.width(), 2 * image.height());
        assert_eq!(&image.as_raw()[..4], &[255, 0, 0, 255]);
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
