#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

rust_i18n::i18n!("locales", fallback = "zh-CN");

use filedeck_core::{
    archive, config, files, image_preview, open_with, places, platform, search, tags,
};
mod app;
mod fonts;
#[cfg(target_os = "macos")]
mod macos;
mod search_dialog;
mod theme;
mod theme_editor;
mod view;
mod wallpaper;

use gpui_kit::{component::TitleBar, *};

fn main() {
    let cwd = std::env::current_dir().unwrap_or_else(|_| ".".into());
    let start = std::env::args_os().nth(1).map(|arg| (cwd.join(arg), None));
    let application = gpui_kit::application().with_assets(assets::AllAssets);
    #[cfg(target_os = "macos")]
    let requests = macos::open::listen(&application);
    application.run(move |cx| {
        #[cfg(target_os = "macos")]
        macos::set_standalone_icon();
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let session = app::session::Session::load();
        let minimum = size(px(940.), px(590.));
        let initial = session
            .as_ref()
            .map_or_else(|_| app::session::DEFAULT_WINDOW_SIZE, |s| s.window_size);
        let initial = size(px(initial.width), px(initial.height));
        let mut bounds = Bounds::centered(None, initial.max(&minimum), cx);
        // A half-pixel origin can enlarge the restored frame when AppKit rounds its edges.
        bounds.origin = bounds.origin.map(|coord| coord.round());
        let chrome = if cfg!(any(target_os = "macos", windows)) {
            TitleBar::window_options()
        } else {
            WindowOptions::default()
        };
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(minimum),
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
                    let start = macos::open::attach(requests, window, cx).or(start);
                    app::Deck::new(session, cwd, start, window, cx)
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
