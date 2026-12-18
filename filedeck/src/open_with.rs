use gpui_kit::RenderImage;
use std::{
    collections::HashMap,
    io,
    path::Path,
    sync::{Arc, LazyLock, Mutex},
};

#[cfg_attr(target_os = "macos", path = "open_with/macos.rs")]
#[cfg_attr(windows, path = "open_with/windows.rs")]
#[cfg_attr(not(any(windows, target_os = "macos")), path = "open_with/linux.rs")]
mod system;
pub use system::AppId;

type Icon = Arc<RenderImage>;

pub struct Application {
    pub id: AppId,
    pub name: String,
    pub icon: Option<Icon>,
}

#[derive(Default)]
pub struct Applications {
    pub default: Option<Application>,
    pub others: Vec<Application>,
}

impl Applications {
    fn new(
        default: Option<Application>,
        candidates: impl IntoIterator<Item = Application>,
    ) -> Self {
        let mut seen = std::collections::HashSet::new();
        if let Some(app) = &default {
            seen.insert(app.id.clone());
        }
        let others = candidates
            .into_iter()
            .filter(|app| seen.insert(app.id.clone()))
            .collect();
        Self { default, others }
    }
}

// Associations can change at any time. Only cache the small rendered icons.
fn cached_icon(id: &AppId, load: impl FnOnce() -> Option<Icon>) -> Option<Icon> {
    static CACHE: LazyLock<Mutex<HashMap<AppId, Icon>>> = LazyLock::new(Mutex::default);
    if let Some(icon) = CACHE.lock().ok()?.get(id) {
        return Some(icon.clone());
    }
    let icon = load()?;
    let mut cache = CACHE.lock().ok()?;
    if cache.len() >= 128 {
        cache.clear();
    }
    cache.insert(id.clone(), icon.clone());
    Some(icon)
}

pub fn applications(path: &Path) -> Applications {
    system::applications(path).unwrap_or_default()
}

pub fn launch(path: &Path, app: Option<AppId>) -> io::Result<()> {
    match app {
        Some(id) => system::launch(path, &id),
        None => crate::platform::open_with(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str) -> Application {
        Application {
            id: id.into(),
            name: "Editor".into(),
            icon: None,
        }
    }

    #[test]
    fn separates_default_and_deduplicates_by_identity_in_system_order() {
        let apps = Applications::new(Some(app("b")), [app("c"), app("b"), app("c"), app("a")]);
        assert_eq!(apps.default.unwrap().id, AppId::from("b"));
        assert_eq!(apps.others.len(), 2);
        assert_eq!(apps.others[0].id, AppId::from("c"));
        assert_eq!(apps.others[1].id, AppId::from("a"));
    }

    #[test]
    fn missing_default_does_not_promote_a_candidate() {
        let apps = Applications::new(None, [app("a")]);
        assert!(apps.default.is_none());
        assert_eq!(apps.others.len(), 1);
    }
}
