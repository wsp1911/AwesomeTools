use rust_i18n::t;
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, path::PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    Mist,
    Mint,
    Midnight,
    Paper,
    Glacier,
    Custom,
}

impl ThemeChoice {
    pub const ALL: [Self; 6] = [
        Self::Mist,
        Self::Mint,
        Self::Midnight,
        Self::Paper,
        Self::Glacier,
        Self::Custom,
    ];

    pub fn label(self) -> Cow<'static, str> {
        match self {
            Self::Mint => t!("theme.mint"),
            Self::Mist => t!("theme.mist"),
            Self::Midnight => t!("theme.midnight"),
            Self::Paper => t!("theme.paper"),
            Self::Glacier => t!("theme.glacier"),
            Self::Custom => t!("theme.custom"),
        }
    }

    pub fn colors(self, custom: Colors) -> Colors {
        match self {
            Self::Mint => Colors::default(),
            Self::Mist => Colors::new(0x1c1f24, 0xd9dce2, 0x8fbaff, 0x9cb7d5),
            Self::Midnight => Colors::new(0x191e29, 0xe7ebff, 0xafb4ff, 0xefb58e),
            Self::Paper => Colors::new(0xf9f6ef, 0x392f26, 0x944623, 0x946522),
            Self::Glacier => Colors::new(0xfcfdfe, 0x233541, 0x086681, 0x357294),
            Self::Custom => custom,
        }
    }
}

/// An opaque sRGB color, shared by the settings file and the color fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct HexColor(u32);

impl HexColor {
    pub fn rgb(self) -> u32 {
        self.0
    }
}

impl TryFrom<String> for HexColor {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl std::str::FromStr for HexColor {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let digits = value.trim().strip_prefix('#').unwrap_or("");
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("expected #RRGGBB");
        }
        u32::from_str_radix(digits, 16)
            .map(Self)
            .map_err(|_| "expected #RRGGBB")
    }
}

impl From<HexColor> for String {
    fn from(color: HexColor) -> Self {
        format!("#{:06X}", color.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct Colors {
    pub background: HexColor,
    pub text: HexColor,
    pub accent: HexColor,
    pub folder: HexColor,
}

impl Default for Colors {
    fn default() -> Self {
        Self::new(0x181c20, 0xe8edec, 0x89ddbf, 0xddba7d)
    }
}

impl Colors {
    pub fn new(background: u32, text: u32, accent: u32, folder: u32) -> Self {
        Self {
            background: HexColor(background),
            text: HexColor(text),
            accent: HexColor(accent),
            folder: HexColor(folder),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct BackgroundImage {
    pub path: PathBuf,
    #[serde(
        default = "default_opacity",
        skip_serializing_if = "is_default_opacity"
    )]
    pub opacity: u8,
}

fn default_opacity() -> u8 {
    BackgroundImage::DEFAULT_OPACITY
}

fn is_default_opacity(value: &u8) -> bool {
    *value == default_opacity()
}

impl BackgroundImage {
    pub const DEFAULT_OPACITY: u8 = 15;
    pub const MAX_OPACITY: u8 = 50;

    pub fn valid(&self) -> bool {
        self.path.is_absolute() && (1..=Self::MAX_OPACITY).contains(&self.opacity)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UiStyle {
    #[default]
    Modern,
    Classic,
}

impl UiStyle {
    pub const ALL: [Self; 2] = [Self::Modern, Self::Classic];

    pub fn label(self) -> Cow<'static, str> {
        match self {
            Self::Classic => t!("theme.classic"),
            Self::Modern => t!("theme.modern"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Appearance {
    pub style: UiStyle,
    pub choice: ThemeChoice,
    pub custom: Colors,
    pub background_image: Option<BackgroundImage>,
}
