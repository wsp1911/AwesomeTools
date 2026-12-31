use super::*;
use cpui::{FileDialog, FontSet, FontSpec, FontStack, IconName as Icon};
#[cfg(target_os = "macos")]
use filedeck_core::macos::defaults::{self, Choice, Role};
use filedeck_core::{
    config::Language,
    fonts::*,
    search::SearchThreads,
    theme::{BackgroundImage, Colors, ThemeChoice, UiStyle},
};
use std::sync::LazyLock;

pub fn fonts(s: &Settings) -> FontSet {
    let mut set = FontSet::default();
    let names = |f: &FontChoice| {
        f.family
            .iter()
            .filter(|n| FAMILIES.binary_search(n).is_ok())
            .cloned()
            .map(FontSpec::Name)
            .collect::<Vec<_>>()
    };
    set.ui.splice(..0, names(&s.fonts.ui));
    set.mono.splice(..0, names(&s.fonts.preview));
    let stack = |f: &FontChoice| {
        let mut v = names(f);
        v.extend(set.ui.clone());
        FontStack::proportional(v)
    };
    set.stacks = vec![stack(&s.fonts.navigation), stack(&s.fonts.files)];
    set
}

const PAGES: &[&[&str]] = &[
    &[
        "settings.general",
        "settings.interface",
        "settings.tabs",
        "settings.language",
        "settings.new_tab_path",
    ],
    &[
        "settings.appearance",
        "theme.style",
        "theme.classic",
        "theme.modern",
        "theme.mist",
        "theme.title",
        "theme.mint",
        "theme.midnight",
        "theme.paper",
        "theme.glacier",
        "theme.custom",
        "theme.background_image",
        "theme.opacity",
        "theme.background",
        "theme.text",
        "theme.accent",
        "theme.folder",
    ],
    &[
        "settings.fonts",
        "fonts.ui",
        "fonts.navigation",
        "fonts.files",
        "fonts.preview",
        "fonts.system",
        "fonts.mono",
        "fonts.inherit",
    ],
    &[
        "settings.sidebar",
        "sidebar.drives",
        "sidebar.frequent",
        "sidebar.recent",
        "sidebar.tags",
    ],
    &[
        "settings.preview",
        "settings.preview_position",
        "settings.preview_bottom",
        "settings.preview_right",
    ],
    &[
        "settings.search",
        "settings.threads",
        #[cfg(target_os = "macos")]
        "settings.spotlight",
    ],
    #[cfg(target_os = "macos")]
    &[
        "settings.integration",
        "settings.open_folders",
        "settings.show_files",
    ],
];

