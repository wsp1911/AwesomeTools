use super::{AppId, Application, Applications, system};
use rust_i18n::t;
use std::{io, path::Path};

pub struct FileDefaults {
    pub kind: String,
    pub label: String,
    pub apps: Applications,
}

pub(super) fn unsupported() -> io::Error {
    io::Error::other(t!("file_default.unsupported"))
}

impl FileDefaults {
    pub fn load(path: &Path) -> io::Result<Self> {
        if !path.symlink_metadata()?.is_file() {
            return Err(unsupported());
        }
        let mut defaults = system::file_defaults(path)?;
        if let Some(ext) = path
            .extension()
            .and_then(|ext| ext.to_str())
            .filter(|s| !s.is_empty() && s.len() <= 16 && s.chars().all(char::is_alphanumeric))
        {
            defaults.label = format!("{} (.{ext})", defaults.label);
        }
        if defaults.apps.others.is_empty() {
            return Err(io::Error::other(
                t!("file_default.no_alternatives", kind = defaults.label).into_owned(),
            ));
        }
        Ok(defaults)
    }

    pub fn change(&self, id: &AppId) -> Option<Change> {
        let next = self.apps.others.iter().find(|app| &app.id == id)?;
        Some(Change {
            kind: self.kind.clone(),
            label: self.label.clone(),
            previous: self.apps.default.clone(),
            next: next.clone(),
        })
    }
}

// Keep the type from the confirmation dialog. Undo must still work if the
// original file has since been renamed, moved or deleted.
#[derive(Clone)]
pub struct Change {
    pub kind: String,
    label: String,
    previous: Option<Application>,
    next: Application,
}

impl Change {
    pub fn message(&self) -> String {
        t!(
            "file_default.saved",
            kind = self.label,
            app = self.next.name
        )
        .into_owned()
    }

    pub fn undo(&self) -> Option<Self> {
        Some(Self {
            kind: self.kind.clone(),
            label: self.label.clone(),
            previous: Some(self.next.clone()),
            next: self.previous.clone()?,
        })
    }

    pub async fn apply(&self) -> io::Result<()> {
        self.apply_with(
            || system::current_default(&self.kind),
            system::set_default(&self.kind, &self.next.id),
        )
        .await
    }

    async fn apply_with(
        &self,
        current: impl Fn() -> io::Result<Option<AppId>>,
        write: impl Future<Output = io::Result<()>>,
    ) -> io::Result<()> {
        if current()?.as_ref() != self.previous.as_ref().map(|app| &app.id) {
            return Err(io::Error::other(t!("file_default.changed")));
        }
        write.await?;
        if current()?.as_ref() != Some(&self.next.id) {
            return Err(io::Error::other(t!("file_default.unconfirmed")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn choices(previous: Option<&str>) -> FileDefaults {
        let app = |id: &str| Application {
            id: id.into(),
            name: "Editor".into(),
            icon: None,
        };
        FileDefaults {
            kind: "type-id".into(),
            label: "Document".into(),
            apps: Applications::new(previous.map(app), [app("new")]),
        }
    }

    #[test]
    fn only_offers_changes_to_a_different_candidate() {
        assert!(choices(Some("old")).change(&"old".into()).is_none());
        assert!(choices(None).change(&"unknown".into()).is_none());
        assert!(
            choices(None)
                .change(&"new".into())
                .unwrap()
                .undo()
                .is_none()
        );
    }

    #[test]
    fn checks_the_default_before_and_after_changes_and_undo() {
        let change = choices(Some("old")).change(&"new".into()).unwrap();
        let state = RefCell::new(Some(AppId::from("old")));
        let current = || Ok(state.borrow().clone());
        let write = |id: &'static str| async {
            state.replace(Some(id.into()));
            Ok(())
        };
        smol::block_on(async {
            assert!(change.apply_with(current, async { Ok(()) }).await.is_err());
            change.apply_with(current, write("new")).await.unwrap();
            let undo = change.undo().unwrap();
            assert_eq!(undo.kind, change.kind);
            undo.apply_with(current, write("old")).await.unwrap();
            state.replace(Some("external".into()));
            for action in [change, undo] {
                assert!(
                    action
                        .apply_with(current, write("overwrite"))
                        .await
                        .is_err()
                );
                assert_eq!(current().unwrap(), Some("external".into()));
            }
        });
    }

    #[test]
    fn propagates_rejection_when_setting_a_first_default() {
        let change = choices(None).change(&"new".into()).unwrap();
        let rejected = async { Err(io::ErrorKind::PermissionDenied.into()) };
        let result = smol::block_on(change.apply_with(|| Ok(None), rejected));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn unknown_extensions_cannot_change_the_generic_data_handler() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unknown.filedeck_unknown_type_test");
        std::fs::write(&path, [0, 255, 0, 255]).unwrap();
        assert!(system::file_defaults(&path).is_err());
    }

    #[test]
    fn directories_never_offer_file_defaults() {
        let folder = tempfile::tempdir().unwrap();
        assert!(FileDefaults::load(folder.path()).is_err());
    }
}
