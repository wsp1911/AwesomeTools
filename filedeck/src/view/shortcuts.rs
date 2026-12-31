use super::*;

impl Deck {
    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(window) {
            return;
        }
        let k = &event.keystroke;
        let primary = k.modifiers.secondary(cx);
        let pane_index = self.workspace.focused;
        let tab = self.workspace[pane_index].tab();
        let entry = tab
            .selected
            .lead()
            .filter(|_| tab.selected.len() == 1)
            .and_then(|i| tab.entries.get(i));
        match (primary, k.key.as_str()) {
            (false, "escape") if self.tab_ui[&tab.id].marquee.is_some() => {
                self.end_marquee(pane_index, true, cx)
            }
            (false, "escape") if cx.stop_active_drag(window) => {}
            (true, "t") => self.new_tab(pane_index, cx),
            (true, "w") => self.close_tabs(
                pane_index,
                self.workspace[pane_index].active,
                CloseTabs::One,
                cx,
            ),
            (true, "l") => self.edit_address(pane_index, window, cx),
            (false, "f5") => self.refresh_tab(tab.id, cx),
            #[cfg(windows)]
            (false, key) if tab.location == Location::Computer => {
                if !self.drive_key(pane_index, key, cx) {
                    return;
                }
            }
            (_, _) if tab.location == Location::Computer => return,
            (true, "1" | "2" | "3") => {
                let mode = match k.key.as_str() {
                    "1" => ViewMode::Icons,
                    "2" => ViewMode::List,
                    _ => ViewMode::Compact,
                };
                self.set_view(pane_index, FileView { mode, ..tab.view }, cx);
            }
            (true, "+" | "=" | "-" | "0") if tab.view.mode == ViewMode::Icons => {
                let icon_size = match k.key.as_str() {
                    "0" => IconSize::default(),
                    "-" => tab.view.icon_size.step(-1),
                    _ => tab.view.icon_size.step(1),
                };
                self.set_view(
                    pane_index,
                    FileView {
                        icon_size,
                        ..tab.view
                    },
                    cx,
                );
            }
            (true, "v") => self.paste(pane_index, cx),
            (true, "a") => self.select(pane_index, Select::All, cx),
            (true, "c" | "x") => {
                let action = if k.key == "x" {
                    ClipboardAction::Cut
                } else {
                    ClipboardAction::Copy
                };
                self.put_files(&tab.selected_paths(), action, cx);
            }
            (false, "delete") => self.confirm_delete(tab.selected_paths(), window, cx),
            (true, "backspace" | "delete") if cfg!(target_os = "macos") => {
                self.confirm_delete(tab.selected_paths(), window, cx)
            }
            (false, "escape") => self.select(pane_index, Select::Clear, cx),
            (false, "f2") => {
                if let Some(e) = entry {
                    self.rename_entry(pane_index, e.path.clone(), window, cx);
                }
            }
            (false, "enter") => {
                if let Some(e) = entry {
                    self.activate(pane_index, e.path.clone(), e.dir, cx);
                }
            }
            (false, "backspace") => self.go_up(pane_index, cx),
            (false, "up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown")
                if !tab.is_loading() =>
            {
                let Some(i) = self.tab_ui[&tab.id].adjacent(tab, &k.key) else {
                    return;
                };
                self.tab_ui[&tab.id].scroll.scroll_to_item(
                    self.tab_ui[&tab.id].file_layout(tab).row(i),
                    ScrollStrategy::Nearest,
                );
                self.select(
                    pane_index,
                    if k.modifiers.shift {
                        Select::Range {
                            end: i,
                            additive: false,
                        }
                    } else {
                        Select::Only(i)
                    },
                    cx,
                );
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}
