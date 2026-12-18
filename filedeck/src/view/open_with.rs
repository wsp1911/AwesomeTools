use super::*;
use crate::open_with::{self, Application, Applications};

impl PathMenu<'_> {
    pub(super) fn open_with_menu(&self, window: &mut Window, cx: &mut App) -> PopupMenuItem {
        let owner = self.owner.clone();
        let path = self.path.to_owned();
        let submenu = PopupMenu::build(window, cx, |menu, window, cx| {
            // Submenus are built on right-click, but their elements aren't
            // rendered until the user hovers or enters with the keyboard.
            let started = Cell::new(false);
            let submenu = cx.entity().downgrade();
            let loading = PopupMenuItem::element(move |window, cx| {
                if !started.replace(true) {
                    let (submenu, owner, path) = (submenu.clone(), owner.clone(), path.clone());
                    let task = cx.background_spawn(async move {
                        let apps = open_with::applications(&path);
                        (path, apps)
                    });
                    window
                        .spawn(cx, async move |cx| {
                            let (path, apps) = task.await;
                            let _ = submenu.update_in(cx, |menu, window, cx| {
                                menu.rebuild(window, cx, |menu, _, _| {
                                    PathMenu { owner, path: &path }.application_items(menu, apps)
                                });
                            });
                        })
                        .detach();
                }
                div().child(t!("menu.loading_apps"))
            })
            .disabled(true);
            menu.min_w(px(192.))
                .max_w(px(340.))
                .max_h((window.viewport_size().height * 0.8).min(px(540.)))
                .scrollable(true)
                .item(loading)
        });
        PopupMenuItem::submenu(t!("menu.open_with"), submenu).icon(IconName::AppWindow)
    }

    fn application_items(&self, mut menu: PopupMenu, apps: Applications) -> PopupMenu {
        if let Some(default) = apps.default {
            menu = menu.item(self.application_item(default, true)).separator();
        } else if apps.others.is_empty() {
            menu = menu.label(t!("menu.no_apps"));
        }
        for app in apps.others {
            menu = menu.item(self.application_item(app, false));
        }
        let owner = self.owner.clone();
        let path = self.path.to_owned();
        menu.separator().item(
            PopupMenuItem::new(t!("menu.other_app")).on_click(move |_, _, cx| {
                let _ = owner.update(cx, |deck, cx| deck.open_with(path.clone(), None, cx));
            }),
        )
    }

    fn application_item(&self, app: Application, default: bool) -> PopupMenuItem {
        let owner = self.owner.clone();
        let path = self.path.to_owned();
        let Application { id, name, icon } = app;
        let suffix = default.then(|| t!("menu.default_app").into_owned());
        let label = format!("{name}{}", suffix.as_deref().unwrap_or_default());
        PopupMenuItem::element(move |_, _| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w(px(0.))
                .child(match &icon {
                    Some(image) => img(image.clone())
                        .size(px(16.))
                        .flex_shrink_0()
                        .into_any_element(),
                    None => kit_icon("app-window").size(px(16.)).into_any_element(),
                })
                .child(div().min_w(px(0.)).truncate().child(name.clone()))
                .when_some(suffix.clone(), |row, suffix| {
                    row.child(div().flex_shrink_0().opacity(0.7).child(suffix))
                })
        })
        .accessibility_label(label)
        .on_click(move |_, _, cx| {
            let _ = owner.update(cx, |deck, cx| {
                deck.open_with(path.clone(), Some(id.clone()), cx)
            });
        })
    }
}
