use super::*;
use gpui_kit::base::{Tab as TabButton, Tabs};

#[derive(Clone)]
pub(super) struct DraggedTab {
    pub(super) pane: PaneIndex,
    pub(super) id: TabId,
    name: SharedString,
    colors: Palette,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        drag_preview(
            ("folder", self.colors.folder),
            self.name.clone(),
            self.colors,
        )
    }
}
impl Deck {
    pub(super) fn tab_strip(
        &self,
        pane_index: PaneIndex,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let colors = self.appearance.palette;
        let font = &self.appearance.fonts.navigation;
        let pane = &self.workspace[pane_index];
        let active = pane_index == self.workspace.focused;
        let current = pane.active;
        // The context menu inherits the tab button's line height. Its 1em default clips descenders.
        let menu_line_height = window.text_style().line_height;
        let current_bg = match (colors.modern, active) {
            (true, true) => colors.focused_selection,
            (true, false) => colors.retained_selection,
            (false, true) => colors.focused_path,
            (false, false) => colors.strip,
        };
        let top_right = self.workspace.layout.columns() - 1;
        let strip = row()
            .id(("tab-scroll", pane_index.0))
            .h_full()
            .gap(px(4.))
            .overflow_x_scroll()
            .lock_scroll_axis()
            .track_scroll(&self.tab_scroll[pane_index.0])
            .children(pane.tabs.iter().enumerate().map(|(index, tab)| {
                let selected = index == current;
                let name: SharedString = tab.location.label().into();
                // Reserve the wider setting so changing focus leaves adjacent tabs in place.
                let width = |weight| font.label_width(&name, 13., weight, window);
                let label_width = width(FontWeight::NORMAL).max(width(FontWeight::SEMIBOLD));
                let content = row()
                    .relative()
                    .h_full()
                    .pl(px(6.))
                    .pr(px(if pane.tabs.len() > 1 { 23. } else { 16. }))
                    .min_w_0()
                    .gap(px(8.))
                    .child(match tab.location {
                        Location::Computer => glyph("monitor", 14., colors.accent),
                        Location::Tag(tag) => glyph("tag", 14., tag.color()),
                        Location::Path(_) => glyph("folder", 14., colors.folder),
                    })
                    .child(
                        div()
                            .w(label_width)
                            .min_w_0()
                            .font_family(font.family.clone())
                            .text_size(px(font.at(13.)))
                            .line_height(px(20.) + font.extra_height())
                            .when(selected && active, |s| {
                                s.text_color(colors.focus_accent)
                                    .font_weight(FontWeight::SEMIBOLD)
                            })
                            .truncate()
                            .child(name.clone()),
                    )
                    .when(pane.tabs.len() > 1, |row| {
                        let close = small_tool(("close-tab", tab.id.0), "x", t!("tabs.close"))
                            .tab_stop(false)
                            .accessibility_label(t!("tabs.close_named", name = name))
                            .on_click(cx.listener(move |deck, _, _, cx| {
                                cx.stop_propagation();
                                deck.close_tabs(pane_index, index, CloseTabs::One, cx);
                            }));
                        row.child(
                            div()
                                .absolute()
                                .right_0()
                                .rounded_sm()
                                .bg(if selected { current_bg } else { colors.rail })
                                .when(!colors.modern || !selected, |s| {
                                    s.invisible().group_hover("file-tab", |s| s.visible())
                                })
                                .child(close),
                        )
                    });
                let owner = cx.entity();
                TabButton::new(("file-tab", tab.id.0))
                    .group("file-tab")
                    .line_height(menu_line_height)
                    .selected(selected)
                    .accessibility_label(name.clone())
                    .set_position(index + 1, pane.tabs.len())
                    .h_full()
                    .flex_shrink_0()
                    .max_w(px(180.))
                    .when_else(
                        colors.modern,
                        |s| s.rounded(CONTROL_RADIUS),
                        |s| s.rounded_t(px(6.)),
                    )
                    .when(selected, |s| s.bg(current_bg))
                    .cursor_pointer()
                    .focus_visible(|s| s.border_1().border_color(colors.muted))
                    .text_color(if selected {
                        colors.ink
                    } else {
                        colors.secondary
                    })
                    .when(!selected, |s| {
                        s.hover(|s| {
                            let s = s.text_color(colors.ink);
                            if colors.modern { s.bg(colors.strip) } else { s }
                        })
                    })
                    .child(content)
                    .on_click(cx.listener(move |deck, _, _, cx| {
                        deck.tab_scroll[pane_index.0].scroll_to_item(index);
                        deck.select_tab(pane_index, index, cx);
                    }))
                    .when(self.workspace.layout.count() > 1, |button| {
                        button.on_drag(
                            DraggedTab {
                                pane: pane_index,
                                id: tab.id,
                                name,
                                colors,
                            },
                            |drag, _, _, cx| cx.new(|_| drag.clone()),
                        )
                    })
                    .context_menu(move |menu, window, cx| {
                        Self::tab_menu(&owner, pane_index, index, menu, window, cx)
                    })
            }));
        let tabs = Tabs::new(("tabs", pane_index.0))
            .relative()
            .when(!colors.modern, |s| s.self_end())
            .min_w_0()
            .h(px(if colors.modern { 28. } else { 30. }))
            .overflow_hidden()
            .child(strip)
            .child(ScrollableMask::vertical_wheel(
                &self.tab_scroll[pane_index.0],
            ));
        let plus = colors
            .tool(("new-tab", pane_index.0), "plus", t!("tabs.new"))
            .on_click(cx.listener(move |deck, _, _, cx| deck.new_tab(pane_index, cx)));
        row()
            .h(colors.tab_height())
            .flex_shrink_0()
            .min_w_0()
            .when_else(
                colors.modern,
                |s| s.rounded_t(PANEL_RADIUS).bg(colors.canvas),
                |s| s.bg(colors.rail),
            )
            .pl(px(8.))
            .child(tabs)
            .child(div().flex_shrink_0().px(px(2.)).child(plus))
            .when(
                cfg!(any(target_os = "macos", windows)) && pane_index.0 <= top_right,
                |row| {
                    let controls = cfg!(windows) && pane_index.0 == top_right;
                    row.child(
                        div()
                            .flex_1()
                            .min_w(if controls {
                                TITLE_BAR_HEIGHT * 3.
                            } else {
                                px(0.)
                            })
                            .overflow_hidden()
                            .child(window_header(controls, colors)),
                    )
                },
            )
    }
}
