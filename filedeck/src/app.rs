#[cfg(windows)]
mod computer;
mod file_images;
mod file_view;
mod inline_edit;
mod loading;
mod operations;
mod preview;
mod selection;
pub mod session;
mod sidebar;
mod tagging;
mod watch;
mod workspace;
pub use filedeck_core::app::{
    CloseTabs, Create, FileView, IconSize, Layout, Location, PaneIndex, PreviewState, Rows, Select,
    Tab, TabId, ViewMode,
};
use filedeck_core::app::{Load, Workspace};
use sidebar::SidebarState;
use std::collections::HashMap;

pub use file_images::ImageKey;
pub use file_view::FileLayout;
pub use filedeck_core::app::operations::{ClipboardAction, can_move_to};
pub use inline_edit::{EditTarget, InlineEdit};

use crate::{
    config::{PreviewPosition, Settings, Toggle},
    files,
    fonts::FontSettingsExt,
    places::Places,
    tags::{Tag, Tags},
    wallpaper::Wallpaper,
};
use gpui_kit::{
    component::{
        WindowExt,
        dialog::DialogEntrance,
        input::{Input, InputState},
    },
    *,
};

use rust_i18n::t;
use session::Session;
#[cfg(windows)]
use std::collections::BTreeMap;
use std::{cell::Cell, ffi::OsString, io, path::PathBuf};

// The key follows a tab across panes. Closing the tab drops its pending UI tasks.
#[derive(Default)]
pub struct TabUi {
    pub list_width: Pixels,
    pub metrics: file_view::FileMetrics,
    pub marquee: Option<selection::Marquee>,
    wheel_delta: Pixels,
    pub preview: preview::PreviewCache,
    pub scroll: UniformListScrollHandle,
}

/// GPUI consumes straight BGRA. Keep that conversion at the rendering boundary.
pub(crate) fn render_image(mut pixels: image::RgbaImage) -> std::sync::Arc<RenderImage> {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    std::sync::Arc::new(RenderImage::new([image::Frame::new(pixels)]))
}

pub struct AppearanceState {
    pub fonts: crate::fonts::Fonts,
    pub wallpaper: Option<Entity<Wallpaper>>,
    pub palette: crate::theme::Palette,
}

impl AppearanceState {
    fn new(settings: &Settings, window: &mut Window, cx: &mut App) -> Self {
        let palette = crate::theme::Palette::for_appearance(&settings.appearance);
        palette.apply(window, cx);
        Self {
            palette,
            fonts: settings.fonts.apply(cx),
            wallpaper: Wallpaper::for_settings(
                settings.appearance.background_image.as_ref(),
                None,
                cx,
            ),
        }
    }
}

pub struct Deck {
    pub workspace: Workspace,
    pub tab_ui: HashMap<TabId, TabUi>,
    pub tab_scroll: [ScrollHandle; 4],
    pub preview_grab: Point<Pixels>,
    watches: HashMap<PathBuf, watch::Watch>,
    pub sidebar: SidebarState,
    pub appearance: AppearanceState,
    pub images: file_images::FileImages,
    window: AnyWindowHandle,
    session: session::SessionStore,
    operations: operations::FileOperations,
    #[cfg(windows)]
    pub volumes: BTreeMap<char, computer::Volume>,
    pub notice: String,
    pub settings: Settings,
    pub settings_navigation: std::rc::Rc<crate::view::SettingsNavigation>,
    #[cfg(not(windows))]
    pub changing_defaults: bool,
    pub focus: FocusHandle,
    pub editor: Option<InlineEdit>,
}

