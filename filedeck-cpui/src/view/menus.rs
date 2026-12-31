use super::*;
use filedeck_core::archive::{self, Destination};

pub(super) fn modes() -> [(ViewMode, Icon, std::borrow::Cow<'static, str>); 3] {
    [
        (ViewMode::Icons, Icon::Table, t!("view.icons")),
        (ViewMode::List, Icon::List, t!("view.list")),
        (ViewMode::Compact, Icon::SplitView, t!("view.compact")),
    ]
}
impl Frame<'_> {
    pub(super) fn modes(&mut self, ui: &mut Ui<'_>, p: PaneIndex, tab: &Tab) {
        for (mode, icon, name) in modes() {
            if ui
                .menu_item(name)
                .icon(icon)
                .checked(tab.view.mode == mode)
                .clicked()
            {
                self.do_it(p, Action::View(FileView { mode, ..tab.view }));
            }
        }
    }
    pub(super) fn icon_sizes(&mut self, ui: &mut Ui<'_>, p: PaneIndex, tab: &Tab) {
        let names = [
            t!("view.small"),
            t!("view.medium"),
            t!("view.large"),
            t!("view.extra_large"),
        ];
        for (icon_size, label) in IconSize::ALL.into_iter().zip(names) {
            let next = FileView {
                mode: ViewMode::Icons,
                icon_size,
            };
            if ui
                .menu_item(t!(
                    "view.icon_size",
                    size = label,
                    pixels = icon_size.edge()
                ))
                .checked(tab.view == next)
                .clicked()
            {
                self.do_it(p, Action::View(next));
            }
        }
    }
    fn view_menu(&mut self, ui: &mut Ui<'_>, p: PaneIndex, tab: &Tab) {
        for (mode, _, name) in modes().into_iter().skip(1) {
            if ui.menu_item(name).checked(tab.view.mode == mode).clicked() {
                self.do_it(p, Action::View(FileView { mode, ..tab.view }));
            }
        }
        ui.menu_separator();
        self.icon_sizes(ui, p, tab);
        if let Some(path) = tab.location.folder() {
            ui.menu_separator();
            if ui
                .menu_item(t!("view.remember"))
                .checked(self.d.workspace.folder_views.contains_key(path))
                .clicked()
            {
                self.do_it(p, Action::Remember);
            }
        }
    }
    pub(super) fn tab_menu(&mut self, ui: &mut Ui<'_>, p: PaneIndex, i: usize) {
        let pane = &self.d.workspace[p];
        let tab = &pane.tabs[i];
        if ui
            .menu_item(t!("menu.refresh"))
            .icon(Icon::Refresh)
            .clicked()
        {
            self.do_it(p, Action::Reload(tab.id));
        }
        if ui
            .menu_item(t!("tabs.duplicate"))
            .icon(Icon::Copy)
            .clicked()
        {
            self.do_it(p, Action::Duplicate(tab.id));
        }
        for (label, scope, disabled) in [
            (t!("tabs.close"), CloseTabs::One, pane.tabs.len() == 1),
            (
                t!("tabs.close_others"),
                CloseTabs::Others,
                pane.tabs.len() == 1,
            ),
            (
                t!("tabs.close_right"),
                CloseTabs::Right,
                i + 1 == pane.tabs.len(),
            ),
        ] {
            if ui.menu_item(label).disabled(disabled).clicked() {
                self.do_it(p, Action::Close(i, scope));
            }
        }
        if let Some(path) = tab.location.folder() {
            ui.menu_separator();
            self.folder_menu(ui, p, tab.id, path);
        }
    }
    pub(super) fn blank_menu(&mut self, ui: &mut Ui<'_>, p: PaneIndex, tab: &Tab) {
        if ui
            .menu_item(t!("menu.refresh"))
            .icon(Icon::Refresh)
            .clicked()
        {
            self.do_it(p, Action::Refresh);
        }
        if tab.location != Location::Computer {
            ui.submenu(t!("view.title"))
                .icon(Icon::List)
                .children(|ui| self.view_menu(ui, p, tab));
        }
        if let Some(path) = tab.location.folder() {
            ui.menu_separator();
            self.folder_menu(ui, p, tab.id, path);
        }
    }
    fn open_with(&mut self, ui: &mut Ui<'_>, p: PaneIndex, path: &Path, dir: bool) {
        let target = || open_with::Target {
            path: path.to_owned(),
            dir,
        };
        ui.submenu(t!("menu.open_with"))
            .icon(Icon::ExternalLink)
            .children(|ui| {
                if !self.s.apps.as_ref().is_some_and(|v| v.0 == path) {
                    self.s.apps = Some((path.to_owned(), None));
                    let t = target();
                    self.d.jobs.submit(&ui.waker(), move || {
                        let apps = t.applications();
                        Event::Apps(t.path, apps)
                    });
                }
                if let Some((_, Some(apps))) = &self.s.apps {
                    if apps.default.is_none() && apps.others.is_empty() {
                        ui.menu_label(t!("menu.no_apps"));
                    }
                    for app in apps.default.iter().chain(&apps.others) {
                        let name = if apps.default.as_ref().is_some_and(|a| a.id == app.id) {
                            format!("{} · {}", app.name, t!("menu.default_app"))
                        } else {
                            app.name.clone()
                        };
                        let item = ui.menu_item(name);
                        let item = if let Some(img) = &app.icon {
                            item.icon(&media::bitmap(img.as_ref().clone()))
                        } else {
                            item
                        };
                        if item.clicked() {
                            self.next = Some((p, Action::Launch(target(), Some(app.id.clone()))));
                        }
                    }
                } else {
                    ui.menu_label(t!("menu.loading_apps"));
                }
                ui.menu_separator();
                if ui.menu_item(t!("menu.other_app")).clicked() {
                    self.do_it(p, Action::Launch(target(), None));
                }
                if !dir && ui.menu_item(t!("menu.change_default")).clicked() {
                    #[cfg(not(windows))]
                    self.do_it(p, Action::Defaults(path.to_owned()));
                    #[cfg(windows)]
                    self.do_it(p, Action::Dialog(Dialog::WindowsDefault(path.to_owned())));
                }
            });
    }
    fn directory_actions(&mut self, ui: &mut Ui<'_>, p: PaneIndex, path: &Path) {
        if ui
            .menu_item(t!("search.folder"))
            .icon(Icon::Search)
            .clicked()
        {
            self.do_it(p, Action::Search(Some(path.into())));
        }
        if ui
            .menu_item(t!("menu.open_in_terminal"))
            .icon(Icon::Terminal)
            .clicked()
        {
            self.do_it(p, Action::Terminal(path.into()));
        }
    }
    fn folder_menu(&mut self, ui: &mut Ui<'_>, p: PaneIndex, id: TabId, path: &Path) {
        self.open_with(ui, p, path, true);
        self.directory_actions(ui, p, path);
        if ui
            .menu_item(t!("menu.copy_folder"))
            .icon(Icon::Copy)
            .clicked()
        {
            self.do_it(p, Action::Put(vec![path.into()], ClipboardAction::Copy));
        }
        if ui
            .menu_item(t!("menu.copy_path"))
            .icon(Icon::Link)
            .clicked()
        {
            ui.copy_text(path.display());
            self.do_it(p, Action::CopiedPath);
        }
        if ui
            .menu_item(t!("menu.paste_here"))
            .icon(Icon::Clipboard)
            .clicked()
        {
            self.do_it(p, Action::Paste(path.into()));
        }
        ui.menu_separator();
        for (dir, title, icon) in [
            (false, t!("menu.new_file"), Icon::FilePlus),
            (true, t!("menu.new_folder"), Icon::FolderPlus),
        ] {
            if ui.menu_item(title).icon(icon).clicked() {
                self.do_it(p, Action::Dialog(Dialog::create(path, dir)));
            }
        }
        if ui
            .menu_item(t!("menu.rename_folder"))
            .icon(Icon::Edit)
            .disabled(path.file_name().is_none())
            .clicked()
        {
            self.do_it(p, Action::EditFolder(id, path.into()));
        }
        if ui
            .menu_item(t!("menu.properties"))
            .icon(Icon::Info)
            .clicked()
        {
            self.do_it(p, Action::Dialog(Dialog::Properties(path.into())));
        }
    }
    pub(super) fn entry_menu(&mut self, ui: &mut Ui<'_>, p: PaneIndex, tab: &Tab, i: usize) {
        let Some(e) = tab.entries.get(i) else {
            return;
        };
        let paths = if tab.selected.contains(i) {
            tab.selected_paths()
        } else {
            vec![e.path.clone()]
        };
        if paths.len() == 1 {
            if ui
                .menu_item(t!("menu.open"))
                .icon(Icon::FolderOpen)
                .clicked()
            {
                self.do_it(p, Action::Open(i));
            }
            if e.dir
                && ui
                    .menu_item(t!("menu.open_new_tab"))
                    .icon(Icon::Plus)
                    .clicked()
            {
                self.do_it(p, Action::NewTab(e.path.clone()));
            }
            self.open_with(ui, p, &e.path, e.dir);
            if e.dir {
                self.directory_actions(ui, p, &e.path);
            }
            if matches!(tab.location, Location::Tag(_))
                && ui.menu_item(t!("tags.reveal")).clicked()
                && let Some(parent) = e.path.parent()
            {
                self.do_it(
                    p,
                    Action::Reveal(parent.into(), e.path.file_name().map(ToOwned::to_owned)),
                );
            }
            ui.menu_separator();
        }
        ui.submenu(t!("sidebar.tags"))
            .icon(Icon::Tag)
            .children(|ui| {
                for tag in Tag::ALL {
                    let all = paths.iter().all(|path| self.d.tags.contains(tag, path));
                    if ui.menu_item(tag.label()).checked(all).clicked() {
                        self.do_it(p, Action::Toggle(paths.clone(), Some(tag)));
                    }
                }
                ui.menu_separator();
                if ui.menu_item(t!("tags.clear")).clicked() {
                    self.do_it(p, Action::Toggle(paths.clone(), None));
                }
            });
        if ui
            .menu_item(t!("menu.compress"))
            .icon(Icon::Archive)
            .disabled(archive::compression_folder(&paths).is_none())
            .clicked()
        {
            self.do_it(p, Action::Dialog(Dialog::compress(paths.clone())));
        }
        if paths.iter().all(|path| archive::supported(path)) {
            for (title, dest) in [
                (t!("menu.extract_folder"), Destination::Folder),
                (t!("menu.extract_here"), Destination::Here),
            ] {
                if ui.menu_item(title).clicked() {
                    self.do_it(
                        p,
                        Action::Run(Operation::Batch(paths.clone(), Batch::Extract(dest))),
                    );
                }
            }
        }
        ui.menu_separator();
        for (title, icon, action) in [
            (t!("menu.copy"), Icon::Copy, ClipboardAction::Copy),
            (t!("menu.cut"), Icon::Scissors, ClipboardAction::Cut),
        ] {
            if ui.menu_item(title).icon(icon).clicked() {
                self.do_it(p, Action::Put(paths.clone(), action));
            }
        }
        if paths.len() == 1 {
            if ui
                .menu_item(t!("menu.copy_path"))
                .icon(Icon::Link)
                .clicked()
            {
                ui.copy_text(e.path.display());
                self.do_it(p, Action::CopiedPath);
            }
            if ui.menu_item(t!("menu.rename")).icon(Icon::Edit).clicked() {
                self.do_it(p, Action::Edit(e.path.clone(), e.dir));
            }
        }
        if ui
            .menu_item(t!("menu.delete"))
            .icon(Icon::Trash)
            .danger()
            .clicked()
        {
            self.do_it(p, Action::Dialog(Dialog::Trash(paths.clone())));
        }
        if let Some(path) = tab.location.folder()
            && ui
                .menu_item(t!("menu.paste_current"))
                .icon(Icon::Clipboard)
                .clicked()
        {
            self.do_it(p, Action::Paste(path.into()));
        }
        if paths.len() == 1
            && ui
                .menu_item(t!("menu.properties"))
                .icon(Icon::Info)
                .clicked()
        {
            self.do_it(p, Action::Dialog(Dialog::Properties(e.path.clone())));
        }
    }
}
