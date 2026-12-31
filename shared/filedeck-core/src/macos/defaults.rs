use crate::config;
use block2::RcBlock;
use objc2::available;
use objc2_app_kit::NSWorkspace;
use objc2_core_foundation::{
    CFPreferencesCopyValue, CFPreferencesSetValue, CFPreferencesSynchronize, CFString,
    kCFPreferencesAnyApplication, kCFPreferencesAnyHost, kCFPreferencesCurrentUser,
};
use objc2_foundation::{NSBundle, NSError, NSString, NSURL};
use objc2_uniform_type_identifiers::{UTType, UTTypeFolder};
use rust_i18n::t;
use std::{cell::Cell, io, path::Path};

const GPUI: &str = "com.wsp1911.awesome-tools.filedeck";
const CPUI: &str = "com.wsp1911.awesome-tools.filedeck-cpui";

pub(crate) fn bundle_id() -> &'static str {
    static ID: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        if NSBundle::mainBundle()
            .bundleIdentifier()
            .is_some_and(|id| id.to_string() == CPUI)
        {
            CPUI
        } else {
            GPUI
        }
    })
}
const FINDER: &str = "com.apple.finder";

#[derive(Clone, Copy)]
pub enum Role {
    Folders,
    Viewer,
}

impl Role {
    pub fn key(self) -> &'static str {
        match self {
            Self::Folders => "settings.open_folders",
            Self::Viewer => "settings.show_files",
        }
    }

    fn backup(self) -> &'static str {
        if bundle_id() == CPUI {
            return match self {
                Self::Folders => "previous-folder-app-cpui.json",
                Self::Viewer => "previous-file-viewer-cpui.json",
            };
        }
        match self {
            Self::Folders => "previous-folder-app.json",
            Self::Viewer => "previous-file-viewer.json",
        }
    }

    fn current(self) -> io::Result<Option<String>> {
        match self {
            Self::Folders => {
                if !available!(macos = 12.0) {
                    return Err(io::Error::other(t!("settings.requires_monterey")));
                }
                // SAFETY: UTTypeFolder is a system constant available from macOS 11.
                let url = NSWorkspace::sharedWorkspace()
                    .URLForApplicationToOpenContentType(unsafe { UTTypeFolder })
                    .ok_or_else(unavailable)?;
                let id = NSBundle::bundleWithURL(&url)
                    .and_then(|app| app.bundleIdentifier())
                    .ok_or_else(unavailable)?;
                Ok(Some(id.to_string()))
            }
            Self::Viewer => read_viewer(),
        }
    }
}

fn unavailable() -> io::Error {
    io::Error::other(t!("settings.integration_unavailable"))
}

// Work on just one key in the current user's global domain, preserving absence.
fn read_viewer() -> io::Result<Option<String>> {
    // SAFETY: Core Foundation exports these immutable preference domain constants.
    unsafe {
        CFPreferencesCopyValue(
            &CFString::from_str("NSFileViewer"),
            kCFPreferencesAnyApplication,
            kCFPreferencesCurrentUser,
            kCFPreferencesAnyHost,
        )
    }
    .map(|value| {
        value
            .downcast_ref::<CFString>()
            .map(ToString::to_string)
            .ok_or_else(unavailable)
    })
    .transpose()
}

fn set_viewer(id: Option<&str>) -> io::Result<()> {
    let value = id.map(CFString::from_str);
    // SAFETY: CFString is a property list value. None removes only this key.
    let saved = unsafe {
        let (app, user, host) = (
            kCFPreferencesAnyApplication,
            kCFPreferencesCurrentUser,
            kCFPreferencesAnyHost,
        );
        CFPreferencesSetValue(
            &CFString::from_str("NSFileViewer"),
            value.as_deref().map(|s| &**s),
            app,
            user,
            host,
        );
        CFPreferencesSynchronize(app, user, host)
    };
    if saved { Ok(()) } else { Err(unavailable()) }
}

// NSFileViewer stores a bundle ID, not the URL of the copy the user ran.
fn check_viewer_registration() -> io::Result<()> {
    let registered = NSWorkspace::sharedWorkspace()
        .URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle_id()))
        .and_then(|url| url.to_file_path())
        .ok_or_else(unavailable)?;
    if NSBundle::mainBundle().bundleURL().to_file_path().as_ref() != Some(&registered) {
        return Err(io::Error::other(
            t!(
                "settings.another_copy",
                path = registered.display().to_string()
            )
            .into_owned(),
        ));
    }
    Ok(())
}

async fn set_folder_app(id: &str) -> io::Result<()> {
    if !available!(macos = 12.0) {
        return Err(unavailable());
    }
    let workspace = NSWorkspace::sharedWorkspace();
    let app = if id == bundle_id() {
        NSBundle::mainBundle().bundleURL()
    } else {
        workspace
            .URLForApplicationWithBundleIdentifier(&NSString::from_str(id))
            .ok_or_else(|| io::Error::other(t!("settings.app_missing", id = id).into_owned()))?
    };
    // SAFETY: UTTypeFolder is available on macOS 11 and later.
    set_default_app(&app, unsafe { UTTypeFolder }).await
}

