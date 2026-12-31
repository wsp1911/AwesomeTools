use crate::{
    files,
    theme::{Appearance, BackgroundImage, Colors, ThemeChoice, UiStyle},
    view::{PANEL_GAP, PANEL_RADIUS, column, glyph, row, text},
    wallpaper::Wallpaper,
};
use gpui_kit::{
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
        radio::RadioGroup,
        slider::{Slider, SliderState},
    },
    prelude::*,
    *,
};
use rust_i18n::t;

pub struct ThemeEditor {
    draft: Appearance,
    pub wallpaper: Option<Entity<Wallpaper>>,
    opacity: Entity<SliderState>,
    picker_error: Option<String>,
    fields: [Entity<InputState>; 4],
    folder_name: String,
}

pub(crate) fn opacity_slider(state: &Entity<SliderState>, label: SharedString, cx: &App) -> Div {
    let slider_state = state.clone();
    div()
        .flex_1()
        // A fast drag may end before the slider receives its first drag move.
        .capture_any_mouse_up(move |event: &MouseUpEvent, window, cx| {
            if event.button == MouseButton::Left && cx.has_active_drag() {
                slider_state.update(cx, |slider, cx| {
                    slider.update_value_by_position(
                        Axis::Horizontal,
                        event.position,
                        false,
                        window,
                        cx,
                    );
                });
            }
        })
        .child(
            Slider::new(state)
                .bg(cx.theme().primary)
                .text_color(cx.theme().background)
                .accessibility_label(label),
        )
}

