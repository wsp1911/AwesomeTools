use crate::{image_preview, theme::BackgroundImage};
use gpui_kit::{prelude::*, *};
use rust_i18n::t;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Shared by the workspace and the settings preview. Each selection owns its
/// own load so that a late result cannot replace a more recent selection.
pub struct Wallpaper {
    pub path: PathBuf,
    pub result: Option<io::Result<Arc<RenderImage>>>,
}

impl Wallpaper {
    pub fn load(path: PathBuf, cx: &mut App) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            let source = path.clone();
            cx.spawn(async move |this, cx| {
                let result = cx.background_spawn(async move { decode(&source) }).await;
                let _ = this.update(cx, |image, cx| {
                    image.result = Some(result);
                    cx.notify();
                });
            })
            .detach();
            cx.on_release(|image, cx| {
                if let Some(Ok(data)) = image.result.take() {
                    cx.drop_image(data, None);
                }
            })
            .detach();
            Self { path, result: None }
        })
    }

    pub fn for_settings(
        settings: Option<&BackgroundImage>,
        cached: Option<Entity<Self>>,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let settings = settings?;
        Some(
            cached
                .filter(|image| image.read(cx).path == settings.path)
                .unwrap_or_else(|| Self::load(settings.path.clone(), cx)),
        )
    }

    // Rounded panels expose the frame at the corners. Paint only the slice
    // behind the file list while keeping one crop across the whole workspace.
    pub fn list_layer(&self, workspace: Bounds<Pixels>, opacity: u8) -> Option<Div> {
        let image = self.result.as_ref()?.as_ref().ok()?.clone();
        let cover = ObjectFit::Cover.get_bounds(workspace, image.size(0));
        let slice = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let _ = window.paint_image(bounds, cover, Corners::default(), image, 0, false);
            },
        );
        Some(
            div()
                .absolute()
                .inset_0()
                .opacity(f32::from(opacity) / 100.)
                .child(slice.size_full()),
        )
    }

    pub fn layer(&self, opacity: u8) -> Option<Img> {
        let image = self.result.as_ref()?.as_ref().ok()?;
        Some(
            img(image.clone())
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Cover)
                .opacity(f32::from(opacity) / 100.),
        )
    }
}

fn decode(path: &Path) -> io::Result<Arc<RenderImage>> {
    let meta = fs::metadata(path)?;
    if !meta.is_file()
        || !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(image_preview::supported)
    {
        return Err(io::Error::other(t!("theme.unsupported_image")));
    }
    image_preview::load(path, meta.len()).map(crate::app::render_image)
}

#[cfg(test)]
mod tests {
    use super::{decode, fs};

    #[test]
    fn accepts_images_and_rejects_missing_or_invalid_sources() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("photo.PNG");
        assert!(decode(&photo).is_err());
        fs::write(&photo, "broken").unwrap();
        assert!(decode(&photo).is_err());
        image::RgbaImage::new(2, 3).save(&photo).unwrap();
        assert!(decode(&photo).is_ok());
        let other = dir.path().join("photo.txt");
        fs::rename(&photo, &other).unwrap();
        assert!(decode(&other).is_err());
        fs::create_dir(&photo).unwrap();
        assert!(decode(&photo).is_err());
    }
}
