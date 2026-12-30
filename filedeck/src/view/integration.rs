use super::*;
use crate::macos::defaults::{self, Choice, Role};
use gpui_kit::component::Disableable;

pub(super) struct Integration {
    choices: [Choice; 2],
    disabled: Option<&'static str>,
}

impl Integration {
    pub fn load(busy: bool) -> Self {
        let disabled = if busy {
            Some("settings.integration_busy")
        } else if !defaults::bundled() {
            Some("settings.integration_bundle")
        } else {
            None
        };
        Self {
            choices: [Role::Folders, Role::Viewer].map(Choice::load),
            disabled,
        }
    }

    pub fn section(self: &Rc<Self>, group: Div, colors: Palette) -> Div {
        let mut group = group;
        for (i, choice) in self.choices.iter().enumerate() {
            let draft = self.clone();
            let key = choice.role.key();
            if i > 0 {
                group = group.child(settings::divider(colors));
            }
            group = group.child(settings::switch_row(
                t!(key),
                Switch::new(key)
                    .small()
                    .checked(choice.enabled.get())
                    .disabled(self.disabled.is_some() || choice.error().is_some())
                    .on_change(move |on, window, _| {
                        draft.choices[i].enabled.set(*on);
                        window.refresh();
                    }),
                colors,
            ));
            if let Some(error) = choice.error() {
                group = group.child(text(error.to_owned(), 12., colors.error));
            }
        }
        group.child(
            div()
                .text_size(rems(12. / 16.))
                .text_color(colors.muted)
                .child(SharedString::from(t!(self
                    .disabled
                    .unwrap_or("settings.integration_hint")))),
        )
    }

    pub fn changed(&self) -> bool {
        self.disabled.is_none() && self.choices.iter().any(Choice::changed)
    }

    pub fn save(self: &Rc<Self>, deck: &mut Deck, cx: &mut Context<Deck>) {
        if deck.changing_defaults || !self.changed() {
            return;
        }
        deck.changing_defaults = true;
        let draft = self.clone();
        cx.spawn(async move |this, cx| {
            let mut errors = Vec::new();
            for choice in &draft.choices {
                if let Err(error) = choice.apply().await {
                    errors.push(format!("{} · {error}", t!(choice.role.key())));
                }
            }
            let _ = this.update(cx, |deck, cx| {
                deck.changing_defaults = false;
                deck.notice = if errors.is_empty() {
                    t!("settings.integration_done").into_owned()
                } else {
                    errors.join("\n")
                };
                cx.notify();
            });
        })
        .detach();
    }
}
