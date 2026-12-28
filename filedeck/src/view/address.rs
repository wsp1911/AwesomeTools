use super::*;
use gpui_kit::component::menu::DropdownMenu;

const GAP: Pixels = px(4.);
const CHEVRON: f32 = 10.;
const MORE_WIDTH: Pixels = px(24.);

// Measure from the nearest parent outwards. Only reserve room for the menu
// once we know the complete path doesn't fit.
fn visible_parents(available: Pixels, widths: impl Iterator<Item = Pixels>) -> usize {
    let separator = GAP * 2. + px(CHEVRON);
    let mut used = px(0.);
    let mut count = 0;
    let mut with_menu = 0;
    for width in widths {
        used += width + separator;
        if used > available {
            return with_menu;
        }
        count += 1;
        if used + MORE_WIDTH + separator <= available {
            with_menu = count;
        }
    }
    count
}

impl Deck {
    pub(super) fn address(&self, p: usize, tab: &Tab, cx: &Context<Self>) -> Stateful<Div> {
        let colors = self.palette;
        let font = &self.fonts.navigation;
        if let Some(editor) = &self.editor
            && editor.tab_id == tab.id
            && !matches!(editor.target, EditTarget::Entry(_))
        {
            return row()
                .id(("edit-address", tab.id))
                .h_full()
                .flex_1()
                .min_w_0()
                .when(matches!(editor.target, EditTarget::Folder), |s| {
                    s.gap(px(4.)).child(glyph("folder-pen", 14., colors.folder))
                })
                .child(self.edit_field(editor, cx));
        }
        if let Location::Tag(tag) = tab.location {
            return row()
                .id(("address", p))
                .h_full()
                .flex_1()
                .min_w_0()
                .gap(px(7.))
                .cursor_text()
                .child(tag.dot(11.))
                .child(
                    font.label(tab.location.label(), 12., colors.ink)
                        .font_weight(FontWeight::MEDIUM),
                )
                .on_click(cx.listener(move |d, _, w, cx| d.edit_address(p, w, cx)));
        }
        let folder = tab.location.folder();
        let address = row()
            .id(("address", p))
            .h_full()
            .flex_1()
            .min_w_0()
            .gap(GAP)
            .cursor_text()
            .on_click(cx.listener(move |d, _, w, cx| d.edit_address(p, w, cx)))
            .when(cfg!(windows), |s| {
                // Keep the same footprint when This PC changes from the current location to a link.
                let computer = row()
                    .id(("computer", p))
                    .flex_shrink_0()
                    .h_full()
                    .gap(px(4.))
                    .font_family(font.family.clone())
                    .text_size(px(font.at(12.)))
                    .text_color(colors.ink)
                    .when(folder.is_none(), |s| s.font_weight(FontWeight::MEDIUM))
                    .whitespace_nowrap()
                    .child(glyph("monitor", 13., colors.muted))
                    .child(t!("computer.title").into_owned())
                    .when(folder.is_some(), |link| {
                        link.role(Role::Link)
                            .aria_label(t!("computer.title"))
                            .cursor_pointer()
                            .text_color(colors.secondary)
                            .hover(|s| s.bg(colors.rail).text_color(colors.accent))
                            .on_click(cx.listener(move |deck, _, _, cx| {
                                cx.stop_propagation();
                                deck.go_to(p, Location::Computer, cx);
                            }))
                    });
                s.child(computer).when(folder.is_some(), |s| {
                    s.child(glyph("chevron-right", CHEVRON, colors.muted))
                })
            });
        let Some(folder) = folder else {
            return address;
        };
        let folder = folder.to_owned();
        let nav = font.clone();
        let owner = cx.weak_entity();
        address.child(
            container_query(move |size, window, _| {
                breadcrumbs(&folder, size.width, &nav, colors, p, owner, window)
            })
            .flex_1()
            .min_w_0(),
        )
    }
}

// A directory name can contain a newline on Unix. Keep the bar on one line.
fn name(path: &Path) -> SharedString {
    files::label(path).replace(['\n', '\r'], " ").into()
}

