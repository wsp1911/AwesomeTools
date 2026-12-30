use super::{Deck, PaneIndex};
use gpui_kit::{Context, ScrollStrategy, Task};
use std::{io, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::{
    Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives, GetVolumeInformationW},
    System::Diagnostics::Debug::{GetThreadErrorMode, SEM_FAILCRITICALERRORS, SetThreadErrorMode},
};

#[derive(Default)]
pub struct Volume {
    pub label: Option<String>,
    pub space: Option<(u64, u64)>,
    pub pending: Option<Task<()>>,
}

fn letters(mask: u32) -> impl Iterator<Item = char> {
    ('A'..='Z').filter(move |&letter| mask & (1 << (letter as u8 - b'A')) != 0)
}

fn read_volume(letter: char) -> (Option<String>, Option<(u64, u64)>) {
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    let mut name = [0u16; 261];
    let (mut free, mut total) = (0, 0);
    // SAFETY: The root is NUL-terminated and the buffers stay live across both calls.
    // Suppress "insert disk" dialogs on this worker only, including for empty readers.
    let (has_name, has_space) = unsafe {
        let mode = GetThreadErrorMode();
        SetThreadErrorMode(mode | SEM_FAILCRITICALERRORS, null_mut());
        let has_name = GetVolumeInformationW(
            root.as_ptr(),
            name.as_mut_ptr(),
            name.len() as u32,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            0,
        ) != 0;
        let has_space = GetDiskFreeSpaceExW(root.as_ptr(), &mut free, &mut total, null_mut()) != 0;
        SetThreadErrorMode(mode, null_mut());
        (has_name, has_space)
    };
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    let label = (has_name && end > 0).then(|| String::from_utf16_lossy(&name[..end]));
    (label, (has_space && total > 0).then_some((free, total)))
}

impl Deck {
    pub(super) fn refresh_volumes(&mut self, cx: &mut Context<Self>) {
        // SAFETY: This getter has no preconditions and does not access the media.
        let mask = unsafe { GetLogicalDrives() };
        if mask == 0 {
            self.notice = io::Error::last_os_error().to_string();
            return;
        }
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
        tab.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Location;
    use std::path::Path;

    #[test]
    fn only_assigned_letters_appear_in_alphabetical_order() {
        assert_eq!(letters(0).next(), None);
        assert_eq!(letters(0x82000015).collect::<String>(), "ACEZ");
    }

    #[test]
    fn addresses_on_this_pc_have_no_implicit_working_directory() {
        let pc = Location::Computer;
        assert_eq!(pc.resolve_address("d:"), Some(PathBuf::from(r"D:\")));
        assert_eq!(
            pc.resolve_address(r"D:\work"),
            Some(PathBuf::from(r"D:\work"))
        );
        assert_eq!(pc.resolve_address("work"), None);
        let folder = Location::Path(PathBuf::from(r"C:\Users"));
        assert_eq!(folder.resolve_address("d:"), Some(PathBuf::from(r"D:\")));
        assert_eq!(
            folder.resolve_address("work"),
            Some(PathBuf::from(r"C:\Users\work"))
        );
    }

    #[test]
    fn the_parent_of_a_drive_is_this_pc() {
        let root = Location::Path(PathBuf::from(r"C:\"));
        assert_eq!(
            Location::Path(PathBuf::from(r"C:\Users")).parent(),
            Some(root.clone())
        );
        assert_eq!(root.parent(), Some(Location::Computer));
        assert_eq!(Location::Computer.parent(), None);
        assert_eq!(Location::Computer.folder(), None);
        assert_eq!(
            Location::Path(PathBuf::from(r"\\server\share\dir"))
                .parent()
                .unwrap()
                .folder(),
            Some(Path::new(r"\\server\share\"))
        );
    }
}
