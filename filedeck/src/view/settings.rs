use super::*;
use crate::{
    config::{Language, PreviewHandleOpacity, Settings},
    search::SearchThreads,
    theme_editor::{ThemeEditor, opacity_slider},
    wallpaper::Wallpaper,
};
use gpui_kit::component::{
    input::{Enter, InputEvent, NumberInput},
    slider::SliderState,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    General,
    Appearance,
    Fonts,
    Sidebar,
    Preview,
    Search,
    #[cfg(target_os = "macos")]
    Integration,
}

impl Category {
    const ALL: &'static [Self] = &[
        Self::General,
        Self::Appearance,
        Self::Fonts,
        Self::Sidebar,
        Self::Preview,
        Self::Search,
        #[cfg(target_os = "macos")]
        Self::Integration,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::General => "settings.general",
            Self::Appearance => "settings.appearance",
            Self::Fonts => "settings.fonts",
            Self::Sidebar => "settings.sidebar",
            Self::Preview => "settings.preview",
            Self::Search => "settings.search",
            #[cfg(target_os = "macos")]
            Self::Integration => "settings.integration",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::General => "sliders-horizontal",
            Self::Appearance => "palette",
            Self::Fonts => "type",
            Self::Sidebar => "panel-left",
            Self::Preview => "eye",
            Self::Search => "search",
            #[cfg(target_os = "macos")]
            Self::Integration => "plug",
        }
    }

    fn keywords(self) -> &'static [&'static str] {
        match self {
            Self::General => &[
                "settings.language",
                "settings.tabs",
                "settings.new_tab_path",
                "settings.path_hint",
            ],
            Self::Appearance => &[
                "theme.title",
                "theme.mint",
                "theme.midnight",
                "theme.paper",
                "theme.glacier",
                "theme.custom",
                "theme.background",
                "theme.text",
                "theme.accent",
                "theme.folder",
                "theme.background_image",
                "theme.opacity",
                "theme.choose_image",
                "theme.remove_image",
            ],
            Self::Fonts => &[
                "fonts.ui",
                "fonts.navigation",
                "fonts.files",
                "fonts.preview",
                "fonts.system",
                "fonts.mono",
                "fonts.size_label",
            ],
            Self::Sidebar => &[
                "sidebar.drives",
                "sidebar.frequent",
                "sidebar.recent",
                "sidebar.tags",
            ],
            Self::Preview => &[
                "settings.preview_position",
                "settings.preview_bottom",
                "settings.preview_right",
                "settings.handle_opacity",
            ],
            Self::Search => &[
                "settings.threads",
                "settings.threads_hint",
                #[cfg(target_os = "macos")]
                "settings.spotlight",
            ],
            #[cfg(target_os = "macos")]
            Self::Integration => &[
                "settings.open_folders",
                "settings.show_files",
                "settings.integration_hint",
            ],
        }
    }

    fn matching(query: &str) -> Vec<Self> {
        let query = query.trim().to_lowercase();
        Self::ALL
            .iter()
            .copied()
            .filter(|category| {
                query.is_empty()
                    || (*category == Self::General
                        && Language::ALL
                            .iter()
                            .any(|lang| lang.native_name().to_lowercase().contains(&query)))
                    || std::iter::once(category.title())
                        .chain(category.keywords().iter().copied())
                        .any(|key| {
                            ["zh-CN", "en"].iter().any(|locale| {
                                t!(key, locale = *locale).to_lowercase().contains(&query)
                            })
                        })
            })
            .collect()
    }
}

struct SettingsDialog {
    colors: Palette,
    filter: Entity<InputState>,
    selected: Category,
    path: Entity<InputState>,
    threads: Entity<InputState>,
    theme: Entity<ThemeEditor>,
    fonts: Entity<font_editor::FontEditor>,
    preview_position: PreviewPosition,
    handle_opacity: Entity<SliderState>,
    language: Language,
    disabled: BTreeSet<Toggle>,
    #[cfg(target_os = "macos")]
    integration: Rc<integration::Integration>,
    error: Option<String>,
}

