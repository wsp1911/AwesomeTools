use gpui_kit::{App, Pixels, SharedString, component::Theme, px};
use serde::{Deserialize, Serialize};

pub const BASE_SIZE: u8 = 13;
pub const PREVIEW_SIZE: u8 = 12;
pub const UI_MAX: u8 = 16;
pub const NAV_MAX: u8 = 18;
pub const FILE_MAX: u8 = 22;
pub const PREVIEW_MAX: u8 = 32;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontChoice {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u8>,
}

fn is_default(choice: &FontChoice) -> bool {
    choice == &FontChoice::default()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontSettings {
    #[serde(skip_serializing_if = "is_default")]
    pub ui: FontChoice,
    #[serde(skip_serializing_if = "is_default")]
    pub navigation: FontChoice,
    #[serde(skip_serializing_if = "is_default")]
    pub files: FontChoice,
    #[serde(skip_serializing_if = "is_default")]
    pub preview: FontChoice,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextFont {
    pub family: SharedString,
    pub size: u8,
}

impl TextFont {
    pub fn extra_height(&self) -> Pixels {
        px(f32::from(self.size.saturating_sub(BASE_SIZE)) * 1.5).ceil()
    }

    // Preserve the hierarchy between primary labels and secondary details.
    pub fn at(&self, base: f32) -> f32 {
        (base + f32::from(self.size) - f32::from(BASE_SIZE)).max(10.)
    }
}

pub struct Fonts {
    pub ui: TextFont,
    pub navigation: TextFont,
    pub files: TextFont,
    pub preview: TextFont,
}

impl FontSettings {
    pub fn resolve(&self, names: &[String], mono: SharedString) -> Fonts {
        let resolve = |choice: &FontChoice, fallback: &TextFont, max| TextFont {
            family: choice
                .family
                .as_ref()
                .filter(|family| names.binary_search(family).is_ok())
                .map(|family| SharedString::from(family.clone()))
                .unwrap_or_else(|| fallback.family.clone()),
            size: choice
                .size
                .filter(|size| (10..=max).contains(size))
                .unwrap_or(fallback.size),
        };
        let ui = resolve(
            &self.ui,
            &TextFont {
                family: ".SystemUIFont".into(),
                size: BASE_SIZE,
            },
            UI_MAX,
        );
        Fonts {
            navigation: resolve(&self.navigation, &ui, NAV_MAX),
            files: resolve(&self.files, &ui, FILE_MAX),
            preview: resolve(
                &self.preview,
                &TextFont {
                    family: mono,
                    size: PREVIEW_SIZE,
                },
                PREVIEW_MAX,
            ),
            ui,
        }
    }

    pub fn apply(&self, cx: &mut App) -> Fonts {
        let custom = [&self.ui, &self.navigation, &self.files, &self.preview]
            .iter()
            .any(|choice| choice.family.is_some());
        let names = if custom {
            cx.text_system().all_font_names()
        } else {
            Vec::new()
        };
        let fonts = self.resolve(&names, Theme::global(cx).mono_font_family.clone());
        Theme::update(cx, |theme| {
            theme.font_family = fonts.ui.family.clone();
            // FileDeck's 13px labels correspond to GPUI Kit's 16px rem.
            theme.font_size = px(16. * f32::from(fonts.ui.size) / f32::from(BASE_SIZE));
        });
        fonts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_and_sizes_inherit_independently() {
        let mut settings = FontSettings::default();
        settings.ui.family = Some("Sans".into());
        settings.ui.size = Some(15);
        settings.files.family = Some("Book".into());
        settings.navigation.size = Some(11);
        let fonts = settings.resolve(&["Book".into(), "Sans".into()], "Mono".into());
        assert_eq!(fonts.navigation.family, "Sans");
        assert_eq!(fonts.navigation.size, 11);
        assert_eq!(fonts.files.family, "Book");
        assert_eq!(fonts.files.size, 15);
        assert_eq!(fonts.preview.family, "Mono");
        assert_eq!(fonts.preview.size, 12);
    }

    #[test]
    fn removed_fonts_and_out_of_range_sizes_fall_back_without_losing_preferences() {
        let mut settings = FontSettings::default();
        settings.ui.size = Some(255);
        settings.preview.family = Some("Missing".into());
        settings.files.family = Some("Missing".into());
        settings.files.size = Some(0);
        let fonts = settings.resolve(&[], "Mono".into());
        assert_eq!(fonts.files, fonts.ui);
        assert_eq!(fonts.ui.size, BASE_SIZE);
        assert_eq!(fonts.preview.family, "Mono");
        assert_eq!(settings.files.family.as_deref(), Some("Missing"));
    }
}
