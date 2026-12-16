//! Git as the app uses it: look at a clone, fast-forward it, and move it to the trash.
//!
//! Every call shells out to the `git` on the user's PATH with `GIT_TERMINAL_PROMPT=0`, so a
//! missing credential fails that repository instead of opening a prompt no window can show.
//! The update itself follows the batch script this app replaces: fetch the target branch,
//! check it out, and merge with `--ff-only` so no local commit is ever rewritten.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{OnceLock, RwLock};

/// The proxy git is told to use, refreshed at startup and before every batch by [`set_proxy`].
static PROXY: OnceLock<RwLock<Option<String>>> = OnceLock::new();

fn proxy_cell() -> &'static RwLock<Option<String>> {
    PROXY.get_or_init(|| RwLock::new(None))
}

/// The states that mean an update must not start, and how they read.
const OPERATIONS: [(&str, &str); 7] = [
    ("MERGE_HEAD", "合并"),
    ("CHERRY_PICK_HEAD", "cherry-pick"),
    ("REVERT_HEAD", "revert"),
    ("rebase-merge", "rebase"),
    ("rebase-apply", "rebase"),
    ("sequencer", "序列操作"),
    ("BISECT_START", "bisect"),
];

/// What updating one repository does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    /// The work tree root.
    pub path: PathBuf,
    pub remote: String,
    /// The branch to check out and fast-forward.
    pub branch: String,
    /// Stash tracked changes first, and restore them once the branch has moved.
    pub stash: bool,
}

/// What a clone looks like right now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The directory is gone, or is not a work tree.
    pub missing: bool,
    /// The branch that is checked out; `None` while detached.
    pub branch: Option<String>,
    /// Commits the local branch has that the remote-tracking ref does not.
    pub ahead: u32,
    /// Commits the remote-tracking ref has that the local branch does not, as of the
    /// last fetch.
    pub behind: u32,
    /// Tracked files have uncommitted changes.
    pub dirty: bool,
    /// A merge, rebase or similar that has not been finished.
    pub operation: Option<String>,
    /// Why the repository cannot be updated at all; `None` for a healthy clone.
    pub problem: Option<String>,
}

/// What a clone turned out to be when it was added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detected {
    /// The work tree root, which may be above the path the user picked.
    pub root: PathBuf,
    /// The branch to track: the checked-out one, else the remote's default.
    pub branch: String,
    pub remote: String,
}

/// What an update did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Commits the fast-forward brought in.
    pub gained: u32,
    /// Commits the local branch still has on top of the remote.
    pub ahead: u32,
    /// Local changes were stashed for the update and restored after it.
    pub stashed: bool,
}

impl Report {
    /// One line for the repository list and the toast.
    pub fn summary(&self) -> String {
        let mut text = if self.gained == 0 {
            "已是最新".to_string()
        } else {
            format!("更新 {} 个提交", self.gained)
        };
        if self.ahead > 0 {
            text.push_str(&format!("，本地领先 {}", self.ahead));
        }
        if self.stashed {
            text.push_str("（已恢复暂存）");
        }
        text
    }
}

/// The destination is always one new directory under the chosen folder.
#[derive(Clone, Debug)]
pub(crate) struct CloneRequest {
    url: String,
    pub target: PathBuf,
}

impl CloneRequest {
    pub fn new(url: &str, parent: &Path) -> Result<Self, String> {
        let url = url.trim();
        let invalid = "请粘贴完整的 Git 仓库链接（HTTPS 或 SSH）";
        if url.starts_with('-')
            || url.contains(['\\', '?', '#'])
            || url.chars().any(char::is_control)
        {
            return Err(invalid.into());
        }
        let path = if let Some((scheme, rest)) = url.split_once("://") {
            let (host, path) = rest.split_once('/').ok_or(invalid)?;
            match scheme {
                "file" if host.is_empty() => {}
                "https" | "http" if host.contains('@') => {
                    return Err("请移除链接中的凭据，使用 Git 凭据管理器或 SSH".into());
                }
                "https" | "http" | "ssh" | "git"
                    if !host.is_empty() && !host.contains(char::is_whitespace) => {}
                _ => return Err(invalid.into()),
            }
            path
        } else {
            // SCP-style SSH, e.g. git@github.com:owner/project.git. Never accept a
            // remote helper invocation (scheme::command) from the clipboard.
            let (host, path) = url.split_once(':').ok_or(invalid)?;
            if host.is_empty()
                || host.contains('/')
                || host.contains(char::is_whitespace)
                || path.starts_with(':')
                || (host.len() == 1 && path.starts_with('/'))
            {
                return Err(invalid.into());
            }
            path
        };
        let leaf = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default();
        let name = leaf.strip_suffix(".git").unwrap_or(leaf);
        if matches!(name, "" | "." | "..")
            || name.eq_ignore_ascii_case(".git")
            || name.contains(':')
            || name.ends_with([' ', '.'])
        {
            return Err("无法从链接确定仓库目录名，请检查链接".into());
        }
        Ok(Self {
            url: url.to_string(),
            target: parent.join(name),
        })
    }