impl Deck {
    pub(super) fn open_settings(&self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(|cx| SettingsDialog::new(self, window, cx));
        let owner = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let body = view.clone();
            let save = view.clone();
            let deck = owner.clone();
            let restore = owner.clone();
            dialog
                .entrance(DialogEntrance::None)
                .confirm()
                .centered()
                .width(px(800.))
                .pt_0()
                .pb(px(12.))
                .gap(px(12.))
                .ok_text(t!("dialog.save"))
                .cancel_text(t!("dialog.cancel"))
                .content(move |content, _, _| content.p_0().child(body.clone()))
                .on_close(move |_, window, cx| {
                    // End the live preview with the saved value, including on cancel.
                    let deck = restore.read(cx);
                    let saved = deck.settings.preview_handle_opacity.percent();
                    let slider = deck.preview_handle_opacity.clone();
                    slider.update(cx, |state, cx| state.set_value(saved, window, cx));
                })
                .on_ok(move |_, window, cx| {
                    save.update(cx, |view, cx| view.save(&deck, window, cx))
                })
        });
    }
}

impl SettingsDialog {
    fn new(deck: &Deck, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(t!("settings.filter")));
        cx.subscribe(&filter, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let path = cx.new(|cx| {
            let mut input = InputState::new(window, cx);
            input.set_value(deck.settings.path_text().to_owned(), window, cx);
            input
        });
        let threads = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .min(1.)
                .max(f64::from(SearchThreads::MAX))
                .step(1.)
                .validate(|value, _| value.bytes().all(|b| b.is_ascii_digit()));
            input.set_value(deck.settings.search_threads.get().to_string(), window, cx);
            input
        });
        for field in [&path, &threads] {
            cx.subscribe(field, |view, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) && view.error.take().is_some() {
                    cx.notify();
                }
            })
            .detach();
        }
        let theme = cx.new(|cx| {
            ThemeEditor::new(
                deck.settings.appearance.clone(),
                deck.wallpaper.clone(),
                deck.panes[deck.focused].tab().location.label(),
                window,
                cx,
            )
        });
        Self {
            colors: deck.palette,
            filter,
            selected: Category::General,
            path,
            threads,
            theme,
            fonts: cx.new(|_| font_editor::FontEditor::new(deck)),
            preview_position: deck.settings.preview_position,
            handle_opacity: deck.preview_handle_opacity.clone(),
            language: deck.settings.language,
            disabled: deck.settings.disabled.clone(),
            #[cfg(target_os = "macos")]
            integration: Rc::new(integration::Integration::load(deck.changing_defaults)),
            error: None,
        }
    }

    fn show_category(&mut self, category: Category, window: &mut Window, cx: &mut Context<Self>) {
        self.filter
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.selected = category;
        cx.notify();
    }

    fn reveal_error(&mut self, category: Category, window: &mut Window, cx: &mut Context<Self>) {
        self.show_category(category, window, cx);
        // The field may have been filtered out of the previous frame.
        let field = match category {
            Category::General => Some(&self.path),
            Category::Search => Some(&self.threads),
            _ => None,
        };
        if let Some(field) = field {
            let focus = field.focus_handle(cx);
            window.on_next_frame(move |window, cx| focus.focus(window, cx));
        }
        self.error = None;
    }

    fn save(&mut self, owner: &Entity<Deck>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(search_threads) = self
            .threads
            .read(cx)
            .value()
            .parse()
            .ok()
            .and_then(SearchThreads::new)
        else {
            self.reveal_error(Category::Search, window, cx);
            self.error =
                Some(t!("settings.threads_invalid", max = SearchThreads::MAX).into_owned());
            return false;
        };
        let Some(appearance) = self.theme.read(cx).appearance(cx) else {
            self.reveal_error(Category::Appearance, window, cx);
            return false;
        };
        let draft = Settings {
            new_tab_path: Some(self.path.read(cx).value().to_string()),
            disabled: self.disabled.clone(),
            language: self.language,
            preview_position: self.preview_position,
            preview_handle_opacity: PreviewHandleOpacity::new(
                self.handle_opacity.read(cx).value().start().round() as u8,
            )
            .unwrap_or_default(),
            search_threads,
            appearance,
            fonts: self.fonts.read(cx).settings(cx),
        };
        if let Err(error) = draft.tab_path() {
            self.reveal_error(Category::General, window, cx);
            self.error = Some(error.to_string());
            return false;
        }
        let result = owner.update(cx, |deck, cx| {
            let drives_visible = deck.settings.enabled(Toggle::Drives);
            let previous = deck.settings.appearance.clone();
            let previous_fonts = deck.settings.fonts.clone();
            deck.settings.save(draft)?;
            deck.wallpaper = Wallpaper::for_settings(
                deck.settings.appearance.background_image.as_ref(),
                self.theme.read(cx).wallpaper.clone(),
                cx,
            );
            let theme_changed = previous.choice != deck.settings.appearance.choice
                || previous.custom != deck.settings.appearance.custom;
            if theme_changed {
                deck.palette = deck.settings.appearance.palette();
                deck.palette.apply(cx);
            }
            if theme_changed || previous_fonts != deck.settings.fonts {
                deck.apply_fonts(cx);
            }
            deck.settings.language.apply();
            #[cfg(target_os = "macos")]
            self.integration.save(deck, cx);
            window.refresh();
            if !drives_visible && deck.settings.enabled(Toggle::Drives) {
                deck.refresh_drives(cx);
            }
            cx.notify();
            Ok::<_, std::io::Error>(())
        });
        if let Err(error) = result {
            self.error = Some(error.to_string());
            cx.notify();
            return false;
        }
        true
    }

    fn group(&self) -> Div {
        column()
            .flex_shrink_0()
            .rounded(px(10.))
            .bg(self.colors.rail)
            .px(px(14.))
            .py(px(12.))
            .gap(px(12.))
    }

    fn label(&self, key: &'static str) -> Div {
        text(t!(key), 13., self.colors.ink).font_weight(FontWeight::MEDIUM)
    }

    fn general(&self, cx: &Context<Self>) -> Div {
        let languages = RadioGroup::horizontal("language")
            .flex_none()
            .children(Language::ALL.map(Language::native_name))
            .selected_index(Language::ALL.iter().position(|lang| *lang == self.language))
            .on_change(cx.listener(|view, index, _, cx| {
                view.language = Language::ALL[*index];
                cx.notify();
            }));
        column()
            .gap(px(20.))
            .child(
                column()
                    .gap(px(6.))
                    .child(text(t!("settings.interface"), 12., self.colors.muted))
                    .child(
                        self.group().child(
                            row()
                                .justify_between()
                                .child(self.label("settings.language"))
                                .child(languages),
                        ),
                    ),
            )
            .child(
                column()
                    .gap(px(6.))
                    .child(text(t!("settings.tabs"), 12., self.colors.muted))
                    .child(
                        self.group()
                            .gap(px(8.))
                            .child(
                                row()
                                    .justify_between()
                                    .child(self.label("settings.new_tab_path"))
                                    .child(reset(
                                        "reset-new-tab-path",
                                        &self.path,
                                        crate::config::HOME.into(),
                                    )),
                            )
                            .child(Input::new(&self.path).aria_label(t!("settings.new_tab_path")))
                            .child(hint(t!("settings.path_hint"), self.colors.muted)),
                    ),
            )
    }

    fn preview(&self, cx: &Context<Self>) -> Div {
        let positions = [PreviewPosition::Bottom, PreviewPosition::Right];
        let percent = self.handle_opacity.read(cx).value().start();
        self.group()
            .child(
                row()
                    .justify_between()
                    .child(self.label("settings.preview_position"))
                    .child(
                        RadioGroup::horizontal("preview-position")
                            .flex_none()
                            .children(
                                [t!("settings.preview_bottom"), t!("settings.preview_right")]
                                    .map(SharedString::from),
                            )
                            .selected_index(
                                positions
                                    .iter()
                                    .position(|pos| *pos == self.preview_position),
                            )
                            .on_change(cx.listener(move |view, index, _, cx| {
                                view.preview_position = positions[*index];
                                cx.notify();
                            })),
                    ),
            )
            .child(divider(self.colors))
            .child(
                row()
                    .gap(px(12.))
                    .child(self.label("settings.handle_opacity"))
                    .child(opacity_slider(
                        &self.handle_opacity,
                        t!("settings.handle_opacity").into(),
                        cx,
                    ))
                    .child(
                        text(format!("{percent:.0}%"), 12., self.colors.ink)
                            .w(px(36.))
                            .text_right(),
                    ),
            )
    }

    fn toggle(&self, option: Toggle, cx: &Context<Self>) -> Div {
        let switch = Switch::new(option.key())
            .small()
            .checked(!self.disabled.contains(&option))
            .on_change(cx.listener(move |view, on, _, cx| {
                if *on {
                    view.disabled.remove(&option);
                } else {
                    view.disabled.insert(option);
                }
                cx.notify();
            }));
        switch_row(option.label(), switch, self.colors)
    }

    fn search(&self, _cx: &Context<Self>) -> Div {
        let group = self
            .group()
            .child(
                row()
                    .gap(px(8.))
                    .child(self.label("settings.threads").flex_1())
                    .child(
                        row().w(px(112.)).child(
                            NumberInput::new(&self.threads)
                                .small()
                                .accessibility_label(t!("settings.threads")),
                        ),
                    )
                    .child(reset(
                        "reset-search-threads",
                        &self.threads,
                        SearchThreads::default().get().to_string(),
                    )),
            )
            .child(hint(
                t!("settings.threads_hint", max = SearchThreads::MAX),
                self.colors.muted,
            ));
        #[cfg(target_os = "macos")]
        let group = group
            .child(divider(self.colors))
            .child(self.toggle(Toggle::Spotlight, _cx));
        group
    }

    fn page(&self, category: Category, cx: &Context<Self>) -> Div {
        match category {
            Category::General => self.general(cx),
            Category::Appearance => self.group().child(self.theme.clone()),
            Category::Fonts => self.group().py(px(8.)).child(self.fonts.clone()),
            Category::Sidebar => self
                .group()
                .child(self.toggle(Toggle::Drives, cx))
                .child(divider(self.colors))
                .child(self.toggle(Toggle::Frequent, cx))
                .child(divider(self.colors))
                .child(self.toggle(Toggle::Recent, cx))
                .child(divider(self.colors))
                .child(self.toggle(Toggle::Tags, cx)),
            Category::Preview => self.preview(cx),
            Category::Search => self.search(cx),
            #[cfg(target_os = "macos")]
            Category::Integration => self.integration.section(self.group(), self.colors),
        }
    }

    fn navigation(&self, items: &[Category], active: Option<Category>, cx: &Context<Self>) -> Div {
        let colors = self.colors;
        column()
            .w(px(200.))
            .flex_shrink_0()
            .bg(colors.rail)
            .rounded_tl(px(8.))
            .border_r_1()
            .border_color(colors.line)
            .px(px(10.))
            .py(px(12.))
            .gap(px(10.))
            .child(
                div()
                    // Consume Enter here before it can confirm the entire dialog.
                    .on_action(cx.listener(move |view, _: &Enter, window, cx| {
                        if let Some(category) = active
                            && !view.filter.read(cx).value().is_empty()
                        {
                            view.show_category(category, window, cx);
                        }
                    }))
                    .child(
                        Input::new(&self.filter)
                            .prefix(glyph("search", 16., colors.muted))
                            .aria_label(t!("settings.filter"))
                            .cleanable(true),
                    ),
            )
            .child(column().gap(px(3.)).children(items.iter().map(|&category| {
                let selected = Some(category) == active;
                let title = t!(category.title());
                Button::new(category.title())
                    .ghost()
                    .toggled(selected)
                    .w_full()
                    .h(px(32.))
                    .px(px(8.))
                    .when(selected, |button| button.bg(colors.line))
                    .accessibility_label(title.clone())
                    .child(
                        row()
                            .w_full()
                            .gap(px(8.))
                            .child(glyph(category.icon(), 16., colors.secondary))
                            .child(text(title, 13., colors.ink)),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.selected = category;
                        cx.notify();
                    }))
            })))
    }
}

