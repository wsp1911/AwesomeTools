use super::{Location, Tab};
use crate::files::Entry;
use std::{
    collections::{BTreeSet, HashSet},
    ffi::{OsStr, OsString},
    path::PathBuf,
};

// Keep native names across reloads. Tag tabs use full paths because the
// same filename may occur in several directories.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Selection {
    pub(super) selected: Option<OsString>,
    pub(super) additional: Vec<OsString>,
    pub(super) anchor: Option<OsString>,
    pub(super) preview: Option<OsString>,
}

impl Selection {
    fn key<'a>(entry: &'a Entry, location: &Location) -> Option<&'a OsStr> {
        match location {
            Location::Tag(_) => Some(entry.path.as_os_str()),
            _ => entry.path.file_name(),
        }
    }

    pub(super) fn capture(tab: &Tab) -> Self {
        if let Some(pending) = &tab.restore {
            return pending.clone();
        }
        let name = |i: usize| Self::key(tab.entries.get(i)?, &tab.location).map(OsStr::to_owned);
        Self {
            selected: tab.selected.lead.and_then(name),
            additional: tab
                .selected
                .indices
                .iter()
                .copied()
                .filter(|&i| Some(i) != tab.selected.lead)
                .filter_map(name)
                .collect(),
            anchor: tab
                .selected
                .anchor
                .filter(|&i| Some(i) != tab.selected.lead)
                .and_then(name),
            preview: tab.preview.and_then(name),
        }
    }

    pub(super) fn resolve(&self, entries: &[Entry], location: &Location) -> (Rows, Option<usize>) {
        let mut rows = Rows::default();
        let mut preview = None;
        if self == &Self::default() {
            return (rows, preview);
        }
        let additional: HashSet<_> = self.additional.iter().map(OsString::as_os_str).collect();
        for (i, entry) in entries.iter().enumerate() {
            let Some(name) = Self::key(entry, location) else {
                continue;
            };
            if Some(name) == self.selected.as_deref() || additional.contains(name) {
                rows.indices.insert(i);
                if Some(name) == self.selected.as_deref() {
                    rows.lead = Some(i);
                }
                if Some(name) == self.anchor.as_deref() {
                    rows.anchor = Some(i);
                }
            }
            if Some(name) == self.preview.as_deref() {
                preview = Some(i);
            }
        }
        rows.lead = rows.lead.or_else(|| rows.indices.first().copied());
        rows.anchor = rows.anchor.or(rows.lead);
        (rows, preview)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub(super) indices: BTreeSet<usize>,
    pub(super) lead: Option<usize>,
    pub(super) anchor: Option<usize>,
}

pub enum Select {
    Clear,
    All,
    Only(usize),
    // Pressing an already selected row must leave the group available to drag or right-click.
    Press(usize),
    Toggle(usize),
    Range { end: usize, additive: bool },
}

impl Rows {
    pub fn single(i: usize) -> Self {
        Self {
            indices: [i].into(),
            lead: Some(i),
            anchor: Some(i),
        }
    }

    pub fn contains(&self, i: usize) -> bool {
        self.indices.contains(&i)
    }

    pub fn indices(&self) -> &BTreeSet<usize> {
        &self.indices
    }

    pub fn extend(&mut self, hits: impl IntoIterator<Item = usize>) {
        for i in hits {
            self.indices.insert(i);
            self.anchor.get_or_insert(i);
            self.lead = Some(i);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    pub fn len(&self) -> usize {
        self.indices.len()
    }

    pub fn lead(&self) -> Option<usize> {
        self.lead
    }

    pub fn apply(&mut self, action: Select, count: usize) {
        match action {
            Select::Clear => *self = Self::default(),
            Select::All => {
                self.indices = (0..count).collect();
                self.lead = self.lead.or_else(|| self.indices.first().copied());
                self.anchor = self.lead;
            }
            Select::Press(i) if self.contains(i) => {}
            Select::Press(i) | Select::Only(i) => *self = Self::single(i),
            Select::Toggle(i) => {
                if self.indices.remove(&i) {
                    if self.lead == Some(i) {
                        self.lead = self.indices.last().copied();
                    }
                } else {
                    self.indices.insert(i);
                    self.lead = Some(i);
                }
                self.anchor = self.lead;
            }
            Select::Range { end, additive } => {
                let start = *self.anchor.get_or_insert(end);
                if !additive {
                    self.indices.clear();
                }
                self.indices.extend(start.min(end)..=start.max(end));
                self.lead = Some(end);
            }
        }
    }
}

impl Tab {
    pub fn selected_entries(&self) -> impl Iterator<Item = &crate::files::Entry> {
        self.selected
            .indices
            .iter()
            .filter_map(|&i| self.entries.get(i))
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected_entries().map(|e| e.path.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Rows, Select::*};
    #[test]
    fn press_preserves_group_until_click_and_unselected_press_replaces_it() {
        let mut rows = Rows::single(1);
        rows.apply(Toggle(3), 6);
        rows.apply(Press(1), 6);
        assert_eq!(rows.indices, [1, 3].into());
        rows.apply(Only(1), 6);
        assert_eq!(rows, Rows::single(1));
        rows.apply(Toggle(4), 6);
        rows.apply(Press(2), 6);
        assert_eq!(rows, Rows::single(2));
    }

    #[test]
    fn ranges_reverse_shrink_and_extend_from_a_fixed_anchor() {
        let mut rows = Rows::single(3);
        for (end, expected) in [(1, vec![1, 2, 3]), (2, vec![2, 3]), (4, vec![3, 4])] {
            rows.apply(
                Range {
                    end,
                    additive: false,
                },
                6,
            );
            assert_eq!(rows.indices, expected.into_iter().collect());
            assert_eq!(rows.lead(), Some(end));
        }
        rows.apply(Toggle(0), 6);
        rows.apply(
            Range {
                end: 1,
                additive: true,
            },
            6,
        );
        assert_eq!(rows.indices, [0, 1, 3, 4].into());
    }

    #[test]
    fn toggling_and_clearing_never_leave_a_stale_lead() {
        let mut rows = Rows::default();
        rows.apply(All, 3);
        rows.apply(Toggle(0), 3);
        assert_eq!(rows.lead(), Some(2));
        rows.apply(Toggle(1), 3);
        rows.apply(Toggle(2), 3);
        assert_eq!(rows, Rows::default());
        rows.apply(
            Range {
                end: 1,
                additive: false,
            },
            3,
        );
        assert_eq!(rows, Rows::single(1));
        rows.apply(Clear, 3);
        assert_eq!(rows, Rows::default());
    }
}