    pub fn uses_network(&self) -> bool {
        !self.url.starts_with("file://")
    }

    pub fn run(&self) -> Result<Detected, String> {
        // Reserve the directory atomically. Git alone would reuse an existing empty one.
        fs::create_dir(&self.target).map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => {
                "目标已存在，请更换保存位置，或从「本地仓库」添加".to_string()
            }
            std::io::ErrorKind::NotFound => "保存位置不存在，请选择已有文件夹".to_string(),
            _ => format!("无法创建仓库目录：{error}"),
        })?;
        if let Err(error) = run(&self.target, &["clone", "--quiet", "--", &self.url, "."]) {
            // Never remove files left by a partial checkout or another process.
            let _ = fs::remove_dir(&self.target);
            return Err(network_hint(error));
        }
        detect(&self.target)
            .map_err(|error| format!("已克隆到 {}，但读取失败：{error}", self.target.display()))
    }
}

/// Reads `path` as a clone: its root, the branch to track and the remote to fetch.
pub fn detect(path: &Path) -> Result<Detected, String> {
    if !path.exists() {
        return Err(format!("路径不存在：{}", path.display()));
    }
    if !path.is_dir() {
        return Err("要选仓库所在的文件夹，不是文件".to_string());
    }
    let root = run(path, &["rev-parse", "--show-toplevel"])
        .map_err(|_| "这个文件夹不是 Git 仓库".to_string())?;
    let root = PathBuf::from(root);

    let branch = current_branch(&root)
        .or_else(|| default_branch(&root))
        .unwrap_or_else(|| "main".to_string());
    let remotes = remotes(&root);
    let remote = if remotes.iter().any(|remote| remote == "origin") {
        "origin".to_string()
    } else {
        remotes
            .into_iter()
            .next()
            .unwrap_or_else(|| "origin".to_string())
    };
    Ok(Detected {
        root,
        branch,
        remote,
    })
}

/// Looks at `spec` without touching the network or the working tree.
pub fn inspect(spec: &Spec) -> Status {
    let mut status = Status::default();
    let dir = spec.path.as_path();
    if !dir.is_dir() {
        status.missing = true;
        status.problem = Some("目录不存在".to_string());
        return status;
    }
    match run(dir, &["rev-parse", "--is-inside-work-tree"]) {
        Ok(answer) if answer == "true" => {}
        _ => {
            status.problem = Some("不是 Git 工作区".to_string());
            return status;
        }
    }
    status.branch = current_branch(dir);
    status.dirty = run(dir, &["status", "--porcelain", "--untracked-files=no"])
        .map(|changed| !changed.is_empty())
        .unwrap_or(false);
    status.operation = in_progress(dir);
    let tracking = tracking_ref(spec);
    status.ahead = count(dir, &format!("{tracking}..HEAD")).unwrap_or(0);
    status.behind = count(dir, &format!("HEAD..{tracking}")).unwrap_or(0);
    status
}

