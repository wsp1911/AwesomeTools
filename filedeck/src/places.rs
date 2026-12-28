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

pub struct DraggedEntry {
    pub place: SidebarPlace,
    pub index: usize,
}

impl DraggedEntry {
    // Slots are gaps in the original list. Removing the source shifts later gaps up one.
    pub fn destination(&self, target: &SidebarPlace, slot: usize) -> Option<usize> {
        match (&self.place, target) {
            (SidebarPlace::Favorite(_), SidebarPlace::Favorite(_)) => {}
            (
                SidebarPlace::GroupEntry { group: a, .. },
                SidebarPlace::GroupEntry { group: b, .. },
            ) if a == b => {}
            _ => return None,
        }
        let index = slot - usize::from(slot > self.index);
        (index != self.index).then_some(index)
    }
}

#[derive(Clone, Copy)]
pub enum PlaceAction {
    MoveTo(usize),
    Remove,
}

impl PlaceAction {
    fn apply<T>(self, items: &mut Vec<T>, matches: impl Fn(&T) -> bool) {
        match self {
            Self::Remove => items.retain(|item| !matches(item)),
            Self::MoveTo(to) => {
                if to < items.len()
                    && let Some(from) = items.iter().position(matches)
                {
                    let item = items.remove(from);
                    items.insert(to, item);
                }
            }
        }
    }
}

