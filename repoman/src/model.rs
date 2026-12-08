//! The repositories the app manages, their groups, and how both are stored.
//!
//! A repository is a local clone the user added: where it is, which remote and branch to
//! fast-forward, and whether uncommitted changes may be stashed for the duration of the
//! update. Groups only order the list; removing a group keeps its repositories under
//! 未分组.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The name shown for repositories that are in no group.
pub const UNGROUPED: &str = "未分组";

/// A named group of repositories.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub id: u64,
    pub name: String,
}

/// A local clone, and what updating it means.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repo {
    pub id: u64,
    /// The group it is listed under; `None` is 未分组.
    #[serde(default)]
    pub group: Option<u64>,
    /// The work tree root, as `git rev-parse --show-toplevel` reports it.
    pub path: PathBuf,
    /// The remote to fetch from.
    #[serde(default = "default_remote")]
    pub remote: String,
    /// The branch to check out and fast-forward.
    pub branch: String,
    /// Stash tracked changes before updating instead of refusing, then restore them.
    #[serde(default)]
    pub stash: bool,
    /// When the last successful update finished, formatted for display.
    #[serde(default)]
    pub updated: Option<String>,
}

fn default_remote() -> String {
    "origin".to_string()
}

/// Everything the app remembers between runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub repos: Vec<Repo>,
}

/// Why a group could not be created or renamed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupError {
    /// The name is blank once trimmed.
    EmptyName,
    /// Another group already uses that name, ignoring case.
    DuplicateName,
    /// The group to rename is gone.
    NotFound,
}

impl GroupError {
    /// A sentence for the user.
    pub fn message(self) -> &'static str {
        match self {
            GroupError::EmptyName => "分组名不能为空",
            GroupError::DuplicateName => "已经有同名分组了",
            GroupError::NotFound => "这个分组已经不在了",
        }
    }
}

/// Why a repository could not be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddError {
    /// The same directory is already in the list.
    Duplicate,
}

impl AddError {
    /// A sentence for the user.
    pub fn message(self) -> &'static str {
        match self {
            AddError::Duplicate => "这个仓库已经在列表里了",
        }
    }
}

/// One group of the list, with the repositories under it in display order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// The group id; `None` for 未分组.
    pub group: Option<u64>,
    pub name: String,
    /// Indices into [`Config::repos`].
    pub repos: Vec<usize>,
}

impl Config {
    pub fn new() -> Config {
        Config::default()
    }

    /// The id a new group or repository takes: one past the highest in use.
    fn next_id(&self) -> u64 {
        let groups = self.groups.iter().map(|group| group.id);
        let repos = self.repos.iter().map(|repo| repo.id);
        groups.chain(repos).max().map_or(1, |id| id + 1)
    }

    pub fn repo(&self, id: u64) -> Option<&Repo> {
        self.repos.iter().find(|repo| repo.id == id)
    }

    pub fn repo_mut(&mut self, id: u64) -> Option<&mut Repo> {
        self.repos.iter_mut().find(|repo| repo.id == id)
    }