/// Fast-forwards `spec` to its remote branch.
///
/// `log` receives one line per step, for the window's run log. Nothing is discarded: a
/// dirty work tree, an unfinished operation or a diverged branch fails the update, unless
/// `spec.stash` lets the dirty case stash and restore its tracked changes.
pub fn update(spec: &Spec, log: &mut dyn FnMut(&str)) -> Result<Report, String> {
    let dir = spec.path.as_path();
    check_clone(spec)?;
    if let Some(operation) = in_progress(dir) {
        return Err(format!("有未完成的{operation}，请先处理"));
    }

    let dirty = !run(dir, &["status", "--porcelain", "--untracked-files=no"])?.is_empty();
    let mut stashed = false;
    if dirty {
        if !spec.stash {
            return Err("有未提交的改动；先提交，或在设置里打开「自动暂存」".to_string());
        }
        log("暂存未提交的改动…");
        run(dir, &["stash", "push", "--quiet", "-m", "repoman"])?;
        stashed = true;
    }

    let mut outcome = fast_forward(spec, log);
    if stashed {
        match run(dir, &["stash", "pop", "--quiet"]) {
            Ok(_) => log("已恢复暂存的改动"),
            Err(error) => {
                let restore =
                    format!("恢复暂存的改动失败，改动仍在 git stash 里，工作区可能有冲突：{error}");
                outcome = Err(match outcome {
                    Ok(_) => restore,
                    Err(first) => format!("{first}；{restore}"),
                });
            }
        }
    }
    outcome.map(|mut report| {
        report.stashed = stashed;
        report
    })
}

/// Brings the remote-tracking ref of the configured branch up to date without touching the
/// branch or the working tree, so the behind count is what the remote holds right now.
///
/// Returns the commits the remote has that the local branch does not, that is the number an
/// update would bring in.
pub fn fetch(spec: &Spec) -> Result<u32, String> {
    check_clone(spec)?;
    fetch_ref(spec).map_err(network_hint)?;
    let short = format!("{}/{}", spec.remote, spec.branch.trim());
    Ok(count(spec.path.as_path(), &format!("HEAD..{short}")).unwrap_or(0))
}

/// The checks every operation makes: a branch to work on, and a work tree to work in.
fn check_clone(spec: &Spec) -> Result<(), String> {
    if spec.branch.trim().is_empty() {
        return Err("还没有设置目标分支".to_string());
    }
    let dir = spec.path.as_path();
    if !dir.is_dir() {
        return Err(format!("目录不存在：{}", dir.display()));
    }
    if run(dir, &["rev-parse", "--is-inside-work-tree"]).is_err() {
        return Err("不是 Git 工作区".to_string());
    }
    Ok(())
}

/// Fetches the configured branch into its remote-tracking ref.
///
/// The `+` lets a rewritten remote branch land here, as it would with a plain `git fetch`,
/// so the status shows what really happened instead of a stale count; the fast-forward that
/// may follow then refuses to merge it.
fn fetch_ref(spec: &Spec) -> Result<(), String> {
    let branch = spec.branch.trim();
    let refspec = format!("+refs/heads/{branch}:{}", tracking_ref(spec));
    run(
        spec.path.as_path(),
        &["fetch", "--no-tags", &spec.remote, &refspec],
    )?;
    Ok(())
}

fn fast_forward(spec: &Spec, log: &mut dyn FnMut(&str)) -> Result<Report, String> {
    let dir = spec.path.as_path();
    let branch = spec.branch.trim();

    log(&format!("拉取 {}/{}", spec.remote, branch));
    fetch_ref(spec).map_err(network_hint)?;

    let short = format!("{}/{}", spec.remote, branch);
    // Counted before the checkout, so a branch created from the remote still reports what it
    // brought in rather than nothing.
    let gained = count(dir, &format!("HEAD..{short}")).unwrap_or(0);
    if succeeded(
        dir,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    ) {
        log(&format!("切换到 {branch}"));
        run(dir, &["checkout", branch])?;
    } else {
        log(&format!("从 {short} 创建本地分支 {branch}"));
        run(
            dir,
            &["checkout", "--quiet", "-b", branch, "--track", &short],
        )?;
    }

    log(&format!("快进合并 {short}"));
    run(dir, &["merge", "--ff-only", "--no-edit", &short])?;
    let ahead = count(dir, &format!("{short}..HEAD")).unwrap_or(0);
    if gained == 0 {
        log("已经是最新");
    } else {
        log(&format!("快进 {gained} 个提交"));
    }
    Ok(Report {
        gained,
        ahead,
        stashed: false,
    })
}

/// Moves `path` to the system trash, returning where it went.
pub fn trash(path: &Path) -> Result<PathBuf, String> {
    if !path.exists() {
        return Err(format!("目录不存在：{}", path.display()));
    }
    #[cfg(target_os = "macos")]
    {
        let trash = home_dir().join(".Trash");
        move_into(&trash, path)
            .map_err(|error| format!("{error}。跨磁盘移动失败时请用 Finder 手动移到废纸篓"))
    }
    #[cfg(target_os = "windows")]
    {
        trash_windows(path)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        trash_freedesktop(path)
    }
}

