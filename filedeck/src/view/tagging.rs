use super::*;
use crate::tags::Tag;

pub(super) trait TagExt {
    fn color(self) -> Hsla;
    fn dot(self, size: f32) -> Div;
}
impl TagExt for Tag {
    fn color(self) -> Hsla {
        rgb(match self {
            Self::Red => 0xf45656,
            Self::Orange => 0xff943b,
            Self::Yellow => 0xf5c52b,
            Self::Green => 0x38bf72,
            Self::Blue => 0x388afa,
            Self::Purple => 0xad65e8,
            Self::Gray => 0x96969c,
        })
        .into()
    }

    fn dot(self, size: f32) -> Div {
        div()
            .size(px(size))
            .flex_shrink_0()
            .rounded_full()
            .bg(self.color())
    }
}

impl Deck {
    pub(super) fn tag_rows(&self, mut side: Div, cx: &Context<Self>) -> Div {
        let colors = self.appearance.palette;
        for (tag, count) in self.sidebar.tags.used() {
            let active = self.workspace.focused_tab().location == Location::Tag(tag);
            let owner = cx.weak_entity();
            side = side.child(
                row()
                    .id(("sidebar-tag", tag as usize))
                    .h(self.sidebar_row_height())
                    .flex_shrink_0()
                    .px(px(10.))
                    .gap(px(9.))
                    .rounded_md()
                    .cursor_pointer()
                    .when(active, |s| s.bg(colors.selection))
                    .when(!active, |s| s.hover(|s| s.bg(colors.strip)))
                    .child(tag.dot(11.))
                    .child(
                        self.appearance
                            .fonts
                            .navigation
                            .label(tag.label(), 13., colors.ink)
                            .flex_1(),
                    )
                    .child(self.appearance.fonts.navigation.label(
                        count.to_string(),
                        11.,
                        colors.muted,
                    ))
                    .on_click(
                        cx.listener(move |deck, _, window, cx| deck.open_tag(tag, window, cx)),
                    )
                    .context_menu(move |menu, _, _| {
                        let owner = owner.clone();
                        menu.item(
                            PopupMenuItem::new(t!("tags.clear_tag"))
                                .icon(kit_icon("tag-x"))
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |deck, cx| deck.clear_tag(tag, cx));
                                }),
                        )
                    }),
            );
        }
        side
    }

    pub(super) fn tag_menu(
        owner: WeakEntity<Self>,
        paths: Rc<Vec<PathBuf>>,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        menu.submenu_with_icon(
            Some(kit_icon("tags")),
            t!("sidebar.tags"),
            window,
            cx,
            move |mut menu, _, cx| {
                let Some(deck) = owner.upgrade() else {
                    return menu;
                };
                let tags = &deck.read(cx).sidebar.tags;
                for tag in Tag::ALL {
                    let owner = owner.clone();
                    let paths = paths.clone();
                    menu = menu.item(
                        PopupMenuItem::element(move |_, _| {
                            row().gap(px(8.)).child(tag.dot(11.)).child(tag.label())
                        })
                        .accessibility_label(tag.label())
                        .checked(paths.iter().all(|path| tags.contains(tag, path)))
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |d, cx| d.toggle_tag(&paths, Some(tag), cx));
                        }),
                    );
                }
                let owner = owner.clone();
                let paths = paths.clone();
                menu.separator().item(
                    PopupMenuItem::new(t!("tags.clear"))
                        .disabled(
                            !paths
                                .iter()
                                .any(|path| tags.for_path(path).next().is_some()),
                        )
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |d, cx| d.toggle_tag(&paths, None, cx));
                        }),
                )
            },
        )
    }

    pub(super) fn tag_dots(&self, path: &Path) -> Option<Div> {
        let tags: Vec<_> = self.sidebar.tags.for_path(path).collect();
        if tags.is_empty() {
            return None;
        }
        // Keep all seven dots visible even at the minimum name column width.
        let (size, overlap) = if tags.len() > 3 { (8., 3.) } else { (10., 4.) };
        let lines = tags.chunks(4).map(|line| {
            row().children(line.iter().enumerate().map(|(i, tag)| {
                tag.dot(size)
                    .border_1()
                    .border_color(self.appearance.palette.canvas)
                    .when(i > 0, |s| s.ml(px(-overlap)))
            }))
        });
        Some(
            column()
                .ml_auto()
                .flex_shrink_0()
                .items_end()
                .children(lines),
        )
    }
}