impl Render for SettingsDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors;
        let items = Category::matching(&self.filter.read(cx).value());
        let active = items
            .iter()
            .copied()
            .find(|item| *item == self.selected)
            .or_else(|| items.first().copied());
        let mut detail = column().flex_1().px(px(20.)).py(px(16.)).gap(px(20.));
        if let Some(category) = active {
            detail = detail
                .child(
                    row()
                        .gap(px(6.))
                        .flex_shrink_0()
                        .child(text(t!("settings.title"), 14., colors.muted))
                        .child(glyph("chevron-right", 14., colors.muted))
                        .child(
                            text(t!(category.title()), 14., colors.ink)
                                .font_weight(FontWeight::MEDIUM),
                        ),
                )
                .child(
                    column()
                        .id(category.title())
                        .flex_1()
                        .overflow_y_scrollbar()
                        .child(self.page(category, cx).flex_shrink_0()),
                );
        } else {
            detail = detail
                .items_center()
                .justify_center()
                .gap(px(12.))
                .child(glyph("search-x", 24., colors.muted))
                .child(text(t!("settings.no_results"), 14., colors.secondary));
        }
        div()
            .flex()
            .w_full()
            .h(px(404.))
            .border_b_1()
            .border_color(colors.line)
            .child(self.navigation(&items, active, cx))
            .child(detail.when_some(self.error.clone(), |s, message| {
                s.child(hint(message, colors.error))
            }))
    }
}

