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
        let p = self.workspace.focused;
        let tab = self.workspace.panes[p].tab();
        let entry = tab
            .selected
            .lead()
            .filter(|_| tab.selected.len() == 1)
            .and_then(|i| tab.entries.get(i));
        match (primary, k.key.as_str()) {
            (false, "escape") if tab.marquee.is_some() => self.end_marquee(p, true, cx),
            (false, "escape") if cx.stop_active_drag(window) => {}
            (true, "t") => self.new_tab(p, cx),
            (true, "w") => self.close_tabs(p, self.workspace.panes[p].active, CloseTabs::One, cx),
            (true, "l") => self.edit_address(p, window, cx),
            (false, "f5") => self.refresh_tab(tab.id, cx),
            #[cfg(windows)]
            (false, key) if tab.location == Location::Computer => {
                if !self.drive_key(p, key, cx) {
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
                self.set_view(p, FileView { mode, ..tab.view }, cx);
            }
            (true, "+" | "=" | "-" | "0") if tab.view.mode == ViewMode::Icons => {
                let icon_size = match k.key.as_str() {
                    "0" => IconSize::default(),
                    "-" => tab.view.icon_size.step(-1),
                    _ => tab.view.icon_size.step(1),
                };
                self.set_view(
                    p,
                    FileView {
                        icon_size,
                        ..tab.view
                    },
                    cx,
                );
            }
            (true, "v") => self.paste(p, cx),
            (true, "a") => self.select(p, Select::All, cx),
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
            (false, "escape") => self.select(p, Select::Clear, cx),
            (false, "f2") => {
                if let Some(e) = entry {
                    self.rename_entry(p, e.path.clone(), window, cx);
                }
            }
            (false, "enter") => {
                if let Some(e) = entry {
                    self.activate(p, e.path.clone(), e.dir, cx);
                }
            }
            (false, "backspace") => self.go_up(p, cx),
            (false, "up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown")
                if !tab.is_loading() =>
            {
                let Some(i) = tab.adjacent(&k.key) else {
                    return;
                };
                tab.scroll
                    .scroll_to_item(tab.file_layout().row(i), ScrollStrategy::Nearest);
                self.select(
                    p,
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
