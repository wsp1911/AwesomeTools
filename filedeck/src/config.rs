use crate::theme::{Appearance, BackgroundImage};
use rust_i18n::t;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

pub fn file(name: &str) -> io::Result<PathBuf> {
    Ok(dirs::config_dir()
        .ok_or_else(|| io::Error::other(t!("error.config_dir")))?
        .join("FileDeck")
        .join(name))
}

pub fn read<T: DeserializeOwned + Default>(file: &Path) -> io::Result<T> {
    match fs::read(file) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e),
    }
}

pub fn write<T: Serialize>(file: &Path, value: &T) -> io::Result<()> {
    let parent = file
        .parent()
        .ok_or_else(|| io::Error::other(t!("error.config_dir")))?;
    fs::create_dir_all(parent)?;
    let temp = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(temp.as_file(), value)?;
    temp.persist(file)?;
    Ok(())
}

const NEW_TAB_PATH: &str = "newTabPath";
pub const HOME: &str = "~";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SidebarSection {
    Drives,
    Frequent,
    Recent,
}

impl SidebarSection {
    pub const ALL: [Self; 3] = [Self::Drives, Self::Frequent, Self::Recent];

    pub fn key(self) -> &'static str {
        match self {
            Self::Drives => "showDrives",
            Self::Frequent => "showFrequent",
            Self::Recent => "showRecent",
        }
    }

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Drives => t!("sidebar.drives"),
            Self::Frequent => t!("sidebar.frequent"),
            Self::Recent => t!("sidebar.recent"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub enum Language {
    #[default]
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "en")]
    English,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::Chinese, Self::English];

    pub fn native_name(self) -> &'static str {
        match self {
            Self::Chinese => "简体中文",
            Self::English => "English",
        }
    }

    pub fn apply(self) {
        gpui_kit::component::set_locale(match self {
            Self::Chinese => "zh-CN",
            Self::English => "en",
        });
    }
}

#[derive(Default)]
pub struct Settings {
    pub language: Language,
    pub appearance: Appearance,
    new_tab_path: Option<String>,
    pub hidden: BTreeSet<SidebarSection>,
}

impl Settings {
    pub fn load() -> io::Result<Self> {
        Self::from_overrides(&read(&file("settings.json")?)?)
    }

    fn from_overrides(overrides: &Map<String, Value>) -> io::Result<Self> {
        let new_tab_path = overrides
            .get(NEW_TAB_PATH)
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()?;
        let language = overrides
            .get("language")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let mut hidden = BTreeSet::new();
        for section in SidebarSection::ALL {
            match overrides.get(section.key()) {
                None | Some(Value::Bool(true)) => {}
                Some(Value::Bool(false)) => {
                    hidden.insert(section);
                }
                Some(_) => {
                    return Err(io::Error::other(
                        t!("error.boolean", key = section.key()).into_owned(),
                    ));
                }
            }
        }
        let appearance = Appearance {
            background_image: overrides
                .get("backgroundImage")
                .and_then(|v| serde_json::from_value::<BackgroundImage>(v.clone()).ok())
                .filter(BackgroundImage::valid),
            choice: overrides
                .get("theme")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default(),
            custom: overrides
                .get("customTheme")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default(),
        };
        Ok(Self {
            appearance,
            language,
            new_tab_path,
            hidden,
        })
    }

    pub fn shows(&self, section: SidebarSection) -> bool {
        !self.hidden.contains(&section)
    }

    pub fn path_text(&self) -> &str {
        self.new_tab_path.as_deref().unwrap_or(HOME)
    }

    pub fn tab_path(&self) -> io::Result<PathBuf> {
        expand(self.path_text(), dirs::home_dir().as_deref())
    }

    pub fn save(
        &mut self,
        value: &str,
        hidden: &BTreeSet<SidebarSection>,
        language: Language,
        appearance: Appearance,
    ) -> io::Result<()> {
        self.save_at(
            &file("settings.json")?,
            value,
            hidden,
            language,
            appearance,
            dirs::home_dir().as_deref(),
        )
    }