static FAMILIES: LazyLock<Vec<String>> = LazyLock::new(|| {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let mut names: Vec<_> = db
        .faces()
        .filter_map(|f| f.families.first().map(|v| v.0.clone()))
        .collect();
    names.sort();
    names.dedup();
    names
});
pub struct Editor {
    draft: Settings,
    filter: String,
    tab: usize,
    path: String,
    colors: [String; 4],
    #[cfg(target_os = "macos")]
    roles: Vec<Choice>,
    image: Option<(PathBuf, cpui::Bitmap)>,
    sample: Option<(FontSettings, cpui::Bitmap)>,
}
impl Editor {
    pub fn new(s: &Settings, tab: usize) -> Self {
        let colors = s.appearance.custom;
        Self {
            draft: s.clone(),
            tab,
            filter: String::new(),
            path: s.path_text().into(),
            colors: [colors.background, colors.text, colors.accent, colors.folder]
                .map(String::from),
            #[cfg(target_os = "macos")]
            roles: if defaults::bundled() {
                vec![Choice::load(Role::Folders), Choice::load(Role::Viewer)]
            } else {
                vec![]
            },
            image: None,
            sample: None,
        }
    }
    fn matches(&self) -> Vec<usize> {
        let query = self.filter.trim().to_lowercase();
        PAGES
            .iter()
            .enumerate()
            .filter(|(i, keys)| {
                query.is_empty()
                    || (*i == 0 && ["english", "简体中文"].iter().any(|s| s.contains(&query)))
                    || keys.iter().any(|key| {
                        ["zh-CN", "en"].iter().any(|locale| {
                            t!(*key, locale = *locale).to_lowercase().contains(&query)
                        })
                    })
            })
            .map(|(i, _)| i)
            .collect()
    }
    pub fn draw(&mut self, ui: &mut Ui<'_>, d: &mut Deck) -> bool {
        let c = view::Palette::new(&d.settings);
        ui.row().w_fill().h(404).children(|ui| {
            let mut matches = vec![];
            ui.column()
                .w(200)
                .h_fill()
                .px(10)
                .py(12)
                .gap(6)
                .bg(c.rail)
                .children(|ui| {
                    let field = ui
                        .text_input(&mut self.filter)
                        .icon(Icon::Search)
                        .placeholder(t!("settings.filter"))
                        .w_fill()
                        .response();
                    matches = self.matches();
                    if !matches.contains(&self.tab)
                        && let Some(i) = matches.first()
                    {
                        self.tab = *i;
                    }
                    if field.submitted() && !matches.is_empty() {
                        self.filter.clear();
                        ui.clear_focus();
                    }
                    for &i in &matches {
                        let icon = [
                            Icon::Settings,
                            Icon::Palette,
                            Icon::Type,
                            Icon::Sidebar,
                            Icon::Eye,
                            Icon::Search,
                            Icon::Plug,
                        ][i];
                        let (_, row) = ui
                            .row()
                            .w_fill()
                            .h(32)
                            .gap(9)
                            .px(9)
                            .items_center()
                            .rounded(6)
                            .bg(if self.tab == i { c.focused } else { c.rail })
                            .hover(|s| s.bg(c.retained))
                            .children_with_response(|ui| {
                                ui.icon(icon);
                                ui.text(t!(PAGES[i][0]));
                            });
                        if row.clicked() {
                            self.tab = i;
                            self.filter.clear();
                            ui.clear_focus();
                            ui.request_repaint();
                        }
                    }
                });
            ui.row().w(1).h_fill().bg(c.line).children(|_| {});
            if matches.is_empty() {
                ui.text(t!("settings.no_results")).muted();
                return;
            }
            ui.key(self.tab, |ui| {
                ui.column().fill().px(20).py(16).gap(12).children(|ui| {
                    ui.row().w_fill().items_center().gap(6).children(|ui| {
                        ui.text(t!("settings.title")).text_size(14).muted();
                        ui.icon(Icon::ChevronRight).size(14).text_color(c.muted);
                        ui.text(t!(PAGES[self.tab][0])).text_size(14).font_medium();
                    });
                    let (_, page) = ui.scroll().fill().children_with_response(|ui| {
                        ui.column().w_fill().gap(12).children(|ui| match self.tab {
                            0 => {
                                ui.text(t!("settings.language"));
                                let languages = Language::ALL.map(|l| (l, l.native_name()));
                                ui.select(&mut self.draft.language, &languages).w(200);
                                ui.text(t!("settings.new_tab_path"));
                                ui.row().w_fill().gap(6).children(|ui| {
                                    ui.text_input(&mut self.path).w_fill();
                                    if ui.button(t!("settings.reset")).clicked() {
                                        self.path = config::HOME.into();
                                    }
                                });
                                ui.text(t!("settings.path_hint")).muted().w_fill();
                            }
                            1 => self.appearance(ui, d),
                            2 => self.fonts(ui),
                            3 => {
                                for toggle in [
                                    Toggle::Drives,
                                    Toggle::Frequent,
                                    Toggle::Recent,
                                    Toggle::Tags,
                                ] {
                                    self.toggle(ui, toggle);
                                }
                            }
                            4 => {
                                ui.text(t!("settings.preview_position"));
                                let choices = [
                                    (PreviewPosition::Bottom, t!("settings.preview_bottom")),
                                    (PreviewPosition::Right, t!("settings.preview_right")),
                                ];
                                ui.select(&mut self.draft.preview_position, &choices).w(198);
                            }
                            5 => {
                                ui.row().w_fill().items_center().children(|ui| {
                                    ui.text(t!("settings.threads")).w_fill();
                                    let mut n = self.draft.search_threads.get();
                                    ui.number_input(&mut n, 1..=SearchThreads::MAX).w(120);
                                    if let Some(n) = SearchThreads::new(n) {
                                        self.draft.search_threads = n;
                                    }
                                });
                                ui.text(t!("settings.threads_hint", max = SearchThreads::MAX))
                                    .w_fill()
                                    .muted();
                                #[cfg(target_os = "macos")]
                                self.toggle(ui, Toggle::Spotlight);
                            }
                            #[cfg(target_os = "macos")]
                            6 => {
                                if self.roles.is_empty() {
                                    ui.text(t!("settings.integration_bundle")).muted().w_fill();
                                }
                                for role in &self.roles {
                                    let mut value = role.enabled.get();
                                    ui.switch(&mut value, t!(role.role.key()))
                                        .disabled(role.error().is_some());
                                    role.enabled.set(value);
                                    if let Some(error) = role.error() {
                                        ui.text(error).muted().w_fill();
                                    }
                                }
                                ui.text(t!("settings.integration_hint")).muted().w_fill();
                            }
                            _ => {}
                        });
                    });
                    if d.settings_tab != self.tab || !d.settings_open {
                        d.settings_tab = self.tab;
                        d.settings_open = true;
                        ui.set_scroll_offset(&page, d.settings_scroll[self.tab]);
                    } else {
                        d.settings_scroll[self.tab] = ui.scroll_offset(&page);
                    }
                });
            });
        });
        self.draft.new_tab_path = d.settings.edited_tab_path(&self.path);
        let changed = self.draft != d.settings;
        #[cfg(target_os = "macos")]
        let changed = changed || self.roles.iter().any(Choice::changed);
        let valid = self.draft.appearance.choice != ThemeChoice::Custom || self.custom().is_some();
        ui.row().w_fill().h(1).bg(c.line).children(|_| {});
        let (cancel, save) = ui.column().w_fill().p(12).children(|ui| {
            dialogs::buttons(
                ui,
                &t!("dialog.save"),
                changed && valid && !d.changing_defaults,
            )
        });
        if save {
            let reset = d.settings.preview_position != self.draft.preview_position;
            let families = |s: &Settings| {
                [
                    &s.fonts.ui,
                    &s.fonts.navigation,
                    &s.fonts.files,
                    &s.fonts.preview,
                ]
                .map(|v| v.family.clone())
            };
            let reload_fonts = families(&d.settings) != families(&self.draft);
            if d.persist {
                if let Err(e) = d.settings.save(self.draft.clone()) {
                    d.error = Some(e.to_string());
                    return false;
                }
            } else {
                d.settings = self.draft.clone();
            }
            // Font stacks belong to the native window. Keep the workspace and replace only the window.
            if reload_fonts && d.persist {
                let mut opts = d.options().maximized(ui.window_maximized());
                if let Some((x, y)) = ui.window_position() {
                    opts = opts.position(x, y);
                }
                let key = if ui.window() == Window::MAIN {
                    Window::named("alternate")
                } else {
                    Window::MAIN
                };
                ui.open_window(key, opts);
                ui.close_window();
            }
            if reset {
                for pane in &mut d.workspace.panes {
                    pane.preview_position = None;
                }
            }
            if let Ok(path) = d.settings.tab_path() {
                d.new_tab = path;
            }
            rust_i18n::set_locale(d.settings.language.locale());
            ui.set_theme(view::Palette::new(&d.settings).window_theme());
            #[cfg(target_os = "macos")]
            if d.persist && self.roles.iter().any(Choice::changed) {
                let roles = std::mem::take(&mut self.roles);
                d.changing_defaults = true;
                d.jobs.submit(&ui.waker(), move || {
                    Event::Integration(smol::block_on(async move {
                        for role in roles {
                            role.apply().await?;
                        }
                        Ok(())
                    }))
                });
            }
            d.dirty();
        }
        save || cancel
    }
    fn toggle(&mut self, ui: &mut Ui<'_>, toggle: Toggle) {
        let mut enabled = self.draft.enabled(toggle);
        ui.switch(&mut enabled, toggle.label());
        if enabled {
            self.draft.disabled.remove(&toggle);
        } else {
            self.draft.disabled.insert(toggle);
        }
    }
    fn custom(&self) -> Option<Colors> {
        let [a, b, c, d] = self.colors.each_ref().map(|v| v.parse().ok());
        Some(Colors {
            background: a?,
            text: b?,
            accent: c?,
            folder: d?,
        })
    }
    fn appearance(&mut self, ui: &mut Ui<'_>, d: &mut Deck) {
        ui.text(t!("theme.style"));
        let styles = UiStyle::ALL.map(|s| (s, s.label()));
        ui.select(&mut self.draft.appearance.style, &styles).w(196);
        ui.text(t!("theme.title"));
        let choices = ThemeChoice::ALL.map(|s| (s, s.label()));
        ui.select(&mut self.draft.appearance.choice, &choices)
            .w(196);
        if self.draft.appearance.choice == ThemeChoice::Custom {
            for (label, value) in [
                t!("theme.background"),
                t!("theme.text"),
                t!("theme.accent"),
                t!("theme.folder"),
            ]
            .into_iter()
            .zip(&mut self.colors)
            {
                ui.row().items_center().w_fill().children(|ui| {
                    ui.text(label).w(110);
                    ui.text_input(value).w_fill();
                });
            }
            if let Some(colors) = self.custom() {
                self.draft.appearance.custom = colors;
            } else {
                ui.text(t!("theme.invalid")).muted();
            }
        }
        let c = view::Palette::new(&self.draft);
        ui.row()
            .w_fill()
            .h(42)
            .gap(8)
            .px(8)
            .items_center()
            .bg(c.canvas)
            .rounded(6)
            .children(|ui| {
                ui.icon(Icon::Folder).text_color(c.folder);
                ui.text("FileDeck").text_color(c.ink);
                ui.icon(Icon::ChevronRight).text_color(c.accent);
                ui.text("src").text_color(c.accent);
            });
        ui.text(t!("theme.background_image"));
        let bg = &mut self.draft.appearance.background_image;
        ui.row().gap(6).children(|ui| {
            if ui.button(t!("theme.choose_image")).clicked() {
                ui.show_file_dialog("wallpaper", FileDialog::open_file());
            }
            if bg.is_some() && ui.button(t!("theme.remove_image")).clicked() {
                *bg = None;
                self.image = None;
            }
        });
        if let Some(path) = ui
            .file_dialog_result("wallpaper")
            .and_then(|v| v.first())
            .cloned()
        {
            match path
                .metadata()
                .and_then(|m| filedeck_core::image_preview::load_sized(&path, m.len(), 1024))
            {
                Ok(img) => {
                    self.image = Some((path.clone(), media::bitmap(img)));
                    *bg = Some(BackgroundImage {
                        path,
                        opacity: bg
                            .as_ref()
                            .map_or(BackgroundImage::DEFAULT_OPACITY, |bg| bg.opacity),
                    });
                }
                Err(e) => d.error = Some(t!("theme.image_error", error = e).into_owned()),
            }
        }
        if let Some(bg) = bg {
            ui.text(bg.path.display()).truncate().w_fill().muted();
            ui.row().gap(8).items_center().w_fill().children(|ui| {
                ui.text(t!("theme.opacity"));
                ui.slider(&mut bg.opacity, 1..=BackgroundImage::MAX_OPACITY)
                    .w_fill();
                ui.text(format!("{}%", bg.opacity));
            });
            if let Some(img) = self
                .image
                .as_ref()
                .map(|v| &v.1)
                .or_else(|| d.state.media.wallpaper.as_ref().and_then(|v| v.1.as_ref()))
            {
                ui.row()
                    .w_fill()
                    .h(90)
                    .opacity(bg.opacity as f32 / 100.)
                    .justify_center()
                    .children(|ui| {
                        let (w, h) = img.size();
                        ui.image(img).size(90. * w as f32 / h as f32, 90);
                    });
            }
        }
    }
    fn fonts(&mut self, ui: &mut Ui<'_>) {
        let f = &mut self.draft.fonts;
        let base = f.ui.size.unwrap_or(BASE_SIZE);
        for (i, (name, choice, max)) in [
            (t!("fonts.ui"), &mut f.ui, UI_MAX),
            (t!("fonts.navigation"), &mut f.navigation, NAV_MAX),
            (t!("fonts.files"), &mut f.files, FILE_MAX),
            (t!("fonts.preview"), &mut f.preview, PREVIEW_MAX),
        ]
        .into_iter()
        .enumerate()
        {
            let default = match i {
                0 => t!("fonts.system"),
                3 => t!("fonts.mono"),
                _ => t!("fonts.inherit"),
            };
            let mut values = vec![(None, default.into_owned())];
            if let Some(family) = &choice.family
                && FAMILIES.binary_search(family).is_err()
            {
                values.push((
                    Some(family.clone()),
                    t!("fonts.unavailable", name = family).into_owned(),
                ));
            }
            values.extend(FAMILIES.iter().map(|n| (Some(n.clone()), n.clone())));
            ui.text(name).font_medium();
            ui.row().w_fill().gap(8).children(|ui| {
                ui.combobox(&mut choice.family, &values)
                    .w_fill()
                    .placeholder(t!("fonts.search"));
                let mut size = choice.size.unwrap_or(match i {
                    0 => BASE_SIZE,
                    3 => PREVIEW_SIZE,
                    _ => base,
                });
                if ui
                    .number_input(&mut size, 10..=max)
                    .w(90)
                    .response()
                    .changed()
                {
                    choice.size = Some(size);
                }
                if (1..=2).contains(&i)
                    && ui
                        .button(t!("fonts.inherit"))
                        .small()
                        .disabled(choice.size.is_none())
                        .clicked()
                {
                    choice.size = None;
                }
            });
        }
        if ui.button(t!("settings.reset")).clicked() {
            *f = FontSettings::default();
        }
        if self.sample.as_ref().is_none_or(|s| s.0 != *f) {
            self.sample = font_sample(&self.draft).map(|bmp| (self.draft.fonts.clone(), bmp));
        }
        if let Some((_, preview)) = &self.sample {
            ui.image(preview).size(520, 144);
        }
    }
}

