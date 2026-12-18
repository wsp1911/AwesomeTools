use super::{Application, Applications, Icon, cached_icon};
use gio::{AppInfo, File, prelude::*};
use gio_unix::DesktopAppInfo;
use std::{io, path::Path};

pub type AppId = String;

pub fn applications(path: &Path) -> Option<Applications> {
    let file = File::for_path(path);
    let info = file
        .query_info(
            "standard::content-type",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .ok()?;
    let mime = info.content_type()?;
    let default = AppInfo::default_for_type(&mime, false).and_then(application);
    let others = AppInfo::all_for_type(&mime)
        .into_iter()
        .filter(|app| app.should_show())
        .filter_map(application);
    Some(Applications::new(default, others))
}

fn application(app: AppInfo) -> Option<Application> {
    let id = app.id()?.to_string();
    let name = app.display_name().to_string();
    let icon = cached_icon(&id, || load_icon(app.icon()?));
    Some(Application { id, name, icon })
}

fn load_icon(icon: gio::Icon) -> Option<Icon> {
    let path = if let Some(file) = icon.downcast_ref::<gio::FileIcon>() {
        file.file().path()?
    } else {
        icon.downcast_ref::<gio::ThemedIcon>()?
            .names()
            .iter()
            .find_map(|name| freedesktop_icons::lookup(name).with_size(32).find())?
    };
    crate::image_preview::load_sized(&path, path.metadata().ok()?.len(), 32).ok()
}

pub fn launch(path: &Path, id: &AppId) -> io::Result<()> {
    let app = DesktopAppInfo::new(id).ok_or(io::ErrorKind::NotFound)?;
    app.launch(&[File::for_path(path)], gio::AppLaunchContext::NONE)
        .map_err(io::Error::other)
}
