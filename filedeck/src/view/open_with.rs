use super::*;
use crate::open_with::{AppId, Application, Applications, Target};

impl PathMenu<'_> {
    pub(super) fn open_with_menu(
        &self,
        dir: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> PopupMenuItem {
        let owner = self.owner.clone();
        let target = Target {
            path: self.path.to_owned(),
            dir,
        };
        let submenu = PopupMenu::build(window, cx, |menu, window, cx| {
            // Submenus are built on right-click, but their elements aren't
            // rendered until the user hovers or enters with the keyboard.
            let started = Cell::new(false);
            let submenu = cx.entity().downgrade();
            let loading = PopupMenuItem::element(move |window, cx| {
                if !started.replace(true) {
                    let (submenu, owner, target) = (submenu.clone(), owner.clone(), target.clone());
                    let task = cx.background_spawn(async move {
                        let apps = target.applications();
                        (target, apps)
                    });
                    window
                        .spawn(cx, async move |cx| {
                            let (target, apps) = task.await;
                            let _ = submenu.update_in(cx, |menu, window, cx| {
                                menu.rebuild(window, cx, |menu, _, _| {
                                    AppMenu { owner, target }.application_items(menu, apps)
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
}

struct AppMenu {
    owner: WeakEntity<Deck>,
    target: Target,
}

impl AppMenu {
    fn application_items(&self, mut menu: PopupMenu, apps: Applications) -> PopupMenu {
        if let Some(default) = apps.default {
            menu = menu.item(self.application_item(default, true)).separator();
        } else if apps.others.is_empty() {
            menu = menu.label(t!("menu.no_apps"));
        }
        for app in apps.others {
            menu = menu.item(self.application_item(app, false));
        }
        menu.separator()
            .item(self.action(PopupMenuItem::new(t!("menu.other_app")), None))
    }

    fn action(&self, item: PopupMenuItem, id: Option<AppId>) -> PopupMenuItem {
        let owner = self.owner.clone();
        let target = self.target.clone();
        item.on_click(move |_, _, cx| {
            let _ = owner.update(cx, |deck, cx| {
                deck.open_with(target.clone(), id.clone(), cx)
            });
        })
    }

    fn application_item(&self, app: Application, default: bool) -> PopupMenuItem {
        let Application { id, name, icon } = app;
        let suffix = default.then(|| t!("menu.default_app").into_owned());
        let label = format!("{name}{}", suffix.as_deref().unwrap_or_default());
        let item = PopupMenuItem::element(move |_, _| {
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
        .accessibility_label(label);
        self.action(item, Some(id))
    }
}
