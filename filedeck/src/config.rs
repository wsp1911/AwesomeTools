use crate::{
    fonts::FontSettings,
    search::SearchThreads,
    theme::{Appearance, BackgroundImage},
};
use rust_i18n::t;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, BufWriter, Write},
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
    {
        let mut writer = BufWriter::new(temp.as_file());
        serde_json::to_writer_pretty(&mut writer, value)?;
        // Surface deferred write errors before replacing the previous file.
        writer.flush()?;
    }
    temp.persist(file)?;
    Ok(())
}

const PREVIEW_POSITION: &str = "previewPosition";
const SEARCH_THREADS: &str = "searchThreads";
const NEW_TAB_PATH: &str = "newTabPath";
pub const HOME: &str = "~";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Toggle {
    Drives,
    Frequent,
    Recent,
    Tags,
    #[cfg(target_os = "macos")]
    Spotlight,
}

impl Toggle {
    const ALL: &'static [Self] = &[
        Self::Drives,
        Self::Frequent,
        Self::Recent,
        Self::Tags,
        #[cfg(target_os = "macos")]
        Self::Spotlight,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Drives => "showDrives",
            Self::Frequent => "showFrequent",
            Self::Recent => "showRecent",
            Self::Tags => "showTags",
            #[cfg(target_os = "macos")]
            Self::Spotlight => "useSpotlight",
        }
    }

    pub fn label(self) -> std::borrow::Cow<'static, str> {
        match self {
            Self::Drives => t!("sidebar.drives"),
            Self::Frequent => t!("sidebar.frequent"),
            Self::Recent => t!("sidebar.recent"),
            Self::Tags => t!("sidebar.tags"),
            #[cfg(target_os = "macos")]
            Self::Spotlight => t!("settings.spotlight"),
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

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PreviewPosition {
    #[default]
    Bottom,
    Right,
}

#[derive(Default, PartialEq)]
pub struct Settings {
    pub preview_position: PreviewPosition,
    pub language: Language,
    pub appearance: Appearance,
    pub fonts: FontSettings,
    pub new_tab_path: Option<String>,
    pub search_threads: SearchThreads,
    pub disabled: BTreeSet<Toggle>,
}

// Only apply edits from this dialog. Another window may have changed the
// remaining settings on disk since this one opened.
fn update_override<T: Default + PartialEq + Serialize>(
    overrides: &mut Map<String, Value>,
    key: &str,
    old: &T,
    new: &T,
) -> io::Result<()> {
    if new != old {
        if *new == T::default() {
            overrides.remove(key);
        } else {
            overrides.insert(key.into(), serde_json::to_value(new)?);
        }
    }
    Ok(())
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
        let preview_position = overrides
            .get(PREVIEW_POSITION)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let search_threads = overrides
            .get(SEARCH_THREADS)
            .and_then(Value::as_u64)
            .and_then(|value| u8::try_from(value).ok())
            .and_then(SearchThreads::new)
            .unwrap_or_default();
        let mut disabled = BTreeSet::new();
        for &toggle in Toggle::ALL {
            match overrides.get(toggle.key()) {
                None | Some(Value::Bool(true)) => {}
                Some(Value::Bool(false)) => {
                    disabled.insert(toggle);
                }
                Some(_) => {
                    return Err(io::Error::other(
                        t!("error.boolean", key = toggle.key()).into_owned(),
                    ));
                }
            }
        }
        let appearance = Appearance {
            style: overrides
                .get("uiStyle")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default(),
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
            fonts: overrides
                .get("fonts")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default(),
            appearance,
            language,
            preview_position,
            new_tab_path,
            search_threads,
            disabled,
        })
    }

    pub fn enabled(&self, toggle: Toggle) -> bool {
        !self.disabled.contains(&toggle)
    }

    pub fn path_text(&self) -> &str {
        self.new_tab_path.as_deref().unwrap_or(HOME)
    }

    pub fn tab_path(&self) -> io::Result<PathBuf> {
        expand(self.path_text(), dirs::home_dir().as_deref())
    }

    pub fn edited_tab_path(&self, value: &str) -> Option<String> {
        if value == self.path_text() {
            return self.new_tab_path.clone();
        }
        // Keep invalid input in the draft for validation when the user saves.
        match tab_path_override(value, dirs::home_dir().as_deref()) {
            Ok(path) => path,
            Err(_) => Some(value.to_owned()),
        }
    }

    pub fn save(&mut self, draft: Settings) -> io::Result<()> {
        self.save_at(&file("settings.json")?, draft, dirs::home_dir().as_deref())
    }

    fn save_at(&mut self, file: &Path, mut draft: Settings, home: Option<&Path>) -> io::Result<()> {
        draft.new_tab_path = tab_path_override(draft.path_text(), home)?;
        let stored: Map<String, Value> = read(file)?;
        let mut overrides = stored.clone();
        update_override(&mut overrides, "fonts", &self.fonts, &draft.fonts)?;
        let before = &self.appearance;
        let after = &draft.appearance;
        update_override(
            &mut overrides,
            "backgroundImage",
            &before.background_image,
            &after.background_image,
        )?;
        update_override(&mut overrides, "uiStyle", &before.style, &after.style)?;
        update_override(&mut overrides, "theme", &before.choice, &after.choice)?;
        update_override(&mut overrides, "customTheme", &before.custom, &after.custom)?;
        update_override(
            &mut overrides,
            NEW_TAB_PATH,
            &self.new_tab_path,
            &draft.new_tab_path,
        )?;
        update_override(
            &mut overrides,
            SEARCH_THREADS,
            &self.search_threads,
            &draft.search_threads,
        )?;
        update_override(
            &mut overrides,
            PREVIEW_POSITION,
            &self.preview_position,
            &draft.preview_position,
        )?;
        update_override(&mut overrides, "language", &self.language, &draft.language)?;
        if draft.language == Language::default()
            && overrides.get("language").and_then(Value::as_str) == Some("zh-CN")
        {
            overrides.remove("language");
        }
        for &toggle in Toggle::ALL {
            let key = toggle.key();
            if draft.enabled(toggle) {
                if !self.enabled(toggle) || overrides.get(key) == Some(&Value::Bool(true)) {
                    overrides.remove(key);
                }
            } else if self.enabled(toggle) {
                overrides.insert(key.into(), Value::Bool(false));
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

fn tab_path_override(value: &str, home: Option<&Path>) -> io::Result<Option<String>> {
    Ok((Some(expand(value, home)?.as_path()) != home).then(|| value.to_owned()))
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
    fn buffered_writes_publish_only_complete_json() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("test.json");
        let names = vec!["document"; 10_000];
        write(&file, &names).unwrap();
        let expected = serde_json::to_vec_pretty(&names).unwrap();
        assert_eq!(fs::read(&file).unwrap(), expected);
        let invalid = std::collections::BTreeMap::from([((1, 2), "invalid JSON key")]);
        assert!(write(&file, &(&names, invalid)).is_err());
        assert_eq!(fs::read(&file).unwrap(), expected);
    }

    #[test]
    fn font_overrides_round_trip_and_reset_independently_of_theme() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let file = home.join("settings.json");
        let mut settings = Settings::default();
        let mut draft = Settings::default();
        draft.fonts.navigation.family = Some("Example Sans".into());
        draft.fonts.files.size = Some(18);
        draft.appearance.choice = crate::theme::ThemeChoice::Paper;
        settings.save_at(&file, draft, Some(home)).unwrap();
        let stored = read(&file).unwrap();
        assert_eq!(
            Settings::from_overrides(&stored).unwrap().fonts,
            settings.fonts
        );
        assert_eq!(
            stored["fonts"],
            serde_json::json!({
                "navigation": {"family": "Example Sans"}, "files": {"size": 18}
            })
        );
        let mut draft = Settings::from_overrides(&stored).unwrap();
        draft.appearance.choice = crate::theme::ThemeChoice::Glacier;
        settings.save_at(&file, draft, Some(home)).unwrap();
        assert_eq!(read::<Value>(&file).unwrap()["fonts"], stored["fonts"]);
        let mut draft = Settings::from_overrides(&read(&file).unwrap()).unwrap();
        draft.fonts = FontSettings::default();
        settings.save_at(&file, draft, Some(home)).unwrap();
        assert_eq!(
            read::<Value>(&file).unwrap(),
            serde_json::json!({"theme":"glacier"})
        );
    }

    #[test]
    fn preview_position_defaults_to_bottom_and_only_stores_right() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let file = home.join("settings.json");
        let mut settings = Settings::default();
        assert_eq!(settings.preview_position, PreviewPosition::Bottom);
        settings
            .save_at(
                &file,
                Settings {
                    preview_position: PreviewPosition::Right,
                    ..Settings::default()
                },
                Some(home),
            )
            .unwrap();
        let stored = read(&file).unwrap();
        assert_eq!(
            Settings::from_overrides(&stored).unwrap().preview_position,
            PreviewPosition::Right
        );
        assert_eq!(stored[PREVIEW_POSITION], "right");
        settings
            .save_at(&file, Settings::default(), Some(home))
            .unwrap();
        assert!(!file.exists());

        let mut invalid = stored;
        invalid.insert(PREVIEW_POSITION.into(), Value::from("unknown"));
        assert_eq!(
            Settings::from_overrides(&invalid).unwrap().preview_position,
            PreviewPosition::Bottom
        );
    }

    #[test]
    fn draft_tracks_changes_and_treats_home_as_the_default_path() {
        let saved = Settings::default();
        let mut draft = Settings {
            new_tab_path: saved.edited_tab_path(saved.path_text()),
            ..Settings::default()
        };
        assert!(draft == saved);
        draft.appearance.choice = crate::theme::ThemeChoice::Paper;
        assert!(draft != saved);
        draft.appearance.choice = saved.appearance.choice;
        assert!(draft == saved);

        draft.new_tab_path = saved.edited_tab_path("relative");
        assert!(draft != saved);
        assert!(draft.tab_path().is_err());
        draft.new_tab_path = saved.edited_tab_path("~/");
        assert!(draft == saved);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            tab_path_override(dir.path().to_str().unwrap(), Some(dir.path())).unwrap(),
            None
        );
    }

    #[test]
    fn stores_only_overrides_and_preserves_other_keys() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let file = home.join("settings.json");
        let mut settings = Settings::default();
        settings
            .save_at(&file, Settings::default(), Some(home))
            .unwrap();
        assert!(!file.exists());
        settings
            .save_at(
                &file,
                Settings {
                    new_tab_path: Some("~/projects".to_owned()),
                    ..Settings::default()
                },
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
                Settings {
                    new_tab_path: Some(home.to_str().unwrap().to_owned()),
                    ..Settings::default()
                },
                Some(home),
            )
            .unwrap();
        assert!(!file.exists());
        write(&file, &serde_json::json!({"theme":"dark"})).unwrap();
        settings
            .save_at(
                &file,
                Settings {
                    new_tab_path: Some("~/work".to_owned()),
                    ..Settings::default()
                },
                Some(home),
            )
            .unwrap();
        settings
            .save_at(&file, Settings::default(), Some(home))
            .unwrap();
        assert_eq!(
            read::<Value>(&file).unwrap(),
            serde_json::json!({"theme":"dark"})
        );
        assert_eq!(expand("~/work", Some(home)).unwrap(), home.join("work"));
    }

    #[test]
    fn ui_style_defaults_to_modern_and_round_trips_independently() {
        use crate::theme::{ThemeChoice, UiStyle};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let defaults = Settings::from_overrides(&Map::new()).unwrap();
        assert_eq!(defaults.appearance.style, UiStyle::Modern);
        assert_eq!(defaults.appearance.choice, ThemeChoice::Mist);
        let mut stored = Map::from_iter([("theme".to_owned(), Value::from("mint"))]);
        let mut settings = Settings::from_overrides(&stored).unwrap();
        assert_eq!(settings.appearance.style, UiStyle::Modern);
        stored.insert("uiStyle".into(), Value::from("unknown"));
        assert_eq!(
            Settings::from_overrides(&stored).unwrap().appearance.style,
            UiStyle::Modern
        );
        write(&file, &stored).unwrap();
        for style in [UiStyle::Classic, UiStyle::Modern] {
            let mut draft = Settings::from_overrides(&stored).unwrap();
            draft.appearance.style = style;
            settings.save_at(&file, draft, Some(dir.path())).unwrap();
            stored = read(&file).unwrap();
            assert_eq!(stored.contains_key("uiStyle"), style == UiStyle::Classic);
            let restored = Settings::from_overrides(&stored).unwrap();
            assert_eq!(restored.appearance.style, style);
            assert_eq!(restored.appearance.choice, ThemeChoice::Mint);
        }
    }

    #[test]
    fn switching_presets_preserves_custom_colors_and_other_settings() {
        use crate::theme::{Colors, ThemeChoice};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let mut settings = Settings::default();
        let mut appearance = Appearance {
            choice: ThemeChoice::Custom,
            style: crate::theme::UiStyle::Classic,
            background_image: None,
            custom: Colors {
                accent: "#AD87F0".parse().unwrap(),
                ..Colors::default()
            },
        };
        write(&file, &serde_json::json!({"language": "en", "other": 1})).unwrap();
        for choice in [
            ThemeChoice::Custom,
            ThemeChoice::Paper,
            ThemeChoice::Mint,
            ThemeChoice::Mist,
        ] {
            appearance.choice = choice;
            settings
                .save_at(
                    &file,
                    Settings {
                        language: settings.language,
                        appearance: appearance.clone(),
                        ..Settings::default()
                    },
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
            assert_eq!(stored.contains_key("theme"), choice != ThemeChoice::Mist);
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
                    Settings {
                        language: Language::English,
                        appearance: appearance.clone(),
                        ..Settings::default()
                    },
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
        let mut settings = Settings::default();
        assert_eq!(settings.language, Language::Chinese);
        settings
            .save_at(
                &file,
                Settings {
                    language: Language::English,
                    ..Settings::default()
                },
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
            .save_at(&file, Settings::default(), Some(dir.path()))
            .unwrap();
        assert!(!file.exists());

        write(&file, &serde_json::json!({"language": "en"})).unwrap();
        settings
            .save_at(
                &file,
                Settings {
                    new_tab_path: Some("~/work".to_owned()),
                    ..Settings::default()
                },
                Some(dir.path()),
            )
            .unwrap();
        assert_eq!(settings.language, Language::English);
        assert_eq!(settings.path_text(), "~/work");
    }

    #[test]
    fn search_threads_round_trip_and_reset_without_changing_other_preferences() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("settings.json");
        let mut settings = Settings::default();
        let default = SearchThreads::default();
        let threads = SearchThreads::new(8).unwrap();
        write(&file, &serde_json::json!({"other": true})).unwrap();
        settings
            .save_at(
                &file,
                Settings {
                    search_threads: threads,
                    ..Settings::default()
                },
                Some(temp.path()),
            )
            .unwrap();
        let stored = read(&file).unwrap();
        assert_eq!(
            Settings::from_overrides(&stored).unwrap().search_threads,
            threads
        );
        assert_eq!(stored["searchThreads"], 8);
        assert_eq!(settings.search_threads, threads);

        settings
            .save_at(&file, Settings::default(), Some(temp.path()))
            .unwrap();
        assert_eq!(settings.search_threads, default);
        assert_eq!(
            read::<Value>(&file).unwrap(),
            serde_json::json!({"other": true})
        );
    }

    #[test]
    fn invalid_search_threads_fall_back_without_resetting_language() {
        for count in [
            serde_json::json!(0),
            serde_json::json!(33),
            serde_json::json!(257),
            serde_json::json!(-1),
            serde_json::json!(1.5),
            serde_json::json!("4"),
        ] {
            let values = serde_json::from_value(
                serde_json::json!({"searchThreads": count, "language": "en"}),
            )
            .unwrap();
            let settings = Settings::from_overrides(&values).unwrap();
            assert_eq!(settings.search_threads, SearchThreads::default());
            assert_eq!(settings.language, Language::English);
        }
    }

    #[test]
    fn toggles_round_trip_and_only_store_disabled_options() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("settings.json");
        let mut settings = Settings::default();
        #[cfg(target_os = "macos")]
        assert!(settings.enabled(Toggle::Spotlight));
        write(&file, &serde_json::json!({"theme":"dark"})).unwrap();
        for mask in 0..(1 << Toggle::ALL.len()) {
            let disabled: BTreeSet<_> = Toggle::ALL
                .iter()
                .copied()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, s)| s)
                .collect();
            settings
                .save_at(
                    &file,
                    Settings {
                        new_tab_path: Some("~/work".to_owned()),
                        disabled: disabled.clone(),
                        ..Settings::default()
                    },
                    Some(temp.path()),
                )
                .unwrap();
            let values: Map<String, Value> = read(&file).unwrap();
            let loaded = Settings::from_overrides(&values).unwrap();
            for &toggle in Toggle::ALL {
                assert_eq!(loaded.enabled(toggle), !disabled.contains(&toggle));
                assert_eq!(
                    values.get(toggle.key()),
                    disabled.contains(&toggle).then_some(&Value::Bool(false))
                );
            }
            assert_eq!(loaded.path_text(), "~/work");
            assert_eq!(values["theme"], "dark");
        }
        settings
            .save_at(&file, Settings::default(), Some(temp.path()))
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
            &serde_json::json!({"newTabPath": "~/work", "showRecent": false, "searchThreads": 8}),
        )
        .unwrap();

        settings
            .save_at(
                &file,
                Settings {
                    disabled: BTreeSet::from([Toggle::Drives]),
                    ..Settings::default()
                },
                Some(dir.path()),
            )
            .unwrap();

        assert_eq!(settings.path_text(), "~/work");
        assert!(!settings.enabled(Toggle::Recent));
        assert_eq!(settings.search_threads.get(), 8);
        assert_eq!(
            read::<Value>(&file).unwrap(),
            serde_json::json!({
                "newTabPath": "~/work", "showRecent": false, "showDrives": false, "searchThreads": 8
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
                Settings {
                    new_tab_path: Some("~/first".to_owned()),
                    ..Settings::default()
                },
                Some(temp.path()),
            )
            .unwrap();
        assert!(
            settings
                .save_at(
                    &file,
                    Settings {
                        new_tab_path: Some("relative".to_owned()),
                        ..Settings::default()
                    },
                    Some(temp.path())
                )
                .is_err()
        );
        assert_eq!(settings.path_text(), "~/first");
        fs::write(&file, "{").unwrap();
        assert!(
            settings
                .save_at(&file, Settings::default(), Some(temp.path()))
                .is_err()
        );
        assert_eq!(fs::read_to_string(file).unwrap(), "{");
    }
}
