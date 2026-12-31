use super::*;
use crate::archive::{self, Destination};

pub(crate) struct PathMenu<'a> {
    pub(crate) owner: WeakEntity<Deck>,
    pub(crate) path: &'a Path,
}

impl PathMenu<'_> {
    pub(crate) fn copy_path(&self) -> PopupMenuItem {
        self.item(
            t!("menu.copy_path"),
            IconName::Route,
            |deck, path, _, cx| deck.copy_path(&path, cx),
        )
    }

    fn properties(&self) -> PopupMenuItem {
        self.item(t!("menu.properties"), IconName::Info, Deck::show_properties)
    }

    fn search(&self, pane: PaneIndex) -> PopupMenuItem {
        self.item(
            t!("search.folder"),
            IconName::FolderSearch,
            move |deck, path, window, cx| {
                deck.open_search(pane, Some(path), window, cx);
            },
        )
    }

    fn open_in_terminal(&self) -> PopupMenuItem {
        self.item(
            t!("menu.open_in_terminal"),
            IconName::SquareTerminal,
            |deck, path, _, cx| deck.open_in_terminal(path, cx),
        )
    }

    fn open_menu(
        &self,
        menu: PopupMenu,
        pane_index: PaneIndex,
        dir: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> PopupMenu {
        let icon = if dir {
            IconName::FolderOpen
        } else {
            IconName::ExternalLink
        };
        menu.item(self.item(t!("menu.open"), icon, move |deck, path, _, cx| {
            deck.activate(pane_index, path, dir, cx)
        }))
        .when(dir, |menu| {
            menu.item(self.item(
                t!("menu.open_new_tab"),
                IconName::CopyPlus,
                move |deck, path, _, cx| deck.open_tab(pane_index, path, None, cx),
            ))
        })
        .item(self.open_with_menu(dir, window, cx))
        .when(dir, |menu| {
            menu.item(self.search(pane_index))
                .item(self.open_in_terminal())
        })
        .separator()
    }

    fn entry_menu(
        &self,
        mut menu: PopupMenu,
        pane_index: PaneIndex,
        dir: bool,
        paths: Rc<Vec<PathBuf>>,
        can_extract: bool,
        tagged: bool,
    ) -> PopupMenu {
        let single = paths.len() == 1;
        let sources = paths.clone();
        menu = menu.item(
            self.item(
                t!("menu.compress"),
                IconName::FileArchive,
                move |deck, _, window, cx| {
                    deck.prompt_compress(sources.clone(), dir, window, cx);
                },
            )
            .disabled(archive::compression_folder(&paths).is_none()),
        );
        if can_extract {
            for (label, icon, destination) in [
                (
                    t!("menu.extract_folder"),
                    IconName::FolderDown,
                    Destination::Folder,
                ),
                (
                    t!("menu.extract_here"),
                    IconName::ArchiveRestore,
                    Destination::Here,
                ),
            ] {
                let paths = paths.clone();
                menu = menu.item(self.item(label, icon, move |deck, _, _, cx| {
                    deck.extract(paths.to_vec(), destination, cx);
                }));
            }
        }
        menu = menu.separator();
        for (label, icon, action) in [
            (t!("menu.copy"), IconName::Copy, ClipboardAction::Copy),
            (t!("menu.cut"), IconName::Scissors, ClipboardAction::Cut),
        ] {
            let paths = paths.clone();
            menu = menu.item(self.item(label, icon, move |deck, _, _, cx| {
                deck.put_files(&paths, action, cx)
            }));
        }
        menu.when(single, |menu| {
            menu.item(self.copy_path()).item(self.item(
                t!("menu.rename"),
                IconName::TextCursorInput,
                move |deck, path, w, cx| deck.rename_entry(pane_index, path, w, cx),
            ))
        })
        .item(
            self.item(t!("menu.delete"), IconName::Trash, move |deck, _, w, cx| {
                deck.confirm_delete(paths.to_vec(), w, cx)
            }),
        )
        .when(single, |menu| {
            menu.separator()
                .when(!tagged, |menu| {
                    menu.item(self.item(
                        t!("menu.paste_current"),
                        IconName::ClipboardPaste,
                        move |deck, _, _, cx| deck.paste(pane_index, cx),
                    ))
                })
                .item(self.properties())
        })
    }

    pub(super) fn item(
        &self,
        label: impl Into<SharedString>,
        icon: IconName,
        action: impl Fn(&mut Deck, PathBuf, &mut Window, &mut Context<Deck>) + 'static,
    ) -> PopupMenuItem {
        let owner = self.owner.clone();
        let path = self.path.to_owned();
        PopupMenuItem::new(label)
            .icon(icon)
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |deck, cx| action(deck, path.clone(), window, cx));
            })
    }

    pub(super) fn for_entry(
        &self,
        menu: PopupMenu,
        pane: PaneIndex,
        index: usize,
        dir: bool,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let Some(deck) = self.owner.upgrade() else {
            return menu;
        };
        let tab = deck.read(cx).workspace[pane].tab();
        let tagged = matches!(tab.location, Location::Tag(_));
        let path = self.path;
        let (paths, can_extract) = if tab.selected.contains(index) {
            (
                tab.selected_paths(),
                tab.selected_entries()
                    .all(|e| !e.dir && archive::supported(&e.path)),
            )
        } else {
            (vec![path.to_owned()], !dir && archive::supported(path))
        };
        let menu = menu.when(paths.len() == 1, |menu| {
            self.open_menu(menu, pane, dir, window, cx)
        });
        let menu = menu.when(tagged && paths.len() == 1, |menu| {
            menu.item(self.item(
                t!("tags.reveal"),
                IconName::FolderOpen,
                move |deck, path, _, cx| {
                    if let Some(parent) = path.parent() {
                        deck.open_tab(pane, parent.to_owned(), path.file_name(), cx);
                    }
                },
            ))
        });
        let paths = Rc::new(paths);
        let menu = Deck::tag_menu(self.owner.clone(), paths.clone(), menu, window, cx);
        self.entry_menu(menu.separator(), pane, dir, paths, can_extract, tagged)
    }
}

