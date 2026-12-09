use crate::config;
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::path::Path;
use std::{io, path::PathBuf};

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Places {
    pub favorites: Vec<PathBuf>,
    pub groups: Vec<Group>,
    pub visits: Vec<Visit>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub paths: Vec<PathBuf>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Visit {
    pub path: PathBuf,
    pub count: u64,
}

#[derive(Clone)]
pub enum SidebarPlace {
    Favorite(PathBuf),
    Group(String),
    GroupEntry { group: String, path: PathBuf },
}

impl Places {
    pub fn load() -> io::Result<Self> {
        config::read(&config::file("places.json")?)
    }
    pub fn save(&self) -> io::Result<()> {
        config::write(&config::file("places.json")?, self)
    }
    pub fn remove(&mut self, place: &SidebarPlace) {
        match place {
            SidebarPlace::Favorite(path) => self.favorites.retain(|p| p != path),
            SidebarPlace::Group(name) => self.groups.retain(|g| &g.name != name),
            SidebarPlace::GroupEntry { group, path } => {
                if let Some(g) = self.groups.iter_mut().find(|g| &g.name == group) {
                    g.paths.retain(|p| p != path);
                }
            }
        }
    }

    pub fn visit(&mut self, path: PathBuf) {
        let count = self
            .visits
            .iter()
            .position(|v| v.path == path)
            .map(|i| self.visits.remove(i).count)
            .unwrap_or(0);
        self.visits.insert(
            0,
            Visit {
                path,
                count: count.saturating_add(1),
            },
        );
        self.visits.truncate(300);
    }
}

pub struct Drive {
    pub name: Option<String>,
    pub path: PathBuf,
    pub total: u64,
    pub free: u64,
}

pub fn drives() -> Vec<Drive> {
    let mut drives = Vec::new();
    for disk in &sysinfo::Disks::new_with_refreshed_list() {
        let path = disk.mount_point();
        #[cfg(target_os = "macos")]
        if path != Path::new("/") && path.parent() != Some(Path::new("/Volumes")) {
            continue;
        }
        let mut name = disk.name().to_string_lossy().into_owned();
        #[cfg(target_os = "macos")]
        if let Some(mount_name) = path.file_name() {
            name = mount_name.to_string_lossy().into_owned();
        }
        if name.is_empty() || cfg!(windows) {
            name = path.display().to_string();
        }
        if drives.iter().any(|d: &Drive| d.path == path) {
            continue;
        }
        drives.push(Drive {
            name: Some(name),
            path: path.to_owned(),
            total: disk.total_space(),
            free: disk.available_space(),
        });
    }
    #[cfg(unix)]
    if !drives.iter().any(|d| d.path == Path::new("/")) {
        drives.push(Drive {
            name: None,
            path: "/".into(),
            total: 0,
            free: 0,
        });
    }
    drives.sort_by(|a, b| a.path.cmp(&b.path));
    drives
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_a_shortcut_only_changes_its_own_collection() {
        let path = PathBuf::from("documents");
        let group = |name: &str| Group {
            name: name.into(),
            paths: vec![path.clone()],
        };
        let mut places = Places {
            favorites: vec![path.clone()],
            groups: vec![group("Work"), group("Personal")],
            visits: vec![Visit {
                path: path.clone(),
                count: 3,
            }],
        };

        places.remove(&SidebarPlace::GroupEntry {
            group: "Work".into(),
            path: path.clone(),
        });
        assert!(places.groups[0].paths.is_empty());
        assert_eq!(places.groups[1].paths, std::slice::from_ref(&path));
        assert_eq!(places.favorites, std::slice::from_ref(&path));

        places.remove(&SidebarPlace::Group("Personal".into()));
        assert_eq!(places.groups.len(), 1);
        assert_eq!(places.groups[0].name, "Work");
        assert_eq!(places.favorites, std::slice::from_ref(&path));

        places.remove(&SidebarPlace::Favorite(path.clone()));
        assert!(places.favorites.is_empty());
        assert_eq!(places.visits[0].path, path);
        assert_eq!(places.visits[0].count, 3);
    }
}