    fn save_at(
        &mut self,
        file: &Path,
        value: &str,
        hidden: &BTreeSet<SidebarSection>,
        language: Language,
        appearance: Appearance,
        home: Option<&Path>,
    ) -> io::Result<()> {
        let path = expand(value, home)?;
        let new_path = (Some(path.as_path()) != home).then(|| value.to_owned());
        let stored: Map<String, Value> = read(file)?;
        let mut overrides = stored.clone();
        if appearance.background_image != self.appearance.background_image {
            if let Some(image) = &appearance.background_image {
                overrides.insert("backgroundImage".into(), serde_json::to_value(image)?);
            } else {
                overrides.remove("backgroundImage");
            }
        }
        if appearance.choice != self.appearance.choice {
            if appearance.choice == Default::default() {
                overrides.remove("theme");
            } else {
                overrides.insert("theme".into(), serde_json::to_value(appearance.choice)?);
            }
        }
        if appearance.custom != self.appearance.custom {
            if appearance.custom == Default::default() {
                overrides.remove("customTheme");
            } else {
                overrides.insert(
                    "customTheme".into(),
                    serde_json::to_value(appearance.custom)?,
                );
            }
        }
        if language != self.language
            || (language == Language::default()
                && overrides.get("language").and_then(Value::as_str) == Some("zh-CN"))
        {
            if language == Language::default() {
                overrides.remove("language");
            } else {
                overrides.insert("language".into(), serde_json::to_value(language)?);
            }
        }
        if new_path != self.new_tab_path {
            match new_path {
                Some(path) => {
                    overrides.insert(NEW_TAB_PATH.into(), Value::String(path));
                }
                None => {
                    overrides.remove(NEW_TAB_PATH);
                }
            }
        }
        for section in SidebarSection::ALL {
            let was_hidden = self.hidden.contains(&section);
            let hide = hidden.contains(&section);
            let key = section.key();
            if hide && !was_hidden {
                overrides.insert(key.into(), Value::Bool(false));
            } else if !hide && (was_hidden || overrides.get(key) == Some(&Value::Bool(true))) {
                overrides.remove(key);
            }
        }
        let updated = Self::from_overrides(&overrides)?;
        if overrides != stored {
            if overrides.is_empty() {
                fs::remove_file(file)?;
            } else {
                write(file, &overrides)?;
            }
        }
        *self = updated;
        Ok(())
    }
}

