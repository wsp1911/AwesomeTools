use rust_i18n::t;
use std::{io, path::Path, time::Duration};

#[cfg(target_os = "macos")]
pub fn move_to_trash(path: &Path) -> io::Result<()> {
    use objc2_foundation::{NSFileManager, NSURL};
    let url = NSURL::from_file_path(path).ok_or(io::ErrorKind::InvalidInput)?;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|error| io::Error::other(error.localizedDescription().to_string()))
}

#[cfg(not(target_os = "macos"))]
pub fn move_to_trash(path: &Path) -> io::Result<()> {
    trash::delete(path).map_err(io::Error::other)
}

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
pub fn open_in_terminal(path: &Path) -> io::Result<()> {
    let status = std::process::Command::new("/usr/bin/open")
        .args(["-b", "com.apple.Terminal", "."])
        .current_dir(path)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(t!("error.terminal")))
    }
}

#[cfg(windows)]
pub fn open_in_terminal(path: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE;

    let windows =
        std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other(t!("error.terminal")))?;
    let powershell = Path::new(&windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    std::process::Command::new(powershell)
        .args(["-NoLogo", "-NoProfile"])
        .current_dir(path)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()?;
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn open_in_terminal(path: &Path) -> io::Result<()> {
    use std::process::Command;

    for (program, directory_flag) in [
        ("xdg-terminal-exec", None),
        ("x-terminal-emulator", None),
        ("gnome-terminal", Some("--working-directory")),
        ("konsole", Some("--workdir")),
        ("xterm", None),
    ] {
        let mut command = Command::new(program);
        command.current_dir(path);
        if let Some(flag) = directory_flag {
            command.arg(flag).arg(path);
        }
        match command.spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
                return Ok(());
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other(t!("error.terminal")))
}

#[cfg(target_os = "macos")]
pub fn open_with(path: &Path, dir: bool) -> io::Result<()> {
    use std::process::Command;
    let prompt = if dir {
        t!("dialog.choose_folder_app")
    } else {
        t!("dialog.choose_app")
    };
    let choice = Command::new("/usr/bin/osascript").args(["-e",
        "on run argv\ntry\nreturn POSIX path of (choose application with prompt (item 1 of argv) as alias)\non error number -128\nreturn \"\"\nend try\nend run"
    ]).arg(prompt.as_ref()).output()?;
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
    open_in_app(path, Path::new(app))
}

#[cfg(target_os = "macos")]
pub fn open_in_app(path: &Path, app: &Path) -> io::Result<()> {
    if !std::process::Command::new("/usr/bin/open")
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
pub fn open_with(path: &Path, dir: bool) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::UI::Shell::{OAIF_EXEC, OPENASINFO, SHOpenWithDialog};
    let path = path.to_owned();
    if dir {
        return shell_sta(move || {
            if let Some(app) = rfd::FileDialog::new()
                .set_title(t!("dialog.choose_folder_app"))
                .add_filter("*.exe", &["exe"])
                .pick_file()
            {
                std::process::Command::new(app).arg(path).spawn()?;
            }
            Ok(())
        });
    }
    shell_sta(move || {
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
            let result = SHOpenWithDialog(null_mut(), &info);
            if result < 0 && result as u32 != 0x800704c7 {
                return Err(io::Error::from_raw_os_error(result));
            }
        }
        Ok(())
    })
}

#[cfg(windows)]
pub fn shell_sta<T: Send + 'static>(
    run: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
    };
    // Own the COM apartment for the entire Shell operation on a dedicated thread.
    std::thread::spawn(move || {
        let init = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
        if init < 0 {
            return Err(io::Error::from_raw_os_error(init));
        }
        let result = run();
        unsafe { CoUninitialize() };
        result
    })
    .join()
    .map_err(|_| io::Error::other(t!("error.app_picker")))?
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn open_with(path: &Path, dir: bool) -> io::Result<()> {
    if let Some(app) = rfd::FileDialog::new()
        .set_title(if dir {
            t!("dialog.choose_folder_app")
        } else {
            t!("dialog.choose_app")
        })
        .set_directory("/usr/bin")
        .pick_file()
    {
        std::process::Command::new(app).arg(path).spawn()?;
    }
    Ok(())
}

// Distinguish a new copy of the very same paths from FileDeck's previous cut.
pub fn clipboard_sequence() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        Some(objc2_app_kit::NSPasteboard::generalPasteboard().changeCount() as u64)
    }
    #[cfg(windows)]
    {
        // SAFETY: This Win32 getter takes no arguments and has no caller preconditions.
        let n = unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() };
        (n != 0).then_some(u64::from(n))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}
