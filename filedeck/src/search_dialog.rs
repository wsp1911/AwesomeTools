use crate::{
    app::Deck,
    files,
    search::{self, Hit, Scope, SearchThreads},
    theme::Palette,
    view::{PathMenu, column, glyph, row, text},
};
use gpui_kit::{
    component::{
        WindowExt,
        dialog::DialogEntrance,
        input::{Input, InputEvent, InputState},
        menu::ContextMenuExt,
        tooltip::Tooltip,
    },
    prelude::*,
    *,
};
use rust_i18n::t;
use std::{cell::Cell, path::PathBuf, time::Duration};

struct SearchDialog {
    deck: WeakEntity<Deck>,
    pane: usize,
    colors: Palette,
    font: crate::fonts::TextFont,
    scope: Scope,
    threads: SearchThreads,
    input: Entity<InputState>,
    task: Option<Task<()>>,
    hits: Vec<Hit>,
    selected: usize,
    scroll: UniformListScrollHandle,
    status: SharedString,
}

impl Deck {
    pub fn open_search(
        &self,
        pane: usize,
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let deck = cx.weak_entity();
        let scope = match folder {
            Some(path) => Scope::Folder(path),
            #[cfg(target_os = "macos")]
            None if self.settings.enabled(crate::config::Toggle::Spotlight) => Scope::Spotlight,
            None => Scope::All,
        };
        let title = match &scope {
            Scope::Folder(_) => t!("search.folder"),
            _ => t!("search.global"),
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(t!("search.placeholder")));
        let search = cx.new(|cx| {
            cx.subscribe(
                &input,
                |dialog: &mut SearchDialog, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        dialog.restart(cx);
                    }
                },
            )
            .detach();
            SearchDialog {
                deck,
                pane,
                colors: self.palette,
                font: self.fonts.files.clone(),
                scope,
                threads: self.settings.search_threads,
                input: input.clone(),
                task: None,
                hits: Vec::new(),
                selected: 0,
                scroll: UniformListScrollHandle::new(),
                status: SharedString::default(),
            }
        });
        let first = Cell::new(true);
        // Return keyboard focus to the pane, even when a transient menu opened search.
        self.focus.focus(window, cx);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            let view = search.clone();
            dialog
                .entrance(DialogEntrance::None)
                .centered()
                .width(px(660.))
                .title(SharedString::from(title.clone()))
                .child(search.clone())
                .on_ok(move |_, _, cx| view.update(cx, |s, cx| s.open(s.selected, cx)))
        });
    }
}

