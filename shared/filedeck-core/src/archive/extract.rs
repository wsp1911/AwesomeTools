use super::{Format, metadata, unsupported_entry};
use crate::files;
use flate2::read::MultiGzDecoder;
use rust_i18n::t;
use std::{
    fs::{self, File},
    io::{self, BufReader, Read},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

#[derive(Clone, Copy)]
pub enum Destination {
    Here,
    Folder,
}

fn identify(path: &Path) -> Option<(&str, Format)> {
    let name = path.file_name()?.to_str()?;
    let lower = name.to_ascii_lowercase();
    for (suffix, format) in [
        (".tar.gz", Format::TarGz),
        (".tgz", Format::TarGz),
        (".tar", Format::Tar),
        (".zip", Format::Zip),
        (".7z", Format::SevenZip),
    ] {
        if let Some(stem) = lower.strip_suffix(suffix)
            && !matches!(stem, "" | "." | "..")
        {
            return Some((&name[..stem.len()], format));
        }
    }
    None
}

pub fn supported(path: &Path) -> bool {
    identify(path).is_some()
}

pub fn extract(path: &Path, destination: Destination) -> io::Result<()> {
    let dest = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let (stem, format) = identify(path).ok_or(io::ErrorKind::Unsupported)?;
    if !metadata(path)?.is_file() {
        return Err(unsupported_entry());
    }
    let input = BufReader::new(File::open(path)?);
    let staging = super::staging_dir(dest)?;
    let mut output = Output {
        root: staging.path(),
        entries: 0,
        remaining: MAX_BYTES,
    };
    match format {
        Format::Zip => output.zip(input)?,
        Format::SevenZip => output.seven_zip(input)?,
        Format::Tar => output.tar(input)?,
        Format::TarGz => {
            let mut decoder = MultiGzDecoder::new(input);
            output.tar(&mut decoder)?;
            // TAR ends before the gzip trailer. Read through it to verify the CRC.
            io::copy(&mut decoder, &mut io::sink())?;
        }
    }
    match destination {
        Destination::Folder => {
            files::publish_unique(staging.path(), dest, stem.as_ref(), None)?;
            // The directory is now the result. Never clean up a reused temporary path.
            let _ = staging.keep();
            Ok(())
        }
        Destination::Here => {
            let entries = fs::read_dir(staging.path())?.collect::<io::Result<Vec<_>>>()?;
            for entry in entries {
                let path = entry.path();
                files::publish_copy(&path, dest, &path, entry.file_type()?.is_dir())?;
            }
            Ok(())
        }
    }
}

const MAX_ENTRIES: usize = 250_000;
const MAX_BYTES: u64 = 64 * 1024 * 1024 * 1024;

fn limit_error() -> io::Error {
    io::Error::other(t!("error.archive_limit"))
}

// Treat both separator styles consistently, even on Unix. Never join an
// absolute path, a drive prefix, an alternate data stream or a parent component.
fn relative_path(name: &str) -> io::Result<PathBuf> {
    if name.starts_with(['/', '\\']) || name.contains([':', '\0']) {
        return Err(unsupported_entry());
    }
    let mut path = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => return Err(unsupported_entry()),
            #[cfg(windows)]
            _ if part.ends_with(['.', ' ']) || windows_device(part) => {
                return Err(unsupported_entry());
            }
            _ => path.push(part),
        }
    }
    Ok(path)
}

#[cfg(windows)]
fn windows_device(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

// All decoders write through this gate into a fresh directory. Only regular
// files and directories can be created, and no entry may overwrite a sibling.
struct Output<'a> {
    root: &'a Path,
    entries: usize,
    remaining: u64,
}

impl Output<'_> {
    fn write(
        &mut self,
        name: &str,
        dir: bool,
        size: u64,
        modified: Option<SystemTime>,
        reader: &mut dyn Read,
    ) -> io::Result<()> {
        self.entries += 1;
        if self.entries > MAX_ENTRIES || size > self.remaining {
            return Err(limit_error());
        }
        let relative = relative_path(name)?;
        let path = self.root.join(&relative);
        if dir && size == 0 {
            return fs::create_dir_all(path);
        }
        if dir || relative.as_os_str().is_empty() {
            return Err(unsupported_entry());
        }
        fs::create_dir_all(path.parent().unwrap())?;
        let mut file = File::create_new(path)?;
        // Read to EOF for checksum verification, bounding even a false size.
        if io::copy(&mut reader.take(size + 1), &mut file)? != size {
            return Err(io::Error::other(t!("error.archive_size")));
        }
        if let Some(time) = modified {
            // Some filesystems cannot represent every archive timestamp.
            let _ = file.set_modified(time);
        }
        self.remaining -= size;
        Ok(())
    }

    fn zip(&mut self, input: BufReader<File>) -> io::Result<()> {
        let mut archive = zip::ZipArchive::new(input)?;
        if archive.len() > MAX_ENTRIES {
            return Err(limit_error());
        }
        if archive.has_overlapping_entries()? {
            return Err(unsupported_entry());
        }
        for index in 0..archive.len() {
            let mut item = archive.by_index(index)?;
            if item.is_symlink()
                || !matches!(
                    item.unix_mode().unwrap_or(0) & 0o170000,
                    0 | 0o100000 | 0o040000
                )
            {
                return Err(unsupported_entry());
            }
            let name = item.name()?.into_owned();
            let modified = item
                .last_modified()
                .and_then(|time| chrono::NaiveDateTime::try_from(time).ok())
                .and_then(|time| time.and_local_timezone(chrono::Local).earliest())
                .map(SystemTime::from);
            self.write(&name, item.is_dir(), item.size(), modified, &mut item)?;
        }
        Ok(())
    }

    fn tar(&mut self, input: impl Read) -> io::Result<()> {
        let mut archive = tar::Archive::new(input);
        for item in archive.entries()? {
            let mut item = item?;
            let kind = item.header().entry_type();
            if kind.is_pax_global_extensions() {
                continue;
            }
            if !kind.is_file() && !kind.is_dir() && !kind.is_gnu_sparse() {
                return Err(unsupported_entry());
            }
            let path = item.path()?.into_owned();
            let name = path.to_str().ok_or_else(unsupported_entry)?;
            let modified = item
                .header()
                .mtime()
                .ok()
                .and_then(|secs| SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs)));
            self.write(name, kind.is_dir(), item.size(), modified, &mut item)?;
        }
        Ok(())
    }

    fn seven_zip(&mut self, input: BufReader<File>) -> io::Result<()> {
        let mut archive = sevenz_rust2::ArchiveReader::new_with_memory_limit(
            input,
            sevenz_rust2::Password::empty(),
            256 * 1024,
        )
        .map_err(io::Error::other)?;
        if archive.archive().files.len() > MAX_ENTRIES {
            return Err(limit_error());
        }
        archive
            .for_each_entries(|entry, reader| {
                let attrs = entry.windows_attributes;
                if entry.is_anti_item
                    || attrs & 0x400 != 0
                    || !matches!((attrs >> 16) & 0o170000, 0 | 0o100000 | 0o040000)
                {
                    return Err(unsupported_entry().into());
                }
                let modified = (entry.has_last_modified_date
                    && u64::from(entry.last_modified_date) <= i64::MAX as u64)
                    .then(|| SystemTime::from(entry.last_modified_date));
                self.write(
                    &entry.name,
                    entry.is_directory,
                    entry.size,
                    modified,
                    reader,
                )?;
                Ok(true)
            })
            .map_err(io::Error::other)
    }
}
