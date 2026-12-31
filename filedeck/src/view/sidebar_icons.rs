use super::*;
use crate::places::{SIDEBAR_ICONS, automatic_icon};

impl Deck {
    pub(super) fn sidebar_icon_picker(&self, path: &Path, y: Pixels, cx: &Context<Self>) -> Div {
        let colors = self.appearance.palette;
        let custom = self.sidebar.places.custom_icon(path);
        let automatic = automatic_icon(path);
        let path = Rc::<Path>::from(path);
        let owner = cx.weak_entity();

        // Anchor to the sidebar edge, independent of scrolling and changes
        // to the order of recent visits while the picker is open.
        let picker = Popover::new("sidebar-icon-picker")
            .anchor(Anchor::LeftCenter)
            .trigger(
                Button::new("icon-anchor")
                    .tab_stop(false)
                    .invisible()
                    .size_0(),
            )
            .open(true)
            .on_open_change(cx.listener(|deck, open, _, cx| {
                if !open {
                    deck.sidebar.icon_picker = None;
                    cx.notify();
                }
            }))
            .p(px(12.))
            .content(move |_, _, cx| {
                let choice = |icon: Option<&'static str>| {
                    let owner = owner.clone();
                    let path = path.clone();
                    let selected = custom == icon;
                    Button::new(icon.unwrap_or("automatic"))
                        .ghost()
                        .toggled(selected)
                        .when(selected, |b| {
                            b.bg(colors.focused_path)
                                .border_1()
                                .border_color(colors.focus_accent)
                        })
                        .on_click(cx.listener(move |popover, _, window, cx| {
                            popover.dismiss(window, cx);
                            let _ = owner.update(cx, |deck, cx| {
                                deck.update_places(cx, |places| places.set_icon(&path, icon));
                            });
                        }))
                };
                let title = row()
                    .justify_between()
                    .child(
                        text(t!("sidebar.icon_title"), 14., colors.ink)
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(
                        small_tool("close-icon-picker", "x", t!("sidebar.close_picker"))
                            .accessibility_label(t!("sidebar.close_picker"))
                            .on_click(
                                cx.listener(|popover, _, window, cx| popover.dismiss(window, cx)),
                            ),
                    );
                let full = path.display().to_string();
                let current = row()
                    .gap(px(8.))
                    .min_w_0()
                    .child(glyph(custom.unwrap_or(automatic), 16., colors.secondary))
                    .child(
                        text(full.clone(), 12., colors.secondary)
                            .text_ellipsis_middle()
                            .min_w_0(),
                    )
                    .id("icon-path")
                    .tooltip(move |window, cx| {
                        Tooltip::new(full.clone()).max_w(px(480.)).build(window, cx)
                    });
                let auto = choice(None)
                    .w_full()
                    .icon(kit_icon(automatic))
                    .label(t!("sidebar.icon_auto"))
                    .child(div().ml_auto().when(custom.is_none(), |s| {
                        s.child(glyph("check", 14., colors.focus_accent))
                    }));
                let grid = SIDEBAR_ICONS.chunks(6).map(|icons| {
                    row().justify_between().children(icons.iter().map(|&icon| {
                        let key = format!("sidebar_icon.{icon}");
                        let label = t!(key).into_owned();
                        choice(Some(icon))
                            .size(px(36.))
                            .p_0()
                            .child(glyph(
                                icon,
                                18.,
                                if custom == Some(icon) {
                                    colors.focus_accent
                                } else {
                                    colors.ink
                                },
                            ))
                            .accessibility_label(label.clone())
                            .tooltip(label)
                    }))
                });
                column()
                    .w(px(244.))
                    .gap(px(8.))
                    .child(title)
                    .child(current)
                    .child(
                        column()
                            .border_t_1()
                            .border_color(colors.line)
                            .pt(px(8.))
                            .child(auto),
                    )
                    .child(column().gap(px(4.)).children(grid))
                    .child(
                        div()
                            .border_t_1()
                            .border_color(colors.line)
                            .pt(px(8.))
                            .text_size(rems(12. / 16.))
                            .text_color(colors.secondary)
                            .child(t!("sidebar.icon_scope").into_owned()),
                    )
            });
        div().absolute().right_0().top(y).size_0().child(picker)
    }
}

#[cfg(test)]
mod tests {
    use super::SIDEBAR_ICONS;
    use gpui_kit::{AssetSource, assets};
    use rust_i18n::t;

    #[test]
    fn picker_icons_have_assets_and_localized_labels() {
        for icon in SIDEBAR_ICONS {
            assert!(
                assets::AllAssets
                    .load(&format!("icons/{icon}.svg"))
                    .unwrap()
                    .is_some(),
                "{icon}"
            );
            let key = format!("sidebar_icon.{icon}");
            for locale in ["zh-CN", "en"] {
                assert_ne!(t!(key.as_str(), locale = locale), key);
            }
        }
    }
}