fn parent_menu(path: &Path, colors: Palette, p: usize, owner: WeakEntity<Deck>) -> Stateful<Div> {
    let path = path.to_owned();
    let menu = colors
        .tool(("path-more", p), "ellipsis", t!("folder.ancestors"))
        .accessibility_label(t!("folder.ancestors"))
        .dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, _| {
            let mut menu = menu.min_w(px(156.)).max_w(px(360.)).scrollable(true);
            // Build the hidden prefix only when the user opens the menu.
            let parents: Vec<_> = path
                .ancestors()
                .filter(|p| !p.as_os_str().is_empty())
                .collect();
            for parent in parents.into_iter().rev() {
                let deck = owner.clone();
                let target = parent.to_owned();
                menu = menu.item(
                    PopupMenuItem::new(name(parent))
                        .icon(kit_icon("folder"))
                        .on_click(move |_, window, cx| {
                            let _ = deck.update(cx, |d, cx| {
                                d.navigate(p, target.clone(), cx);
                                d.focus.focus(window, cx);
                            });
                        }),
                );
            }
            menu
        });
    row()
        .id(("path-menu", p))
        .w(MORE_WIDTH)
        .flex_shrink_0()
        .cursor_pointer()
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(menu)
}

fn breadcrumbs(
    folder: &Path,
    available: Pixels,
    nav: &TextFont,
    colors: Palette,
    p: usize,
    owner: WeakEntity<Deck>,
    window: &Window,
) -> Div {
    let width = |label: &SharedString, weight| {
        let mut run = window.text_style().to_run(label.len());
        run.font.family = nav.family.clone();
        run.font.weight = weight;
        window
            .text_system()
            .shape_line(label.clone(), px(nav.at(12.)), &[run], None)
            .width
            .ceil()
    };
    let current = name(folder);
    let current_width = width(&current, FontWeight::MEDIUM);
    let mut parents = folder
        .ancestors()
        .skip(1)
        .filter(|path| !path.as_os_str().is_empty());
    let visible = visible_parents(
        available - current_width,
        parents
            .clone()
            .map(|path| width(&name(path), FontWeight::NORMAL)),
    );
    let shown: Vec<_> = parents.by_ref().take(visible).collect();
    let separator = || glyph("chevron-right", CHEVRON, colors.muted);
    let mut trail = row()
        .size_full()
        .gap(GAP)
        .overflow_hidden()
        .font_family(nav.family.clone())
        .text_size(px(nav.at(12.)));
    let mut remaining = available;
    if let Some(hidden) = parents.next() {
        trail = trail
            .child(parent_menu(hidden, colors, p, owner.clone()))
            .child(separator());
        remaining -= MORE_WIDTH + GAP * 2. + px(CHEVRON);
    }
    for (i, path) in shown.into_iter().enumerate().rev() {
        let label = name(path);
        let target = path.to_path_buf();
        let deck = owner.clone();
        trail = trail
            .child(
                row()
                    .id(("ancestor", i))
                    .role(Role::Link)
                    .aria_label(label.clone())
                    .h_full()
                    .flex_shrink_0()
                    .cursor_pointer()
                    .text_color(colors.secondary)
                    .hover(|s| s.bg(colors.rail).text_color(colors.accent))
                    .whitespace_nowrap()
                    .child(label)
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = deck.update(cx, |d, cx| d.navigate(p, target.clone(), cx));
                    }),
            )
            .child(separator());
    }
    trail.child(
        nav.label(current.clone(), 12., colors.ink)
            .id(("current-folder", p))
            .font_weight(FontWeight::MEDIUM)
            .text_ellipsis_middle()
            .min_w_0()
            .when(current_width > remaining, |s| {
                s.tooltip(move |window, cx| {
                    Tooltip::new(current.clone())
                        .max_w(px(480.))
                        .build(window, cx)
                })
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::{px, visible_parents};

    #[test]
    fn exact_fit_needs_no_menu() {
        let widths = [px(40.), px(32.), px(10.)];
        assert_eq!(visible_parents(px(136.), widths.into_iter()), 3);
        assert_eq!(visible_parents(px(135.), widths.into_iter()), 1);
    }

    #[test]
    fn folding_keeps_a_contiguous_suffix_and_reserves_the_menu() {
        let widths = [px(40.), px(100.), px(8.)];
        assert_eq!(visible_parents(px(100.), widths.into_iter()), 1);
        assert_eq!(visible_parents(px(99.), widths.into_iter()), 0);
        assert_eq!(visible_parents(px(-5.), widths.into_iter()), 0);
        assert_eq!(visible_parents(px(100.), std::iter::empty()), 0);
    }
}
