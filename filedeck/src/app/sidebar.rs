use super::{Deck, Places, Tags};
use crate::places::{self, Drive};
use gpui_kit::{AppContext, Context, Pixels, ScrollHandle};
use rust_i18n::t;
use std::{
    io,
    path::{Path, PathBuf},
};

pub struct SidebarState {
    pub width: Pixels,
    pub scroll: ScrollHandle,
    pub places: Places,
    pub icon_picker: Option<(PathBuf, Pixels)>,
    pub tags: Tags,
    pub drives: Vec<Drive>,
    pub(super) can_save_places: bool,
    can_save_tags: bool,
}

impl SidebarState {
    pub(super) fn new(width: Pixels, places: io::Result<Places>, tags: io::Result<Tags>) -> Self {
        Self {
            width,
            scroll: ScrollHandle::new(),
            can_save_places: places.is_ok(),
            places: places.unwrap_or_default(),
            icon_picker: None,
            can_save_tags: tags.is_ok(),
            tags: tags.unwrap_or_default(),
            drives: Vec::new(),
        }
    }

    fn update_places(&mut self, edit: impl FnOnce(&mut Places)) -> Result<(), String> {
        if !self.can_save_places {
            return Err(t!("notice.cannot_save_sidebar").into_owned());
        }
        self.places
            .try_update(edit, Places::save)
            .map_err(|error| t!("notice.sidebar_save", error = error).into_owned())
    }

    pub(super) fn replace_tags(&mut self, updated: Tags) -> Result<Option<Tags>, String> {
        if updated == self.tags {
            return Ok(None);
        }
        if !self.can_save_tags {
            return Err(t!("tags.read_only").into_owned());
        }
        updated
            .save()
            .map_err(|error| t!("tags.save_error", error = error).into_owned())?;
        Ok(Some(std::mem::replace(&mut self.tags, updated)))
    }
}

impl Deck {
    pub fn refresh_drives(&mut self, cx: &mut Context<Self>) {
        let work = cx.background_spawn(async { places::drives() });
        cx.spawn(async move |this, cx| {
            let drives = work.await;
            let _ = this.update(cx, |deck, cx| {
                deck.sidebar.drives = drives;
                cx.notify();
            });
        })
        .detach();
    }
    pub fn update_places(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Places)) {
        if let Err(error) = self.sidebar.update_places(edit) {
            self.notice = error;
        }
        cx.notify();
    }

    pub fn pin(&mut self, group: Option<usize>, cx: &mut Context<Self>) {
        let Some(path) = self
            .workspace
            .focused_tab()
            .location
            .folder()
            .map(Path::to_owned)
        else {
            return;
        };
        self.update_places(cx, |places| places.pin(group, path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_places_reject_user_edits_before_modifying_memory() {
        let mut sidebar = SidebarState::new(
            gpui_kit::px(200.),
            Err(io::ErrorKind::InvalidData.into()),
            Ok(Tags::default()),
        );
        assert!(
            sidebar
                .update_places(|places| places.pin(None, "test".into()))
                .is_err()
        );
        assert!(sidebar.places.favorites.is_empty());
    }
}