impl SearchDialog {
    fn restart(&mut self, cx: &mut Context<Self>) {
        // Each task owns its receiver. Dropping it cancels the previous walk
        // and prevents late results from reaching the new list.
        self.task = None;
        self.hits.clear();
        self.selected = 0;
        self.scroll = UniformListScrollHandle::new();
        cx.notify();
        let query = self.input.read(cx).value().trim().to_owned();
        if query.is_empty() {
            self.status = SharedString::default();
            return;
        }
        self.status = t!("search.running").into();
        let scope = self.scope.clone();
        let threads = self.threads;
        self.task = Some(cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            executor.timer(Duration::from_millis(200)).await;
            let (tx, rx) = smol::channel::bounded(search::LIMIT);
            let worker = executor.spawn(search::run(scope, query, threads, tx));
            while let Ok(hit) = rx.recv().await {
                if this
                    .update(cx, |s, cx| {
                        s.hits.push(hit);
                        while let Ok(hit) = rx.try_recv() {
                            s.hits.push(hit);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
                if !rx.is_closed() {
                    executor.timer(Duration::from_millis(40)).await;
                }
            }
            let result = worker.await;
            let _ = this.update(cx, |s, cx| {
                let n = s.hits.len();
                s.status = match result {
                    Err(e) => t!("search.error", error = e),
                    _ if n == search::LIMIT => t!("search.limit", n = n),
                    Ok(skipped) if skipped > 0 => t!("search.partial", n = n, skipped = skipped),
                    _ if n == 0 => t!("search.empty"),
                    _ => t!("search.count", n = n),
                }
                .into();
                cx.notify();
            });
        }));
    }

    fn open(&self, index: usize, cx: &mut Context<Self>) -> bool {
        let Some(hit) = self.hits.get(index) else {
            return false;
        };
        self.deck
            .update(cx, |deck, cx| {
                let (folder, reveal) = hit.target();
                deck.open_tab(self.pane, folder.to_owned(), reveal, cx);
            })
            .is_ok()
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.hits.is_empty() || event.keystroke.modifiers.modified() {
            return;
        }
        self.selected = match event.keystroke.key.as_str() {
            "up" => self.selected.saturating_sub(1),
            "down" => (self.selected + 1).min(self.hits.len() - 1),
            _ => return,
        };
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.stop_propagation();
        cx.notify();
    }

    fn item(&self, i: usize, hit: &Hit, cx: &Context<Self>) -> impl IntoElement + use<> {
        let colors = self.colors;
        let (icon, tint) = if hit.dir {
            ("folder", colors.folder)
        } else {
            ("file", colors.secondary)
        };
        let parent = hit.path.parent().unwrap_or(&hit.path);
        let owner = self.deck.clone();
        let path = hit.path.clone();
        let full_path = SharedString::from(hit.path.display().to_string());
        row()
            .id(("hit", i))
            .role(Role::Button)
            .aria_label(full_path.clone())
            .tooltip(move |window, cx| Tooltip::new(full_path.clone()).build(window, cx))
            .w_full()
            .h(px(48.) + self.font.extra_height() * 2.)
            .px(px(10.))
            .gap(px(10.))
            .rounded_md()
            .cursor_pointer()
            .when(i == self.selected, |s| s.bg(colors.selection))
            .when(i != self.selected, |s| s.hover(|s| s.bg(colors.strip)))
            .child(glyph(icon, 18., tint))
            .child(
                column()
                    .flex_1()
                    .child(self.font.label(files::label(&hit.path), 14., colors.ink))
                    .child(
                        self.font
                            .label(parent.display().to_string(), 12., colors.muted),
                    ),
            )
            .when(i == self.selected, |s| {
                s.child(glyph("corner-down-left", 15., colors.accent))
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, _, _, cx| {
                    s.selected = i;
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |s, _, window, cx| {
                if s.open(i, cx) {
                    window.close_dialog(cx);
                }
            }))
            .context_menu(move |menu, _, _| {
                let target = PathMenu {
                    owner: owner.clone(),
                    path: &path,
                };
                menu.item(target.copy_path())
            })
    }
}

impl Render for SearchDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors;
        let scope = match &self.scope {
            Scope::Folder(path) => Some(
                row()
                    .gap(px(6.))
                    .child(glyph("folder", 14., colors.folder))
                    .child(text(path.display().to_string(), 12., colors.secondary)),
            ),
            Scope::All => Some(row().child(text(t!("search.all"), 12., colors.secondary))),
            #[cfg(target_os = "macos")]
            Scope::Spotlight => None,
        };
        let view = cx.entity();
        column()
            .gap(px(10.))
            .capture_key_down(cx.listener(Self::key))
            .children(scope)
            .child(
                Input::new(&self.input)
                    .prefix(glyph("search", 16., colors.muted))
                    .cleanable(true),
            )
            .child(text(self.status.clone(), 12., colors.secondary).h(px(18.)))
            .child(
                div().h(px(288.)).w_full().child(
                    uniform_list("search-hits", self.hits.len(), move |range, _, cx| {
                        view.update(cx, |s, cx| {
                            range
                                .filter_map(|i| s.hits.get(i).map(|hit| s.item(i, hit, cx)))
                                .collect::<Vec<_>>()
                        })
                    })
                    .track_scroll(&self.scroll)
                    .size_full(),
                ),
            )
    }
}
