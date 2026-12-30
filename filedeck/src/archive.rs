mod extract;

pub use extract::{Destination, extract, supported};

use crate::files;
use flate2::{Compression, write::GzEncoder};
use rust_i18n::t;
use std::{
    fs::{self, File, Metadata},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};
use walkdir::WalkDir;
use zip::{ZipWriter, write::SimpleFileOptions};

#[derive(Clone, Copy)]
pub enum Format {
    Zip,
    SevenZip,
    TarGz,
    Tar,
}

impl Format {
    pub const ALL: [Self; 4] = [Self::Zip, Self::SevenZip, Self::TarGz, Self::Tar];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZip => "7z",
            Self::TarGz => "tar.gz",
            Self::Tar => "tar",
        }
    }
}

fn unsupported_entry() -> io::Error {
    io::Error::other(t!("error.archive_entry"))
}

fn staging_dir(dest: &Path) -> io::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.prefix(".filedeck-archive-").tempdir_in(dest)
}

fn metadata(path: &Path) -> io::Result<Metadata> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(unsupported_entry());
        }
    }
    if !meta.is_file() && !meta.is_dir() {
        return Err(unsupported_entry());
    }
    Ok(meta)
}

fn walk(
    paths: &[PathBuf],
    mut add: impl FnMut(&Path, &str, &Metadata) -> io::Result<()>,
) -> io::Result<()> {
    for root in paths {
        let parent = root.parent().ok_or(io::ErrorKind::InvalidInput)?;
        for entry in WalkDir::new(root).follow_root_links(false) {
            let entry = entry?;
            let path = entry.path();
            let meta = metadata(path)?;
            let relative = path.strip_prefix(parent).map_err(io::Error::other)?;
            let name = relative.to_str().ok_or_else(unsupported_entry)?;
            if name.contains(':') || (cfg!(unix) && name.contains('\\')) {
                return Err(unsupported_entry());
            }
            #[cfg(windows)]
            let name = &name.replace('\\', "/");
            add(path, name, &meta)?;
        }
    }
    Ok(())
}

pub fn compression_folder(paths: &[PathBuf]) -> Option<&Path> {
    let folder = paths.first()?.parent()?;
    paths
        .iter()
        .all(|path| path.parent() == Some(folder))
        .then_some(folder)
}

pub fn compress(paths: &[PathBuf], stem: &str, format: Format) -> io::Result<()> {
    let dest = compression_folder(paths)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, t!("error.archive_folder")))?;
    let ext = format.extension();
    files::child_path(dest, stem)?;
    let staging = staging_dir(dest)?;
    let staged = staging.path().join("archive");
    let output = BufWriter::new(File::create_new(&staged)?);
    match format {
        Format::Zip => {
            let mut zip = ZipWriter::new(output);
            walk(paths, |path, name, meta| {
                let mut options = SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated)
                    .large_file(meta.len() >= u32::MAX as u64);
                if let Ok(time) = meta.modified()
                    && let Ok(date) = chrono::DateTime::<chrono::Local>::from(time)
                        .naive_local()
                        .try_into()
                {
                    options = options.last_modified_time(date);
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    options = options.unix_permissions(meta.permissions().mode());
                }
                if meta.is_dir() {
                    zip.add_directory(name, options)?;
                } else {
                    zip.start_file(name, options)?;
                    io::copy(&mut File::open(path)?, &mut zip)?;
                }
                Ok(())
            })?;
            zip.finish()?.flush()?;
        }
        Format::SevenZip => {
            let mut archive = sevenz_rust2::ArchiveWriter::new(output).map_err(io::Error::other)?;
            walk(paths, |path, name, meta| {
                let entry = sevenz_rust2::ArchiveEntry::from_path(path, name.into());
                let input = meta.is_file().then(|| File::open(path)).transpose()?;
                archive
                    .push_archive_entry(entry, input)
                    .map_err(io::Error::other)?;
                Ok(())
            })?;
            archive.finish()?.flush()?;
        }
        Format::TarGz => {
            let encoder = GzEncoder::new(output, Compression::default());
            write_tar(paths, encoder)?.finish()?.flush()?;
        }
        Format::Tar => write_tar(paths, output)?.flush()?,
    }
    files::publish_unique(&staged, dest, stem.as_ref(), Some(ext.as_ref()))
}

fn write_tar<W: Write>(paths: &[PathBuf], output: W) -> io::Result<W> {
    let mut tar = tar::Builder::new(output);
    tar.follow_symlinks(false);
    walk(paths, |path, name, _| tar.append_path_with_name(path, name))?;
    tar.into_inner()
}

#[cfg(test)]
mod tests;
