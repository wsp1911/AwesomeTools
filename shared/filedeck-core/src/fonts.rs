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
