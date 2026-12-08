//! The run log on disk: one file, plus the previous one kept as it rotates.
//!
//! Every write appends one tab-separated line and, once the file would pass [`MAX_BYTES`],
//! first moves it aside to `<name>.1`, dropping the file that was there. Two files, so the
//! log never grows past two megabytes on disk and never loses the recent past either.
//!
//! - `repoman.log`: the current file
//! - `repoman.log.1`: the file before the last rotation
//!
//! Lines are `<stamp>\t<LEVEL>\t<source>\t<message>`, where `source` is a repository name or
//! `-` for the application itself. Tabs are replaced when logging, so a message can never
//! break the columns apart.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// How large one file may grow before it is rotated away.
pub const MAX_BYTES: u64 = 1024 * 1024;

/// The file name, inside the log directory.
const FILE: &str = "repoman.log";

/// The source of a line that belongs to the application rather than to one repository.
pub const APP: &str = "-";

/// How loud a line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }

    fn parse(text: &str) -> Option<Level> {
        Some(match text {
            "INFO" => Level::Info,
            "WARN" => Level::Warn,
            "ERROR" => Level::Error,
            _ => return None,
        })
    }
}

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Local time, `2026-02-05 12:00:02.123`.
    pub stamp: String,
    pub level: Level,
    /// A repository's name, or [`APP`].
    pub source: String,
    pub message: String,
}

impl Entry {
    /// The line as it goes into the file, newline included.
    pub fn line(&self) -> String {
        format!(
            "{}\t{}\t{}\t{}\n",
            self.stamp,
            self.level.as_str(),
            self.source,
            self.message
        )
    }

    /// Reads back a line [`Entry::line`] wrote; `None` for anything else, such as a line cut
    /// in half by a crash.
    pub fn parse(line: &str) -> Option<Entry> {
        let mut fields = line.trim_end_matches('\n').splitn(4, '\t');
        let stamp = fields.next()?;
        let level = Level::parse(fields.next()?)?;
        let source = fields.next()?;
        let message = fields.next()?;
        if stamp.is_empty() || source.is_empty() {
            return None;
        }
        Some(Entry {
            stamp: stamp.to_string(),
            level,
            source: source.to_string(),
            message: message.to_string(),
        })
    }
}

/// Writes the log, rotating it as it grows.
///
/// One handle is opened per line instead of being held, so a rotation is a plain rename and
/// nothing has to be closed first — which is what Windows needs.
pub struct Log {
    path: PathBuf,
    rotated: PathBuf,
    size: u64,
}

impl Log {
    /// Opens (or creates) `<dir>/repoman.log`.
    pub fn open(dir: &Path) -> io::Result<Log> {
        fs::create_dir_all(dir)?;
        let path = dir.join(FILE);
        OpenOptions::new().create(true).append(true).open(&path)?;
        let size = fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        Ok(Log {
            rotated: rotated_path(&path),
            path,
            size,
        })
    }

    /// The current file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The directory holding both files.
    pub fn dir(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new("."))
    }

    /// Appends one line, rotating first when it would not fit. A failure is returned, not
    /// swallowed, so the window can say once that logging stopped working.
    pub fn line(&mut self, level: Level, source: &str, message: &str) -> io::Result<()> {
        let entry = Entry {
            stamp: stamp(),
            level,
            source: clean(source),
            message: clean(message),
        };
        let line = entry.line();
        if self.size + line.len() as u64 > MAX_BYTES {
            self.rotate()?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(line.as_bytes())?;
        self.size += line.len() as u64;
        Ok(())
    }

    /// Moves the current file to `<name>.1`, dropping the one already there.
    fn rotate(&mut self) -> io::Result<()> {
        let _ = fs::remove_file(&self.rotated);
        fs::rename(&self.path, &self.rotated)?;
        self.size = 0;
        Ok(())
    }

    /// The newest `count` entries, oldest first, read across both files.
    pub fn tail(&self, count: usize) -> Vec<Entry> {
        let mut text = String::new();
        for path in [&self.rotated, &self.path] {
            if let Ok(part) = fs::read_to_string(path) {
                text.push_str(&part);
            }
        }
        let mut entries: Vec<Entry> = text
            .lines()
            .filter_map(Entry::parse)
            .rev()
            .take(count)
            .collect();
        entries.reverse();
        entries
    }
}