fn expand(value: &str, home: Option<&Path>) -> io::Result<PathBuf> {
    let path = Path::new(value);
    if let Ok(tail) = path.strip_prefix(HOME) {
        return Ok(home
            .ok_or_else(|| io::Error::other(t!("error.home")))?
            .join(tail));
    }
    if path.is_absolute() {
        return Ok(path.to_owned());
    }
    Err(io::Error::other(t!("error.absolute_path")))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stores_only_overrides_and_preserves_other_keys() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let file = home.join("settings.json");
        let mut settings = Settings::default();
        settings
            .save_at(
                &file,
                "~",
                &BTreeSet::new(),
                Language::Chinese,
                Appearance::default(),
                Some(home),
            )
            .unwrap();
        assert!(!file.exists());
        settings
            .save_at(
                &file,
                "~/projects",
                &BTreeSet::new(),
                Language::Chinese,
                Appearance::default(),
                Some(home),
            )
            .unwrap();
        assert_eq!(
            read::<Value>(&file).unwrap(),
            serde_json::json!({"newTabPath":"~/projects"})
        );
        settings
            .save_at(
                &file,
                home.to_str().unwrap(),
                &BTreeSet::new(),
                Language::Chinese,
                Appearance::default(),
                Some(home),
            )
            .unwrap();
        assert!(!file.exists());
        write(&file, &serde_json::json!({"theme":"dark"})).unwrap();
        settings
            .save_at(
                &file,
                "~/work",
                &BTreeSet::new(),
                Language::Chinese,
                Appearance::default(),
                Some(home),
            )
            .unwrap();
        settings
            .save_at(
                &file,
                "~",
                &BTreeSet::new(),
                Language::Chinese,
                Appearance::default(),
                Some(home),
            )
            .unwrap();
        assert_eq!(
            read::<Value>(&file).unwrap(),
            serde_json::json!({"theme":"dark"})
        );
        assert_eq!(expand("~/work", Some(home)).unwrap(), home.join("work"));
    }

    #[test]
    fn switching_presets_preserves_custom_colors_and_other_settings() {
        use crate::theme::{Colors, ThemeChoice};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let mut settings = Settings::default();
        let hidden = BTreeSet::new();
        let mut appearance = Appearance {
            choice: ThemeChoice::Custom,
            background_image: None,
            custom: Colors {
                accent: "#AD87F0".parse().unwrap(),
                ..Colors::default()
            },
        };
        write(&file, &serde_json::json!({"language": "en", "other": 1})).unwrap();
        for choice in [ThemeChoice::Custom, ThemeChoice::Paper, ThemeChoice::Mint] {
            appearance.choice = choice;
            settings
                .save_at(
                    &file,
                    HOME,
                    &hidden,
                    settings.language,
                    appearance.clone(),
                    Some(dir.path()),
                )
                .unwrap();
            let stored: Map<String, Value> = read(&file).unwrap();
            assert_eq!(
                Settings::from_overrides(&stored).unwrap().appearance,
                appearance
            );
            assert_eq!(stored["customTheme"]["accent"], "#AD87F0");
            assert_eq!(stored["language"], "en");
            assert_eq!(stored["other"], 1);
            assert_eq!(stored.contains_key("theme"), choice != ThemeChoice::Mint);
        }
    }

    #[test]
    fn background_image_round_trips_and_can_be_removed_independently() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let path = dir.path().join("风景 1.png");
        let mut settings = Settings::default();
        let mut appearance = Appearance {
            choice: crate::theme::ThemeChoice::Paper,
            ..Appearance::default()
        };
        for opacity in [Some(BackgroundImage::DEFAULT_OPACITY), Some(31), None] {
            appearance.background_image = opacity.map(|opacity| BackgroundImage {
                path: path.clone(),
                opacity,
            });
            settings
                .save_at(
                    &file,
                    HOME,
                    &BTreeSet::new(),
                    Language::English,
                    appearance.clone(),
                    Some(dir.path()),
                )
                .unwrap();
            let stored: Map<String, Value> = read(&file).unwrap();
            assert_eq!(
                Settings::from_overrides(&stored).unwrap().appearance,
                appearance
            );
            assert_eq!(stored["language"], "en");
            assert_eq!(stored["theme"], "paper");
            assert_eq!(stored.contains_key("backgroundImage"), opacity.is_some());
            if opacity == Some(BackgroundImage::DEFAULT_OPACITY) {
                assert_eq!(stored["backgroundImage"], serde_json::json!({"path": path}));
            }
        }
    }

    #[test]
    fn invalid_background_does_not_reset_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        for image in [
            serde_json::json!({"path": "relative.png"}),
            serde_json::json!({"path": dir.path().join("test.png"), "opacity": 0}),
            serde_json::json!({"path": dir.path().join("test.png"), "opacity": 51}),
            serde_json::json!("invalid"),
        ] {
            let overrides = serde_json::from_value(serde_json::json!({
                "backgroundImage": image, "theme": "paper", "language": "en"
            }))
            .unwrap();
            let settings = Settings::from_overrides(&overrides).unwrap();
            assert_eq!(settings.appearance.background_image, None);
            assert_eq!(settings.appearance.choice, crate::theme::ThemeChoice::Paper);
            assert_eq!(settings.language, Language::English);
        }
    }

    #[test]
    fn invalid_theme_data_falls_back_without_losing_other_preferences() {
        let overrides = serde_json::from_value(serde_json::json!({
            "theme": "unknown", "language": "en",
            "customTheme": {"background": "#2D2930", "text": "#FAFAFA", "accent": "blue", "folder": "#FFCC80"}
        })).unwrap();
        let settings = Settings::from_overrides(&overrides).unwrap();
        assert_eq!(settings.appearance, Appearance::default());
        assert_eq!(settings.language, Language::English);
    }

    #[test]
    fn language_override_round_trips_and_respects_external_changes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let hidden = BTreeSet::new();
        let mut settings = Settings::default();
        assert_eq!(settings.language, Language::Chinese);
        settings
            .save_at(
                &file,
                HOME,
                &hidden,
                Language::English,
                Appearance::default(),
                Some(dir.path()),
            )
            .unwrap();
        let stored = read(&file).unwrap();
        assert_eq!(
            Settings::from_overrides(&stored).unwrap().language,
            Language::English
        );
        assert_eq!(
            serde_json::Value::Object(stored),
            serde_json::json!({"language": "en"})
        );
        settings
            .save_at(
                &file,
                HOME,
                &hidden,
                Language::Chinese,
                Appearance::default(),
                Some(dir.path()),
            )
            .unwrap();
        assert!(!file.exists());

        write(&file, &serde_json::json!({"language": "en"})).unwrap();
        settings
            .save_at(
                &file,
                "~/work",
                &hidden,
                Language::Chinese,
                Appearance::default(),
                Some(dir.path()),
            )
            .unwrap();
        assert_eq!(settings.language, Language::English);
        assert_eq!(settings.path_text(), "~/work");
    }

    #[test]
    fn sidebar_choices_round_trip_and_only_store_disabled_sections() {
        use SidebarSection::*;
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("settings.json");
        let mut settings = Settings::default();
        write(&file, &serde_json::json!({"theme":"dark"})).unwrap();
        for mask in 0u8..8 {
            let hidden: BTreeSet<_> = [Drives, Frequent, Recent]
                .into_iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, s)| s)
                .collect();
            settings
                .save_at(
                    &file,
                    "~/work",
                    &hidden,
                    Language::Chinese,
                    Appearance::default(),
                    Some(temp.path()),
                )
                .unwrap();
            let values: Map<String, Value> = read(&file).unwrap();
            let loaded = Settings::from_overrides(&values).unwrap();
            for section in SidebarSection::ALL {
                assert_eq!(loaded.shows(section), !hidden.contains(&section));
                assert_eq!(
                    values.get(section.key()),
                    hidden.contains(&section).then_some(&Value::Bool(false))
                );
            }
            assert_eq!(loaded.path_text(), "~/work");
            assert_eq!(values["theme"], "dark");
        }
        settings
            .save_at(
                &file,
                "~",
                &BTreeSet::new(),
                Language::Chinese,
                Appearance::default(),
                Some(temp.path()),
            )
            .unwrap();
        assert_eq!(
            read::<Value>(&file).unwrap(),
            serde_json::json!({"theme":"dark"})
        );
    }

    #[test]
    fn saving_one_setting_preserves_external_changes_to_untouched_settings() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let mut settings = Settings::default();
        write(
            &file,
            &serde_json::json!({"newTabPath": "~/work", "showRecent": false}),
        )
        .unwrap();

        settings
            .save_at(
                &file,
                HOME,
                &BTreeSet::from([SidebarSection::Drives]),
                Language::Chinese,
                Appearance::default(),
                Some(dir.path()),
            )
            .unwrap();

        assert_eq!(settings.path_text(), "~/work");
        assert!(!settings.shows(SidebarSection::Recent));
        assert_eq!(
            read::<Value>(&file).unwrap(),
            serde_json::json!({
                "newTabPath": "~/work", "showRecent": false, "showDrives": false
            })
        );
    }

    #[test]
    fn invalid_changes_preserve_stored_settings() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("settings.json");
        let mut settings = Settings::default();
        settings
            .save_at(
                &file,
                "~/first",
                &BTreeSet::new(),
                Language::Chinese,
                Appearance::default(),
                Some(temp.path()),
            )
            .unwrap();
        assert!(
            settings
                .save_at(
                    &file,
                    "relative",
                    &BTreeSet::new(),
                    Language::Chinese,
                    Appearance::default(),
                    Some(temp.path())
                )
                .is_err()
        );
        assert_eq!(settings.path_text(), "~/first");
        fs::write(&file, "{").unwrap();
        assert!(
            settings
                .save_at(
                    &file,
                    "~",
                    &BTreeSet::new(),
                    Language::Chinese,
                    Appearance::default(),
                    Some(temp.path())
                )
                .is_err()
        );
        assert_eq!(fs::read_to_string(file).unwrap(), "{");
    }
}
