//! The app: the list on disk, the batch running in the background, and the actions the
//! interface triggers.
//!
//! The frame is immediate, so a click sets a flag, the flag changes state here, and the
//! next frame draws the result. Actions that take time — everything that touches git —
//! are handed to [`Runner`] and report back through [`Event`]s.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use cpui::{App, Ui, Waker};

use crate::git::{self, Report, Spec, Status};
use crate::logs::{APP, Level, Log};
use crate::model::{self, AddError, Config, GroupError};
use crate::update::{Event, Job, Runner, Work};

/// The dialog the add form lives in.
pub(crate) const ADD_DIALOG: &str = "add-repo";
/// The dialog that edits one repository.
pub(crate) const EDIT_DIALOG: &str = "edit-repo";
/// The dialog that creates or renames a group.
pub(crate) const GROUP_DIALOG: &str = "group";
/// The confirmation before moving a repository to the trash.
pub(crate) const DELETE_DIALOG: &str = "delete-repo";
/// The confirmation after the trash refused, asking about a permanent delete.
pub(crate) const PURGE_DIALOG: &str = "purge-repo";
/// The confirmation before removing a group.
pub(crate) const GROUP_DELETE_DIALOG: &str = "delete-group";
/// The key of the folder picker the add form opens.
pub(crate) const FOLDER_KEY: &str = "choose-folder";

/// What the last run did to one repository, shown in its row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Not touched yet in this run, or looked at again since.
    #[default]
    Idle,
    /// A job is working on it; the kind says whether it fetches or merges.
    Running(Work),
    Succeeded(String),
    Failed(String),
}

impl Phase {
    /// Whether a job is working on the row right now.
    pub fn is_running(&self) -> bool {
        matches!(self, Phase::Running(_))
    }
}

/// A repository's row: what git last said about it, and what the run did.
///
/// `status` stays `None` until the first inspection, so a repository that was just added
/// reads 「还没检查」 instead of guessing at a branch nobody looked at yet.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub status: Option<Status>,
    pub phase: Phase,
}

/// What the add dialog holds while it is open.
#[derive(Clone, Debug, Default)]
pub struct AddForm {
    pub path: String,
    pub from_url: bool,
    pub url: String,
    pub parent: String,
    pub group: Option<u64>,
    pub error: Option<String>,
}

impl AddForm {
    pub(crate) fn clone_request(&self) -> Result<git::CloneRequest, String> {
        if self.url.trim().is_empty() {
            return Err("请粘贴仓库链接".into());
        }
        let parent = model::expand_path(&self.parent).map_err(|_| "请选择保存位置")?;
        git::CloneRequest::new(&self.url, &parent)
    }
}

/// What the settings dialog holds.
#[derive(Clone, Debug)]
pub struct EditForm {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub branch: String,
    pub group: Option<u64>,
    pub stash: bool,
    pub updated: Option<String>,
    pub error: Option<String>,
}

/// What the group dialog holds, for a new group or a rename.
#[derive(Clone, Debug)]
pub struct GroupForm {
    /// The group being renamed; `None` creates one.
    pub id: Option<u64>,
    pub name: String,
    pub error: Option<String>,
}

/// One repository line as the row drawing sees it, copied out of the state.
#[derive(Clone, Debug)]
pub struct Row {
    pub id: u64,
    pub name: String,
    pub path: String,
    pub branch: String,
    pub stash: bool,
    pub updated: Option<String>,
    pub status: Option<Status>,
    pub phase: Phase,
}

/// One group as the window draws it.
#[derive(Clone, Debug)]
pub struct Section {
    pub group: Option<u64>,
    pub name: String,
    pub rows: Vec<Row>,
}

/// Something the interface asks for, applied once the frame has been declared.
#[derive(Clone, Debug)]
pub enum Action {
    /// Update these repositories.
    Update(Vec<u64>),
    /// Fetch these repositories' remote branches without merging them.
    Fetch(Vec<u64>),
    /// Refresh every repository's status.
    Inspect,
    AddRepo,
    Edit(u64),
    Reveal(u64),
    NewGroup,
    RenameGroup(u64),
    DeleteGroup(u64),
    /// Open the folder the run log is written to.
    OpenLogs,
}

/// A dialog to open on the next frame, for previews and tests.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewDialog {
    Add,
    Clone,
    Edit(u64),
    Group,
    Delete(u64),
    Purge(u64),
    GroupDelete(u64),
}