fn reset(id: &'static str, field: &Entity<InputState>, value: String) -> Button {
    let field = field.clone();
    Button::new(id)
        .ghost()
        .small()
        .label(t!("settings.reset"))
        .on_click(move |_, w, cx| {
            field.update(cx, |input, cx| input.replace_all(value.clone(), w, cx))
        })
}

fn hint(value: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .text_size(rems(12. / 16.))
        .text_color(color)
        .child(value.into())
}

pub(super) fn divider(colors: Palette) -> Div {
    div().h(px(1.)).flex_shrink_0().bg(colors.strip)
}

pub(super) fn switch_row(label: impl Into<SharedString>, switch: Switch, colors: Palette) -> Div {
    let label = label.into();
    row()
        .gap(px(12.))
        .justify_between()
        .child(
            div()
                .text_size(rems(13. / 16.))
                .text_color(colors.ink)
                .child(label.clone()),
        )
        .child(switch.accessibility_label(label))
}

#[cfg(test)]
mod tests {
    use super::Category;

    #[test]
    fn filter_matches_titles_options_and_labels_in_both_languages() {
        assert_eq!(Category::matching("  gENeral "), [Category::General]);
        assert_eq!(Category::matching("简体中文"), [Category::General]);
        assert_eq!(Category::matching("字号"), [Category::Fonts]);
        assert_eq!(Category::matching("monospace"), [Category::Fonts]);
        assert_eq!(Category::matching("最近访问"), [Category::Sidebar]);
        assert_eq!(Category::matching("MiDNight"), [Category::Appearance]);
        assert_eq!(Category::matching("扫描线程"), [Category::Search]);
        assert_eq!(
            Category::matching("opacity"),
            [Category::Appearance, Category::Preview]
        );
        assert_eq!(
            Category::matching("不透明度"),
            [Category::Appearance, Category::Preview]
        );
    }

    #[test]
    fn filter_handles_empty_and_platform_specific_results() {
        assert_eq!(Category::matching("  "), Category::ALL);
        assert!(Category::matching("no-such-setting").is_empty());
        assert_eq!(
            !Category::matching("spotlight").is_empty(),
            cfg!(target_os = "macos")
        );
        assert_eq!(
            !Category::matching("系统集成").is_empty(),
            cfg!(target_os = "macos")
        );
    }
}
