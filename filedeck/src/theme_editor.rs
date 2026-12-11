use crate::{
    theme::{Appearance, Colors, ThemeChoice},
    view::{column, glyph, row, text},
};
use gpui_kit::{
    component::{
        ActiveTheme, Sizable,
        input::{Input, InputEvent, InputState},
        radio::RadioGroup,
    },
    prelude::*,
    *,
};
use rust_i18n::t;

pub struct ThemeEditor {
    draft: Appearance,
    fields: [Entity<InputState>; 4],
    folder_name: String,
}

impl ThemeEditor {
    pub fn new(
        draft: Appearance,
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
        Self {
            draft,
            fields,
            folder_name,
        }
    }

    pub fn appearance(&self, cx: &App) -> Option<Appearance> {
        let custom = match self.custom_colors(cx) {
            Some(colors) => colors,
            None if self.draft.choice != ThemeChoice::Custom => self.draft.custom,
            None => return None,
        };
        Some(Appearance {
            custom,
            ..self.draft
        })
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
            .mb(px(10.))
            .gap(px(8.))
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
        match self.appearance(cx) {
            Some(appearance) => {
                let p = appearance.palette();
                editor.child(
                    row()
                        .w_full()
                        .h(px(32.))
                        .gap(px(8.))
                        .px(px(10.))
                        .rounded_md()
                        .border_1()
                        .border_color(p.line)
                        .bg(p.canvas)
                        .child(div().w(px(3.)).h(px(16.)).rounded_full().bg(p.accent))
                        .child(glyph("folder", 16., p.folder))
                        .child(text(self.folder_name.clone(), 13., p.ink).flex_1())
                        .child(text(t!("file.folder"), 11., p.secondary)),
                )
            }
            None => editor.child(text(t!("theme.invalid"), 12., cx.theme().danger)),
        }
    }
}
