//! Windows drive overview. Sidebar volumes follow the separate system disk list.
use super::*;
use filedeck_core::volumes::{drive_mask, letters, read_volume};

#[derive(Default)]
pub struct Volume {
    pub label: Option<String>,
    pub space: Option<(u64, u64)>,
    pub pending: Option<u64>,
}
#[derive(Default)]
pub struct Computer {
    next: u64,
    pub drives: std::collections::BTreeMap<char, Volume>,
}
impl Deck {
    pub fn refresh_volumes(&mut self, w: &Waker) {
        let mask = match drive_mask() {
            Ok(mask) => mask,
            Err(err) => {
                self.error = Some(err.to_string());
                return;
            }
        };
        let pc = &mut self.computer;
        pc.drives
            .retain(|l, _| letters(mask).any(|letter| letter == *l));
        for letter in letters(mask) {
            let v = pc.drives.entry(letter).or_default();
            if v.pending.is_some() {
                continue;
            }
            // A drive letter may have been removed and reused while its old request was pending.
            pc.next += 1;
            let request = pc.next;
            v.pending = Some(request);
            self.jobs.submit(w, move || {
                let (label, space) = read_volume(letter);
                Event::Volume(
                    letter,
                    request,
                    Volume {
                        label,
                        space,
                        pending: None,
                    },
                )
            });
        }
    }
}