/// Moves `path` into `directory`, adding " 2", " 3"… when the name is taken.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn move_into(directory: &Path, path: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(directory)
        .map_err(|error| format!("无法创建 {}：{error}", directory.display()))?;
    let name = path
        .file_name()
        .ok_or_else(|| "看不出仓库的目录名".to_string())?;
    let mut target = directory.join(name);
    let mut suffix = 2;
    while target.exists() {
        target = directory.join(format!("{} {suffix}", name.to_string_lossy()));
        suffix += 1;
    }
    fs::rename(path, &target).map_err(|error| format!("无法移到废纸篓：{error}"))?;
    Ok(target)
}

#[cfg(target_os = "windows")]
fn trash_windows(path: &Path) -> Result<PathBuf, String> {
    let quoted = path.display().to_string().replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName Microsoft.VisualBasic; \
         [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory('{quoted}', \
         'OnlyErrorDialogs', 'SendToRecycleBin')"
    );
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("无法调用 PowerShell：{error}"))?;
    if output.status.success() {
        Ok(path.to_path_buf())
    } else {
        Err(format!("无法移到回收站：{}", message(&output)))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn trash_freedesktop(path: &Path) -> Result<PathBuf, String> {
    for (program, arguments) in [("gio", vec!["trash"]), ("trash-put", Vec::new())] {
        let mut command = Command::new(program);
        command.args(&arguments).arg(path).stdin(Stdio::null());
        match command.output() {
            Ok(output) if output.status.success() => return Ok(path.to_path_buf()),
            Ok(output) => return Err(format!("{program} 失败：{}", message(&output))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("无法运行 {program}：{error}")),
        }
    }
    Err("没有找到 gio 或 trash-put，无法移到回收站".to_string())
}

/// Opens the repository folder in the platform's file manager.
pub fn reveal(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(path);
        command
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("explorer");
        command.arg(path);
        command
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(path);
        command
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法打开 {}：{error}", path.display()))
}

/// The ref a clone's branch is tracked at, such as `refs/remotes/origin/main`.
fn tracking_ref(spec: &Spec) -> String {
    format!("refs/remotes/{}/{}", spec.remote, spec.branch.trim())
}

fn current_branch(dir: &Path) -> Option<String> {
    // A newly cloned empty remote has a branch name but no commit to resolve yet.
    let head = run(dir, &["symbolic-ref", "--quiet", "HEAD"]).ok()?;
    head.strip_prefix("refs/heads/").map(str::to_owned)
}

/// The branch `origin/HEAD` points at, which a detached clone falls back to.
fn default_branch(dir: &Path) -> Option<String> {
    let name = run(
        dir,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    )
    .ok()?;
    name.rsplit_once('/').map(|(_, branch)| branch.to_string())
}

fn remotes(dir: &Path) -> Vec<String> {
    run(dir, &["remote"])
        .map(|list| {
            list.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The unfinished operation in `dir`, if any.
fn in_progress(dir: &Path) -> Option<String> {
    for (file, label) in OPERATIONS {
        let Ok(path) = run(dir, &["rev-parse", "--git-path", file]) else {
            continue;
        };
        if dir.join(path).exists() {
            return Some(label.to_string());
        }
    }
    None
}

/// The number of commits in `range`, or why git could not count them.
fn count(dir: &Path, range: &str) -> Result<u32, String> {
    let text = run(dir, &["rev-list", "--count", range])?;
    text.trim()
        .parse()
        .map_err(|_| format!("读不出提交数：{text}"))
}

/// Tells every later git call which proxy to use, with what [`crate::proxy::detect`] found. A
/// window started from Finder inherits no shell environment, so without this git would dial a
/// blocked remote directly; it is set again before each batch so starting or stopping the
/// proxy program does not need a restart.
pub fn set_proxy(url: Option<&str>) {
    *proxy_cell().write().expect("the proxy lock") = url.map(str::to_string);
}

fn proxy_url() -> Option<String> {
    proxy_cell().read().expect("the proxy lock").clone()
}

/// Whether git is being told about a proxy, for the message a failed fetch gets.
fn has_proxy() -> bool {
    proxy_cell().read().expect("the proxy lock").is_some()
}

fn command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null());
    if let Some(proxy) = proxy_url() {
        // Per invocation, so the user's git config is never written to.
        command.arg("-c").arg(format!("http.proxy={proxy}"));
    }
    command
}

/// Runs git in `dir` and returns its trimmed stdout, or the reason it failed.
fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = command(dir).args(args).output().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "没有找到 git 命令，请先安装 Git".to_string()
        } else {
            format!("无法运行 git：{error}")
        }
    })?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(message(&output))
    }
}

