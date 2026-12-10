use rust_i18n::t;
use std::{io, path::Path, time::Duration};

#[cfg(target_os = "macos")]
pub fn set_standalone_icon() {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::{NSBundle, NSData};

    // Finder and the Dock already use the icon declared by an app bundle.
    if NSBundle::mainBundle()
        .bundlePath()
        .to_string()
        .ends_with(".app")
    {
        return;
    }
    let main_thread = MainThreadMarker::new().expect("GPUI starts on the main thread");
    let data = NSData::with_bytes(include_bytes!("../assets/filedeck.svg"));
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        let app = NSApplication::sharedApplication(main_thread);
        // SAFETY: AppKit receives a non-null NSImage on the main thread.
        unsafe { app.setApplicationIconImage(Some(&image)) };
    }
}

pub fn double_click_interval() -> Duration {
    #[cfg(target_os = "macos")]
    {
        Duration::from_secs_f64(objc2_app_kit::NSEvent::doubleClickInterval())
    }
    #[cfg(windows)]
    {
        // This Win32 getter takes no arguments and has no caller preconditions.
        Duration::from_millis(
            unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() }.into(),
        )
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        // Matches GPUI's X11 and Wayland click counters.
        Duration::from_millis(400)
    }
}

#[cfg(target_os = "macos")]
pub fn open_with(path: &Path) -> io::Result<()> {
    use std::process::Command;
    let choice = Command::new("/usr/bin/osascript").args(["-e",
        "on run argv\ntry\nreturn POSIX path of (choose application with prompt (item 1 of argv) as alias)\non error number -128\nreturn \"\"\nend try\nend run"
    ]).arg(t!("dialog.choose_app").as_ref()).output()?;
    if !choice.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&choice.stderr).into_owned(),
        ));
    }
    let app = String::from_utf8_lossy(&choice.stdout);
    let app = app.trim_end_matches(['\n', '\r']);
    if app.is_empty() {
        return Ok(());
    }
    if !Command::new("/usr/bin/open")
        .arg("-a")
        .arg(app)
        .arg(path)
        .status()?
        .success()
    {
        return Err(io::Error::other(t!("error.cannot_open")));
    }
    Ok(())
}

#[cfg(windows)]
pub fn open_with(path: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::Shell::{OAIF_EXEC, OPENASINFO, SHOpenWithDialog},
    };
    let path = path.to_owned();
    // The shell dialog needs an STA. Its dedicated thread owns the COM lifetime.
    std::thread::spawn(move || {
        let wide = path
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>();
        let info = OPENASINFO {
            pcszFile: wide.as_ptr(),
            pcszClass: std::ptr::null(),
            oaifInFlags: OAIF_EXEC,
        };
        unsafe {
            let init = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
            if init < 0 {
                return Err(io::Error::from_raw_os_error(init));
            }
            let result = SHOpenWithDialog(null_mut(), &info);
            CoUninitialize();
            if result < 0 && result as u32 != 0x800704c7 {
                return Err(io::Error::from_raw_os_error(result));
            }
        }
        Ok(())
    })
    .join()
    .map_err(|_| io::Error::other(t!("error.app_picker")))?
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn open_with(path: &Path) -> io::Result<()> {
    if let Some(app) = rfd::FileDialog::new()
        .set_title(t!("dialog.choose_app"))
        .set_directory("/usr/bin")
        .pick_file()
    {
        std::process::Command::new(app).arg(path).spawn()?;
    }
    Ok(())
}