    pub fn group(&self, id: u64) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == id)
    }

    /// Adds a group named `name`, which must be unique ignoring case.
    pub fn add_group(&mut self, name: &str) -> Result<u64, GroupError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(GroupError::EmptyName);
        }
        if self.groups.iter().any(|group| same_name(&group.name, name)) {
            return Err(GroupError::DuplicateName);
        }
        let id = self.next_id();
        self.groups.push(Group {
            id,
            name: name.to_string(),
        });
        Ok(id)
    }

    /// Renames the group `id`, keeping the name unique.
    pub fn rename_group(&mut self, id: u64, name: &str) -> Result<(), GroupError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(GroupError::EmptyName);
        }
        let taken = self
            .groups
            .iter()
            .any(|group| group.id != id && same_name(&group.name, name));
        if taken {
            return Err(GroupError::DuplicateName);
        }
        let group = self
            .groups
            .iter_mut()
            .find(|group| group.id == id)
            .ok_or(GroupError::NotFound)?;
        group.name = name.to_string();
        Ok(())
    }

    /// Removes a group; its repositories move to 未分组 rather than disappear.
    pub fn remove_group(&mut self, id: u64) {
        self.groups.retain(|group| group.id != id);
        for repo in &mut self.repos {
            if repo.group == Some(id) {
                repo.group = None;
            }
        }
    }

    /// Adds the clone at `path` under `group`, or says that it is already listed.
    pub fn add_repo(
        &mut self,
        path: PathBuf,
        group: Option<u64>,
        branch: String,
        remote: String,
    ) -> Result<u64, AddError> {
        if self.repos.iter().any(|repo| same_path(&repo.path, &path)) {
            return Err(AddError::Duplicate);
        }
        let id = self.next_id();
        let known = group.filter(|id| self.groups.iter().any(|group| group.id == *id));
        self.repos.push(Repo {
            id,
            group: known,
            path,
            remote,
            branch,
            stash: false,
            updated: None,
        });
        Ok(id)
    }

    /// Drops the repository `id` from the list. The directory is left alone.
    pub fn remove_repo(&mut self, id: u64) -> Option<Repo> {
        let index = self.repos.iter().position(|repo| repo.id == id)?;
        Some(self.repos.remove(index))
    }

    /// The repositories of `group`, or all of them for `None`; in list order.
    pub fn ids(&self, group: Option<u64>) -> Vec<u64> {
        self.repos
            .iter()
            .filter(|repo| group.is_none() || repo.group == group)
            .map(|repo| repo.id)
            .collect()
    }

    /// The list as the window draws it: every group in order, repositories sorted by
    /// name, and 未分组 last while it has any.
    pub fn sections(&self) -> Vec<Section> {
        let mut sections: Vec<Section> = self
            .groups
            .iter()
            .map(|group| Section {
                group: Some(group.id),
                name: group.name.clone(),
                repos: Vec::new(),
            })
            .collect();
        let mut loose = Section {
            group: None,
            name: UNGROUPED.to_string(),
            repos: Vec::new(),
        };
        for (index, repo) in self.repos.iter().enumerate() {
            match repo.group.and_then(|id| {
                sections
                    .iter_mut()
                    .find(|section| section.group == Some(id))
            }) {
                Some(section) => section.repos.push(index),
                None => loose.repos.push(index),
            }
        }
        let order = |a: &usize, b: &usize| {
            let name = |index: &usize| repo_name(&self.repos[*index].path).to_lowercase();
            name(a).cmp(&name(b))
        };
        for section in &mut sections {
            section.repos.sort_by(order);
        }
        if !loose.repos.is_empty() {
            loose.repos.sort_by(order);
            sections.push(loose);
        }
        sections
    }

    /// Drops references to groups that are gone, duplicates and duplicate ids, so a
    /// hand-edited or half-written file still opens.
    fn reconcile(&mut self) {
        let mut seen_groups = Vec::new();
        self.groups.retain(|group| {
            let unique = !seen_groups.contains(&group.id);
            seen_groups.push(group.id);
            unique
        });

        let mut seen_ids: Vec<u64> = Vec::new();
        let mut seen_paths: Vec<PathBuf> = Vec::new();
        self.repos.retain(|repo| {
            let fresh = !seen_ids.contains(&repo.id) && !seen_paths.contains(&repo.path);
            seen_ids.push(repo.id);
            seen_paths.push(repo.path.clone());
            fresh
        });

        let known: Vec<u64> = self.groups.iter().map(|group| group.id).collect();
        for repo in &mut self.repos {
            if repo.group.is_some_and(|id| !known.contains(&id)) {
                repo.group = None;
            }
            if repo.branch.trim().is_empty() {
                repo.branch = "main".to_string();
            }
            if repo.remote.trim().is_empty() {
                repo.remote = default_remote();
            }
        }
    }
}