impl ThemeEditor {
    pub fn new(
        draft: Appearance,
        wallpaper: Option<Entity<Wallpaper>>,
        folder_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let colors = draft.custom;
        let fields = [colors.background, colors.text, colors.accent, colors.folder].map(|color| {
            let field = cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                input.set_value(String::from(color), window, cx);
                input
            });
            cx.subscribe(&field, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            field
        });
        let opacity = draft
            .background_image
            .as_ref()
            .map_or(BackgroundImage::DEFAULT_OPACITY, |image| image.opacity);
        let opacity = cx.new(|_| {
            SliderState::new()
                .min(1.)
                .max(f32::from(BackgroundImage::MAX_OPACITY))
                .default_value(f32::from(opacity))
        });
        Self {
            draft,
            wallpaper,
            opacity,
            picker_error: None,
            fields,
            folder_name,
        }
    }

    fn choose_image(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("theme.choose_image").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = picker.await else { return };
            let _ = this.update(cx, |editor, cx| {
                match result {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.into_iter().next() {
                            editor.picker_error = None;
                            editor.wallpaper = Some(Wallpaper::load(path, cx));
                        }
                    }
                    Ok(None) => return,
                    Err(error) => editor.picker_error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn opacity(&self, cx: &App) -> u8 {
        self.opacity.read(cx).value().start().round() as u8
    }

    pub fn appearance(&self, cx: &App) -> Option<Appearance> {
        let background_image = if let Some(image) = &self.wallpaper {
            let image = image.read(cx);
            // A missing saved image must not prevent changes to other settings.
            if !matches!(image.result, Some(Ok(_))) {
                let saved = self.draft.background_image.as_ref()?;
                if saved.path != image.path {
                    return None;
                }
            }
            Some(BackgroundImage {
                path: image.path.clone(),
                opacity: self.opacity(cx),
            })
        } else {
            None
        };
        Some(Appearance {
            style: self.draft.style,
            choice: self.draft.choice,
            custom: self.validated_colors(cx)?,
            background_image,
        })
    }

    fn validated_colors(&self, cx: &App) -> Option<Colors> {
        self.custom_colors(cx)
            .or_else(|| (self.draft.choice != ThemeChoice::Custom).then_some(self.draft.custom))
    }

    fn custom_colors(&self, cx: &App) -> Option<Colors> {
        let [background, text, accent, folder] = self
            .fields
            .each_ref()
            .map(|field| field.read(cx).value().parse().ok());
        Some(Colors {
            background: background?,
            text: text?,
            accent: accent?,
            folder: folder?,
        })
    }
}

impl Render for ThemeEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = cx.theme().foreground;
        let muted = cx.theme().muted_foreground;
        let mut editor = column()
            .gap(px(12.))
            .child(
                row()
                    .justify_between()
                    .child(text(t!("theme.style"), 13., ink).font_weight(FontWeight::MEDIUM))
                    .child(
                        RadioGroup::horizontal("ui-style")
                            .flex_none()
                            .children(UiStyle::ALL.map(|style| SharedString::from(style.label())))
                            .selected_index(
                                UiStyle::ALL
                                    .iter()
                                    .position(|style| *style == self.draft.style),
                            )
                            .on_change(cx.listener(|editor, index, _, cx| {
                                editor.draft.style = UiStyle::ALL[*index];
                                cx.notify();
                            })),
                    ),
            )
            .child(text(t!("theme.title"), 13., ink).font_weight(FontWeight::MEDIUM))
            .child(
                RadioGroup::horizontal("theme")
                    .children(ThemeChoice::ALL.map(|theme| SharedString::from(theme.label())))
                    .selected_index(
                        ThemeChoice::ALL
                            .iter()
                            .position(|choice| *choice == self.draft.choice),
                    )
                    .on_change(cx.listener(|editor, index, _, cx| {
                        editor.draft.choice = ThemeChoice::ALL[*index];
                        cx.notify();
                    })),
            );
        if self.draft.choice == ThemeChoice::Custom {
            let labels = [
                t!("theme.background"),
                t!("theme.text"),
                t!("theme.accent"),
                t!("theme.folder"),
            ];
            editor = editor.child(
                row()
                    .gap(px(8.))
                    .children(self.fields.iter().zip(labels).enumerate().map(
                        |(index, (input, label))| {
                            column()
                                .flex_1()
                                .gap(px(3.))
                                .child(text(label.clone(), 12., muted))
                                .child(
                                    Input::new(input)
                                        .small()
                                        .id(("theme-color", index))
                                        .aria_label(label),
                                )
                        },
                    )),
            );
        }
        let image = self.wallpaper.as_ref().map(|image| image.read(cx));
        let opacity = self.opacity(cx);
        let mut controls = row()
            .gap(px(8.))
            .child(text(t!("theme.background_image"), 13., ink).font_weight(FontWeight::MEDIUM))
            .child(
                text(
                    image.map(|i| files::label(&i.path)).unwrap_or_default(),
                    12.,
                    muted,
                )
                .flex_1()
                .min_w_0(),
            )
            .child(
                Button::new("choose-image")
                    .small()
                    .label(t!("theme.choose_image"))
                    .on_click(cx.listener(|editor, _, _, cx| editor.choose_image(cx))),
            );
        if image.is_some() {
            controls = controls.child(
                Button::new("remove-image")
                    .ghost()
                    .small()
                    .label(t!("theme.remove_image"))
                    .on_click(cx.listener(|editor, _, _, cx| {
                        editor.wallpaper = None;
                        editor.picker_error = None;
                        cx.notify();
                    })),
            );
        }
        editor = editor.child(controls);
        if let Some(error) = &self.picker_error {
            editor = editor.child(text(error.clone(), 12., cx.theme().danger));
        }
        if let Some(image) = image {
            editor = editor.child(match &image.result {
                None => text(t!("preview.loading"), 12., muted),
                Some(Err(error)) => div()
                    .text_size(rems(12. / 16.))
                    .text_color(cx.theme().danger)
                    .child(SharedString::from(t!("theme.image_error", error = error))),
                Some(Ok(_)) => row()
                    .gap(px(12.))
                    .child(text(t!("theme.opacity"), 12., muted))
                    .child(opacity_slider(
                        &self.opacity,
                        t!("theme.opacity").into(),
                        cx,
                    ))
                    .child(
                        text(format!("{opacity}%"), 12., ink)
                            .w(px(34.))
                            .text_right(),
                    ),
            });
        }
        match self.validated_colors(cx) {
            Some(colors) => {
                let p = crate::theme::Palette::for_appearance(&Appearance {
                    custom: colors,
                    ..self.draft.clone()
                });
                let sample = row()
                    .w_full()
                    .relative()
                    .h(px(if image.is_some() { 64. } else { 32. }))
                    .gap(px(8.))
                    .px(px(10.))
                    .when_else(
                        p.modern,
                        |s| s.rounded(PANEL_RADIUS),
                        |s| s.rounded_md().border_1().border_color(p.line),
                    )
                    .bg(p.canvas)
                    .children(image.and_then(|i| i.layer(opacity)).map(|layer| {
                        layer.when_else(p.modern, |s| s.rounded(PANEL_RADIUS), |s| s.rounded_md())
                    }))
                    .child(div().w(px(3.)).h(px(16.)).rounded_full().bg(p.accent))
                    .child(glyph("folder", 16., p.folder))
                    .child(text(self.folder_name.clone(), 13., p.ink).flex_1())
                    .child(text(t!("file.folder"), 11., p.secondary));
                editor.child(if p.modern {
                    row()
                        .bg(p.frame())
                        .rounded(PANEL_RADIUS + PANEL_GAP)
                        .p(PANEL_GAP)
                        .child(sample)
                } else {
                    sample
                })
            }
            None => editor.child(text(t!("theme.invalid"), 12., cx.theme().danger)),
        }
    }
}
