//! UI-independent services and state for FileDeck.
rust_i18n::i18n!("../../filedeck/locales", fallback = "zh-CN");

#[cfg(target_os = "macos")]
pub mod macos {
    pub mod defaults;
    pub mod open;
}
pub mod app;
pub mod archive;
pub mod config;
pub mod files;
pub mod fonts;
pub mod image_preview;
pub mod open_with;
pub mod places;
pub mod platform;
pub mod search;
pub mod tags;
pub mod theme;
#[cfg(windows)]
pub mod volumes;
