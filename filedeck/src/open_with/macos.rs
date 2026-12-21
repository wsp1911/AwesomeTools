use super::defaults::{FileDefaults, unsupported};
use super::{Application, Applications, Icon, Target, cached_icon};
use image::{Frame, RgbaImage};
use objc2::{available, rc::autoreleasepool};
use objc2_app_kit::{NSImage, NSWorkspace};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo};
use objc2_foundation::{
    NSBundle, NSFileManager, NSPoint, NSRect, NSSize, NSString, NSURL, NSURLContentTypeKey,
};
use objc2_uniform_type_identifiers::{UTType, UTTypeData};
use rust_i18n::t;
use std::{
    io,
    path::{Path, PathBuf},
};

pub type AppId = PathBuf;

pub fn applications(target: &Target) -> Option<Applications> {
    autoreleasepool(|_| {
        let path = &target.path;
        let url = if target.dir {
            NSURL::from_directory_path(path)
        } else {
            NSURL::from_file_path(path)
        }?;
        let workspace = NSWorkspace::sharedWorkspace();
        let default = workspace.URLForApplicationToOpenURL(&url);
        let mut urls = workspace.URLsForApplicationsToOpenURL(&url);
        // Unknown extensions such as CACHEDIR.TAG can have no handlers. Offer
        // generic data viewers without inventing a default for this file.
        if !target.dir
            && default.is_none()
            && urls.is_empty()
            && available!(macos = 12.0)
            && let Some(ext) = path.extension().and_then(|ext| ext.to_str())
            && UTType::typeWithFilenameExtension(&NSString::from_str(ext))
                .is_some_and(|ty| ty.isDynamic())
        {
            // SAFETY: UTTypeData is an immutable system constant on macOS 11+.
            urls = workspace.URLsForApplicationsToOpenContentType(unsafe { UTTypeData });
        }
        let candidate = |app: &NSURL| {
            if target.dir
                && NSBundle::bundleWithURL(app)
                    .and_then(|bundle| bundle.bundleIdentifier())
                    .is_some_and(|id| id.to_string() == crate::macos::defaults::FILEDECK)
            {
                return None;
            }
            application(&workspace, app)
        };
        Some(Applications::new(
            default.as_deref().and_then(candidate),
            urls.iter().filter_map(|app| candidate(&app)),
        ))
    })
}

fn application(workspace: &NSWorkspace, app: &NSURL) -> Option<Application> {
    let id = app.to_file_path()?;
    let path = app.path()?;
    let name = NSFileManager::defaultManager()
        .displayNameAtPath(&path)
        .to_string();
    let icon = cached_icon(&id, || render_icon(&workspace.iconForFile(&path), 32));
    Some(Application { id, name, icon })
}

pub fn file_defaults(path: &Path) -> io::Result<FileDefaults> {
    if !available!(macos = 12.0) {
        return Err(io::Error::other(t!("file_default.requires_monterey")));
    }
    autoreleasepool(|_| {
        let url = NSURL::from_file_path(path).ok_or_else(unsupported)?;
        let mut value = None;
        // SAFETY: NSURLContentTypeKey is available since macOS 11. The output
        // is an optional object, checked for UTType before use.
        unsafe { url.getResourceValue_forKey_error(&mut value, NSURLContentTypeKey) }
            .map_err(|err| io::Error::other(err.localizedDescription().to_string()))?;
        let ty = value
            .and_then(|v| v.downcast::<UTType>().ok())
            .ok_or_else(unsupported)?;
        // Never promote the one-off fallback for unknown files to a system default.
        // SAFETY: UTTypeData is an immutable constant available since macOS 11.
        if !ty.isDeclared() || ty.isDynamic() || !ty.isSubtypeOfType(unsafe { UTTypeData }) {
            return Err(unsupported());
        }
        let kind = ty.identifier().to_string();
        let label = ty
            .localizedDescription()
            .map(|s| s.to_string())
            .unwrap_or_else(|| kind.clone());
        let workspace = NSWorkspace::sharedWorkspace();
        let default = workspace
            .URLForApplicationToOpenContentType(&ty)
            .map(|url| application(&workspace, &url).ok_or_else(unsupported))
            .transpose()?;
        let urls = workspace.URLsForApplicationsToOpenContentType(&ty);
        let apps = Applications::new(
            default,
            urls.iter().filter_map(|url| application(&workspace, &url)),
        );
        Ok(FileDefaults { kind, label, apps })
    })
}

pub fn current_default(kind: &str) -> io::Result<Option<AppId>> {
    let ty = UTType::typeWithIdentifier(&NSString::from_str(kind)).ok_or_else(unsupported)?;
    NSWorkspace::sharedWorkspace()
        .URLForApplicationToOpenContentType(&ty)
        .map(|url| url.to_file_path().ok_or_else(unsupported))
        .transpose()
}

pub async fn set_default(kind: &str, id: &AppId) -> io::Result<()> {
    let ty = UTType::typeWithIdentifier(&NSString::from_str(kind)).ok_or_else(unsupported)?;
    let app = NSURL::from_directory_path(id).ok_or_else(unsupported)?;
    crate::macos::defaults::set_default_app(&app, &ty).await
}

pub fn file_icon(path: &Path, edge: u32) -> Option<Icon> {
    autoreleasepool(|_| {
        let path = NSURL::from_file_path(path)?.path()?;
        render_icon(&NSWorkspace::sharedWorkspace().iconForFile(&path), edge)
    })
}

fn render_icon(icon: &NSImage, edge: u32) -> Option<Icon> {
    // Draw one Retina-sized representation. TIFFRepresentation would serialize
    // every resolution and appearance of the application icon.
    let rect = NSRect::new(NSPoint::new(0., 0.), NSSize::new(edge.into(), edge.into()));
    let mut proposed = rect;
    // SAFETY: proposed is writable for this call and no hints are supplied.
    let image = unsafe { icon.CGImageForProposedRect_context_hints(&mut proposed, None, None) }?;
    let mut pixels = RgbaImage::new(edge, edge);
    let space = CGColorSpace::new_device_rgb()?;
    // SAFETY: the RGBA buffer outlives the context and has four bytes per pixel.
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            edge as usize,
            edge as usize,
            8,
            edge as usize * 4,
            Some(&space),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    }?;
    CGContext::draw_image(Some(&context), rect, Some(&image));
    drop(context);
    for pixel in pixels.pixels_mut() {
        gpui_kit::swap_rgba_pa_to_bgra(&mut pixel.0);
    }
    Some(Icon::new(gpui_kit::RenderImage::new([Frame::new(pixels)])))
}

pub fn launch(target: &Target, app: &AppId) -> io::Result<()> {
    crate::platform::open_in_app(&target.path, app)
}
