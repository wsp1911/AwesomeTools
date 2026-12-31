//! Shared across panes. Only painted items submit work, never directory scans
//! or the uniform list's off-screen measurement row.
use super::{Deck, FileView, Tab, TabId, ViewMode};
use crate::{files::Entry, image_preview, open_with};
use gpui_kit::{App, AppContext, Context, RenderImage};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::SystemTime,
};

const MAX_RUNNING: usize = 3;
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 2048;
type Image = Arc<RenderImage>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ImageKey {
    path: PathBuf,
    modified: Option<SystemTime>,
    bytes: Option<u64>,
    edge: u32,
    grid_size: Option<super::IconSize>,
    thumbnail: bool,
}

impl ImageKey {
    pub fn new(entry: &Entry, view: FileView, scale: f32) -> Option<Self> {
        let grid = view.mode == ViewMode::Icons;
        // Only applications need individual system artwork at list size.
        if (entry.dir || !grid) && !is_application(entry) {
            return None;
        }
        Some(Self {
            path: entry.path.clone(),
            modified: entry.modified,
            bytes: entry.size,
            grid_size: grid.then_some(view.icon_size),
            edge: if grid {
                (view.icon_size.edge() * scale.clamp(1., 2.)).ceil() as u32
            } else {
                40
            },
            thumbnail: grid
                && entry.size.is_some()
                && entry
                    .extension
                    .as_deref()
                    .is_some_and(image_preview::supported),
        })
    }

    pub fn is_thumbnail(&self) -> bool {
        self.thumbnail
    }

    fn load(&self) -> Option<Image> {
        if self.thumbnail
            && let Some(bytes) = self.bytes
            && let Ok(image) = image_preview::load_sized(&self.path, bytes, self.edge)
        {
            return Some(super::render_image(image));
        }
        open_with::file_icon(&self.path, self.edge)
            .map(|icon| super::render_image(Arc::unwrap_or_clone(icon)))
    }

    fn visible(&self, tab: &Tab, ui: &super::TabUi, i: usize, preview_open: bool) -> bool {
        let Some(entry) = tab.entries.get(i) else {
            return false;
        };
        if tab.is_loading()
            || tab.error.is_some()
            || self.path != entry.path
            || self.bytes != entry.size
            || self.modified != entry.modified
        {
            return false;
        }
        // The preview header can still show an application after its row
        // scrolls off screen, including while the grid uses a larger icon.
        if self.grid_size.is_none() && preview_open && tab.preview == Some(i) {
            return true;
        }
        if self.grid_size != (tab.view.mode == ViewMode::Icons).then_some(tab.view.icon_size) {
            return false;
        }
        let scroll = ui.scroll.0.borrow();
        let handle = &scroll.base_handle;
        ui.file_layout(tab)
            .intersects_viewport(i, -handle.offset().y, handle.bounds().size.height)
    }
}

fn is_application(entry: &Entry) -> bool {
    #[cfg(target_os = "macos")]
    {
        entry.dir
            && entry
                .path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    }
    #[cfg(windows)]
    {
        matches!(entry.extension.as_deref(), Some("EXE" | "LNK"))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        matches!(entry.extension.as_deref(), Some("DESKTOP" | "APPIMAGE"))
    }
}

struct Cached {
    // Cache misses as well, so broken files aren't retried on every frame.
    image: Option<Image>,
    last_used: Cell<u64>,
}

impl Cached {
    fn bytes(&self) -> usize {
        self.image
            .as_ref()
            .and_then(|im| im.as_bytes(0))
            .map_or(0, <[u8]>::len)
    }
}

#[derive(Default)]
pub struct FileImages {
    ready: HashMap<ImageKey, Cached>,
    running: HashSet<ImageKey>,
    clock: Cell<u64>,
    bytes: usize,
}

impl FileImages {
    fn tick(&self) -> u64 {
        let next = self.clock.get() + 1;
        self.clock.set(next);
        next
    }

    pub fn get(&self, key: &ImageKey) -> Option<Option<Image>> {
        let entry = self.ready.get(key)?;
        entry.last_used.set(self.tick());
        Some(entry.image.clone())
    }

    fn insert(&mut self, key: ImageKey, image: Option<Image>, mut release: impl FnMut(Image)) {
        let entry = Cached {
            image,
            last_used: Cell::new(self.tick()),
        };
        self.bytes += entry.bytes();
        self.ready.insert(key, entry);
        while self.bytes > MAX_BYTES || self.ready.len() > MAX_ENTRIES {
            let oldest = self
                .ready
                .iter()
                .min_by_key(|(_, e)| e.last_used.get())
                .unwrap()
                .0
                .clone();
            let old = self.ready.remove(&oldest).unwrap();
            self.bytes -= old.bytes();
            if let Some(image) = old.image {
                release(image);
            }
        }
    }
}