/// The name a clone is shown under: the last component of its path.
pub fn repo_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Expands the path typed into the add dialog: trims it, drops quotes, and turns a
/// leading `~` into the home directory.
pub fn expand_path(text: &str) -> Result<PathBuf, String> {
    let text = text.trim().trim_matches(['"', '\'']);
    if text.is_empty() {
        return Err("填写仓库路径，或点「选择文件夹」".to_string());
    }
    if text == "~" {
        return Ok(home_dir());
    }
    if let Some(rest) = text.strip_prefix("~/").or_else(|| text.strip_prefix("~\\")) {
        return Ok(home_dir().join(rest));
    }
    Ok(PathBuf::from(text))
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn same_name(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Whether two paths point at one directory, following symlinks where both exist.
fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Where the list is kept.
pub fn storage_path() -> PathBuf {
    app_data_dir().join("repos.json")
}

/// Where the run log is kept, next to the list.
pub fn log_dir() -> PathBuf {
    app_data_dir().join("logs")
}

#[cfg(target_os = "macos")]
fn app_data_dir() -> PathBuf {
    home_dir()
        .join("Library")
        .join("Application Support")
        .join("AwesomeTools")
        .join("repoman")
}

#[cfg(target_os = "windows")]
fn app_data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(home_dir)
        .join("AwesomeTools")
        .join("repoman")
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn app_data_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("share"))
        .join("awesome-tools")
        .join("repoman")
}

/// Reads the list, falling back to an empty one when the file is missing or unreadable.
pub fn load(path: &Path) -> Config {
    let Ok(raw) = fs::read_to_string(path) else {
        return Config::new();
    };
    match serde_json::from_str::<Config>(&raw) {
        Ok(mut config) => {
            config.reconcile();
            config
        }
        Err(_) => Config::new(),
    }
}