/// The whole application.
pub struct RepoMan {
    pub(crate) config: Config,
    pub(crate) storage: PathBuf,
    pub(crate) views: HashMap<u64, View>,
    pub(crate) runner: Runner,
    /// Repositories waiting for the running batch to end.
    pending: Vec<Job>,
    /// The repositories of the running batch, for the summary when it ends.
    batch: Vec<u64>,
    batch_total: usize,
    batch_done: usize,
    batch_work: Option<Work>,
    /// The log on disk; `None` when it could not be opened, or in previews and tests that do
    /// not care about it.
    log: Option<Log>,
    /// Set once, so a disk that refuses to take the log is reported once and not every line.
    log_failed: bool,
    /// What the search box holds.
    pub(crate) search: String,
    pub(crate) add: Option<AddForm>,
    /// While queued or running the add form stays intact, even if the dialog is hidden.
    pub(crate) cloning: Option<git::CloneRequest>,
    pub(crate) edit: Option<EditForm>,
    pub(crate) group_form: Option<GroupForm>,
    pub(crate) confirm_delete: Option<u64>,
    /// A move to the trash failed; this asks whether to delete for good.
    pub(crate) confirm_purge: Option<(u64, String)>,
    pub(crate) confirm_group: Option<u64>,
    /// A dialog to open at the start of the next frame.
    queued_dialog: Option<&'static str>,
    /// Problems worth telling the user about; the footer shows the first one.
    pub(crate) warnings: Vec<String>,
    waker: Option<Waker>,
    toast: Option<(String, bool)>,
    /// Set until the first frame has asked for every status.
    scan_now: bool,
}

impl Default for RepoMan {
    fn default() -> RepoMan {
        RepoMan::new()
    }
}

impl RepoMan {
    /// Opens the list and the run log on disk.
    pub fn new() -> RepoMan {
        let storage = model::storage_path();
        let config = model::load(&storage);
        let mut app = RepoMan::from_config(config, storage);
        match Log::open(&model::log_dir()) {
            Ok(log) => app.log = Some(log),
            Err(error) => app.warnings.push(format!("打不开运行日志：{error}")),
        }
        // A window opened from the Finder or the Dock inherits no shell environment, so the
        // proxy is looked up here and handed to git; the line says which one, so a failing
        // fetch can be explained by the log alone.
        app.refresh_proxy();
        app
    }

    /// Looks for the proxy again and records what git will use. Cheap enough to run before
    /// every batch: it means starting or stopping the proxy program takes effect without a
    /// restart, and each batch's log starts by saying whether it went through one.
    fn refresh_proxy(&mut self) {
        let proxy = crate::proxy::detect();
        git::set_proxy(proxy.url());
        self.log(Level::Info, APP, &proxy.describe());
    }

    /// The same app on a list already in memory, without touching the disk or git. Previews
    /// and tests use it.
    pub fn from_config(config: Config, storage: PathBuf) -> RepoMan {
        RepoMan {
            config,
            storage,
            views: HashMap::new(),
            runner: Runner::new(),
            pending: Vec::new(),
            batch: Vec::new(),
            batch_total: 0,
            batch_done: 0,
            batch_work: None,
            log: None,
            log_failed: false,
            search: String::new(),
            add: None,
            cloning: None,
            edit: None,
            group_form: None,
            confirm_delete: None,
            confirm_purge: None,
            confirm_group: None,
            queued_dialog: None,
            warnings: Vec::new(),
            waker: None,
            toast: None,
            scan_now: false,
        }
    }

    /// Writes the run log next to the list, so the window has somewhere to put it.
    pub fn with_log(mut self, log: Log) -> RepoMan {
        self.log = Some(log);
        self
    }

    /// The first launch reads every repository's status once.
    pub fn scanning_on_start(mut self) -> RepoMan {
        self.scan_now = true;
        self
    }

    /// Takes in everything the batch and the dialogs produced since the last frame.
    fn drain(&mut self, ui: &mut Ui) {
        if self.waker.is_none() {
            self.waker = Some(ui.waker());
        }
        for event in self.runner.poll() {
            match event {
                Event::Started(id, work) => self.started(id, work),
                Event::Line(id, line) => {
                    let source = self.source_of(id);
                    self.log(Level::Info, &source, &line);
                }
                Event::Updated(id, Ok(report)) => {
                    let summary = report.summary();
                    let source = self.source_of(id);
                    self.log(Level::Info, &source, &summary);
                    self.view(id).phase = Phase::Succeeded(summary);
                    self.batch_done += 1;
                    if let Some(repository) = self.config.repo_mut(id) {
                        repository.updated = Some(stamp());
                    }
                    self.persist();
                }
                Event::Updated(id, Err(error)) => {
                    let source = self.source_of(id);
                    self.log(Level::Error, &source, &format!("失败：{error}"));
                    self.view(id).phase = Phase::Failed(error);
                    self.batch_done += 1;
                }
                Event::Fetched(id, result, elapsed) => self.fetched(id, result, elapsed),
                Event::Inspected(id, status) => self.view(id).status = Some(status),
                Event::Cloned(result) => {
                    self.cloning = None;
                    let group = self.add.as_ref().and_then(|form| form.group);
                    match result.and_then(|repo| self.track(repo, group)) {
                        Ok(()) => {
                            self.add = None;
                            ui.close_dialog(ADD_DIALOG);
                        }
                        Err(error) => {
                            self.log(Level::Error, APP, &format!("克隆添加失败：{error}"));
                            if let Some(form) = self.add.as_mut() {
                                form.error = Some(error.clone());
                            }
                            if !ui.is_dialog_open(ADD_DIALOG) {
                                self.notify(format!("克隆添加失败：{error}"), false);
                            }
                        }
                    }
                }
                Event::Done => self.finish_batch(),
            }
        }
        if self.scan_now {
            self.scan_now = false;
            self.inspect_all();
        }
        self.start_pending();
    }