impl Deck {
    pub(super) fn refresh_item(owner: &Entity<Self>, tab_id: TabId) -> PopupMenuItem {
        let owner = owner.downgrade();
        PopupMenuItem::new(t!("menu.refresh"))
            .icon(kit_icon("refresh-cw"))
            .on_click(move |_, _, cx| {
                let _ = owner.update(cx, |deck, cx| deck.refresh_tab(tab_id, cx));
            })
    }

    pub(super) fn tab_menu(
        owner: &Entity<Self>,
        pane_index: PaneIndex,
        index: usize,
        mut menu: PopupMenu,
        window: &mut Window,
        cx: &mut App,
    ) -> PopupMenu {
        let pane = &owner.read(cx).workspace[pane_index];
        let Some(tab) = pane.tabs.get(index) else {
            return menu;
        };
        let id = tab.id;
        let deck = owner.clone();
        menu = menu.item(Self::refresh_item(owner, id));
        menu = menu.item(
            PopupMenuItem::new(t!("tabs.duplicate"))
                .icon(IconName::CopyPlus)
                .on_click(move |_, _, cx| {
                    deck.update(cx, |deck, cx| deck.duplicate_tab(pane_index, id, cx));
                }),
        );
        for (name, icon, scope, enabled) in [
            (
                t!("tabs.close"),
                IconName::X,
                CloseTabs::One,
                pane.tabs.len() > 1,
            ),
            (
                t!("tabs.close_others"),
                IconName::CopyX,
                CloseTabs::Others,
                pane.tabs.len() > 1,
            ),
            (
                t!("tabs.close_right"),
                IconName::PanelRightClose,
                CloseTabs::Right,
                index + 1 < pane.tabs.len(),
            ),
        ] {
            let owner = owner.clone();
            menu = menu.item(
                PopupMenuItem::new(name)
                    .icon(icon)
                    .disabled(!enabled)
                    .on_click(move |_, _, cx| {
                        owner.update(cx, |deck, cx| {
                            if let Some(index) = deck.workspace[pane_index]
                                .tabs
                                .iter()
                                .position(|tab| tab.id == id)
                            {
                                deck.close_tabs(pane_index, index, scope, cx);
                            }
                        });
                    }),
            );
        }
        match tab.location.folder().map(Path::to_owned) {
            Some(path) => {
                Self::folder_menu(owner, pane_index, id, &path, menu.separator(), window, cx)
            }
            None => menu,
        }
    }

    pub(super) fn folder_menu(
        owner: &Entity<Self>,
        pane_index: PaneIndex,
        tab_id: TabId,
        path: &Path,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut App,
    ) -> PopupMenu {
        let target = PathMenu {
            owner: owner.downgrade(),
            path,
        };
        menu.item(target.open_with_menu(true, window, cx))
            .item(target.search(pane_index))
            .item(target.open_in_terminal())
            .item(target.item(
                t!("menu.copy_folder"),
                IconName::Copy,
                |deck, path, _, cx| deck.put_files(&[path], ClipboardAction::Copy, cx),
            ))
            .item(target.copy_path())
            .item(target.item(
                t!("menu.paste_here"),
                IconName::ClipboardPaste,
                |deck, path, _, cx| deck.paste_into(path, cx),
            ))
            .separator()
            .item(target.item(
                t!("menu.new_file"),
                IconName::FilePlus,
                move |deck, path, w, cx| deck.prompt_create(Create::File, path, w, cx),
            ))
            .item(target.item(
                t!("menu.new_folder"),
                IconName::FolderPlus,
                move |deck, path, w, cx| deck.prompt_create(Create::Folder, path, w, cx),
            ))
            .item(
                target
                    .item(
                        t!("menu.rename_folder"),
                        IconName::FolderPen,
                        move |deck, path, w, cx| {
                            deck.rename_folder(pane_index, tab_id, path, w, cx)
                        },
                    )
                    .disabled(path.parent().is_none()),
            )
            .item(target.properties())
    }
}
