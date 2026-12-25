use crate::config;
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tag {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Gray,
}

impl Tag {
    pub const ALL: [Self; 7] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Blue,
        Self::Purple,
        Self::Gray,
    ];

    pub fn label(self) -> String {
        match self {
            Self::Red => t!("tags.red"),
            Self::Orange => t!("tags.orange"),
            Self::Yellow => t!("tags.yellow"),
            Self::Green => t!("tags.green"),
            Self::Blue => t!("tags.blue"),
            Self::Purple => t!("tags.purple"),
            Self::Gray => t!("tags.gray"),
        }
        .into_owned()
    }
}

// Each color is an index of absolute paths. Opening a tag never walks a tree.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Tags(BTreeMap<Tag, BTreeSet<PathBuf>>);

impl Tags {
    pub fn load() -> io::Result<Self> {
        Self::read(&config::file("tags.json")?)
    }

    fn read(file: &Path) -> io::Result<Self> {
        let mut tags: Self = config::read(file)?;
        tags.0.retain(|_, paths| {
            paths.retain(|p| p.is_absolute() && p.file_name().is_some());
            !paths.is_empty()
        });
        Ok(tags)
    }

    pub fn save(&self) -> io::Result<()> {
        config::write(&config::file("tags.json")?, self)
    }

    pub fn used(&self) -> impl Iterator<Item = (Tag, usize)> + '_ {
        self.0.iter().map(|(&tag, paths)| (tag, paths.len()))
    }

    pub fn paths(&self, tag: Tag) -> Vec<PathBuf> {
        self.0.get(&tag).into_iter().flatten().cloned().collect()
    }

    pub fn same_paths(&self, other: &Self, tag: Tag) -> bool {
        self.0.get(&tag) == other.0.get(&tag)
    }

    pub fn contains(&self, tag: Tag, path: &Path) -> bool {
        self.0.get(&tag).is_some_and(|paths| paths.contains(path))
    }

    pub fn for_path(&self, path: &Path) -> impl Iterator<Item = Tag> {
        self.0
            .iter()
            .filter_map(move |(&tag, paths)| paths.contains(path).then_some(tag))
    }

    // Mixed selections gain the color. Only a fully checked selection loses it.
    pub fn toggle(&mut self, paths: &[PathBuf], tag: Option<Tag>) {
        if let Some(tag) = tag
            && !paths.iter().all(|p| self.contains(tag, p))
        {
            self.0.entry(tag).or_default().extend(paths.iter().cloned());
        } else {
            self.0.retain(|&color, tagged| {
                if tag.is_none_or(|tag| tag == color) {
                    for path in paths {
                        tagged.remove(path);
                    }
                }
                !tagged.is_empty()
            });
        }
    }

    pub fn clear(&mut self, tag: Tag) {
        self.0.remove(&tag);
    }

    pub fn update_paths(&mut self, mut keep: impl FnMut(&mut PathBuf) -> bool) {
        self.0.retain(|_, paths| {
            *paths = std::mem::take(paths)
                .into_iter()
                .filter_map(|mut path| keep(&mut path).then_some(path))
                .collect();
            !paths.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files;

    #[test]
    fn mixed_selection_adds_missing_colors_and_removes_empty_groups() {
        let mut tags = Tags::default();
        let paths = [PathBuf::from("first"), PathBuf::from("second")];
        tags.toggle(&paths[..1], Some(Tag::Purple));
        tags.toggle(&paths, Some(Tag::Red));
        tags.toggle(&paths, Some(Tag::Purple));
        assert_eq!(
            tags.used().collect::<Vec<_>>(),
            [(Tag::Red, 2), (Tag::Purple, 2)]
        );
        tags.toggle(&paths, Some(Tag::Purple));
        assert_eq!(tags.used().collect::<Vec<_>>(), [(Tag::Red, 2)]);
        tags.toggle(&paths[1..], Some(Tag::Green));
        tags.toggle(&paths[1..], None);
        assert_eq!(tags.paths(Tag::Red), paths[..1]);
        tags.toggle(&paths, None);
        assert!(tags.used().next().is_none());
    }

    #[test]
    fn clearing_a_color_removes_it_everywhere_and_preserves_other_colors() {
        let mut tags = Tags::default();
        let paths = [PathBuf::from("a/item"), PathBuf::from("b/item")];
        tags.toggle(&paths, Some(Tag::Blue));
        tags.toggle(&paths[..1], Some(Tag::Red));
        tags.clear(Tag::Blue);
        assert!(tags.paths(Tag::Blue).is_empty());
        assert_eq!(tags.paths(Tag::Red), paths[..1]);
        assert_eq!(tags.used().collect::<Vec<_>>(), [(Tag::Red, 1)]);
        tags.clear(Tag::Red);
        assert!(tags.used().next().is_none());
    }

    #[test]
    fn persistent_tags_ignore_relative_paths_but_keep_offline_items() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("tags.json");
        let missing = root.path().join("外接盘/报告");
        let mut tags = Tags::read(&file).unwrap();
        tags.toggle(std::slice::from_ref(&missing), Some(Tag::Green));
        tags.toggle(&["relative".into()], Some(Tag::Blue));
        config::write(&file, &tags).unwrap();
        let loaded = Tags::read(&file).unwrap();
        assert_eq!(loaded.used().collect::<Vec<_>>(), [(Tag::Green, 1)]);
        let entries = files::tagged(loaded.paths(Tag::Green), files::Sort::default());
        assert_eq!(entries[0].path, missing);
        assert!(entries[0].unavailable);
    }
}