    /// A job began. Only work that reports back shows on the row: an inspection has no
    /// matching [`Event::Updated`] or [`Event::Fetched`], so a spinner started for one would
    /// never stop and would keep the row's buttons disabled for good.
    fn started(&mut self, id: u64, work: Work) {
        self.view(id).phase = match work {
            Work::Update | Work::Fetch => Phase::Running(work),
            // An inspection replaces what the last run said with what git reports now, so
            // the row falls back to its status instead of keeping a stale summary.
            Work::Inspect => Phase::Idle,
        };
    }

    /// A fetch finished: the row says what an update would now bring in, and the run log
    /// keeps the same line plus how long the network took, which is the number to look at when
    /// a refresh feels stuck.
    fn fetched(&mut self, id: u64, result: Result<u32, String>, elapsed: Duration) {
        let (phase, line) = match result {
            Ok(new) => {
                let text = match new {
                    0 => "远端没有新提交".to_string(),
                    1 => "远端有 1 个新提交".to_string(),
                    count => format!("远端有 {count} 个新提交"),
                };
                (Phase::Succeeded(text.clone()), text)
            }
            Err(error) => (Phase::Failed(error.clone()), format!("失败：{error}")),
        };
        self.batch_done += 1;
        self.view(id).phase = phase;
        let level = match self.view(id).phase {
            Phase::Failed(_) => Level::Error,
            _ => Level::Info,
        };
        let source = self.source_of(id);
        let line = format!("{line}（耗时 {:.1}s）", elapsed.as_secs_f64());
        self.log(level, &source, &line);
    }

    /// Appends one line to the run log on disk. A log that cannot be written says so once.
    fn log(&mut self, level: Level, source: &str, message: &str) {
        let Some(log) = &mut self.log else {
            return;
        };
        if let Err(error) = log.line(level, source, message)
            && !self.log_failed
        {
            self.log_failed = true;
            self.warnings.push(format!("写不进运行日志：{error}"));
        }
    }

    /// A repository's name for the log's source column; its id when it is gone already.
    fn source_of(&self, id: u64) -> String {
        self.config
            .repo(id)
            .map(|repo| model::repo_name(&repo.path))
            .unwrap_or_else(|| format!("#{id}"))
    }

    /// Opens the folder holding the log files, so they can be read in a real editor. The folder
    /// is made first: nothing else creates it, and a machine that never managed to write a log
    /// would otherwise find nothing to open.
    fn open_logs(&mut self) {
        let dir = model::log_dir();
        if let Err(error) = fs::create_dir_all(&dir) {
            self.notify(format!("建不了日志文件夹：{error}"), false);
            return;
        }
        if let Err(error) = git::reveal(&dir) {
            self.notify(error, false);
        }
    }

    /// The entries written so far, oldest first, so a test can read back what was logged.
    #[cfg(test)]
    pub fn log_entries(&self, count: usize) -> Vec<crate::logs::Entry> {
        self.log
            .as_ref()
            .map(|log| log.tail(count))
            .unwrap_or_default()
    }

    /// Summarises the batch that just ended, then starts whatever queued up behind it.
    fn finish_batch(&mut self) {
        let (mut ok, mut failed) = (0, 0);
        for id in &self.batch {
            match self.views.get(id).map(|view| &view.phase) {
                Some(Phase::Succeeded(_)) => ok += 1,
                Some(Phase::Failed(_)) => failed += 1,
                _ => {}
            }
        }
        let work = self.batch_work.take();
        let total = self.batch.len();
        self.batch.clear();
        self.batch_total = 0;
        self.batch_done = 0;
        let noun = match work {
            Some(Work::Update) => "更新",
            Some(Work::Fetch) => "刷新远端",
            Some(Work::Inspect) | None => return,
        };
        if total == 0 {
            return;
        }
        if failed == 0 {
            self.notify(format!("{noun}结束：{ok} 个仓库都成功"), true);
        } else {
            self.notify(format!("{noun}结束：成功 {ok}，失败 {failed}"), false);
        }
    }

    fn view(&mut self, id: u64) -> &mut View {
        self.views.entry(id).or_default()
    }

    /// What updating repository `id` means.
    fn spec(&self, id: u64) -> Option<Spec> {
        self.config.repo(id).map(|repo| Spec {
            path: repo.path.clone(),
            remote: repo.remote.clone(),
            branch: repo.branch.clone(),
            stash: repo.stash,
        })
    }

    fn jobs(&self, ids: Vec<u64>, work: Work) -> Vec<Job> {
        ids.into_iter()
            .filter_map(|id| self.spec(id).map(|spec| Job { id, spec, work }))
            .collect()
    }

