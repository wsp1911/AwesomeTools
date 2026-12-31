use super::*;
use crate::fonts::FontSettingsExt;
use crate::fonts::{
    BASE_SIZE, FILE_MAX, FontChoice, FontSettings, NAV_MAX, PREVIEW_MAX, PREVIEW_SIZE, UI_MAX,
};
use gpui_kit::component::{
    IndexPath, Theme,
    select::{SearchableVec, Select as Picker, SelectEvent, SelectItem, SelectState},
};

#[derive(Clone)]
struct Choice<T> {
    label: SharedString,
    value: Option<T>,
}

impl<T: Clone + PartialEq> SelectItem for Choice<T> {
    type Value = Option<T>;

    fn value(&self) -> &Self::Value {
        &self.value
    }

    fn title(&self) -> SharedString {
        self.label.clone()
    }
}

type Families = SearchableVec<Choice<String>>;
type Sizes = Vec<Choice<u8>>;

struct Field {
    label: SharedString,
    family: Entity<SelectState<Families>>,
    size: Entity<SelectState<Sizes>>,
    saved_default_size: Option<u8>,
}

impl Field {
    fn new(
        key: &'static str,
        choice: &FontChoice,
        max: u8,
        names: &[String],
        window: &mut Window,
        cx: &mut Context<FontEditor>,
    ) -> Self {
        let (default_family, default_size) = match key {
            "fonts.ui" => (t!("fonts.system"), Some(BASE_SIZE)),
            "fonts.preview" => (t!("fonts.mono"), Some(PREVIEW_SIZE)),
            _ => (t!("fonts.inherit"), None),
        };
        let mut families = vec![Choice {
            label: default_family.into(),
            value: None,
        }];
        if let Some(name) = &choice.family
            && names.binary_search(name).is_err()
        {
            families.push(Choice {
                label: t!("fonts.unavailable", name = name).into(),
                value: Some(name.clone()),
            });
        }
        families.extend(names.iter().map(|name| Choice {
            label: name.clone().into(),
            value: Some(name.clone()),
        }));
        let index = families
            .iter()
            .position(|item| item.value == choice.family)
            .unwrap_or_default();
        let family = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(families),
                Some(IndexPath::new(index)),
                window,
                cx,
            )
            .searchable(true)
        });
        let mut sizes = Vec::new();
        if default_size.is_none() {
            sizes.push(Choice {
                label: t!("fonts.inherit").into(),
                value: None,
            });
        }
        sizes.extend((10..=max).map(|n| Choice {
            label: format!("{n} px").into(),
            value: (Some(n) != default_size).then_some(n),
        }));
        let index = sizes
            .iter()
            .position(|item| item.value.or(default_size) == choice.size.or(default_size))
            .or_else(|| sizes.iter().position(|item| item.value.is_none()))
            .unwrap_or_default();
        // The default row represents both an omitted size and an explicit default
        // (or a value outside the picker range). Opening Fonts must not edit it.
        let saved_default_size = choice.size.filter(|_| sizes[index].value.is_none());
        let size = cx.new(|cx| SelectState::new(sizes, Some(IndexPath::new(index)), window, cx));
        cx.subscribe(&family, |_, _, _: &SelectEvent<Families>, cx| cx.notify())
            .detach();
        cx.subscribe(&size, |_, _, _: &SelectEvent<Sizes>, cx| cx.notify())
            .detach();
        Self {
            label: t!(key).into(),
            family,
            size,
            saved_default_size,
        }
    }

    fn choice(&self, cx: &App) -> FontChoice {
        FontChoice {
            family: self.family.read(cx).selected_value().cloned().flatten(),
            size: self
                .size
                .read(cx)
                .selected_value()
                .copied()
                .flatten()
                .or(self.saved_default_size),
        }
    }

    fn render(&self, colors: Palette) -> Div {
        row()
            .gap(px(10.))
            .child(
                text(self.label.clone(), 13., colors.ink)
                    .w(px(110.))
                    .flex_shrink_0(),
            )
            .child(
                div().flex_1().min_w_0().child(
                    Picker::new(&self.family)
                        .small()
                        .accessibility_label(self.label.clone())
                        .search_placeholder(t!("fonts.search"))
                        .highlight_matches(true)
                        .menu_max_h(px(230.)),
                ),
            )
            .child(
                div().w(px(142.)).flex_shrink_0().child(
                    Picker::new(&self.size)
                        .small()
                        .accessibility_label(t!("fonts.size", group = self.label))
                        .menu_max_h(px(208.)),
                ),
            )
    }
}