// The four draft stacks are isolated from the live window until Save.
fn font_sample(settings: &Settings) -> Option<cpui::Bitmap> {
    struct Sample(view::Palette);
    impl App for Sample {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let c = self.0;
            ui.column().fill().bg(c.canvas).gap(5).children(|ui| {
                ui.text(t!("fonts.sample_ui")).text_size(c.ui);
                ui.text(t!("fonts.sample_path"))
                    .text_size(c.nav)
                    .font(cpui::FontKind::Custom(0));
                ui.text("README.md")
                    .text_size(c.files)
                    .font(cpui::FontKind::Custom(1));
                ui.text(t!("fonts.sample_text"))
                    .text_size(c.preview)
                    .font(cpui::FontKind::Mono);
            });
        }
    }
    let mut target = cpui::Offscreen::with_fonts(520., 144., 2., &fonts(settings)).ok()?;
    let c = view::Palette::new(settings);
    cpui::Context::new(c.theme()).frame(&mut target, &mut Sample(c));
    let snap = target.snapshot();
    let rgba: Vec<u8> = snap
        .pixels
        .iter()
        .flat_map(|px| [(px >> 16) as u8, (px >> 8) as u8, *px as u8, 255])
        .collect();
    cpui::Bitmap::from_rgba(snap.width, snap.height, rgba)
}