    /// Queues the jobs, or starts them when nothing else is running.
    fn start(&mut self, jobs: Vec<Job>) {
        if jobs.is_empty() {
            return;
        }
        if self.runner.busy() {
            self.pending.extend(jobs);
            return;
        }
        let Some(waker) = self.waker.clone() else {
            self.pending.extend(jobs);
            return;
        };
        self.batch = jobs.iter().map(|job| job.id).collect();
        self.batch_total = jobs.len();
        self.batch_done = 0;
        self.batch_work = jobs.first().map(|job| job.work);
        let started = match self.batch_work {
            Some(Work::Update) => "开始更新",
            Some(Work::Fetch) => "开始刷新远端",
            Some(Work::Inspect) | None => "开始检查状态",
        };
        self.log(
            Level::Info,
            APP,
            &format!("{started}，共 {} 个仓库", jobs.len()),
        );
        if matches!(self.batch_work, Some(Work::Update | Work::Fetch)) {
            // Only the jobs that touch the network need a proxy, and only they can be
            // surprised by one that moved.
            self.refresh_proxy();
        }
        self.runner.start(jobs, waker);
    }

    fn start_pending(&mut self) {
        if self.runner.busy() {
            return;
        }
        if let Some(request) = self.cloning.clone() {
            let Some(waker) = self.waker.clone() else {
                return;
            };
            if request.uses_network() {
                self.refresh_proxy();
            }
            self.log(
                Level::Info,
                APP,
                &format!("开始克隆到 {}", request.target.display()),
            );
            self.runner.start_clone(request, waker);
        } else if !self.pending.is_empty() {
            let jobs = std::mem::take(&mut self.pending);
            self.start(jobs);
        }
    }

    fn inspect_all(&mut self) {
        let ids = self.config.ids(None);
        let jobs = self.jobs(ids, Work::Inspect);
        self.start(jobs);
    }

    /// What the running batch is doing and how far it is, without the queue behind it.
    pub(crate) fn batch_activity(&self) -> Option<(Work, usize, usize)> {
        (self.batch_total > 0).then(|| {
            (
                self.batch_work.unwrap_or(Work::Update),
                self.batch_done,
                self.batch_total,
            )
        })
    }

    /// The rows of the list, filtered by the search box.
    pub(crate) fn sections(&self) -> Vec<Section> {
        let needle = self.search.trim().to_lowercase();
        let mut sections = Vec::new();
        for section in self.config.sections() {
            let mut rows = Vec::new();
            for index in section.repos {
                let repo = &self.config.repos[index];
                let name = model::repo_name(&repo.path);
                let path = repo.path.display().to_string();
                let matches = needle.is_empty()
                    || name.to_lowercase().contains(&needle)
                    || path.to_lowercase().contains(&needle)
                    || repo.branch.to_lowercase().contains(&needle);
                if !matches {
                    continue;
                }
                let view = self.views.get(&repo.id).cloned().unwrap_or_default();
                rows.push(Row {
                    id: repo.id,
                    name,
                    path,
                    branch: repo.branch.clone(),
                    stash: repo.stash,
                    updated: repo.updated.clone(),
                    status: view.status,
                    phase: view.phase,
                });
            }
            if !needle.is_empty() && rows.is_empty() {
                continue;
            }
            sections.push(Section {
                group: section.group,
                name: section.name,
                rows,
            });
        }
        sections
    }

    /// The line under the title.
    pub(crate) fn subtitle(&self) -> String {
        let repos = self.config.repos.len();
        let groups = self.config.groups.len();
        match self.batch_activity() {
            Some((work, done, total)) => {
                format!("{repos} 个仓库 · {} {done}/{total}", work.verb())
            }
            None if self.cloning.is_some() => format!("{repos} 个仓库 · 正在克隆"),
            None if repos == 0 => "还没有仓库".to_string(),
            None => format!("{repos} 个仓库 · {groups} 个分组"),
        }
    }

    /// The options the group selects offer, 未分组 first.
    pub(crate) fn group_options(&self) -> Vec<(Option<u64>, String)> {
        let mut options = vec![(None, model::UNGROUPED.to_string())];
        options.extend(
            self.config
                .groups
                .iter()
                .map(|group| (Some(group.id), group.name.clone())),
        );
        options
    }

    pub(crate) fn edit_form(&self, id: u64) -> Option<EditForm> {
        let repo = self.config.repo(id)?;
        Some(EditForm {
            id,
            name: model::repo_name(&repo.path),
            path: repo.path.display().to_string(),
            branch: repo.branch.clone(),
            group: repo.group,
            stash: repo.stash,
            updated: repo.updated.clone(),
            error: None,
        })
    }

    /// Writes the list, remembering a failure instead of hiding it.
    fn persist(&mut self) {
        if let Err(error) = model::save(&self.config, &self.storage) {
            let message = format!("写入 {} 失败：{error}", self.storage.display());
            if !self.warnings.contains(&message) {
                self.warnings.push(message.clone());
            }
            self.log(Level::Error, APP, &message);
        }
    }