pub(super) struct FontEditor {
    colors: Palette,
    initial: FontSettings,
    names: Vec<String>,
    fields: Option<[Field; 4]>,
}

impl FontEditor {
    pub(super) fn new(deck: &Deck) -> Self {
        Self {
            colors: deck.appearance.palette,
            initial: deck.settings.fonts.clone(),
            names: Vec::new(),
            fields: None,
        }
    }

    pub(super) fn settings(&self, cx: &App) -> FontSettings {
        let Some([ui, navigation, files, preview]) = &self.fields else {
            return self.initial.clone();
        };
        FontSettings {
            ui: ui.choice(cx),
            navigation: navigation.choice(cx),
            files: files.choice(cx),
            preview: preview.choice(cx),
        }
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for field in self.fields.iter().flatten() {
            field
                .family
                .update(cx, |s, cx| s.set_selected_value(&None, window, cx));
            field
                .size
                .update(cx, |s, cx| s.set_selected_value(&None, window, cx));
        }
        cx.notify();
    }
}

impl Render for FontEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Enumerate installed families only when the font page is first shown.
        if self.fields.is_none() {
            self.names = cx.text_system().all_font_names();
            let initial = &self.initial;
            self.fields = Some(
                [
                    ("fonts.ui", &initial.ui, UI_MAX),
                    ("fonts.navigation", &initial.navigation, NAV_MAX),
                    ("fonts.files", &initial.files, FILE_MAX),
                    ("fonts.preview", &initial.preview, PREVIEW_MAX),
                ]
                .map(|(key, value, max)| Field::new(key, value, max, &self.names, window, cx)),
            );
        }
        let fonts = self
            .settings(cx)
            .resolve(&self.names, Theme::global(cx).mono_font_family.clone());
        let c = self.colors;
        column()
            .gap(px(7.))
            .children(self.fields.iter().flatten().map(|field| field.render(c)))
            .child(
                row()
                    .justify_between()
                    .child(
                        fonts
                            .ui
                            .label(t!("fonts.sample_ui"), 13., c.ink)
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        Button::new("reset-fonts")
                            .small()
                            .ghost()
                            .label(t!("settings.reset"))
                            .on_click(
                                cx.listener(|editor, _, window, cx| editor.reset(window, cx)),
                            ),
                    ),
            )
            .child(
                column()
                    .rounded(px(6.))
                    .bg(c.canvas)
                    .px(px(12.))
                    .py(px(6.))
                    .gap(px(2.))
                    .child(
                        row()
                            .gap(px(6.))
                            .child(glyph("folder", 14., c.folder))
                            .child(fonts.navigation.label(
                                t!("fonts.sample_path"),
                                13.,
                                c.secondary,
                            )),
                    )
                    .child(
                        row()
                            .gap(px(6.))
                            .child(glyph("file-text", 14., c.secondary))
                            .child(fonts.files.label("README.md", 13., c.ink).flex_1())
                            .child(fonts.files.label("12 KB", 11., c.secondary)),
                    )
                    .child(
                        div()
                            .font_family(fonts.preview.family)
                            .text_size(px(f32::from(fonts.preview.size)))
                            .text_color(c.secondary)
                            .line_height(px(f32::from(fonts.preview.size) * 1.3))
                            .child(t!("fonts.sample_text").into_owned()),
                    ),
            )
    }
}
