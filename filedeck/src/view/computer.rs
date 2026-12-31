use super::*;

impl Deck {
    pub(super) fn computer_view(&self, p: PaneIndex, tab: &Tab, cx: &Context<Self>) -> Div {
        let colors = self.appearance.palette;
        if self.volumes.is_empty() {
            return column()
                .flex_1()
                .items_center()
                .justify_center()
                .child(text(t!("computer.empty"), 13., colors.secondary));
        }
        let owner = cx.entity();
        let count = self.volumes.len();
        let list = uniform_list(("computer-drives", tab.id.0), count, move |range, _, cx| {
            owner.update(cx, |deck, cx| {
                let selected = deck.workspace[p].tab().selected_drive;
                deck.volumes
                    .iter()
                    .skip(range.start)
                    .take(range.len())
                    .map(|(&letter, volume)| {
                        let title = match &volume.label {
                            Some(label) => format!("{letter}:   {label}"),
                            None => format!("{letter}:"),
                        };
                        let capacity = match volume.space {
                            Some((free, total)) => t!(
                                "computer.space",
                                free = files::size(free),
                                total = files::size(total)
                            ),
                            None if volume.pending.is_some() => t!("computer.loading"),
                            None => t!("computer.unavailable"),
                        };
                        let info = column()
                            .flex_1()
                            .gap(px(5.))
                            .child(
                                deck.appearance
                                    .fonts
                                    .files
                                    .label(title.clone(), 14., colors.ink)
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .when_some(volume.space, |s, (free, total)| {
                                let used = 1. - free.min(total) as f32 / total as f32;
                                s.child(
                                    div()
                                        .w_full()
                                        .h(px(5.))
                                        .bg(colors.line)
                                        .rounded_full()
                                        .child(div().w(relative(used)).h_full().rounded_full().bg(
                                            if used >= 0.9 {
                                                colors.error
                                            } else {
                                                colors.accent
                                            },
                                        )),
                                )
                            })
                            .child(deck.appearance.fonts.files.label(
                                capacity.clone(),
                                12.,
                                colors.secondary,
                            ));
                        row()
                            .id(("drive-root", letter as usize))
                            .role(Role::Link)
                            .aria_label(format!("{title}, {capacity}"))
                            .w_full()
                            .h(px(82.) + deck.appearance.fonts.files.extra_height() * 2.)
                            .px(px(18.))
                            .gap(px(14.))
                            .border_b_1()
                            .border_color(colors.row_line)
                            .cursor_pointer()
                            .when(selected != Some(letter), |s| {
                                s.hover(|s| s.bg(colors.strip))
                            })
                            .when(selected == Some(letter), |s| {
                                highlight_selection(s, colors, deck.workspace.focused == p)
                            })
                            .child(glyph("hard-drive", 27., colors.accent))
                            .child(info)
                            .child(glyph("chevron-right", 14., colors.muted))
                            .on_click(
                                cx.listener(move |deck, _, _, cx| deck.open_drive(p, letter, cx)),
                            )
                    })
                    .collect::<Vec<_>>()
            })
        })
        .track_scroll(&self.tab_ui[&tab.id].scroll)
        .size_full();
        column()
            .flex_1()
            .child(
                row()
                    .h(px(34.))
                    .px(px(16.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(colors.line)
                    .child(
                        text(t!("computer.drives", count = count), 12., colors.secondary)
                            .font_weight(FontWeight::MEDIUM),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(list)
                    .vertical_scrollbar(&self.tab_ui[&tab.id].scroll),
            )
    }
}