    pub(crate) fn notify(&mut self, message: String, ok: bool) {
        self.toast = Some((message, ok));
    }

    /// Adds the clone the add form points at, then asks git what state it is in.
    pub(crate) fn submit_add(&mut self, form: &AddForm) -> Result<(), String> {
        if form.from_url {
            let request = form.clone_request()?;
            // A missing working tree can still be tracked with its old branch and remote.
            if self
                .config
                .repos
                .iter()
                .any(|repo| repo.path == request.target)
            {
                return Err("目标路径已在跟踪列表中，请选择其他保存位置".into());
            }
            self.cloning = Some(request);
            self.start_pending();
            return Ok(());
        }
        let path = model::expand_path(&form.path)?;
        self.track(git::detect(&path)?, form.group)
    }

    fn track(&mut self, detected: git::Detected, group: Option<u64>) -> Result<(), String> {
        let branch = detected.branch.clone();
        let id = self
            .config
            .add_repo(
                detected.root.clone(),
                group,
                detected.branch,
                detected.remote,
            )
            .map_err(|error: AddError| error.message().to_string())?;
        self.persist();
        self.views.insert(id, View::default());
        let name = model::repo_name(&detected.root);
        self.log(Level::Info, APP, &format!("添加 {name}（分支 {branch}）"));
        self.notify(format!("已添加 {name}（{branch}）"), true);
        let jobs = self.jobs(vec![id], Work::Inspect);
        self.start(jobs);
        Ok(())
    }

    /// Saves the settings dialog for the repository it edits.
    pub(crate) fn submit_edit(&mut self, form: &EditForm) -> Result<(), String> {
        let branch = form.branch.trim();
        if branch.is_empty() {
            return Err("目标分支不能为空".to_string());
        }
        let group = form
            .group
            .filter(|id| self.config.groups.iter().any(|group| group.id == *id));
        let Some(repo) = self.config.repo_mut(form.id) else {
            return Err("这个仓库已经不在列表里了".to_string());
        };
        let name = model::repo_name(&repo.path);
        repo.branch = branch.to_string();
        repo.group = group;
        repo.stash = form.stash;
        self.persist();
        self.log(
            Level::Info,
            APP,
            &format!("改 {name} 的设置：分支 {branch}，自动暂存 {}", form.stash),
        );
        self.notify("设置已保存".to_string(), true);
        let jobs = self.jobs(vec![form.id], Work::Inspect);
        self.start(jobs);
        Ok(())
    }

    /// Saves the group dialog: a new group, or a rename.
    pub(crate) fn submit_group(&mut self, form: &GroupForm) -> Result<u64, String> {
        let id = match form.id {
            Some(id) => {
                self.config
                    .rename_group(id, &form.name)
                    .map_err(|error: GroupError| error.message().to_string())?;
                id
            }
            None => self
                .config
                .add_group(&form.name)
                .map_err(|error: GroupError| error.message().to_string())?,
        };
        self.persist();
        self.log(
            Level::Info,
            APP,
            &format!(
                "分组「{}」已保存",
                self.config.group(id).map_or("", |group| &group.name)
            ),
        );
        Ok(id)
    }

    /// Removes a group; its repositories stay in the list, under 未分组.
    pub(crate) fn delete_group(&mut self, id: u64) {
        let Some(name) = self.config.group(id).map(|group| group.name.clone()) else {
            return;
        };
        self.config.remove_group(id);
        if let Some(form) = &mut self.add
            && form.group == Some(id)
        {
            form.group = None;
        }
        self.persist();
        self.log(Level::Info, APP, &format!("删除分组「{name}」"));
        self.notify(format!("已删除分组「{name}」，组里的仓库移到未分组"), true);
    }

    /// Puts a repository's state in place without running git, for previews and tests.
    pub fn show(&mut self, id: u64, status: Status, phase: Phase) {
        self.views.insert(
            id,
            View {
                status: Some(status),
                phase,
            },
        );
    }

    /// The list as it is stored, for previews and tests.
    pub fn groups(&self) -> &[model::Group] {
        &self.config.groups
    }

    pub fn repos(&self) -> &[model::Repo] {
        &self.config.repos
    }