/// Whether git exited cleanly, for probes whose failure is an answer.
fn succeeded(dir: &Path, args: &[&str]) -> bool {
    command(dir)
        .args(args)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

/// The most useful line of a failed run: the `fatal:` or `error:` one if there is one,
/// else the first with text.
/// Adds the one thing the user needs when a fetch cannot reach the remote: it had no proxy, so
/// the window's environment is the first thing to look at.
fn network_hint(error: String) -> String {
    let dialled = error.contains("Couldn't connect to server")
        || error.contains("Failed to connect")
        || error.contains("Could not resolve host");
    if dialled && !has_proxy() {
        format!("{error}（本次没有走代理，直连失败：检查系统代理设置，或给 git 配置 http.proxy）")
    } else {
        error
    }
}

fn message(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stderr
        .lines()
        .chain(stdout.lines())
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let important = lines
        .iter()
        .find(|line| line.starts_with("fatal:") || line.starts_with("error:"));
    match important.or_else(|| lines.first()) {
        Some(line) => line.to_string(),
        None => format!("git 退出码 {}", output.status.code().unwrap_or(-1)),
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dial_out_failure_says_the_run_had_no_proxy() {
        let error = "fatal: unable to access 'https://github.com/openai/codex.git/': Failed to connect to github.com port 443 after 75023 ms: Couldn't connect to server";
        let hinted = network_hint(error.to_string());
        assert!(
            hinted.starts_with(error),
            "the git message is kept as it was"
        );
        assert!(
            hinted.contains("没有走代理"),
            "and the likely cause is named"
        );
    }

    #[test]
    fn another_failure_is_left_alone() {
        let error = "有未完成的合并，请先处理".to_string();
        assert_eq!(network_hint(error.clone()), error);
    }

    /// A directory under the system temporary folder, removed when the test ends.
    struct Sandbox {
        root: PathBuf,
    }

    impl Sandbox {
        fn new(tag: &str) -> Sandbox {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir()
                .join(format!("repoman-git-{}-{tag}-{unique}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).expect("the sandbox");
            Sandbox { root }
        }

        fn join(&self, name: &str) -> PathBuf {
            self.root.join(name)
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    /// Runs git with a throwaway identity, so the developer's own settings do not leak in.
    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    /// A bare origin, a seed clone that pushed `main`, and a clone of it.
    ///
    /// Returns the sandbox, the bare origin, and the clone `repo`.
    fn fixture(tag: &str) -> (Sandbox, PathBuf, PathBuf) {
        let sandbox = Sandbox::new(tag);
        let origin = sandbox.join("origin.git");
        fs::create_dir_all(&origin).expect("the origin");
        git(&origin, &["init", "--bare", "--quiet"]);

        let seed = sandbox.join("seed");
        fs::create_dir_all(&seed).expect("the seed");
        git(&seed, &["init", "--quiet", "-b", "main"]);
        fs::write(seed.join("README.md"), "one\n").expect("write");
        git(&seed, &["add", "README.md"]);
        git(&seed, &["commit", "--quiet", "-m", "one"]);
        git(
            &seed,
            &[
                "remote",
                "add",
                "origin",
                origin.to_str().expect("utf-8 path"),
            ],
        );
        git(&seed, &["push", "--quiet", "-u", "origin", "main"]);

        let repo = sandbox.join("repo");
        git(
            &sandbox.root,
            &[
                "clone",
                "--quiet",
                origin.to_str().expect("utf-8 path"),
                "repo",
            ],
        );
        (sandbox, origin, repo)
    }

    fn advance_origin(seed: &Path, text: &str, commit: &str) {
        fs::write(seed.join("README.md"), text).expect("write");
        git(seed, &["add", "README.md"]);
        git(seed, &["commit", "--quiet", "-m", commit]);
        git(seed, &["push", "--quiet", "origin", "main"]);
    }

    fn spec(repo: &Path) -> Spec {
        Spec {
            path: repo.to_path_buf(),
            remote: "origin".to_string(),
            branch: "main".to_string(),
            stash: false,
        }
    }

    #[test]
    fn clone_links_resolve_to_one_safe_child_directory() {
        let parent = Path::new("my projects");
        for url in [
            " https://github.com/org/example.git/ ",
            "https://host/team/example",
            "git@host:org/example.git",
            "git@host:example",
            "ssh://git@host:2222/org/example.git",
        ] {
            let request = CloneRequest::new(url, parent).expect(url);
            assert_eq!(request.target, parent.join("example"));
            assert_eq!(request.url, url.trim());
        }
        for url in [
            "",
            "not a link",
            "https://host/",
            "https://host/.git",
            "https://host/..",
            "git@host:org/...git",
            "https://host/a\\b",
            "--upload-pack=cmd",
            "ext::command",
            "https://token@host/repo",
            "https://host/repo?token=secret",
        ] {
            assert!(CloneRequest::new(url, parent).is_err(), "{url}");
        }
    }

    #[test]
    fn clone_never_reuses_an_existing_destination() {
        let sandbox = Sandbox::new("clone-existing");
        let request = CloneRequest::new("file:///missing/example.git", &sandbox.root).unwrap();
        fs::create_dir(&request.target).unwrap();
        assert!(request.run().unwrap_err().contains("目标已存在"));
        let keep = request.target.join("important");
        fs::write(&keep, "keep me").unwrap();
        assert!(request.run().unwrap_err().contains("目标已存在"));
        assert_eq!(fs::read_to_string(keep).unwrap(), "keep me");
    }

    #[test]
    fn a_new_clone_can_fetch_and_update_like_an_existing_one() {
        let (sandbox, origin, _) = fixture("clone-and-track");
        let parent = sandbox.join("my projects");
        fs::create_dir(&parent).unwrap();
        let url = format!(
            "file:///{}",
            origin
                .to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        let request = CloneRequest::new(&url, &parent).unwrap();
        let detected = request.run().unwrap();
        assert_eq!(detected.root, parent.join("origin").canonicalize().unwrap());
        assert_eq!(detected.branch, "main");
        assert_eq!(detected.remote, "origin");
        advance_origin(&sandbox.join("seed"), "two\n", "second");
        let repo = spec(&detected.root);
        assert_eq!(fetch(&repo), Ok(1));
        assert_eq!(update(&repo, &mut |_| {}).unwrap().gained, 1);
        assert_eq!(
            fs::read_to_string(repo.path.join("README.md")).unwrap(),
            "two\n"
        );
    }

    #[test]
    fn detect_finds_the_root_branch_and_remote() {
        let (sandbox, _, repo) = fixture("detect");
        fs::create_dir_all(repo.join("nested")).expect("nested");
        let detected = detect(&repo.join("nested")).expect("a clone");
        // git reports the real path, which on macOS is not the one under /var.
        assert_eq!(detected.root, repo.canonicalize().expect("the clone"));
        assert_eq!(detected.branch, "main");
        assert_eq!(detected.remote, "origin");

        assert!(
            detect(&sandbox.join("origin.git")).is_err(),
            "a bare repo has no work tree"
        );
        let plain = sandbox.join("plain");
        fs::create_dir_all(&plain).expect("plain");
        assert_eq!(detect(&plain), Err("这个文件夹不是 Git 仓库".to_string()));
        assert!(detect(&sandbox.join("missing")).is_err());
    }

    #[test]
    fn inspect_reports_what_the_last_fetch_left() {
        let (sandbox, origin, repo) = fixture("inspect");
        let status = inspect(&spec(&repo));
        assert_eq!(status.problem, None);
        assert_eq!(status.branch.as_deref(), Some("main"));
        assert_eq!((status.ahead, status.behind), (0, 0));
        assert!(!status.dirty);

        // A second clone pushes a commit; this clone only knows about it after a fetch.
        let other = sandbox.join("other");
        git(
            &sandbox.root,
            &[
                "clone",
                "--quiet",
                origin.to_str().expect("utf-8 path"),
                "other",
            ],
        );
        fs::write(other.join("README.md"), "two\n").expect("write");
        git(&other, &["commit", "--quiet", "-am", "two"]);
        git(&other, &["push", "--quiet", "origin", "main"]);

        assert_eq!(inspect(&spec(&repo)).behind, 0);
        git(&repo, &["fetch", "--quiet", "origin"]);
        assert_eq!(inspect(&spec(&repo)).behind, 1);

        fs::write(repo.join("README.md"), "local\n").expect("write");
        assert!(inspect(&spec(&repo)).dirty);

        let missing = Spec {
            path: sandbox.join("gone"),
            ..spec(&repo)
        };
        assert!(inspect(&missing).missing);
        assert_eq!(inspect(&missing).problem.as_deref(), Some("目录不存在"));
    }

    #[test]
    fn fetch_makes_the_behind_count_current_without_moving_anything() {
        let (sandbox, _origin, repo) = fixture("fetch");
        let seed = sandbox.join("seed");
        advance_origin(&seed, "two\n", "two");

        let before = branch_tip(&repo, "main");
        assert_eq!(inspect(&spec(&repo)).behind, 0, "nothing fetched yet");
        assert_eq!(fetch(&spec(&repo)).expect("the fetch"), 1);
        assert_eq!(inspect(&spec(&repo)).behind, 1);
        assert_eq!(
            branch_tip(&repo, "main"),
            before,
            "the local branch did not move"
        );
        assert_eq!(
            fs::read_to_string(repo.join("README.md")).expect("read"),
            "one\n",
            "the working tree is left alone"
        );
        assert_eq!(
            fetch(&spec(&repo)).expect("a second fetch"),
            1,
            "an update would still bring one commit"
        );

        let missing = Spec {
            path: sandbox.join("gone"),
            ..spec(&repo)
        };
        assert!(
            fetch(&missing)
                .expect_err("no directory")
                .starts_with("目录不存在")
        );
    }

    /// The sha a branch points at.
    fn branch_tip(dir: &Path, branch: &str) -> String {
        git(dir, &["rev-parse", &format!("refs/heads/{branch}")])
    }

    #[test]
    fn update_fast_forwards_and_counts_the_commits() {
        let (sandbox, origin, repo) = fixture("update");
        let seed = sandbox.join("seed");
        advance_origin(&seed, "two\n", "two");
        advance_origin(&seed, "three\n", "three");

        let mut lines = Vec::new();
        let report =
            update(&spec(&repo), &mut |line| lines.push(line.to_string())).expect("a fast-forward");
        assert_eq!(report.gained, 2);
        assert_eq!(report.ahead, 0);
        assert!(!report.stashed);
        assert_eq!(
            fs::read_to_string(repo.join("README.md")).expect("read"),
            "three\n"
        );
        assert!(
            lines.iter().any(|line| line.contains("快进 2 个提交")),
            "{lines:?}"
        );

        // Nothing new: the next run is a no-op that still succeeds.
        let report = update(&spec(&repo), &mut |_| ()).expect("up to date");
        assert_eq!(report.gained, 0);
        assert_eq!(report.summary(), "已是最新");
        let _ = origin;
    }

    #[test]
    fn a_dirty_clone_is_refused_unless_stashing_is_allowed() {
        let (sandbox, origin, repo) = fixture("dirty");
        let seed = sandbox.join("seed");
        advance_origin(&seed, "two\n", "two");
        // A change in a file the remote did not touch, so restoring it cannot conflict.
        fs::write(repo.join("NOTES.md"), "draft\n").expect("write");
        git(&repo, &["add", "NOTES.md"]);

        let error = update(&spec(&repo), &mut |_| ()).expect_err("a dirty clone");
        assert!(error.contains("未提交的改动"), "{error}");
        assert_eq!(
            fs::read_to_string(repo.join("NOTES.md")).expect("read"),
            "draft\n",
            "the new file stays"
        );

        let with_stash = Spec {
            stash: true,
            ..spec(&repo)
        };
        let report = update(&with_stash, &mut |_| ()).expect("stash, update, restore");
        assert_eq!(report.gained, 1);
        assert!(report.stashed);
        assert_eq!(
            fs::read_to_string(repo.join("README.md")).expect("read"),
            "two\n",
            "the branch moved"
        );
        assert_eq!(
            fs::read_to_string(repo.join("NOTES.md")).expect("read"),
            "draft\n",
            "the change comes back"
        );
        let status = inspect(&spec(&repo));
        assert!(status.dirty, "the restored change is uncommitted again");
        assert_eq!(status.behind, 0);
        let _ = origin;
    }

    #[test]
    fn a_stash_that_conflicts_with_the_update_stays_in_the_stash() {
        let (sandbox, origin, repo) = fixture("stash-conflict");
        let seed = sandbox.join("seed");
        advance_origin(&seed, "remote\n", "remote");
        fs::write(repo.join("README.md"), "local edit\n").expect("write");

        let with_stash = Spec {
            stash: true,
            ..spec(&repo)
        };
        let error = update(&with_stash, &mut |_| ()).expect_err("the restore conflicts");
        assert!(error.contains("仍在 git stash 里"), "{error}");
        let conflicted = fs::read_to_string(repo.join("README.md")).expect("read");
        assert!(
            conflicted.contains("<<<<<<<"),
            "the conflict is left to resolve: {conflicted}"
        );
        assert!(
            git(&repo, &["stash", "list"]).contains("repoman"),
            "the edit is kept in the stash"
        );
        let _ = origin;
    }

    #[test]
    fn a_diverged_branch_is_not_rewritten() {
        let (sandbox, origin, repo) = fixture("diverged");
        let seed = sandbox.join("seed");
        advance_origin(&seed, "remote\n", "remote");
        fs::write(repo.join("NOTES.md"), "local\n").expect("write");
        git(&repo, &["add", "NOTES.md"]);
        git(&repo, &["commit", "--quiet", "-m", "local"]);

        let error = update(&spec(&repo), &mut |_| ()).expect_err("a diverged branch");
        assert!(
            error.contains("fast-forward") || error.contains("fast forward"),
            "{error}"
        );
        assert_eq!(
            fs::read_to_string(repo.join("NOTES.md")).expect("read"),
            "local\n",
            "the local commit survives"
        );
        let _ = origin;
    }

    #[test]
    fn a_new_branch_is_created_from_the_remote() {
        let (sandbox, origin, repo) = fixture("new-branch");
        let seed = sandbox.join("seed");
        git(&seed, &["checkout", "--quiet", "-b", "topic"]);
        fs::write(seed.join("topic.txt"), "topic\n").expect("write");
        git(&seed, &["add", "topic.txt"]);
        git(&seed, &["commit", "--quiet", "-m", "topic"]);
        git(&seed, &["push", "--quiet", "-u", "origin", "topic"]);
        git(&seed, &["checkout", "--quiet", "main"]);
        git(&repo, &["fetch", "--quiet", "origin"]);

        let spec = Spec {
            branch: "topic".to_string(),
            ..spec(&repo)
        };
        let report = update(&spec, &mut |_| ()).expect("a fresh branch");
        assert_eq!(report.gained, 1);
        assert_eq!(
            fs::read_to_string(repo.join("topic.txt")).expect("read"),
            "topic\n"
        );
        assert_eq!(current_branch(&repo).as_deref(), Some("topic"));
        let _ = origin;
    }

    #[test]
    fn a_non_repository_and_a_blank_branch_are_refused() {
        let sandbox = Sandbox::new("refusals");
        let plain = sandbox.join("plain");
        fs::create_dir_all(&plain).expect("plain");
        let spec = Spec {
            path: plain,
            remote: "origin".into(),
            branch: "main".into(),
            stash: false,
        };
        assert_eq!(
            update(&spec, &mut |_| ()),
            Err("不是 Git 工作区".to_string())
        );

        let blank = Spec {
            branch: "  ".into(),
            ..spec
        };
        assert_eq!(
            update(&blank, &mut |_| ()),
            Err("还没有设置目标分支".to_string())
        );
    }

    #[test]
    fn move_into_the_trash_avoids_taken_names() {
        let sandbox = Sandbox::new("trash");
        let trash = sandbox.join("trash");
        let first = sandbox.join("repo");
        fs::create_dir_all(&first).expect("first");
        fs::write(first.join("a.txt"), "a").expect("write");

        let moved = move_into(&trash, &first).expect("moved");
        assert!(!first.exists());
        assert_eq!(moved, trash.join("repo"));

        let second = sandbox.join("repo");
        fs::create_dir_all(&second).expect("second");
        let moved = move_into(&trash, &second).expect("moved again");
        assert_eq!(moved, trash.join("repo 2"));
        assert!(moved.join("a.txt").exists() || moved.is_dir());
    }

    #[test]
    fn the_summary_reads_like_a_sentence() {
        let report = Report {
            gained: 3,
            ahead: 1,
            stashed: true,
        };
        assert_eq!(report.summary(), "更新 3 个提交，本地领先 1（已恢复暂存）");
    }
}
