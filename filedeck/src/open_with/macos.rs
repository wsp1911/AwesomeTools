use super::{Application, Applications, Icon, Target, cached_icon};
use image::{Frame, RgbaImage};
use objc2::{available, rc::autoreleasepool};
use objc2_app_kit::{NSImage, NSWorkspace};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo};
use objc2_foundation::{NSBundle, NSFileManager, NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_uniform_type_identifiers::{UTType, UTTypeData};
use std::{io, path::PathBuf};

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
        let application = |app: &NSURL| {
            if target.dir
                && NSBundle::bundleWithURL(app)
                    .and_then(|bundle| bundle.bundleIdentifier())
                    .is_some_and(|id| id.to_string() == crate::macos::defaults::FILEDECK)
            {
                return None;
            }
            let id = app.to_file_path()?;
            let path = app.path()?;
            let name = NSFileManager::defaultManager()
                .displayNameAtPath(&path)
                .to_string();
            let icon = cached_icon(&id, || render_icon(&workspace.iconForFile(&path)));
            Some(Application { id, name, icon })
        };
        Some(Applications::new(
            default.as_deref().and_then(application),
            urls.iter().filter_map(|app| application(&app)),
        ))
    })
}

fn render_icon(icon: &NSImage) -> Option<Icon> {
    // Draw one Retina-sized representation. TIFFRepresentation would serialize
    // every resolution and appearance of the application icon.
    let rect = NSRect::new(NSPoint::new(0., 0.), NSSize::new(32., 32.));
    let mut proposed = rect;
    // SAFETY: proposed is writable for this call and no hints are supplied.
    let image = unsafe { icon.CGImageForProposedRect_context_hints(&mut proposed, None, None) }?;
    let mut pixels = RgbaImage::new(32, 32);
    let space = CGColorSpace::new_device_rgb()?;
    // SAFETY: the 32x32 RGBA buffer outlives the context and has a 128-byte stride.
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            32,
            32,
            8,
            128,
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
