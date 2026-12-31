use super::*;

impl Deck {
    pub(super) fn file_gestures(
        &self,
        p: PaneIndex,
        tab: &Tab,
        layout: FileLayout,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        let icons = tab.view.mode == ViewMode::Icons;
        let selection = self.tab_ui[&tab.id]
            .marquee
            .as_ref()
            .filter(|drag| drag.dragging)
            .map(|drag| drag.rect());
        let accent = self.appearance.palette.accent;
        let scroll = self.tab_ui[&tab.id].scroll.0.borrow().base_handle.clone();
        let id = tab.id;
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                // Consume modified wheel events before uniform_list scrolls.
                if icons {
                    let owner = owner.clone();
                    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                        if phase.capture()
                            && hitbox.should_handle_scroll(window)
                            && event.modifiers.secondary(cx)
                        {
                            cx.stop_propagation();
                            let _ = owner.update(cx, |deck, cx| deck.wheel_zoom(p, event, cx));
                        }
                    });
                }
                let moving = owner.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture()
                        && moving.upgrade().is_some_and(|deck| {
                            deck.read(cx)
                                .tab_ui
                                .get(&id)
                                .is_some_and(|ui| ui.marquee.is_some())
                        })
                    {
                        let _ = moving.update(cx, |deck, cx| {
                            if event.dragging() {
                                deck.extend_marquee(p, layout, event.position, cx);
                            } else {
                                deck.end_marquee(p, false, cx);
                            }
                        });
                    }
                });
                let release = owner.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        let _ = release.update(cx, |deck, cx| deck.end_marquee(p, false, cx));
                    }
                });
                let Some(mut rect) = selection else { return };
                rect.origin += bounds.origin + scroll.offset();
                window.paint_quad(quad(
                    rect,
                    px(1.),
                    accent.opacity(0.14),
                    px(1.),
                    accent,
                    BorderStyle::Solid,
                ));
                // Continue extending the selection when resting at an edge.
                let y = edge_scroll(&scroll, window.mouse_position().y);
                if y != scroll.offset().y {
                    window.on_next_frame(move |window, cx| {
                        let _ = owner.update(cx, |deck, cx| {
                            let tab = deck.workspace[p].tab();
                            if tab.id == id
                                && deck.tab_ui[&id].marquee.is_some()
                                && window.is_window_active()
                            {
                                let mouse = window.mouse_position();
                                scroll.set_offset(point(px(0.), edge_scroll(&scroll, mouse.y)));
                                deck.extend_marquee(p, layout, mouse, cx);
                            }
                        });
                    });
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
    }
}

pub(super) fn edge_scroll(scroll: &ScrollHandle, mouse: Pixels) -> Pixels {
    let bounds = scroll.bounds();
    let edge = px(28.).min(bounds.size.height / 2.);
    let top = (edge - (mouse - bounds.top())).clamp(px(0.), edge);
    let bottom = (edge - (bounds.bottom() - mouse)).clamp(px(0.), edge);
    (scroll.offset().y + (top - bottom) * 0.25).clamp(-scroll.max_offset().y, px(0.))
}