pub(crate) async fn set_default_app(app: &NSURL, kind: &UTType) -> io::Result<()> {
    // macOS can show a consent prompt. Never block the main run loop waiting for it.
    let (sender, receiver) = smol::channel::bounded(1);
    let completion = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: The optional error is valid for the duration of this callback.
        let result = match unsafe { error.as_ref() } {
            Some(error) => Err(io::Error::other(error.localizedDescription().to_string())),
            None => Ok(()),
        };
        let _ = sender.try_send(result);
    });
    NSWorkspace::sharedWorkspace().setDefaultApplicationAtURL_toOpenContentType_completionHandler(
        app,
        kind,
        Some(&completion),
    );
    receiver.recv().await.map_err(io::Error::other)?
}

pub struct Choice {
    pub role: Role,
    original: Result<Option<String>, String>,
    pub enabled: Cell<bool>,
}

impl Choice {
    pub fn load(role: Role) -> Self {
        let original = role.current().map_err(|e| e.to_string());
        let enabled = matches!(&original, Ok(Some(id)) if id == bundle_id());
        Self {
            role,
            original,
            enabled: Cell::new(enabled),
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.original.as_ref().err().map(String::as_str)
    }

    pub fn changed(&self) -> bool {
        self.original
            .as_ref()
            .is_ok_and(|id| self.enabled.get() != (id.as_deref() == Some(bundle_id())))
    }

    fn plan(&self, current: Option<String>, backup: &Path) -> io::Result<Option<String>> {
        if self.original.as_ref().ok() != Some(&current) {
            return Err(io::Error::other(t!("settings.integration_changed")));
        }
        if self.enabled.get() {
            // Persist before asking the system so quitting during consent never loses the old ID.
            config::write(backup, &current)?;
            Ok(Some(bundle_id().into()))
        } else {
            let previous: Option<String> = config::read(backup)?;
            Ok(previous
                .filter(|id| id != bundle_id())
                .or_else(|| match self.role {
                    Role::Folders => Some(FINDER.into()),
                    Role::Viewer => None,
                }))
        }
    }

    pub async fn apply(&self) -> io::Result<()> {
        if !self.changed() {
            return Ok(());
        }
        if matches!(self.role, Role::Viewer) && self.enabled.get() {
            check_viewer_registration()?;
        }
        let backup = config::file(self.role.backup())?;
        let desired = self.plan(self.role.current()?, &backup)?;
        match self.role {
            Role::Folders => set_folder_app(desired.as_deref().unwrap_or(FINDER)).await?,
            Role::Viewer => set_viewer(desired.as_deref())?,
        }
        if self.role.current()? != desired {
            return Err(io::Error::other(t!("settings.integration_failed")));
        }
        if !self.enabled.get() {
            let _ = std::fs::remove_file(backup);
        }
        Ok(())
    }
}

pub fn bundled() -> bool {
    NSBundle::mainBundle()
        .bundleIdentifier()
        .is_some_and(|id| id.to_string() == bundle_id())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(role: Role, id: Option<&str>, enabled: bool) -> Choice {
        Choice {
            role,
            original: Ok(id.map(str::to_owned)),
            enabled: Cell::new(enabled),
        }
    }

    #[test]
    fn restores_previous_ids_and_absent_viewer() {
        let dir = tempfile::tempdir().unwrap();
        for (role, original) in [
            (Role::Folders, Some(FINDER)),
            (Role::Folders, Some("example.browser")),
            (Role::Viewer, Some("example.viewer")),
            (Role::Viewer, None),
        ] {
            let backup = dir.path().join(role.backup());
            let on = choice(role, original, true);
            assert!(on.changed());
            let current = on.plan(original.map(str::to_owned), &backup).unwrap();
            assert_eq!(current.as_deref(), Some(GPUI));
            let off = choice(role, Some(GPUI), false);
            assert_eq!(off.plan(current, &backup).unwrap().as_deref(), original);
        }
    }

    #[test]
    fn stale_dialog_cannot_overwrite_a_new_default_or_its_backup() {
        let dir = tempfile::tempdir().unwrap();
        let backup = dir.path().join("previous.json");
        for choice in [
            choice(Role::Viewer, Some(GPUI), false),
            choice(Role::Viewer, None, true),
        ] {
            assert!(choice.plan(Some("another.app".into()), &backup).is_err());
        }
        assert!(!backup.exists());
        assert!(!choice(Role::Folders, Some(FINDER), false).changed());
        assert!(!choice(Role::Viewer, Some(GPUI), true).changed());
    }

    #[test]
    fn missing_backup_uses_system_defaults() {
        let dir = tempfile::tempdir().unwrap();
        for (role, expected) in [(Role::Folders, Some(FINDER)), (Role::Viewer, None)] {
            let off = choice(role, Some(GPUI), false);
            let restore = off.plan(Some(GPUI.into()), &dir.path().join(role.backup()));
            assert_eq!(restore.unwrap().as_deref(), expected);
        }
    }
}
