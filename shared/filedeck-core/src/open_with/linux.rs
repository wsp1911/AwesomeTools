use super::defaults::{FileDefaults, unsupported};
use super::{Application, Applications, Icon, Target, cached_icon};
use gio::{AppInfo, File, prelude::*};
use gio_unix::DesktopAppInfo;
use std::{io, path::Path};

pub type AppId = String;

pub fn applications(target: &Target) -> Option<Applications> {
    let mime = if target.dir {
        "inode/directory".into()
    } else {
        content_type(&target.path).ok()?
    };
    Some(for_type(&mime, target.dir))
}

fn content_type(path: &Path) -> io::Result<String> {
    let info = File::for_path(path)
        .query_info(
            "standard::content-type",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .map_err(io::Error::other)?;
    Ok(info.content_type().ok_or_else(unsupported)?.to_string())
}

fn for_type(mime: &str, dir: bool) -> Applications {
    let candidate = |app: AppInfo| application(app, dir);
    let default = AppInfo::default_for_type(mime, false).and_then(candidate);
    let others = AppInfo::all_for_type(mime)
        .into_iter()
        .filter(|app| app.should_show())
        .filter_map(candidate);
    Applications::new(default, others)
}

pub fn file_defaults(path: &Path) -> io::Result<FileDefaults> {
    let kind = content_type(path)?;
    // GIO may fall back to plain text after sniffing a file with an
    // unrecognized extension. Don't change the default for all text files.
    if gio::content_type_is_unknown(&kind)
        || (kind == "text/plain" && gio::content_type_guess(Some(path), None).1)
        || kind.starts_with("inode/")
        || kind == "application/x-zerosize"
    {
        return Err(unsupported());
    }
    let label = gio::content_type_get_description(&kind).to_string();
    let apps = for_type(&kind, false);
    Ok(FileDefaults { kind, label, apps })
}

pub fn current_default(kind: &str) -> io::Result<Option<AppId>> {
    AppInfo::default_for_type(kind, false)
        .map(|app| app.id().map(|id| id.to_string()).ok_or_else(unsupported))
        .transpose()
}

pub async fn set_default(kind: &str, id: &AppId) -> io::Result<()> {
    let (kind, id) = (kind.to_owned(), id.clone());
    smol::unblock(move || {
        let app = DesktopAppInfo::new(&id).ok_or(io::ErrorKind::NotFound)?;
        app.set_as_default_for_type(&kind).map_err(io::Error::other)
    })
    .await
}

fn application(app: AppInfo, dir: bool) -> Option<Application> {
    let id = app.id()?.to_string();
    if dir
        && (id.eq_ignore_ascii_case("filedeck.desktop")
            || app
                .executable()
                .as_deref()
                .and_then(|path| path.file_name())
                .is_some_and(|name| name.eq_ignore_ascii_case(std::ffi::OsStr::new("filedeck"))))
    {
        return None;
    }
    let name = app.display_name().to_string();
    let icon = cached_icon(&id, || load_icon(app.icon()?, 32));
    Some(Application { id, name, icon })
}

pub fn file_icon(path: &Path, edge: u32) -> Option<Icon> {
    let info = File::for_path(path)
        .query_info(
            "standard::icon",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .ok()?;
    load_icon(info.icon()?, edge)
}

fn load_icon(icon: gio::Icon, edge: u32) -> Option<Icon> {
    let path = if let Some(file) = icon.downcast_ref::<gio::FileIcon>() {
        file.file().path()?
    } else {
        icon.downcast_ref::<gio::ThemedIcon>()?
            .names()
            .iter()
            .find_map(|name| {
                freedesktop_icons::lookup(name)
                    .with_size(edge as u16)
                    .find()
            })?
    };
    crate::image_preview::load_sized(&path, path.metadata().ok()?.len(), edge)
        .ok()
        .map(Icon::new)
}

pub fn launch(target: &Target, id: &AppId) -> io::Result<()> {
    let app = DesktopAppInfo::new(id).ok_or(io::ErrorKind::NotFound)?;
    app.launch(&[File::for_path(&target.path)], gio::AppLaunchContext::NONE)
        .map_err(io::Error::other)
}
