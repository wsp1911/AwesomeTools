use ignore::{DirEntry, WalkBuilder, WalkState};
use regex::{Regex, RegexBuilder};
use smol::channel::Sender;
use std::{
    ffi::OsStr,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
};

pub const LIMIT: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct SearchThreads(u8);

impl SearchThreads {
    pub const MAX: u8 = 32;

    pub fn new(count: u8) -> Option<Self> {
        (1..=Self::MAX).contains(&count).then_some(Self(count))
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

impl Default for SearchThreads {
    fn default() -> Self {
        Self(std::thread::available_parallelism().map_or(1, |n| n.get().min(4) as u8))
    }
}

#[derive(Clone)]
pub enum Scope {
    Folder(PathBuf),
    All,
    #[cfg(target_os = "macos")]
    Spotlight,
}

pub struct Hit {
    pub path: PathBuf,
    pub dir: bool,
}

impl Hit {
    pub fn target(&self) -> (&Path, Option<&OsStr>) {
        if !self.dir
            && let Some(parent) = self.path.parent()
        {
            (parent, self.path.file_name())
        } else {
            (&self.path, None)
        }
    }
}

#[derive(Clone)]
struct Search {
    threads: SearchThreads,
    pattern: Regex,
    results: Sender<Hit>,
    sent: Arc<AtomicUsize>,
}

pub async fn run(
    scope: Scope,
    query: String,
    threads: SearchThreads,
    results: Sender<Hit>,
) -> io::Result<usize> {
    if query.trim().is_empty() || results.is_closed() {
        return Ok(0);
    }
    let search = Search::new(&query, threads, results)?;
    match scope {
        Scope::Folder(root) => search.scan([root], false, None),
        Scope::All => {
            #[cfg(unix)]
            let roots = [PathBuf::from("/")];
            #[cfg(windows)]
            let roots = crate::places::drives().into_iter().map(|d| d.path);
            search.scan_all(roots, dirs::home_dir())
        }
        #[cfg(target_os = "macos")]
        Scope::Spotlight => search.spotlight(&query).await,
    }
}

// FileDeck searches hidden names and files covered by .gitignore or .ignore.
fn walker(roots: impl IntoIterator<Item = PathBuf>) -> WalkBuilder {
    let mut builder = WalkBuilder::from_iter(roots);
    builder.standard_filters(false).follow_links(false);
    builder
}

impl Search {
    fn new(query: &str, threads: SearchThreads, results: Sender<Hit>) -> io::Result<Self> {
        Ok(Self {
            threads,
            pattern: RegexBuilder::new(&regex::escape(query))
                .case_insensitive(true)
                .build()
                .map_err(io::Error::other)?,
            results,
            sent: Arc::default(),
        })
    }

    fn stopped(&self) -> bool {
        self.results.is_closed() || self.sent.load(Relaxed) >= LIMIT
    }

    fn matches(&self, name: &OsStr) -> bool {
        self.pattern.is_match(&name.to_string_lossy())
    }

    fn send(&self, path: PathBuf, dir: bool) {
        // Reserve a slot before publishing. Other workers may still be matching
        // entries when the last slot is taken, even after WalkState::Quit.
        if self.sent.fetch_add(1, Relaxed) < LIMIT {
            // The channel holds LIMIT hits, so only cancellation can fail.
            let _ = self.results.try_send(Hit { path, dir });
        }
    }

    fn scan_all(
        &self,
        roots: impl IntoIterator<Item = PathBuf>,
        home: Option<PathBuf>,
    ) -> io::Result<usize> {
        // Parallel roots have no ordering guarantee, so finish home first.
        let Some(home) = home else {
            return self.scan(roots, true, None);
        };
        // Keep the user's path in results, but skip the physical directory
        // reached from the drive root even if HOME contains symlinks.
        let resolved = dunce::canonicalize(&home).unwrap_or_else(|_| home.clone());
        if resolved.parent().is_none() {
            return self.scan(roots, true, None);
        }
        let skipped = self.scan([home], true, None)?;
        Ok(skipped + self.scan(roots, true, Some(resolved))?)
    }

    fn scan(
        &self,
        roots: impl IntoIterator<Item = PathBuf>,
        global: bool,
        home: Option<PathBuf>,
    ) -> io::Result<usize> {
        if self.stopped() {
            return Ok(0);
        }
        // WalkParallel buffers a directory before visiting it. Stream the
        // first level so flat folders can return early without that cost.
        let mut skipped = 0;
        let mut subdirs = walker([]);
        for result in walker(roots).max_depth(Some(1)).build() {
            if self.stopped() {
                return Ok(skipped);
            }
            match result {
                Err(err) if !global && err.depth() == Some(0) => {
                    let kind = err.io_error().map_or(io::ErrorKind::Other, io::Error::kind);
                    return Err(io::Error::new(kind, err));
                }
                Err(_) => skipped += 1,
                Ok(entry) if entry.depth() == 0 => {
                    if !global
                        && !entry.file_type().is_some_and(|kind| kind.is_dir())
                        && !entry.path().is_dir()
                    {
                        return Err(io::ErrorKind::NotADirectory.into());
                    }
                }
                Ok(entry) => {
                    if self.visit(&entry, global, home.as_deref()) {
                        subdirs.add(entry.path());
                    }
                }
            }
        }
        if self.stopped() {
            return Ok(skipped);
        }
        let skipped = AtomicUsize::new(skipped);
        let search = self.clone();
        subdirs
            .threads(usize::from(self.threads.get()))
            // Match before queueing so each worker only schedules subdirectories.
            .filter_entry(move |entry| {
                !search.stopped() && search.visit(entry, global, home.as_deref())
            })
            .build_parallel()
            .run(|| {
                Box::new(|result| {
                    if self.stopped() {
                        return WalkState::Quit;
                    }
                    if result.is_err() {
                        skipped.fetch_add(1, Relaxed);
                    }
                    WalkState::Continue
                })
            });
        Ok(skipped.into_inner())
    }

    // Return whether the walker should descend into this entry.
    fn visit(&self, entry: &DirEntry, global: bool, home: Option<&Path>) -> bool {
        let Some(kind) = entry.file_type() else {
            return false;
        };
        if self.matches(entry.file_name()) {
            let dir = kind.is_dir() || (kind.is_symlink() && entry.path().is_dir());
            self.send(entry.path().to_owned(), dir);
        }
        kind.is_dir()
            && !is_reparse_point(entry)
            && !(global && (home == Some(entry.path()) || excluded(entry.path())))
    }

    #[cfg(target_os = "macos")]
    async fn spotlight(&self, query: &str) -> io::Result<usize> {
        use smol::{
            io::{AsyncBufReadExt, BufReader},
            process::{Command, Stdio},
            stream::StreamExt,
        };
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};

        // Pass a single predicate, never a shell command. Recheck wildcard matches
        // against the same literal filename matcher as the filesystem search.
        let mut escaped = String::new();
        for ch in query.chars() {
            if matches!(ch, '\\' | '"' | '*' | '?') {
                escaped.push('\\');
            }
            escaped.push(ch);
        }
        let mut child = Command::new("/usr/bin/mdfind")
            .arg("-0")
            .arg(format!(r#"kMDItemFSName == "*{escaped}*"c"#))
            .kill_on_drop(true)
            .stdout(Stdio::piped())
            .spawn()?;
        let mut paths = BufReader::new(child.stdout.take().unwrap()).split(0);
        while let Some(bytes) = paths.next().await {
            let path = PathBuf::from(OsString::from_vec(bytes?));
            if path.file_name().is_some_and(|name| self.matches(name))
                && let Ok(meta) = path.metadata()
            {
                self.send(path, meta.is_dir());
            }
            if self.stopped() {
                return Ok(0);
            }
        }
        let status = child.status().await?;
        if !status.success() {
            return Err(io::Error::other(status.to_string()));
        }
        Ok(0)
    }
}

fn excluded(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    if path == Path::new("/System/Volumes/Data") {
        return true;
    }
    cfg!(unix)
        && ["/dev", "/proc", "/sys"]
            .iter()
            .any(|p| path == Path::new(p))
}

#[cfg(windows)]
fn is_reparse_point(entry: &DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    // Directory junctions can point back to an ancestor.
    !entry
        .metadata()
        .is_ok_and(|meta| meta.file_attributes() & 0x400 == 0)
}

#[cfg(not(windows))]
fn is_reparse_point(_: &DirEntry) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn find(root: &Path, query: &str) -> io::Result<Vec<Hit>> {
        let (tx, rx) = smol::channel::bounded(LIMIT);
        let skipped = smol::block_on(run(
            Scope::Folder(root.to_owned()),
            query.to_owned(),
            SearchThreads::default(),
            tx,
        ))?;
        assert_eq!(skipped, 0);
        Ok(std::iter::from_fn(|| rx.try_recv().ok()).collect())
    }

    #[test]
    fn matches_literal_names_recursively_and_opens_the_correct_folder() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("scope");
        let folder = root.join("nested").join("报告[A].2026");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("项目报告[a].txt");
        fs::write(&file, "").unwrap();
        fs::write(folder.join("unrelated.txt"), "报告[a].").unwrap();
        fs::write(root.join("报告AX.txt"), "").unwrap();
        fs::write(temp.path().join("报告[A].txt"), "").unwrap();

        let hits = find(&root, "报告[a].").unwrap();
        assert_eq!(hits.len(), 2);
        assert!(
            hits.iter()
                .any(|h| h.path == folder && h.target() == (folder.as_path(), None))
        );
        assert!(
            hits.iter()
                .any(|h| h.path == file && h.target() == (folder.as_path(), file.file_name()))
        );
    }

    #[test]
    fn includes_hidden_and_ignored_entries_at_both_levels() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join(".git")).unwrap();
        fs::write(root.join(".gitignore"), "match.log").unwrap();
        fs::write(root.join("match.log"), "").unwrap();
        let nested = root.join(".hidden");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join(".ignore"), "ignored/").unwrap();
        fs::create_dir(nested.join("ignored")).unwrap();
        fs::write(nested.join("ignored/.match"), "").unwrap();

        let hits = find(root, "match").unwrap();
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().any(|h| h.path == root.join("match.log")));
        assert!(hits.iter().any(|h| h.path == nested.join("ignored/.match")));
    }

    #[test]
    fn global_scan_searches_home_first_and_only_once() {
        let temp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap();
        let home = root.join("users/me");
        fs::create_dir_all(home.join("docs")).unwrap();
        let inside = home.join("docs/match");
        let outside = root.join("match");
        fs::write(&inside, "").unwrap();
        fs::write(&outside, "").unwrap();

        let (tx, rx) = smol::channel::bounded(LIMIT);
        let search = Search::new("match", SearchThreads::new(1).unwrap(), tx).unwrap();
        let roots = [root.to_owned(), root.join("missing-drive")];
        assert_eq!(search.scan_all(roots, Some(home)).unwrap(), 1);
        assert_eq!(rx.try_recv().unwrap().path, inside);
        assert_eq!(rx.try_recv().unwrap().path, outside);
        assert!(rx.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn global_scan_skips_home_reached_through_a_directory_alias() {
        let temp = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(temp.path()).unwrap();
        let users = root.join("users");
        let alias = root.join("alias");
        fs::create_dir_all(users.join("me")).unwrap();
        std::os::unix::fs::symlink(&users, &alias).unwrap();
        fs::write(users.join("me/match.txt"), "").unwrap();

        let (tx, rx) = smol::channel::bounded(LIMIT);
        let search = Search::new("match", SearchThreads::default(), tx).unwrap();
        let home = alias.join("me");
        search.scan_all([root], Some(home.clone())).unwrap();
        assert_eq!(rx.try_recv().unwrap().path, home.join("match.txt"));
        assert!(rx.is_empty());
    }

    #[test]
    fn empty_and_cancelled_queries_do_not_open_the_root() {
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("missing");
        assert!(find(&missing, "   ").unwrap().is_empty());
        let (tx, rx) = smol::channel::bounded(LIMIT);
        drop(rx);
        assert_eq!(
            smol::block_on(run(
                Scope::Folder(missing.clone()),
                "name".into(),
                SearchThreads::default(),
                tx
            ))
            .unwrap(),
            0
        );
        assert!(matches!(find(&missing, "name"), Err(e) if e.kind() == io::ErrorKind::NotFound));
    }

    #[test]
    fn reports_a_folder_replaced_with_a_file() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("former-folder");
        fs::write(&path, "").unwrap();
        assert!(
            matches!(find(&path, "folder"), Err(e) if e.kind() == io::ErrorKind::NotADirectory)
        );
    }

    #[test]
    fn stops_at_limit_even_if_channel_has_spare_capacity() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("item-root"), "").unwrap();
        for i in 0..10 {
            let dir = temp.path().join(format!("folder-{i}"));
            fs::create_dir(&dir).unwrap();
            for j in 0..(LIMIT / 10 + 1) {
                fs::write(dir.join(format!("item-{j}")), "").unwrap();
            }
        }
        let (tx, rx) = smol::channel::bounded(LIMIT + 10);
        smol::block_on(run(
            Scope::Folder(temp.path().to_owned()),
            "item".into(),
            SearchThreads::new(6).unwrap(),
            tx,
        ))
        .unwrap();
        assert_eq!(rx.len(), LIMIT);
    }

    #[cfg(unix)]
    #[test]
    fn directory_links_are_searchable_but_not_followed() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("inside");
        fs::create_dir(&root).unwrap();
        fs::write(temp.path().join("match.txt"), "").unwrap();
        let child = root.join("child");
        fs::create_dir(&child).unwrap();
        for folder in [&root, &child] {
            symlink(temp.path(), folder.join("match-link")).unwrap();
        }
        let hits = find(&root, "match").unwrap();
        assert_eq!(hits.len(), 2);
        assert!(
            hits.iter()
                .all(|hit| hit.dir && hit.path.ends_with("match-link"))
        );
    }
}