/// Writes through a temporary file, so an interrupted write cannot truncate the list.
pub fn save(config: &Config, path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let encoded = serde_json::to_vec_pretty(config).map_err(io::Error::other)?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, encoded)?;
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_file(tag: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "repoman-test-{}-{tag}-{unique}.json",
            std::process::id()
        ))
    }

    /// A config with the groups `names` and one repository in each, named after it.
    fn config_with(names: &[&str]) -> Config {
        let mut config = Config::new();
        for name in names {
            let group = config.add_group(name).expect("a fresh group name");
            config
                .add_repo(
                    PathBuf::from(format!("/tmp/{name}/{}", name.to_lowercase())),
                    Some(group),
                    "main".to_string(),
                    "origin".to_string(),
                )
                .expect("a fresh path");
        }
        config
    }

    #[test]
    fn ids_are_unique_across_groups_and_repos() {
        let config = config_with(&["工作", "开源"]);
        let mut ids: Vec<u64> = config.groups.iter().map(|group| group.id).collect();
        ids.extend(config.repos.iter().map(|repo| repo.id));
        let unique: std::collections::BTreeSet<u64> = ids.iter().copied().collect();
        assert_eq!(unique.len(), ids.len());
    }

    #[test]
    fn a_group_name_is_required_and_unique() {
        let mut config = Config::new();
        assert_eq!(config.add_group("  "), Err(GroupError::EmptyName));
        config.add_group("工作").expect("the first group");
        assert_eq!(config.add_group(" 工作 "), Err(GroupError::DuplicateName));
        assert!(config.add_group("WORK").is_ok(), "only case is ignored");
    }

    #[test]
    fn renaming_keeps_the_names_unique_and_the_id() {
        let mut config = config_with(&["工作", "开源"]);
        let id = config.groups[1].id;
        config.rename_group(id, "开源项目").expect("a free name");
        assert_eq!(
            config.group(id).map(|group| group.name.as_str()),
            Some("开源项目")
        );
        assert_eq!(
            config.rename_group(id, "工作"),
            Err(GroupError::DuplicateName)
        );
        assert_eq!(config.rename_group(999, "别的"), Err(GroupError::NotFound));
    }

    #[test]
    fn removing_a_group_keeps_its_repositories() {
        let mut config = config_with(&["工作", "开源"]);
        let id = config.groups[0].id;
        let repos = config.repos.len();
        config.remove_group(id);
        assert_eq!(config.repos.len(), repos);
        assert_eq!(
            config.repos[0].group, None,
            "the removed group's repo is loose"
        );
        assert_eq!(
            config.repos[1].group,
            Some(config.groups[0].id),
            "the other group keeps its repo"
        );
        let sections = config.sections();
        assert_eq!(sections.len(), 2, "the other group and 未分组");
        assert_eq!(sections[1].name, UNGROUPED);
        assert_eq!(sections[1].repos.len(), 1);
    }

    #[test]
    fn the_same_directory_is_added_once() {
        let mut config = Config::new();
        let path = PathBuf::from("/tmp/repos/codex");
        config
            .add_repo(path.clone(), None, "main".into(), "origin".into())
            .expect("the first add");
        assert_eq!(
            config.add_repo(path, None, "main".into(), "origin".into()),
            Err(AddError::Duplicate)
        );
        assert_eq!(config.repos.len(), 1);
    }

    #[test]
    fn an_unknown_group_becomes_ungrouped() {
        let mut config = Config::new();
        config
            .add_repo("/tmp/a".into(), Some(42), "main".into(), "origin".into())
            .expect("add");
        assert_eq!(config.repos[0].group, None);
    }

    #[test]
    fn sections_list_groups_then_the_loose_repositories() {
        let mut config = Config::new();
        let work = config.add_group("工作").expect("group");
        config.add_group("空分组").expect("group");
        for (path, group) in [
            ("/tmp/zeta", Some(work)),
            ("/tmp/alpha", Some(work)),
            ("/tmp/loose", None),
        ] {
            config
                .add_repo(path.into(), group, "main".into(), "origin".into())
                .expect("add");
        }
        let sections = config.sections();
        let names: Vec<&str> = sections
            .iter()
            .map(|section| section.name.as_str())
            .collect();
        assert_eq!(names, ["工作", "空分组", UNGROUPED]);

        let work_repos: Vec<String> = sections[0]
            .repos
            .iter()
            .map(|index| repo_name(&config.repos[*index].path))
            .collect();
        assert_eq!(work_repos, ["alpha", "zeta"], "sorted by name");
        assert!(sections[1].repos.is_empty());
        assert_eq!(sections[2].repos.len(), 1);
    }

    #[test]
    fn ids_can_be_selected_by_group() {
        let config = config_with(&["工作", "开源"]);
        let work = config.groups[0].id;
        assert_eq!(config.ids(Some(work)).len(), 1);
        assert_eq!(config.ids(None).len(), 2);
    }

    #[test]
    fn a_leading_tilde_expands_to_the_home_directory() {
        let home = home_dir();
        assert_eq!(expand_path("~/repos/x").unwrap(), home.join("repos/x"));
        assert_eq!(expand_path("  \"~/a b\" ").unwrap(), home.join("a b"));
        assert_eq!(expand_path("~").unwrap(), home);
        assert_eq!(expand_path("/tmp/x").unwrap(), PathBuf::from("/tmp/x"));
        assert!(expand_path("   ").is_err());
    }

    #[test]
    fn save_and_load_round_trip() {
        let path = temp_file("roundtrip");
        let mut config = config_with(&["工作"]);
        let id = config.repos[0].id;
        config.repo_mut(id).expect("the repo").stash = true;
        config.repo_mut(id).expect("the repo").updated = Some("2025-01-02 03:04".into());

        save(&config, &path).expect("save");
        let loaded = load(&path);
        assert_eq!(loaded, config);

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn a_broken_file_opens_empty() {
        let path = temp_file("broken");
        fs::write(&path, "{ not json").expect("write");
        assert_eq!(load(&path), Config::new());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn loading_repairs_dangling_groups_and_duplicates() {
        let path = temp_file("repair");
        let raw = r#"{
            "groups": [{ "id": 1, "name": "工作" }],
            "repos": [
                { "id": 2, "group": 9, "path": "/tmp/a", "branch": "main" },
                { "id": 2, "group": 1, "path": "/tmp/b", "branch": "dev" },
                { "id": 3, "group": 1, "path": "/tmp/a", "branch": "dev" },
                { "id": 4, "group": 1, "path": "/tmp/c", "branch": "" }
            ]
        }"#;
        fs::write(&path, raw).expect("write");
        let config = load(&path);
        assert_eq!(
            config.repos.len(),
            2,
            "the repeated id and path are dropped"
        );
        assert_eq!(config.repos[0].group, None, "the unknown group is cleared");
        assert_eq!(config.repos[1].path, PathBuf::from("/tmp/c"));
        assert_eq!(config.repos[1].branch, "main", "a blank branch falls back");
        let _ = fs::remove_file(&path);
    }
}