/// `repoman.log` → `repoman.log.1`.
fn rotated_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".1");
    path.with_file_name(name)
}

/// One line cannot hold a tab or a stray carriage return, or the columns would not read back.
fn clean(text: &str) -> String {
    text.replace(['\t', '\n', '\r'], " ")
}

/// The local time to the millisecond.
fn stamp() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S%.3f")
        .to_string()
}

/// A directory under the system temporary folder, removed when the test ends. Shared with the
/// app tests, which need a log of their own.
#[cfg(test)]
pub(crate) struct Sandbox {
    pub(crate) root: PathBuf,
}

#[cfg(test)]
impl Sandbox {
    pub(crate) fn new(tag: &str) -> Sandbox {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("repoman-log-{}-{tag}-{unique}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        Sandbox { root }
    }
}

#[cfg(test)]
impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_survives_the_round_trip() {
        let entry = Entry {
            stamp: "2026-02-05 12:00:02.123".into(),
            level: Level::Warn,
            source: "codex".into(),
            message: "有未提交的改动".into(),
        };
        assert_eq!(Entry::parse(&entry.line()), Some(entry));
    }

    #[test]
    fn a_broken_line_is_skipped_instead_of_panicking() {
        assert_eq!(Entry::parse("half a line"), None);
        assert_eq!(Entry::parse("2026-05-01\tLOUD\t-\thello"), None);
        assert_eq!(Entry::parse(""), None);
    }

    #[test]
    fn tabs_and_newlines_in_a_message_cannot_break_the_columns() {
        let sandbox = Sandbox::new("clean");
        let mut log = Log::open(&sandbox.root).expect("the log");
        log.line(Level::Info, "co\tdex", "two\nlines")
            .expect("a write");
        let entries = log.tail(1);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].source, "co dex");
        assert_eq!(entries[0].message, "two lines");
    }

    #[test]
    fn the_tail_keeps_the_newest_entries_in_order() {
        let sandbox = Sandbox::new("tail");
        let mut log = Log::open(&sandbox.root).expect("the log");
        for number in 0..5 {
            log.line(Level::Info, APP, &format!("line {number}"))
                .expect("a write");
        }
        let tail = log.tail(3);
        let messages: Vec<&str> = tail.iter().map(|entry| entry.message.as_str()).collect();
        assert_eq!(messages, ["line 2", "line 3", "line 4"]);

        let reopened = Log::open(&sandbox.root).expect("the log again");
        assert_eq!(reopened.tail(1)[0].message, "line 4");
    }

    #[test]
    fn a_file_that_would_pass_the_limit_is_rotated_away_and_only_two_are_kept() {
        let sandbox = Sandbox::new("rotate");
        let mut log = Log::open(&sandbox.root).expect("the log");
        let chunk = "x".repeat(1024);
        // Fill well past three files' worth, so the rotation happens more than once.
        for _ in 0..(3 * MAX_BYTES / 1024 + 8) {
            log.line(Level::Info, APP, &chunk).expect("a write");
        }

        let current = sandbox.root.join(FILE);
        let rotated = sandbox.root.join("repoman.log.1");
        assert!(current.exists(), "the live file is still there");
        assert!(rotated.exists(), "the previous file was kept");
        assert!(
            !sandbox.root.join("repoman.log.2").exists(),
            "no third file is ever created"
        );
        for path in [&current, &rotated] {
            let size = fs::metadata(path).expect("a file").len();
            assert!(size <= MAX_BYTES, "{path:?} is {size} bytes");
        }

        // Both files still parse, and the newest line is in the live one.
        assert_eq!(log.tail(1)[0].message.len(), chunk.len());
        assert!(!log.tail(2 * (MAX_BYTES as usize / 1024)).is_empty());
    }

    #[test]
    fn a_fresh_directory_gets_a_readable_file() {
        let sandbox = Sandbox::new("fresh");
        let dir = sandbox.root.join("nested").join("logs");
        let log = Log::open(&dir).expect("the log");
        assert_eq!(log.path(), dir.join(FILE));
        assert_eq!(log.dir(), dir);
        assert!(
            log.path().exists(),
            "the file exists before anything is written"
        );
        assert!(log.tail(10).is_empty());
    }
}
