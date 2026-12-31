#[path = "../../shared/filedeck-desktop/folder.rs"]
mod folder_asset;
use crate::{Jobs, Waker, jobs::Event};
use cpui::Bitmap;
use filedeck_core::{
    app::TabId,
    files::{self, Entry},
    image_preview, open_with,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::SystemTime,
};

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub path: PathBuf,
    size: Option<u64>,
    modified: Option<SystemTime>,
    edge: u32,
}
impl Key {
    fn new(e: &Entry, edge: u32) -> Self {
        Self {
            path: e.path.clone(),
            size: e.size,
            modified: e.modified,
            edge,
        }
    }
}

pub fn bitmap(img: image::RgbaImage) -> Bitmap {
    Bitmap::from_rgba(img.width(), img.height(), img.into_raw()).expect("valid RGBA image")
}

type Content = Result<files::Preview<Bitmap>, String>;
#[derive(Default)]
pub struct Media {
    folders: HashMap<u32, (cpui::Color, Bitmap)>,
    pub previews: HashMap<TabId, (Key, Option<Content>)>,
    waiting: HashSet<Key>,
    cache: HashMap<Key, (u64, Option<Bitmap>)>,
    clock: u64,
    bytes: usize,
    pub wallpaper: Option<(PathBuf, Option<Bitmap>)>,
}
impl Media {
    pub fn folder(&mut self, edge: f32, color: cpui::Color) -> &Bitmap {
        let key = edge as u32;
        if !self
            .folders
            .get(&key)
            .is_some_and(|(tint, _)| *tint == color)
        {
            let svg = folder_asset::folder(edge);
            let tree =
                resvg::usvg::Tree::from_data(svg, &Default::default()).expect("built-in folder");
            let mut pixmap = resvg::tiny_skia::Pixmap::new(2 * key, 2 * key).unwrap();
            resvg::render(
                &tree,
                resvg::tiny_skia::Transform::from_scale(edge / 12., edge / 12.),
                &mut pixmap.as_mut(),
            );
            let mut rgba = pixmap.take();
            let tint = [color.r, color.g, color.b].map(|v| (v * 255.).round() as u8);
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel[..3].copy_from_slice(&tint);
            }
            self.folders.insert(
                key,
                (color, Bitmap::from_rgba(key * 2, key * 2, rgba).unwrap()),
            );
        }
        &self.folders[&key].1
    }
    pub fn preview(
        &mut self,
        id: TabId,
        entry: &Entry,
        jobs: &Jobs,
        w: &Waker,
    ) -> Option<&Content> {
        let key = Key::new(entry, 0);
        if !self.previews.get(&id).is_some_and(|(k, _)| k == &key) {
            self.previews.insert(id, (key.clone(), None));
            jobs.submit(w, move || {
                let result = files::preview(&key.path);
                Event::Preview(id, key, result)
            });
        }
        self.previews[&id].1.as_ref()
    }

    pub fn thumbnail(&mut self, e: &Entry, edge: f32, jobs: &Jobs, w: &Waker) -> Option<&Bitmap> {
        self.clock += 1;
        let key = Key::new(e, (edge * 2.) as u32);
        if let Some((time, img)) = self.cache.get_mut(&key) {
            *time = self.clock;
            return img.as_ref();
        }
        if self.waiting.len() < 3 && self.waiting.insert(key.clone()) {
            let image = e.extension.as_deref().is_some_and(image_preview::supported);
            jobs.submit(w, move || {
                let img = if image {
                    image_preview::load_sized(&key.path, key.size.unwrap_or(0), key.edge).ok()
                } else {
                    None
                }
                .or_else(|| {
                    open_with::file_icon(&key.path, key.edge).map(std::sync::Arc::unwrap_or_clone)
                });
                Event::Thumbnail(key, img)
            });
        }
        None
    }

    pub fn insert(&mut self, key: Key, img: Option<image::RgbaImage>) {
        self.waiting.remove(&key);
        let img = img.map(bitmap);
        self.bytes += img.as_ref().map_or(0, |img| img.rgba().len());
        self.cache.insert(key, (self.clock, img));
        while self.bytes > 64 * 1024 * 1024 || self.cache.len() > 2048 {
            let oldest = self
                .cache
                .iter()
                .min_by_key(|(_, v)| v.0)
                .unwrap()
                .0
                .clone();
            if let Some((_, Some(img))) = self.cache.remove(&oldest) {
                self.bytes -= img.rgba().len();
            }
        }
    }
}

pub fn application_icon() -> Bitmap {
    use resvg::{tiny_skia, usvg};
    let svg = include_bytes!("../../filedeck/assets/filedeck.svg");
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).expect("FileDeck icon");
    let mut image = tiny_skia::Pixmap::new(256, 256).unwrap();
    let scale = 256. / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut image.as_mut(),
    );
    let pixels: Vec<u8> = image
        .pixels()
        .iter()
        .flat_map(|p| {
            let pixel = p.demultiply();
            [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
        })
        .collect();
    Bitmap::from_rgba(256, 256, pixels).unwrap()
}