    /// Opens one of the dialogs on the next frame, as a click would. Previews and tests use
    /// it; the interface itself opens them through [`Action`]s.
    #[doc(hidden)]
    pub fn preview_dialog(&mut self, dialog: PreviewDialog) {
        match dialog {
            PreviewDialog::Add | PreviewDialog::Clone => {
                self.add = Some(AddForm {
                    path: "~/projects/repos/octos".to_string(),
                    from_url: dialog == PreviewDialog::Clone,
                    url: "https://github.com/wsp1911/AwesomeTools.git".into(),
                    parent: "~/projects".into(),
                    group: self.config.groups.first().map(|group| group.id),
                    error: None,
                });
                self.queued_dialog = Some(ADD_DIALOG);
            }
            PreviewDialog::Edit(id) => {
                if let Some(form) = self.edit_form(id) {
                    self.edit = Some(form);
                    self.queued_dialog = Some(EDIT_DIALOG);
                }
            }
            PreviewDialog::Group => {
                self.group_form = Some(GroupForm {
                    id: None,
                    name: "工作".to_string(),
                    error: None,
                });
                self.queued_dialog = Some(GROUP_DIALOG);
            }
            PreviewDialog::Delete(id) => {
                self.confirm_delete = Some(id);
                self.queued_dialog = Some(DELETE_DIALOG);
            }
            PreviewDialog::Purge(id) => {
                self.confirm_purge = Some((id, "该位置不能移入废纸篓".to_string()));
                self.queued_dialog = Some(PURGE_DIALOG);
            }
            PreviewDialog::GroupDelete(id) => {
                self.confirm_group = Some(id);
                self.queued_dialog = Some(GROUP_DELETE_DIALOG);
            }
        }
    }

    /// Drops the repository from the list, leaving the directory alone.
    pub(crate) fn remove_repo(&mut self, id: u64) {
        let Some(repo) = self.config.remove_repo(id) else {
            return;
        };
        let name = model::repo_name(&repo.path);
        self.views.remove(&id);
        self.pending.retain(|job| job.id != id);
        self.persist();
        self.log(Level::Info, APP, &format!("从列表移除 {name}，目录保留"));
        self.notify(format!("已从列表移除 {name}，目录仍然保留"), true);
    }

    /// Moves the repository's directory to the trash and drops it from the list.
    pub(crate) fn trash_repo(&mut self, id: u64) {
        let Some(repo) = self.config.repo(id).cloned() else {
            return;
        };
        match git::trash(&repo.path) {
            Ok(target) => {
                self.config.remove_repo(id);
                self.views.remove(&id);
                self.pending.retain(|job| job.id != id);
                self.persist();
                self.log(
                    Level::Warn,
                    APP,
                    &format!(
                        "把 {} 移到废纸篓：{}",
                        repo.path.display(),
                        target.display()
                    ),
                );
                self.notify(format!("已移到废纸篓：{}", target.display()), true);
            }
            Err(error) => self.confirm_purge = Some((id, error)),
        }
    }

    /// Deletes the repository's directory for good, after the trash refused.
    pub(crate) fn purge_repo(&mut self, id: u64) {
        let Some(repo) = self.config.repo(id).cloned() else {
            return;
        };
        match std::fs::remove_dir_all(&repo.path) {
            Ok(()) => {
                self.config.remove_repo(id);
                self.views.remove(&id);
                self.pending.retain(|job| job.id != id);
                self.persist();
                self.log(
                    Level::Warn,
                    APP,
                    &format!("永久删除 {}", repo.path.display()),
                );
                self.notify(format!("已删除 {}", repo.path.display()), true);
            }
            Err(error) => self.notify(format!("删除 {} 失败：{error}", repo.path.display()), false),
        }
    }

    /// Carries out what the frame asked for.
    pub(crate) fn apply(&mut self, ui: &mut Ui, actions: Vec<Action>) {
        for action in actions {
            match action {
                Action::Update(ids) => {
                    if ids.is_empty() {
                        self.notify("没有可更新的仓库".to_string(), false);
                        continue;
                    }
                    let jobs = self.jobs(ids, Work::Update);
                    self.start(jobs);
                }
                Action::Fetch(ids) => {
                    if ids.is_empty() {
                        self.notify("没有可刷新的仓库".to_string(), false);
                        continue;
                    }
                    let jobs = self.jobs(ids, Work::Fetch);
                    self.start(jobs);
                }
                Action::Inspect => self.inspect_all(),
                Action::AddRepo => {
                    self.add.get_or_insert_default();
                    ui.open_dialog(ADD_DIALOG);
                }
                Action::Edit(id) => {
                    if let Some(form) = self.edit_form(id) {
                        self.edit = Some(form);
                        ui.open_dialog(EDIT_DIALOG);
                    }
                }
                Action::Reveal(id) => {
                    if let Some(repo) = self.config.repo(id)
                        && let Err(error) = git::reveal(&repo.path)
                    {
                        self.notify(error, false);
                    }
                }
                Action::NewGroup => {
                    self.group_form = Some(GroupForm {
                        id: None,
                        name: String::new(),
                        error: None,
                    });
                    ui.open_dialog(GROUP_DIALOG);
                }
                Action::RenameGroup(id) => {
                    if let Some(group) = self.config.group(id) {
                        self.group_form = Some(GroupForm {
                            id: Some(id),
                            name: group.name.clone(),
                            error: None,
                        });
                        ui.open_dialog(GROUP_DIALOG);
                    }
                }
                Action::DeleteGroup(id) => {
                    self.confirm_group = Some(id);
                    ui.open_dialog(GROUP_DELETE_DIALOG);
                }
                Action::OpenLogs => self.open_logs(),
            }
        }
    }
}

