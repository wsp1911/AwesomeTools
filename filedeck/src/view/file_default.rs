use super::*;
use crate::open_with::{
    AppId,
    defaults::{Change, FileDefaults},
};
use gpui_kit::component::{
    IndexPath,
    dialog::DialogFooter,
    notification::Notification,
    select::{Select as AppSelect, SelectEvent, SelectItem, SelectState},
};

use super::open_with::ApplicationItem;
impl SelectItem for ApplicationItem {
    type Value = AppId;

    fn value(&self) -> &AppId {
        &self.id
    }

    fn title(&self) -> SharedString {
        self.name.clone().into()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(open_with::application_row(self).into_any_element())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        open_with::application_row(self)
    }
}

impl Deck {
    pub(super) fn choose_file_default(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.changing_defaults {
            self.notice = t!("file_default.busy").into_owned();
            cx.notify();
            return;
        }
        let work = cx.background_spawn(async move { FileDefaults::load(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |deck, window, cx| match result {
                Ok(defaults) => deck.default_dialog(defaults, window, cx),
                Err(error) => {
                    deck.notice = error.to_string();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn default_dialog(&self, defaults: FileDefaults, window: &mut Window, cx: &mut Context<Self>) {
        let apps = &defaults.apps;
        let initial = apps.default.as_ref().map(|_| IndexPath::default());
        let items = apps
            .default
            .iter()
            .chain(&apps.others)
            .cloned()
            .map(ApplicationItem::from)
            .collect::<Vec<_>>();
        let selection = cx.new(|cx| SelectState::new(items, initial, window, cx));
        cx.subscribe_in(
            &selection,
            window,
            |_, _, _: &SelectEvent<Vec<ApplicationItem>>, window, _| window.refresh(),
        )
        .detach();
        let current = apps
            .default
            .as_ref()
            .map(|app| app.name.clone())
            .unwrap_or_else(|| t!("file_default.none").into_owned());
        let owner = cx.entity();
        let colors = self.appearance.palette;
        window.open_alert_dialog(cx, move |dialog, _, cx| {
            let change = selection
                .read(cx)
                .selected_value()
                .and_then(|id| defaults.change(id));
            let disabled = change.is_none();
            let owner = owner.clone();
            let confirm = move |window: &mut Window, cx: &mut App| {
                let Some(change) = change.clone() else {
                    return false;
                };
                owner.update(cx, |deck, cx| {
                    deck.apply_file_default(change, true, window, cx)
                })
            };
            let on_ok = confirm.clone();
            dialog
                .entrance(DialogEntrance::None)
                .width(px(440.))
                .title(SharedString::from(t!(
                    "file_default.title",
                    kind = defaults.label
                )))
                .description(SharedString::from(t!(
                    "file_default.current",
                    app = current
                )))
                .child(
                    div().h(px(32.)).flex_shrink_0().child(
                        AppSelect::new(&selection)
                            .accessibility_label(t!("file_default.choose"))
                            .placeholder(t!("file_default.choose"))
                            .menu_max_h(px(220.)),
                    ),
                )
                .child(
                    div()
                        .mt(px(8.))
                        .text_size(rems(13. / 16.))
                        .text_color(colors.muted)
                        .child(SharedString::from(t!("file_default.scope"))),
                )
                .on_ok(move |_, window, cx| on_ok(window, cx))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel")
                                .label(t!("dialog.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("set-default")
                                .primary()
                                .label(t!("file_default.set"))
                                .disabled(disabled)
                                .on_click(move |_, window, cx| {
                                    if confirm(window, cx) {
                                        window.close_dialog(cx);
                                    }
                                }),
                        ),
                )
        });
    }

    fn apply_file_default(
        &mut self,
        change: Change,
        offer_undo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.changing_defaults {
            self.notice = t!("file_default.busy").into_owned();
            cx.notify();
            return false;
        }
        self.changing_defaults = true;
        cx.spawn_in(window, async move |this, cx| {
            let result = change.apply().await;
            let _ = this.update_in(cx, |deck, window, cx| {
                deck.changing_defaults = false;
                let mut note = match result {
                    Ok(()) => Notification::success(change.message())
                        .id1::<Change>(SharedString::from(change.kind.clone())),
                    Err(error) => {
                        window.push_notification(Notification::error(error.to_string()), cx);
                        return;
                    }
                };
                if offer_undo && let Some(undo) = change.undo() {
                    let owner = cx.entity().downgrade();
                    note = note.action(move |_, _, cx| {
                        let owner = owner.clone();
                        let undo = undo.clone();
                        Button::new("undo-default")
                            .label(t!("file_default.undo"))
                            .on_click(cx.listener(move |note, _, window, cx| {
                                let started = owner.update(cx, |deck, cx| {
                                    deck.apply_file_default(undo.clone(), false, window, cx)
                                });
                                if matches!(started, Ok(true)) {
                                    note.dismiss(window, cx);
                                }
                            }))
                    });
                }
                window.push_notification(note, cx);
            });
        })
        .detach();
        true
    }
}