impl Deck {
    pub fn new(
        session: io::Result<Session>,
        cwd: PathBuf,
        start: Option<(PathBuf, Option<OsString>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = Places::load();
        let tags = Tags::load();
        let settings = Settings::load();
        gpui_kit::component::set_locale(
            settings
                .as_ref()
                .map(|s| s.language)
                .unwrap_or_default()
                .locale(),
        );
        let mut notice = [
            session
                .as_ref()
                .err()
                .map(|e| t!("notice.layout_read", error = e).into_owned()),
            tags.as_ref()
                .err()
                .map(|e| t!("tags.read_error", error = e).into_owned()),
            saved
                .as_ref()
                .err()
                .map(|e| t!("notice.sidebar_read", error = e).into_owned()),
            settings
                .as_ref()
                .err()
                .map(|e| t!("notice.settings_read", error = e).into_owned()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let settings = settings.unwrap_or_default();
        let appearance = AppearanceState::new(&settings, window, cx);
        let can_save_layout = session.as_ref().err().is_none_or(|e| {
            matches!(
                e.kind(),
                io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
            )
        });
        let session = session.unwrap_or_default();
        let new_tab = settings.tab_path().unwrap_or_else(|e| {
            notice = t!("notice.tab_path", error = e).into_owned();
            dirs::home_dir().unwrap_or_else(|| cwd.clone())
        });
        let restored = session.restore(cwd, start, &new_tab);
        let workspace = restored.workspace;
        let tab_scroll: [ScrollHandle; 4] = Default::default();
        for (pane, scroll) in workspace.panes.iter().zip(&tab_scroll) {
            scroll.scroll_to_item(pane.active);
        }
        let tab_ui = workspace
            .panes
            .iter()
            .flat_map(|pane| &pane.tabs)
            .map(|tab| (tab.id, TabUi::default()))
            .collect();
        let mut deck = Self {
            tab_ui,
            tab_scroll,
            preview_grab: Default::default(),
            watches: Default::default(),
            workspace,
            sidebar: SidebarState::new(px(restored.sidebar_width), saved, tags),
            appearance,
            images: Default::default(),
            operations: Default::default(),
            window: window.window_handle(),
            session: session::SessionStore::new(window.window_bounds().get_bounds().size),
            notice,
            settings,
            settings_navigation: Default::default(),
            #[cfg(not(windows))]
            changing_defaults: false,
            #[cfg(windows)]
            volumes: BTreeMap::new(),
            focus,
            editor: None,
        };
        deck.track_activation(window, cx);
        if can_save_layout {
            deck.track_session(window, cx);
        }
        let mut reveal = restored.reveal;
        for p in deck.workspace.layout.indices() {
            let mode = reveal.take().map_or(Load::Restore, Load::Reveal);
            deck.load(deck.workspace[p].tab().id, mode, cx);
        }
        if deck.settings.enabled(Toggle::Drives) {
            deck.refresh_drives(cx);
        }
        deck
    }
    pub fn activate(&mut self, p: PaneIndex, path: PathBuf, dir: bool, cx: &mut Context<Self>) {
        self.workspace.focused = p;
        if dir {
            self.navigate(p, path, cx);
        } else {
            self.operation(None, move |_| open::that(path), cx);
        }
    }
    pub fn open_with(
        &mut self,
        target: crate::open_with::Target,
        app: Option<crate::open_with::AppId>,
        cx: &mut Context<Self>,
    ) {
        self.operation(None, move |_| target.launch(app), cx);
    }
    #[cfg(windows)]
    pub fn open_default_app_settings(&mut self, cx: &mut Context<Self>) {
        self.operation(None, |_| open::that("ms-settings:defaultapps"), cx);
    }

    pub fn open_in_terminal(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.operation(None, move |_| crate::platform::open_in_terminal(&path), cx);
    }
    pub fn prompt_create(
        &mut self,
        kind: Create,
        parent: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = match kind {
            Create::File => t!("dialog.new_file"),
            Create::Folder => t!("dialog.new_folder"),
            Create::Group => t!("sidebar.new_group"),
        };
        let input = cx.new(|cx| InputState::new(window, cx));
        let entity = cx.entity();
        let first = Cell::new(true);
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            let (entity, input, parent) = (entity.clone(), input.clone(), parent.clone());
            dialog
                .entrance(DialogEntrance::None)
                .confirm()
                .title(SharedString::from(title.clone()))
                .child(Input::new(&input))
                .cancel_text(t!("dialog.cancel"))
                .ok_text(t!("dialog.ok"))
                .on_ok(move |_, _, cx| {
                    let name = input.read(cx).value().to_string();
                    if name.is_empty() {
                        return false;
                    }
                    entity.update(cx, |deck, cx| deck.create(kind, parent.clone(), name, cx));
                    true
                })
        });
        cx.notify();
    }
    fn create(&mut self, kind: Create, parent: PathBuf, name: String, cx: &mut Context<Self>) {
        match kind {
            Create::Group => {
                self.update_places(cx, |places| places.pin_in_group(name, parent));
                return;
            }
            Create::File | Create::Folder => {
                let to = match files::child_path(&parent, &name) {
                    Ok(to) => to,
                    Err(e) => {
                        self.notice = e.to_string();
                        cx.notify();
                        return;
                    }
                };
                self.operation(
                    None,
                    move |changes| changes.create(to, matches!(kind, Create::Folder)),
                    cx,
                );
            }
        }
        cx.notify();
    }
}