impl Deck {
    pub fn request_image(
        &mut self,
        tab_id: TabId,
        i: usize,
        key: ImageKey,
        cx: &mut Context<Self>,
    ) {
        // No backlog: a free slot triggers a repaint, so the next job always
        // comes from the current viewport, even after a long fling.
        if self.images.running.len() >= MAX_RUNNING
            || self.images.ready.contains_key(&key)
            || !self.images.running.insert(key.clone())
        {
            return;
        }
        let job = cx.background_spawn(async move {
            let image = key.load();
            (key, image)
        });
        cx.spawn(async move |this, cx| {
            let (key, image) = job.await;
            let _ = this.update(cx, |deck, cx| {
                deck.images.running.remove(&key);
                if deck.workspace.visible().iter().any(|pane| {
                    let tab = pane.tab();
                    tab.id == tab_id
                        && key.visible(tab, &deck.tab_ui[&tab.id], i, pane.preview.expanded)
                }) {
                    deck.images
                        .insert(key, image, |old| App::drop_image(cx, old, None));
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files;
    use image::{Frame, RgbaImage};

    #[test]
    fn rgba_becomes_bgra_without_changing_alpha() {
        let image =
            super::super::render_image(RgbaImage::from_pixel(1, 1, image::Rgba([255, 80, 0, 128])));
        assert_eq!(image.as_bytes(0).unwrap(), &[0, 80, 255, 128]);
    }

    #[test]
    fn thumbnail_keys_track_content_and_resolution_without_reading_list_images() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("sample.PNG");
        RgbaImage::new(240, 120).save(&path).unwrap();
        let mut entries = files::list(folder.path(), Default::default()).unwrap();
        let entry = &mut entries[0];
        let view = FileView {
            mode: ViewMode::Icons,
            ..Default::default()
        };
        let key = ImageKey::new(entry, view, 2.).unwrap();
        let image = key.load().unwrap();
        assert_eq!(image.as_bytes(0).unwrap().len(), 128 * 64 * 4);
        assert_ne!(key, ImageKey::new(entry, view, 1.).unwrap());
        for mode in [ViewMode::List, ViewMode::Compact] {
            assert!(ImageKey::new(entry, FileView { mode, ..view }, 2.).is_none());
        }
        entry.modified = Some(SystemTime::UNIX_EPOCH);
        assert_ne!(key, ImageKey::new(entry, view, 2.).unwrap());
        entry.dir = true;
        assert!(ImageKey::new(entry, view, 2.).is_none());
    }

    #[test]
    fn applications_keep_native_icons_in_all_views() {
        let folder = tempfile::tempdir().unwrap();
        if cfg!(target_os = "macos") {
            std::fs::create_dir(folder.path().join("Sample.app")).unwrap();
        } else {
            let name = if cfg!(windows) {
                "Sample.exe"
            } else {
                "Sample.desktop"
            };
            std::fs::write(folder.path().join(name), "").unwrap();
        }
        let entries = files::list(folder.path(), Default::default()).unwrap();
        for mode in [ViewMode::List, ViewMode::Compact, ViewMode::Icons] {
            let view = FileView {
                mode,
                ..Default::default()
            };
            let key = ImageKey::new(&entries[0], view, 2.).unwrap();
            assert!(!key.thumbnail);
            assert_eq!(key.edge, if mode == ViewMode::Icons { 128 } else { 40 });
        }
    }

    fn key(i: usize) -> ImageKey {
        ImageKey {
            path: i.to_string().into(),
            modified: None,
            bytes: None,
            edge: 40,
            grid_size: None,
            thumbnail: false,
        }
    }

    #[test]
    fn pixel_budget_evicts_the_least_recently_used_image_before_the_entry_limit() {
        let mut images = FileImages::default();
        let bitmap = Arc::new(RenderImage::new([Frame::new(RgbaImage::new(256, 256))]));
        let bytes = bitmap.as_bytes(0).unwrap().len();
        let count = MAX_BYTES / bytes;
        assert!(count < MAX_ENTRIES);
        for i in 0..count {
            images.insert(key(i), Some(bitmap.clone()), |_| panic!());
        }
        assert!(images.get(&key(0)).is_some());
        let mut releases = 0;
        images.insert(key(count), Some(bitmap), |_| releases += 1);
        assert_eq!(releases, 1);
        assert_eq!(images.bytes, count * bytes);
        assert!(images.get(&key(0)).is_some());
        assert!(images.get(&key(1)).is_none());
        assert!(images.get(&key(count)).is_some());
    }

    #[test]
    fn recent_images_survive_eviction_and_failures_are_cached() {
        let mut images = FileImages::default();
        let bitmap = Arc::new(RenderImage::new([Frame::new(RgbaImage::new(40, 40))]));
        for i in 0..MAX_ENTRIES {
            images.insert(key(i), Some(bitmap.clone()), |_| panic!());
        }
        assert!(images.get(&key(0)).unwrap().is_some());
        let mut releases = 0;
        images.insert(key(MAX_ENTRIES), None, |_| releases += 1);
        assert_eq!(releases, 1);
        assert!(images.get(&key(1)).is_none());
        assert!(images.get(&key(0)).is_some());
        assert_eq!(images.get(&key(MAX_ENTRIES)), Some(None));
        assert_eq!(images.bytes, (MAX_ENTRIES - 1) * 40 * 40 * 4);
    }
}