/// The local time, minute precision, as the list shows it.
fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

impl App for RepoMan {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.drain(ui);
        if let Some(key) = self.queued_dialog.take() {
            ui.open_dialog(key);
        }
        let sections = self.sections();
        let mut actions = Vec::new();
        self.header(ui, &mut actions);
        self.body(ui, &sections, &mut actions);
        self.footer(ui, &mut actions);
        self.apply(ui, actions);
        self.dialogs(ui);
        if let Some((message, ok)) = self.toast.take() {
            let toast = ui.toast(message);
            if ok {
                toast.success();
            } else {
                toast.danger();
            }
        }
    }
}

/// The report line a successful update shows.
pub fn updated_summary(report: &Report) -> String {
    report.summary()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logs;
    use std::path::PathBuf;

    fn app_with(names: &[&str]) -> RepoMan {
        let mut config = Config::new();
        for name in names {
            let group = config.add_group(name).expect("group");
            config
                .add_repo(
                    PathBuf::from(format!("/tmp/{name}")),
                    Some(group),
                    "main".into(),
                    "origin".into(),
                )
                .expect("repo");
        }
        RepoMan::from_config(config, PathBuf::from("/tmp/repoman-test.json"))
    }

    /// The same app, with a log of its own in a throwaway directory.
    fn app_with_log(names: &[&str], sandbox: &logs::Sandbox) -> RepoMan {
        app_with(names).with_log(Log::open(&sandbox.root).expect("the log"))
    }

    #[test]
    fn failed_clone_can_be_retried_and_only_success_is_tracked() {
        let sandbox = logs::Sandbox::new("clone");
        let parent = sandbox.root.join("my projects");
        fs::create_dir_all(&parent).unwrap();
        let origin = sandbox.root.join("sample.git");
        let mut app = RepoMan::from_config(Config::new(), sandbox.root.join("repos.json"));
        let group = app.config.add_group("工作").unwrap();
        let form = AddForm {
            from_url: true,
            url: format!(
                "file:///{}",
                origin
                    .to_string_lossy()
                    .replace('\\', "/")
                    .trim_start_matches('/')
            ),
            parent: parent.display().to_string(),
            group: Some(group),
            ..Default::default()
        };
        let mut context = cpui::Context::new(cpui::Theme::light());
        let mut target = cpui::Offscreen::new(940.0, 620.0, 1.0).unwrap();
        let mut submit = |app: &mut RepoMan| {
            app.add = Some(form.clone());
            app.submit_add(&form).unwrap();
            assert!(app.repos().is_empty());
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while app.cloning.is_some() || app.runner.busy() {
                assert!(std::time::Instant::now() < deadline, "clone did not finish");
                context.frame(&mut target, app);
                std::thread::sleep(Duration::from_millis(5));
            }
        };

        submit(&mut app);
        assert!(app.add.as_ref().unwrap().error.is_some());
        assert!(app.repos().is_empty());
        assert!(!app.storage.exists());
        assert!(!parent.join("sample").exists());

        let init = std::process::Command::new("git")
            .args(["init", "--bare", "-b", "trunk"])
            .arg(&origin)
            .output()
            .unwrap();
        assert!(init.status.success());
        submit(&mut app);
        assert!(app.add.is_none());
        assert_eq!(app.repos().len(), 1);
        let repo = &app.repos()[0];
        assert_eq!(repo.group, Some(group));
        assert_eq!(repo.remote, "origin");
        assert_eq!(repo.branch, "trunk");
        assert_eq!(
            app.views[&repo.id]
                .status
                .as_ref()
                .unwrap()
                .branch
                .as_deref(),
            Some("trunk")
        );
        assert_eq!(model::load(&app.storage), app.config);
    }

    #[test]
    fn an_inspection_clears_what_the_last_run_said() {
        let mut app = app_with(&["工作"]);
        let id = app.config.repos[0].id;
        app.show(
            id,
            Status::default(),
            Phase::Succeeded("更新 2 个提交".into()),
        );

        app.started(id, Work::Inspect);
        assert_eq!(
            app.sections()[0].rows[0].phase,
            Phase::Idle,
            "a fresh inspection replaces the summary instead of keeping a stale one"
        );

        app.started(id, Work::Fetch);
        assert_eq!(app.sections()[0].rows[0].phase, Phase::Running(Work::Fetch));
    }

    #[test]
    fn a_fetch_result_reads_as_a_count_and_keeps_the_counts_current() {
        let sandbox = logs::Sandbox::new("fetch");
        let mut app = app_with_log(&["工作"], &sandbox);
        let id = app.config.repos[0].id;

        app.fetched(id, Ok(0), Duration::from_millis(1200));
        assert_eq!(
            app.sections()[0].rows[0].phase,
            Phase::Succeeded("远端没有新提交".into())
        );

        app.fetched(id, Ok(1), Duration::from_millis(1200));
        assert_eq!(
            app.sections()[0].rows[0].phase,
            Phase::Succeeded("远端有 1 个新提交".into())
        );

        app.fetched(id, Ok(4), Duration::from_millis(1200));
        assert_eq!(
            app.sections()[0].rows[0].phase,
            Phase::Succeeded("远端有 4 个新提交".into())
        );

        app.fetched(id, Err("认证失败".into()), Duration::from_millis(1200));
        assert_eq!(
            app.sections()[0].rows[0].phase,
            Phase::Failed("认证失败".into())
        );

        let messages: Vec<String> = app
            .log_entries(20)
            .into_iter()
            .filter(|entry| entry.source == "工作")
            .map(|entry| entry.message)
            .collect();
        assert_eq!(
            messages,
            [
                "远端没有新提交（耗时 1.2s）",
                "远端有 1 个新提交（耗时 1.2s）",
                "远端有 4 个新提交（耗时 1.2s）",
                "失败：认证失败（耗时 1.2s）"
            ],
            "the log on disk keeps one line per fetch"
        );
    }

    #[test]
    fn an_inspection_leaves_the_row_idle_but_an_update_shows_as_running() {
        let sandbox = logs::Sandbox::new("started");
        let mut app = app_with_log(&["工作"], &sandbox);
        let id = app.config.repos[0].id;

        app.started(id, Work::Inspect);
        assert_eq!(
            app.sections()[0].rows[0].phase,
            Phase::Idle,
            "an inspection has no update to finish, so it must not show a spinner"
        );

        app.started(id, Work::Update);
        assert_eq!(
            app.sections()[0].rows[0].phase,
            Phase::Running(Work::Update)
        );
        assert!(
            app.log_entries(20).is_empty(),
            "starting a job writes nothing itself; the batch line comes from start()"
        );
    }

    #[test]
    fn sections_follow_the_groups_and_the_search_box() {
        let mut app = app_with(&["工作", "开源"]);
        assert_eq!(app.sections().len(), 2);

        app.search = "工作".to_string();
        let sections = app.sections();
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].name, "工作");

        app.search = "nothing matches".to_string();
        assert!(app.sections().is_empty());
    }

    #[test]
    fn a_repository_removed_from_the_list_can_be_added_again() {
        let mut app = app_with(&["工作"]);
        let id = app.config.repos[0].id;
        app.remove_repo(id);
        assert!(app.config.repos.is_empty());
        assert!(app.views.is_empty());
        assert!(
            app.config
                .add_repo("/tmp/工作".into(), None, "main".into(), "origin".into())
                .is_ok()
        );
    }

    #[test]
    fn submitting_an_edit_rewrites_branch_group_and_stash() {
        let mut app = app_with(&["工作", "开源"]);
        let id = app.config.repos[0].id;
        let group = app.config.groups[1].id;
        let form = EditForm {
            id,
            name: "工作".into(),
            path: "/tmp/工作".into(),
            branch: " dev ".into(),
            group: Some(group),
            stash: true,
            updated: None,
            error: None,
        };
        app.submit_edit(&form).expect("saved");
        let repo = app.config.repo(id).expect("still there");
        assert_eq!(repo.branch, "dev");
        assert_eq!(repo.group, Some(group));
        assert!(repo.stash);

        let blank = EditForm {
            branch: "  ".into(),
            ..form.clone()
        };
        assert!(app.submit_edit(&blank).is_err());
    }

    #[test]
    fn a_group_dialog_creates_then_renames() {
        let mut app = app_with(&[]);
        let form = GroupForm {
            id: None,
            name: " 工作 ".into(),
            error: None,
        };
        let id = app.submit_group(&form).expect("created");
        assert_eq!(app.config.group(id).map(|g| g.name.as_str()), Some("工作"));

        let rename = GroupForm {
            id: Some(id),
            name: "工作项目".into(),
            error: None,
        };
        app.submit_group(&rename).expect("renamed");
        assert_eq!(
            app.config.group(id).map(|g| g.name.as_str()),
            Some("工作项目")
        );

        let duplicate = GroupForm {
            id: None,
            name: "工作项目".into(),
            error: None,
        };
        assert!(app.submit_group(&duplicate).is_err());
    }

    #[test]
    fn the_subtitle_counts_and_reports_progress() {
        let mut app = app_with(&["工作", "开源"]);
        assert_eq!(app.subtitle(), "2 个仓库 · 2 个分组");
        app.batch_total = 4;
        app.batch_done = 1;
        app.batch_work = Some(Work::Update);
        assert_eq!(app.subtitle(), "2 个仓库 · 正在更新 1/4");
        app.batch_work = Some(Work::Inspect);
        assert_eq!(app.subtitle(), "2 个仓库 · 正在检查 1/4");
    }

    #[test]
    fn group_options_start_with_ungrouped() {
        let app = app_with(&["工作"]);
        let options = app.group_options();
        assert_eq!(options[0].0, None);
        assert_eq!(options[1].1, "工作");
    }
}
