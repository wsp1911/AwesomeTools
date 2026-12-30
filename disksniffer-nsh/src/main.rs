#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

mod explorer;
mod map;
#[cfg(test)]
mod tests;
mod ui;

use nsh_core::{element::desktop::window, prelude::*};

#[component]
fn App() -> impl IntoElement {
    let mut attrs = nsh_core::desktop::WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(900.), px(560.))));
    window()
        .id("main")
        .attributes(attrs)
        .title("DiskSniffer · NSH")
        .default_size(size(px(1200.), px(760.)))
        .content(ui::root)
}

fn main() -> impl std::process::Termination {
    platform::run_app(
        platform::AppSource::Rust(platform::Root::of::<App>()),
        platform::AppOptions {
            title: "DiskSniffer · NSH".into(),
            app_id: "dev.bitfun.disksniffer.nsh".into(),
            size: (1200, 760),
            ..Default::default()
        },
    )
}
