use crate::config;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::LazyLock,
};

pub const SIDEBAR_ICONS: [&str; 24] = [
    "folder",
    "house",
    "monitor",
    "download",
    "file-text",
    "image",
    "music",
    "clapperboard",
    "hard-drive",
    "cloud",
    "archive",
    "book-open",
    "code-xml",
    "terminal",
    "git-branch",
    "layers",
    "box",
    "database",
    "briefcase",
    "camera",
    "pen-tool",
    "gamepad-2",
    "heart",
    "star",
];

// Query the platform once, not on every sidebar redraw. Home wins when
// another known folder is configured to point to the same directory.
pub fn automatic_icon(path: &Path) -> &'static str {
    static FOLDERS: LazyLock<[(Option<PathBuf>, &str); 7]> = LazyLock::new(|| {
        [
            (dirs::home_dir(), "house"),
            (dirs::desktop_dir(), "monitor"),
            (dirs::download_dir(), "download"),
            (dirs::document_dir(), "file-text"),
            (dirs::picture_dir(), "image"),
            (dirs::audio_dir(), "music"),
            (dirs::video_dir(), "clapperboard"),
        ]
    });
    if path.is_absolute() && path.parent().is_none() {
        return "hard-drive";
    }
    FOLDERS
        .iter()
        .find_map(|(dir, icon)| (dir.as_deref() == Some(path)).then_some(*icon))
        .unwrap_or("folder")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Section {
    Drives,
    Frequent,
    Recent,
    Tags,
    Favorites,
    Group(String),
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Places {
    pub favorites: Vec<PathBuf>,
    pub groups: Vec<Group>,
    pub visits: Vec<Visit>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub icons: BTreeMap<PathBuf, String>,
    #[serde(default)]
    pub section_order: Vec<Section>,
}

impl Default for Places {
    fn default() -> Self {
        Self {
            favorites: Vec::new(),
            groups: Vec::new(),
            visits: Vec::new(),
            icons: BTreeMap::new(),
            section_order: vec![
                Section::Drives,
                Section::Frequent,
                Section::Recent,
                Section::Tags,
                Section::Favorites,
            ],
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub paths: Vec<PathBuf>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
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
        Self::read(&config::file("places.json")?)
    }

    fn read(file: &std::path::Path) -> io::Result<Self> {
        let mut places: Self = config::read(file)?;
        // Older versions stored only the group order. Keep valid user ordering
        // and append missing sections, including groups from the old format.
        let mut missing = Self::default().section_order;
        missing.extend(places.groups.iter().map(|g| Section::Group(g.name.clone())));
        places.section_order.retain(|section| {
            let Some(index) = missing.iter().position(|item| item == section) else {
                return false;
            };
            missing.remove(index);
            true
        });
        places.section_order.extend(missing);
        Ok(places)
    }

    pub fn try_update(
        &mut self,
        edit: impl FnOnce(&mut Self),
        save: impl FnOnce(&Self) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut next = self.clone();
        edit(&mut next);
        if next != *self {
            save(&next)?;
            *self = next;
        }
        Ok(())
    }

    pub fn set_icon(&mut self, path: &Path, icon: Option<&str>) {
        if let Some(icon) = icon {
            self.icons.insert(path.to_owned(), icon.to_owned());
        } else {
            self.icons.remove(path);
        }
    }

    pub fn custom_icon(&self, path: &Path) -> Option<&'static str> {
        // An unknown name from another version must not break the sidebar.
        let name = self.icons.get(path)?;
        SIDEBAR_ICONS.into_iter().find(|icon| *icon == name)
    }

    pub fn icon(&self, path: &Path) -> &'static str {
        self.custom_icon(path)
            .unwrap_or_else(|| automatic_icon(path))
    }

    pub fn pin(&mut self, group: Option<usize>, path: PathBuf) {
        let paths = match group {
            None => &mut self.favorites,
            Some(index) => &mut self.groups[index].paths,
        };
        if !paths.contains(&path) {
            paths.push(path);
        }
    }

    pub fn pin_in_group(&mut self, name: String, path: PathBuf) {
        if let Some(index) = self.groups.iter().position(|g| g.name == name) {
            self.pin(Some(index), path);
        } else {
            self.add_group(Group {
                name,
                paths: vec![path],
            });
        }
    }

    pub fn paths_mut(&mut self) -> impl Iterator<Item = &mut PathBuf> {
        self.favorites
            .iter_mut()
            .chain(self.groups.iter_mut().flat_map(|group| &mut group.paths))
            .chain(self.visits.iter_mut().map(|visit| &mut visit.path))
    }
    pub fn save(&self) -> io::Result<()> {
        config::write(&config::file("places.json")?, self)
    }

    pub fn add_group(&mut self, group: Group) {
        self.section_order.push(Section::Group(group.name.clone()));
        self.groups.push(group);
    }

    pub fn edit(&mut self, place: &SidebarPlace, action: PlaceAction) {
        match place {
            SidebarPlace::Favorite(path) => action.apply(&mut self.favorites, |p| p == path),
            SidebarPlace::Group(name) => {
                if matches!(action, PlaceAction::Remove) {
                    self.groups.retain(|g| &g.name != name);
                    self.section_order
                        .retain(|s| !matches!(s, Section::Group(n) if n == name));
                }
            }
            SidebarPlace::GroupEntry { group, path } => {
                if let Some(g) = self.groups.iter_mut().find(|g| &g.name == group) {
                    action.apply(&mut g.paths, |p| p == path);
                }
            }
        }
    }

    pub fn visit(&mut self, path: PathBuf) {
        // A path that cannot be stored in JSON must not block later edits.
        if path.to_str().is_none() {
            return;
        }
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
    fn automatic_icons_match_known_paths_not_names() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().ancestors().last().unwrap();
        assert_eq!(automatic_icon(root), "hard-drive");
        if let Some(home) = dirs::home_dir()
            && home.parent().is_some()
        {
            assert_eq!(automatic_icon(&home), "house");
        }
        for name in ["Downloads", "Pictures", "Desktop", "Music"] {
            assert_eq!(automatic_icon(&dir.path().join(name)), "folder");
        }
    }

    #[test]
    fn sidebar_icons_are_shared_by_path_and_can_revert_to_automatic() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("places.json");
        let root = dir.path().ancestors().last().unwrap().to_owned();
        let mut places = Places::default();
        places.pin(None, root.clone());
        places.pin_in_group("Work".into(), root.clone());
        places.visit(root.clone());
        places.set_icon(&root, Some("code-xml"));
        config::write(&file, &places).unwrap();
        let mut saved = Places::read(&file).unwrap();
        assert_eq!(saved.icon(&saved.favorites[0]), "code-xml");
        assert_eq!(saved.icon(&saved.groups[0].paths[0]), "code-xml");
        assert_eq!(saved.icon(&saved.visits[0].path), "code-xml");
        saved.edit(&SidebarPlace::Favorite(root.clone()), PlaceAction::Remove);
        assert_eq!(saved.icon(&root), "code-xml");
        saved.icons.insert(root.clone(), "unknown-icon".into());
        assert_eq!(saved.icon(&root), "hard-drive");
        saved.set_icon(&root, None);
        assert_eq!(saved.icon(&root), "hard-drive");
        assert!(serde_json::to_value(saved).unwrap().get("icons").is_none());
    }

    #[test]
    fn legacy_places_keep_group_order_and_repair_partial_section_lists() {
        use Section::{Drives, Favorites, Frequent, Recent, Tags};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("places.json");
        let mut legacy = serde_json::json!({
            "favorites":["fav"], "visits":[{"path":"old","count":3}],
            "groups":[{"name":"Work","paths":["docs"]},{"name":"Other","paths":[]}]
        });
        config::write(&file, &legacy).unwrap();
        let places = Places::read(&file).unwrap();
        assert!(places.icons.is_empty());
        let work = Section::Group("Work".into());
        let other = Section::Group("Other".into());
        assert_eq!(places.favorites, [PathBuf::from("fav")]);
        assert_eq!(places.visits[0].count, 3);
        assert_eq!(places.groups[0].paths, [PathBuf::from("docs")]);
        assert_eq!(
            places.section_order,
            [
                Drives,
                Frequent,
                Recent,
                Tags,
                Favorites,
                work.clone(),
                other.clone()
            ]
        );
        legacy["sectionOrder"] =
            serde_json::json!(["favorites","favorites",{"group":"Other"},{"group":"Gone"}]);
        config::write(&file, &legacy).unwrap();
        let repaired = Places::read(&file).unwrap();
        assert_eq!(
            repaired.section_order,
            [Favorites, other, Drives, Frequent, Recent, Tags, work]
        );
    }

    #[test]
    fn failed_sidebar_edits_leave_no_unsaved_changes() {
        let mut places = Places::default();
        let result = places.try_update(
            |p| {
                p.pin(None, "fav".into());
                p.set_icon(Path::new("fav"), Some("heart"));
                p.pin_in_group("Work".into(), "docs".into());
            },
            |_| Err(io::ErrorKind::PermissionDenied.into()),
        );
        assert!(result.is_err());
        assert!(places == Places::default());
        places
            .try_update(|p| p.pin_in_group("Work".into(), "docs".into()), |_| Ok(()))
            .unwrap();
        places
            .try_update(
                |p| p.pin_in_group("Work".into(), "docs".into()),
                |_| panic!("duplicate write"),
            )
            .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_visits_do_not_block_saving_favorites() {
        use std::os::unix::ffi::OsStringExt;
        let mut places = Places::default();
        places.visit(std::ffi::OsString::from_vec(vec![0xff]).into());
        places.visit("valid".into());
        places.pin(None, "fav".into());
        assert_eq!(places.visits.len(), 1);
        assert!(serde_json::to_vec(&places).is_ok());
    }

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
    fn section_order_survives_hidden_sections_and_group_recreation() {
        use Section::{Drives, Favorites, Frequent, Recent, Tags};
        let mut places = Places::default();
        let group = Group {
            name: "Work".into(),
            paths: vec![PathBuf::from("projects")],
        };
        let work = Section::Group(group.name.clone());
        places.add_group(group.clone());
        // Move Work above Favorites, then above Recent while Tags is hidden.
        places.section_order.swap(5, 4);
        places.section_order.swap(4, 2);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("places.json");
        config::write(&file, &places).unwrap();
        let mut saved: Places = config::read(&file).unwrap();
        assert_eq!(
            saved.section_order,
            [Drives, Frequent, work.clone(), Tags, Recent, Favorites]
        );
        assert_eq!(saved.groups[0].paths, group.paths);
        saved.edit(
            &SidebarPlace::Group(group.name.clone()),
            PlaceAction::Remove,
        );
        saved.add_group(group);
        assert_eq!(
            saved.section_order,
            [Drives, Frequent, Tags, Recent, Favorites, work]
        );
    }

    #[test]
    fn reordering_preserves_groups_and_only_moves_entries_within_their_list() {
        let paths = || vec![PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("c")];
        let mut places = Places {
            favorites: paths(),
            ..Default::default()
        };
        for name in ["Work", "Personal"] {
            places.add_group(Group {
                name: name.into(),
                paths: paths(),
            });
        }

        places.edit(&SidebarPlace::Favorite("b".into()), PlaceAction::MoveTo(0));
        places.edit(
            &SidebarPlace::GroupEntry {
                group: "Work".into(),
                path: "b".into(),
            },
            PlaceAction::MoveTo(2),
        );
        let work = Section::Group("Work".into());
        let personal = Section::Group("Personal".into());
        places.section_order.swap(5, 6);

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("places.json");
        config::write(&file, &places).unwrap();
        let saved: Places = config::read(&file).unwrap();
        assert_eq!(saved.favorites, ["b", "a", "c"].map(PathBuf::from));
        assert!(saved.section_order.ends_with(&[personal, work]));
        assert_eq!(saved.groups[0].name, "Work");
        assert_eq!(saved.groups[0].paths, ["a", "c", "b"].map(PathBuf::from));
        assert_eq!(saved.groups[1].name, "Personal");
        assert_eq!(saved.groups[1].paths, paths());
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
            visits: vec![Visit {
                path: path.clone(),
                count: 3,
            }],
            ..Default::default()
        };

        places.add_group(group("Work"));
        places.add_group(group("Personal"));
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
