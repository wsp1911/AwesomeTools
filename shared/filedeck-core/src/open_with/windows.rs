use super::{Application, Applications, Icon, Target, cached_icon};
use image::RgbaImage;
use std::{io, path::Path};
use windows::{
    Win32::{
        Foundation::{S_OK, SIZE},
        Graphics::Gdi::{
            BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
            DeleteObject, GetDIBits,
        },
        System::Com::{CoTaskMemFree, IDataObject},
        UI::Shell::{
            ASSOC_FILTER_NONE, ASSOCF_NONE, ASSOCSTR, ASSOCSTR_APPID, ASSOCSTR_EXECUTABLE,
            ASSOCSTR_PROGID, AssocQueryStringW, BHID_DataObject, IAssocHandler, IObjectWithProgID,
            IShellItem, IShellItemImageFactory, SHAssocEnumHandlers, SHCreateItemFromParsingName,
            SIIGBF_ICONONLY, SIIGBF_SCALEUP,
        },
    },
    core::{HSTRING, Interface, PWSTR},
};

pub type AppId = String;

// Handler strings are allocated by the Shell with the COM task allocator.
fn take_string(value: PWSTR) -> Option<String> {
    if value.is_null() {
        return None;
    }
    unsafe {
        let text = value.to_string().ok();
        CoTaskMemFree(Some(value.0.cast()));
        text.filter(|s| !s.is_empty())
    }
}

fn association(ext: &HSTRING, kind: ASSOCSTR) -> Option<String> {
    let mut size = 0;
    // SAFETY: the first call gives the required UTF-16 length including NUL.
    unsafe {
        AssocQueryStringW(ASSOCF_NONE, kind, ext, None, None, &mut size)
            .ok()
            .ok()?;
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u16; size as usize];
        AssocQueryStringW(
            ASSOCF_NONE,
            kind,
            ext,
            None,
            Some(PWSTR(buf.as_mut_ptr())),
            &mut size,
        )
        .ok()
        .ok()?;
        let end = buf.iter().position(|c| *c == 0)?;
        String::from_utf16(&buf[..end]).ok()
    }
}

// COM handlers stay on the STA. Only identities, labels and pixels travel to
// the UI thread; look up the chosen handler again on the launch thread.
fn handlers(ext: &HSTRING) -> io::Result<impl Iterator<Item = (String, IAssocHandler)>> {
    // SAFETY: the extension is nul-terminated and the caller owns the apartment.
    let handlers = unsafe { SHAssocEnumHandlers(ext, ASSOC_FILTER_NONE) }?;
    Ok(std::iter::from_fn(move || {
        let mut slot = [None];
        let mut fetched = 0;
        unsafe { handlers.Next(&mut slot, Some(&mut fetched)) }.ok()?;
        slot[0].take()
    })
    .filter_map(|handler| {
        let id = take_string(unsafe { handler.GetName() }.ok()?)?;
        Some((id, handler))
    }))
}

fn extension(path: &Path) -> Option<HSTRING> {
    let ext = path.extension()?.to_str()?;
    (!ext.is_empty()).then(|| HSTRING::from(format!(".{ext}")))
}

pub fn applications(target: &Target) -> Option<Applications> {
    if target.dir {
        return crate::platform::shell_sta(|| Ok(folder_apps())).ok();
    }
    let ext = extension(&target.path)?;
    crate::platform::shell_sta(move || {
        let prog_id = association(&ext, ASSOCSTR_PROGID);
        let executable = association(&ext, ASSOCSTR_EXECUTABLE);
        let app_id = association(&ext, ASSOCSTR_APPID);
        let mut apps = Vec::new();
        let mut default = None;
        for (id, handler) in handlers(&ext)? {
            let is_default = executable
                .iter()
                .chain(&app_id)
                .any(|s| s.eq_ignore_ascii_case(&id))
                || prog_id.as_ref().is_some_and(|prog| {
                    handler
                        .cast::<IObjectWithProgID>()
                        .ok()
                        .and_then(|obj| unsafe { obj.GetProgID() }.ok())
                        .and_then(take_string)
                        .is_some_and(|s| s.eq_ignore_ascii_case(prog))
                });
            // The effective default need not be marked as recommended.
            if !is_default && unsafe { handler.IsRecommended() } != S_OK {
                continue;
            }
            let Some(name) = unsafe { handler.GetUIName() }.ok().and_then(take_string) else {
                continue;
            };
            let icon = cached_icon(&id, || icon_for(&id));
            let app = Application { id, name, icon };
            if is_default && default.is_none() {
                default = Some(app);
            } else {
                apps.push(app);
            }
        }
        Ok(Applications::new(default, apps))
    })
    .ok()
}

