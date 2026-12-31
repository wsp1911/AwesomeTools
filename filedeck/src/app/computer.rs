use super::{Deck, PaneIndex};
use filedeck_core::volumes::{drive_mask, letters, read_volume};
use gpui_kit::{Context, ScrollStrategy, Task};
use std::path::PathBuf;

#[derive(Default)]
pub struct Volume {
    pub label: Option<String>,
    pub space: Option<(u64, u64)>,
    pub pending: Option<Task<()>>,
}

impl Deck {
    pub(super) fn refresh_volumes(&mut self, cx: &mut Context<Self>) {
        let mask = match drive_mask() {
            Ok(mask) => mask,
            Err(error) => {
                self.notice = error.to_string();
                return;
            }
        };
        self.volumes
            .retain(|letter, _| letters(mask).any(|l| l == *letter));
        for letter in letters(mask) {
            let volume = self.volumes.entry(letter).or_default();
            if volume.pending.is_some() {
                continue;
            }
            // A slow mapped drive must not delay the other rows. Removing the
            // letter drops the task so its result cannot update a reassigned drive.
            volume.pending = Some(cx.spawn(async move |this, cx| {
                let (label, space) = smol::unblock(move || read_volume(letter)).await;
                let _ = this.update(cx, |deck, cx| {
                    if let Some(volume) = deck.volumes.get_mut(&letter) {
                        volume.label = label;
                        volume.space = space;
                        volume.pending = None;
                        cx.notify();
                    }
                });
            }));
        }
    }

    pub fn open_drive(&mut self, p: PaneIndex, letter: char, cx: &mut Context<Self>) {
        self.navigate(p, PathBuf::from(format!("{letter}:\\")), cx);
    }

    pub fn drive_key(&mut self, p: PaneIndex, key: &str, cx: &mut Context<Self>) -> bool {
        let tab = self.workspace[p].tab_mut();
        let index = self
            .volumes
            .keys()
            .position(|&letter| Some(letter) == tab.selected_drive);
        let last = self.volumes.len().saturating_sub(1);
        let next = match key {
            "up" | "left" => index.map_or(last, |i| i.saturating_sub(1)),
            "down" | "right" => index.map_or(0, |i| (i + 1).min(last)),
            "home" => 0,
            "end" => last,
            "escape" => {
                tab.selected_drive = None;
                cx.notify();
                return true;
            }
            "enter" => {
                if let Some(letter) = tab.selected_drive.filter(|l| self.volumes.contains_key(l)) {
                    self.open_drive(p, letter, cx);
                }
                return true;
            }
            _ => return false,
        };
        tab.selected_drive = self.volumes.keys().nth(next).copied();
        self.tab_ui[&tab.id]
            .scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
        true
    }
}
