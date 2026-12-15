use super::{Deck, Tab};
use gpui_kit::Context;
use std::{collections::BTreeSet, path::PathBuf};

#[derive(Debug, Default, PartialEq, Eq)]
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

    pub fn len(&self) -> usize {
        self.indices.len()
    }

    pub fn lead(&self) -> Option<usize> {
        self.lead
    }

    pub(super) fn apply(&mut self, action: Select, count: usize) {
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

impl Deck {
    pub fn select(&mut self, p: usize, action: Select, cx: &mut Context<Self>) {
        self.focused = p;
        let tab = self.panes[p].tab_mut();
        if tab.loading {
            return;
        }
        tab.pending_click = None;
        tab.selected.apply(action, tab.entries.len());
        cx.notify();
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