fn folder_apps() -> Applications {
    use super::windows_command::folder_executable;
    use windows_registry::CLASSES_ROOT;

    let default = ["Directory", "Folder"]
        .into_iter()
        .find_map(|class| association(&HSTRING::from(class), ASSOCSTR_EXECUTABLE));
    let mut apps = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |id: String, name: String| {
        if seen.insert(id.to_lowercase()) && Path::new(&id).is_file() {
            let icon = cached_icon(&id, || icon_for(&id));
            apps.push(Application { id, name, icon });
        }
    };
    if let Some(root) = std::env::var_os("SystemRoot") {
        let explorer = Path::new(&root).join("explorer.exe");
        add(
            explorer.to_string_lossy().into_owned(),
            rust_i18n::t!("menu.file_explorer").into_owned(),
        );
    }
    for key in [
        r"Directory\shell",
        r"Directory\Background\shell",
        r"Folder\shell",
    ] {
        let Ok(shell) = CLASSES_ROOT.open(key) else {
            continue;
        };
        let Ok(verbs) = shell.keys() else { continue };
        for verb in verbs {
            let Ok(entry) = shell.open(&verb) else {
                continue;
            };
            if ["LegacyDisable", "ProgrammaticAccessOnly", "Extended"]
                .iter()
                .any(|flag| entry.get_type(flag).is_ok())
            {
                continue;
            }
            let Ok(command) = entry.open("command").and_then(|key| key.get_string("")) else {
                continue;
            };
            let label = entry.get_string("").unwrap_or_default();
            if let Some(exe) = folder_executable(&verb, &label, &command)
                && let Some(name) = Path::new(exe).file_stem()
            {
                add(exe.to_owned(), name.to_string_lossy().into_owned());
            }
        }
    }
    let default = default
        .and_then(|id| apps.iter().position(|app| app.id.eq_ignore_ascii_case(&id)))
        .map(|index| apps.remove(index));
    Applications::new(default, apps)
}

pub fn launch(target: &Target, id: &AppId) -> io::Result<()> {
    let path = target.path.as_path();
    if target.dir {
        std::process::Command::new(id).arg(path).spawn()?;
        return Ok(());
    }
    let ext = extension(path).ok_or(io::ErrorKind::InvalidInput)?;
    let path = HSTRING::from(path);
    let id = id.clone();
    crate::platform::shell_sta(move || {
        let (_, handler) = handlers(&ext)?
            .find(|(name, _)| *name == id)
            .ok_or(io::ErrorKind::NotFound)?;
        // SAFETY: the file, data object and handler all live in this apartment.
        unsafe {
            let file: IShellItem = SHCreateItemFromParsingName(&path, None)?;
            let data: IDataObject = file.BindToHandler(None, &BHID_DataObject)?;
            handler.Invoke(&data)?;
        }
        Ok(())
    })
}

fn icon_for(id: &str) -> Option<Icon> {
    let path = if Path::new(id).is_absolute() {
        HSTRING::from(id)
    } else {
        HSTRING::from(format!("shell:AppsFolder\\{id}"))
    };
    shell_icon(path, 32)
}

pub fn file_icon(path: &Path, edge: u32) -> Option<Icon> {
    let path = path.to_owned();
    crate::platform::shell_sta(move || {
        Ok(shell_icon(HSTRING::from(path.as_os_str()), edge.min(256)))
    })
    .ok()
    .flatten()
}

fn shell_icon(path: HSTRING, edge: u32) -> Option<Icon> {
    let mut pixels = RgbaImage::new(edge, edge);
    let side = edge as i32;
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: request a top-down 32-bit DIB matching the buffer and release
    // both GDI handles before returning, including on conversion failure.
    let rows = unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&path, None).ok()?;
        let bitmap = factory
            .GetImage(
                SIZE { cx: side, cy: side },
                SIIGBF_ICONONLY | SIIGBF_SCALEUP,
            )
            .ok()?;
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(
            dc,
            bitmap,
            0,
            edge,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        rows
    };
    (rows == side).then(|| {
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        Icon::new(pixels)
    })
}