impl Places {
    pub fn load() -> io::Result<Self> {
        config::read(&config::file("places.json")?)
    }
    pub fn save(&self) -> io::Result<()> {
        config::write(&config::file("places.json")?, self)
    }
    pub fn edit(&mut self, place: &SidebarPlace, action: PlaceAction) {
        match place {
            SidebarPlace::Favorite(path) => action.apply(&mut self.favorites, |p| p == path),
            SidebarPlace::Group(name) => action.apply(&mut self.groups, |g| &g.name == name),
            SidebarPlace::GroupEntry { group, path } => {
                if let Some(g) = self.groups.iter_mut().find(|g| &g.name == group) {
                    action.apply(&mut g.paths, |p| p == path);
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
    pub read_only: bool,
}

impl Drive {
    pub fn used_percent(&self) -> Option<f32> {
        (self.total > 0)
            .then(|| 100. * self.total.saturating_sub(self.free) as f32 / self.total as f32)
    }

    pub fn low_space(&self) -> bool {
        !self.read_only && self.total > 0 && self.free <= self.total / 10
    }
}

pub fn drives() -> Vec<Drive> {
    let mut drives = Vec::new();
    let disks = sysinfo::Disks::new_with_refreshed_list_specifics(
        sysinfo::DiskRefreshKind::nothing().with_storage(),
    );
    for disk in &disks {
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
        let read_only = disk.is_read_only();
        // macOS presents the sealed system and writable Data volumes as one startup disk.
        #[cfg(target_os = "macos")]
        let read_only = read_only
            && !(path == Path::new("/")
                && disks.list().iter().any(|d| {
                    d.mount_point() == Path::new("/System/Volumes/Data") && !d.is_read_only()
                }));
        drives.push(Drive {
            name: Some(name),
            read_only,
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
            read_only: false,
        });
    }
    drives.sort_by(|a, b| a.path.cmp(&b.path));
    drives
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_usage_and_warning_handle_read_only_and_unknown_capacity() {
        let mut drive = Drive {
            name: None,
            path: PathBuf::new(),
            total: 100,
            free: 11,
            read_only: false,
        };
        assert!(!drive.low_space());
        drive.free = 10;
        assert_eq!(drive.used_percent(), Some(90.));
        assert!(drive.low_space());
        drive.free = 0;
        assert!(drive.low_space());
        drive.read_only = true;
        assert!(!drive.low_space());
        assert_eq!(drive.used_percent(), Some(100.));
        drive.read_only = false;
        drive.total = 0;
        assert_eq!(drive.used_percent(), None);
        assert!(!drive.low_space());
        drive.total = 100;
        drive.free = 101;
        assert_eq!(drive.used_percent(), Some(0.));
    }

    #[test]
    fn reordering_preserves_groups_and_only_moves_entries_within_their_list() {
        let paths = || vec![PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("c")];
        let mut places = Places {
            favorites: paths(),
            groups: ["Work", "Personal"]
                .map(|name| Group {
                    name: name.into(),
                    paths: paths(),
                })
                .into(),
            ..Default::default()
        };

        places.edit(&SidebarPlace::Favorite("b".into()), PlaceAction::MoveTo(0));
        places.edit(
            &SidebarPlace::GroupEntry {
                group: "Work".into(),
                path: "b".into(),
            },
            PlaceAction::MoveTo(2),
        );
        places.edit(&SidebarPlace::Group("Work".into()), PlaceAction::MoveTo(1));

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("places.json");
        config::write(&file, &places).unwrap();
        let saved: Places = config::read(&file).unwrap();
        assert_eq!(saved.favorites, ["b", "a", "c"].map(PathBuf::from));
        assert_eq!(saved.groups[0].name, "Personal");
        assert_eq!(saved.groups[0].paths, paths());
        assert_eq!(saved.groups[1].name, "Work");
        assert_eq!(saved.groups[1].paths, ["a", "c", "b"].map(PathBuf::from));
    }

    #[test]
    fn dragging_uses_the_indicated_gap_in_both_directions() {
        let mut places = Places {
            favorites: ["a", "b", "c", "d", "e"].map(PathBuf::from).into(),
            ..Default::default()
        };
        let mut drag = DraggedEntry {
            place: SidebarPlace::Favorite("b".into()),
            index: 1,
        };
        let target = SidebarPlace::Favorite("e".into());
        assert_eq!(drag.destination(&target, 4), Some(3));
        let end = drag.destination(&target, 5).unwrap();
        places.edit(&drag.place, PlaceAction::MoveTo(end));
        assert_eq!(
            places.favorites,
            ["a", "c", "d", "e", "b"].map(PathBuf::from)
        );

        drag.index = end;
        let first = drag
            .destination(&SidebarPlace::Favorite("a".into()), 0)
            .unwrap();
        places.edit(&drag.place, PlaceAction::MoveTo(first));
        assert_eq!(
            places.favorites,
            ["b", "a", "c", "d", "e"].map(PathBuf::from)
        );
    }

    #[test]
    fn dragging_rejects_unchanged_positions_and_other_lists() {
        let entry = |name: &str| SidebarPlace::GroupEntry {
            group: name.into(),
            path: "a".into(),
        };
        let drag = DraggedEntry {
            place: entry("Work"),
            index: 1,
        };
        assert_eq!(drag.destination(&entry("Work"), 1), None);
        assert_eq!(drag.destination(&entry("Work"), 2), None);
        assert_eq!(drag.destination(&entry("Personal"), 0), None);
        assert_eq!(
            drag.destination(&SidebarPlace::Favorite("a".into()), 0),
            None
        );
        assert_eq!(drag.destination(&entry("Work"), 0), Some(0));
    }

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

        places.edit(
            &SidebarPlace::GroupEntry {
                group: "Work".into(),
                path: path.clone(),
            },
            PlaceAction::Remove,
        );
        assert!(places.groups[0].paths.is_empty());
        assert_eq!(places.groups[1].paths, std::slice::from_ref(&path));
        assert_eq!(places.favorites, std::slice::from_ref(&path));

        places.edit(&SidebarPlace::Group("Personal".into()), PlaceAction::Remove);
        assert_eq!(places.groups.len(), 1);
        assert_eq!(places.groups[0].name, "Work");
        assert_eq!(places.favorites, std::slice::from_ref(&path));

        places.edit(&SidebarPlace::Favorite(path.clone()), PlaceAction::Remove);
        assert!(places.favorites.is_empty());
        assert_eq!(places.visits[0].path, path);
        assert_eq!(places.visits[0].count, 3);
    }
}
