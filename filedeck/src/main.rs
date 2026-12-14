#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

rust_i18n::i18n!("locales", fallback = "zh-CN");

mod app;
mod config;
mod files;
mod image_preview;
#[cfg(target_os = "macos")]
mod macos;
mod places;
mod platform;
mod search;
mod search_dialog;
mod theme;
mod theme_editor;
mod view;
mod wallpaper;

use gpui_kit::{component::TitleBar, *};

fn main() {
    let cwd = std::env::current_dir().unwrap_or_else(|_| ".".into());
    let start = std::env::args_os()
        .nth(1)
        .map(|arg| cwd.join(arg))
        .unwrap_or(cwd);
    let application = gpui_kit::application().with_assets(assets::AllAssets);
    #[cfg(target_os = "macos")]
    let requests = macos::open::listen(&application);
    application.run(move |cx| {
        #[cfg(target_os = "macos")]
        platform::set_standalone_icon();
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1400.), px(840.)), cx);
        let chrome = if cfg!(any(target_os = "macos", windows)) {
            TitleBar::window_options()
        } else {
            WindowOptions::default()
        };
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(940.), px(590.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("FileDeck".into()),
                    ..chrome.titlebar.unwrap_or_default()
                }),
                ..chrome
            },
            cx,
            move |window, cx| {
                cx.new(|cx| {
                    #[cfg(target_os = "macos")]
                    let (start, reveal) = macos::open::attach(requests, start, window, cx);
                    #[cfg(not(target_os = "macos"))]
                    let reveal = None;
                    app::Deck::new(start, reveal, window, cx)
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
