//! The frame: the header, the groups of repositories, the footer and every dialog.

use std::path::{Path, PathBuf};

use cpui::{Color, FileDialog, IconName, Style, Theme, Ui};

use crate::app::{
    ADD_DIALOG, Action, DELETE_DIALOG, EDIT_DIALOG, FOLDER_KEY, GROUP_DELETE_DIALOG, GROUP_DIALOG,
    PURGE_DIALOG, Phase, RepoMan, Row, Section,
};
use crate::git::Status;
use crate::model;

/// How a status line should read.
enum Mood {
    Work,
    Good,
    Warn,
    Bad,
    Calm,
}

impl Mood {
    fn color(self, theme: &Theme) -> Color {
        match self {
            Mood::Work => theme.accent,
            Mood::Good => theme.success,
            Mood::Warn => theme.warning,
            Mood::Bad => theme.danger,
            Mood::Calm => theme.muted_foreground,
        }
    }
}

/// What one repository's status cell says, and how loudly.
fn status_line(status: Option<&Status>, phase: &Phase) -> (String, Mood) {
    match phase {
        Phase::Running(work) => (format!("{}…", work.progressive()), Mood::Work),
        Phase::Failed(error) => (format!("失败：{error}"), Mood::Bad),
        Phase::Succeeded(summary) => (summary.clone(), Mood::Good),
        Phase::Idle => {
            let Some(status) = status else {
                return ("还没检查".to_string(), Mood::Calm);
            };
            if let Some(problem) = &status.problem {
                return (problem.clone(), Mood::Bad);
            }
            if let Some(operation) = &status.operation {
                return (format!("有未完成的{operation}"), Mood::Warn);
            }
            if status.dirty {
                return ("有未提交的改动".to_string(), Mood::Warn);
            }
            if status.behind > 0 {
                return (format!("落后 {} 个提交", status.behind), Mood::Warn);
            }
            if status.ahead > 0 {
                return (format!("本地领先 {} 个提交", status.ahead), Mood::Calm);
            }
            if status.branch.is_none() && !status.missing {
                return ("HEAD 游离，切回分支再更新".to_string(), Mood::Warn);
            }
            ("已同步".to_string(), Mood::Good)
        }
    }
}

impl RepoMan {
    /// Title, search, and the batch buttons.
    pub(crate) fn header(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let theme = ui.theme();
        let subtitle = self.subtitle();
        let total = self.config.repos.len();
        let busy = self.runner.busy();
        let everything: Vec<u64> = self.config.ids(None);

        ui.column().w_fill().children(|ui| {
            ui.row()
                .w_fill()
                .px(20)
                .py(12)
                .gap(12)
                .items_center()
                .children(|ui| {
                    ui.icon(IconName::FileGit).size(22).text_color(theme.accent);
                    ui.column().gap(2).children(|ui| {
                        ui.heading("仓库管家");
                        ui.text(&subtitle).text_sm().muted();
                    });
                    ui.spacer();
                    ui.text_input(&mut self.search)
                        .placeholder("搜索名称、路径或分支")
                        .small()
                        .w(210)
                        .icon(IconName::Search)
                        .clearable();
                    if ui
                        .button("检查状态")
                        .small()
                        .outline()
                        .icon(IconName::Search)
                        .disabled(busy)
                        .clicked()
                    {
                        actions.push(Action::Inspect);
                    }
                    // Icon only: the header has no room for another label at the minimum
                    // window width, and the tooltip says the rest.
                    if ui
                        .button("刷新远端")
                        .icon(IconName::Download)
                        .icon_only()
                        .small()
                        .outline()
                        .tooltip("刷新远端：只拉取最新索引，不合并、不动工作区")
                        .disabled(busy || total == 0)
                        .clicked()
                    {
                        actions.push(Action::Fetch(everything.clone()));
                    }
                    if ui
                        .button("更新全部")
                        .small()
                        .primary()
                        .icon(IconName::Sync)
                        .disabled(busy || total == 0)
                        .clicked()
                    {
                        actions.push(Action::Update(everything.clone()));
                    }
                    if ui
                        .button("添加仓库")
                        .small()
                        .outline()
                        .icon(IconName::FolderPlus)
                        .clicked()
                    {
                        actions.push(Action::AddRepo);
                    }
                    if ui
                        .button("新建分组")
                        .small()
                        .ghost()
                        .icon(IconName::Plus)
                        .clicked()
                    {
                        actions.push(Action::NewGroup);
                    }
                });
            ui.separator();
        });
    }

    /// The list of groups, or the empty state.
    pub(crate) fn body(&mut self, ui: &mut Ui, sections: &[Section], actions: &mut Vec<Action>) {
        if sections.is_empty() {
            let no_repos = self.config.repos.is_empty();
            let mut add = false;
            ui.column().fill().center().children(|ui| {
                if no_repos {
                    add = ui
                        .empty("还没有仓库")
                        .icon(IconName::FileGit)
                        .description("选择已有的本地仓库，或粘贴仓库链接克隆到电脑。")
                        .children(|ui| {
                            ui.button("添加仓库")
                                .primary()
                                .icon(IconName::FolderPlus)
                                .clicked()
                        });
                } else {
                    ui.empty("没有匹配的仓库")
                        .icon(IconName::Search)
                        .description("换个关键词，或清空搜索框。")
                        .children(|_ui| ());
                }
            });
            if add {
                actions.push(Action::AddRepo);
            }
            return;
        }

        ui.scroll().fill().px(20).py(14).children(|ui| {
            ui.column().w_fill().gap(14).children(|ui| {
                for section in sections {
                    self.group_card(ui, section, actions);
                }
            });
        });
    }

    /// One group: its name, the batch button, and its repositories.
    fn group_card(&self, ui: &mut Ui, section: &Section, actions: &mut Vec<Action>) {
        let theme = ui.theme();
        let busy = self.runner.busy();
        let ids: Vec<u64> = section.rows.iter().map(|row| row.id).collect();

        ui.card().gap(4).children(|ui| {
            ui.row()
                .w_fill()
                .py(2)
                .gap(8)
                .items_center()
                .children(|ui| {
                    ui.icon(IconName::Folders)
                        .size(16)
                        .text_color(theme.muted_foreground);
                    ui.text(&section.name).font_semibold();
                    ui.text(format!("{} 个", section.rows.len()))
                        .text_sm()
                        .muted();
                    ui.spacer();
                    if ui
                        .button("更新本组")
                        .icon(IconName::Sync)
                        .icon_only()
                        .small()
                        .ghost()
                        .tooltip("更新本组：逐个 fetch 后快进")
                        .disabled(busy || ids.is_empty())
                        .clicked()
                    {
                        actions.push(Action::Update(ids.clone()));
                    }
                    if ui
                        .button("刷新本组远端")
                        .icon(IconName::Download)
                        .icon_only()
                        .small()
                        .ghost()
                        .tooltip("刷新本组远端：只 fetch，不合并")
                        .disabled(busy || ids.is_empty())
                        .clicked()
                    {
                        actions.push(Action::Fetch(ids.clone()));
                    }
                    if let Some(group) = section.group {
                        if ui
                            .button("重命名分组")
                            .icon(IconName::Edit)
                            .icon_only()
                            .small()
                            .ghost()
                            .tooltip("重命名分组")
                            .clicked()
                        {
                            actions.push(Action::RenameGroup(group));
                        }
                        if ui
                            .button("删除分组")
                            .icon(IconName::Trash)
                            .icon_only()
                            .small()
                            .ghost()
                            .tooltip("只删分组，仓库移到未分组")
                            .clicked()
                        {
                            actions.push(Action::DeleteGroup(group));
                        }
                    }
                });
            if section.rows.is_empty() {
                ui.text("这个分组还没有仓库，添加仓库时选它即可")
                    .text_sm()
                    .muted();
            }
            for row in &section.rows {
                self.repo_row(ui, row, actions);
            }
        });
    }

    /// One repository: what it is, where it stands, and what can be done to it.
    fn repo_row(&self, ui: &mut Ui, row: &Row, actions: &mut Vec<Action>) {
        let theme = ui.theme();
        let (label, mood) = status_line(row.status.as_ref(), &row.phase);
        let running = row.phase.is_running();
        let detail = label.clone();

        ui.container(
            Style::row()
                .w_fill()
                .py(6)
                .px(4)
                .gap(10)
                .items_center()
                .rounded(theme.radius_sm),
        )
        .hover(|style| style.bg(theme.muted))
        .children(|ui| {
            ui.column().w_fill().gap(1).children(|ui| {
                ui.row().gap(6).items_center().children(|ui| {
                    ui.text(&row.name).font_medium();
                    if row.stash {
                        ui.icon(IconName::Archive)
                            .size(12)
                            .text_color(theme.muted_foreground)
                            .tooltip("更新前自动暂存改动");
                    }
                });
                ui.text(&row.path).text_sm().muted().w_fill().truncate();
            });
            ui.row().w(126).gap(4).items_center().children(|ui| {
                ui.icon(IconName::GitBranch)
                    .size(12)
                    .text_color(theme.muted_foreground);
                ui.text(&row.branch).text_sm().truncate();
            });
            ui.row().w(210).gap(6).items_center().children(|ui| {
                if running {
                    ui.spinner().size(12);
                }
                ui.text(&label)
                    .text_sm()
                    .text_color(mood.color(&theme))
                    .w_fill()
                    .truncate()
                    .tooltip(&detail);
            });
            ui.text(
                row.updated
                    .clone()
                    .unwrap_or_else(|| "从未更新".to_string()),
            )
            .text_sm()
            .muted()
            .w(104);
            ui.row().gap(4).items_center().children(|ui| {
                if ui
                    .button("更新")
                    .icon(IconName::Refresh)
                    .icon_only()
                    .small()
                    .ghost()
                    .tooltip("更新这个仓库：fetch 后快进")
                    .disabled(running)
                    .clicked()
                {
                    actions.push(Action::Update(vec![row.id]));
                }
                if ui
                    .button("刷新远端")
                    .icon(IconName::Download)
                    .icon_only()
                    .small()
                    .ghost()
                    .tooltip("刷新远端：只 fetch，不合并")
                    .disabled(running)
                    .clicked()
                {
                    actions.push(Action::Fetch(vec![row.id]));
                }
                if ui
                    .button("设置")
                    .icon(IconName::Gear)
                    .icon_only()
                    .small()
                    .ghost()
                    .tooltip("分支、分组、自动暂存与删除")
                    .clicked()
                {
                    actions.push(Action::Edit(row.id));
                }
                if ui
                    .button("打开")
                    .icon(IconName::FolderOpen)
                    .icon_only()
                    .small()
                    .ghost()
                    .tooltip("在文件管理器中打开")
                    .clicked()
                {
                    actions.push(Action::Reveal(row.id));
                }
            });
        });
        ui.separator();
    }

    /// What is on disk, how far the batch is, and the way to its log.
    pub(crate) fn footer(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let theme = ui.theme();
        let repos = self.config.repos.len();
        let groups = self.config.groups.len();
        let progress = self.batch_activity();
        let warning = self.warnings.first().cloned();
        let storage = short_path(&self.storage);

        ui.column().w_fill().children(|ui| {
            ui.separator();
            ui.row()
                .w_fill()
                .px(20)
                .py(8)
                .gap(10)
                .items_center()
                .children(|ui| {
                    match progress {
                        Some((work, done, total)) => {
                            ui.spinner().size(13);
                            ui.text(format!("{} {done}/{total}", work.progressive()))
                                .text_sm();
                        }
                        None if self.cloning.is_some() => {
                            ui.spinner().size(13);
                            ui.text("正在克隆…").text_sm();
                        }
                        None => {
                            ui.text(format!("{repos} 个仓库 · {groups} 个分组"))
                                .text_sm()
                                .muted();
                        }
                    }
                    ui.spacer();
                    match warning {
                        Some(warning) => {
                            ui.text(warning)
                                .text_sm()
                                .text_color(theme.danger)
                                .w_fill()
                                .truncate();
                        }
                        None => {
                            ui.text(format!("列表保存在 {storage}"))
                                .text_sm()
                                .muted()
                                .w_fill()
                                .truncate();
                        }
                    }
                    if ui
                        .button("日志")
                        .small()
                        .ghost()
                        .icon(IconName::Folder)
                        .tooltip("打开日志文件夹")
                        .clicked()
                    {
                        actions.push(Action::OpenLogs);
                    }
                });
        });
    }

    /// Every dialog the app can show; each draws itself only while open.
    pub(crate) fn dialogs(&mut self, ui: &mut Ui) {
        self.add_dialog(ui);
        self.edit_dialog(ui);
        self.group_dialog(ui);
        self.delete_dialog(ui);
        self.purge_dialog(ui);
        self.group_delete_dialog(ui);
    }

    fn add_dialog(&mut self, ui: &mut Ui) {
        if !ui.is_dialog_open(ADD_DIALOG) {
            return;
        }
        let Some(mut form) = self.add.take() else {
            return;
        };
        if let Some(path) = ui
            .file_dialog_result(FOLDER_KEY)
            .and_then(|paths| paths.first())
        {
            let field = if form.from_url {
                &mut form.parent
            } else {
                &mut form.path
            };
            *field = path.display().to_string();
            form.error = None;
        }
        let theme = ui.theme();
        let options = self.group_options();
        let mut submit = false;
        let mut cancel = false;
        let mut choose = false;

        let _ = ui.dialog(ADD_DIALOG).title("添加仓库").children(|ui| {
            if let Some(request) = &self.cloning {
                let waiting = self.batch_activity().is_some();
                ui.row().gap(8).items_center().children(|ui| {
                    ui.spinner().size(14);
                    ui.text(if waiting {
                        "等待当前任务完成后克隆…"
                    } else {
                        "正在克隆，完成后将自动加入跟踪…"
                    });
                });
                let path = short_path(&request.target);
                ui.text(&path)
                    .text_sm()
                    .muted()
                    .w_fill()
                    .truncate()
                    .tooltip(&path);
                ui.row().w_fill().justify_end().children(|ui| {
                    cancel = ui.button("后台运行").outline().clicked();
                });
                return;
            }
            if ui
                .tabs(
                    &mut form.from_url,
                    &[(false, "本地仓库"), (true, "从链接克隆")],
                )
                .changed()
            {
                form.error = None;
            }
            if form.from_url {
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text("仓库链接").text_sm().muted();
                    let input = ui
                        .text_input(&mut form.url)
                        .placeholder("粘贴 HTTPS 或 SSH 链接")
                        .w_fill()
                        .response();
                    if input.changed() {
                        form.error = None;
                    }
                    submit = input.submitted();
                });
            }
            ui.column().w_fill().gap(4).children(|ui| {
                let (label, field, placeholder) = if form.from_url {
                    ("保存位置", &mut form.parent, "~/projects")
                } else {
                    ("仓库路径", &mut form.path, "~/projects/repos/codex")
                };
                ui.text(label).text_sm().muted();
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    let input = ui.key(label, |ui| {
                        ui.text_input(field)
                            .placeholder(placeholder)
                            .w_fill()
                            .response()
                    });
                    if input.changed() {
                        form.error = None;
                    }
                    submit |= input.submitted();
                    choose = ui
                        .button("选择文件夹…")
                        .outline()
                        .icon(IconName::FolderOpen)
                        .clicked();
                });
                if form.from_url {
                    let hint = match form.clone_request() {
                        Ok(request) => format!("将克隆到 {}", short_path(&request.target)),
                        Err(_) => "将在所选文件夹下新建与仓库同名的目录".into(),
                    };
                    ui.text(&hint)
                        .text_sm()
                        .muted()
                        .w_fill()
                        .truncate()
                        .tooltip(&hint);
                } else {
                    ui.text("添加后跟踪当前分支，可在设置中更改。")
                        .text_sm()
                        .muted();
                }
            });
            ui.column().w(220).gap(4).children(|ui| {
                ui.text("分组").text_sm().muted();
                ui.select(&mut form.group, &options).w_fill();
            });
            if let Some(error) = &form.error {
                ui.text(error)
                    .text_sm()
                    .text_color(theme.danger)
                    .w_fill()
                    .truncate()
                    .tooltip(error);
            }
            ui.row().w_fill().justify_end().gap(8).children(|ui| {
                cancel = ui.button("取消").ghost().clicked();
                let (label, icon) = if form.from_url {
                    ("克隆并添加", IconName::Download)
                } else {
                    ("添加", IconName::Check)
                };
                submit |= ui.button(label).primary().icon(icon).clicked();
            });
        });
        // The first frame of a dialog animates from nothing, so the state follows whether the
        // dialog is open rather than whether it drew anything.
        if choose {
            let title = if form.from_url {
                "选择保存位置"
            } else {
                "选择 Git 仓库"
            };
            ui.show_file_dialog(FOLDER_KEY, FileDialog::open_folder().title(title));
        }
        if submit {
            match self.submit_add(&form) {
                Ok(()) if form.from_url => form.error = None,
                Ok(()) => ui.close_dialog(ADD_DIALOG),
                Err(error) => form.error = Some(error),
            }
        } else if cancel {
            ui.close_dialog(ADD_DIALOG);
        }
        if ui.is_dialog_open(ADD_DIALOG) || self.cloning.is_some() {
            self.add = Some(form);
        }
    }

    fn edit_dialog(&mut self, ui: &mut Ui) {
        let Some(mut form) = self.edit.take() else {
            return;
        };
        let theme = ui.theme();
        let options = self.group_options();
        let view = self.views.get(&form.id).cloned().unwrap_or_default();
        let current = view
            .status
            .as_ref()
            .and_then(|status| status.branch.clone());
        let mut save = false;
        let mut cancel = false;
        let mut use_current = false;
        let mut remove = false;
        let mut delete = false;

        let _ = ui
            .dialog(EDIT_DIALOG)
            .title(format!("{} · 设置", form.name))
            .children(|ui| {
                ui.text(&form.path)
                    .text_sm()
                    .muted()
                    .w_fill()
                    .truncate()
                    .tooltip(&form.path);
                ui.separator();
                ui.row().w_fill().gap(10).items_end().children(|ui| {
                    ui.column().w(220).gap(4).children(|ui| {
                        ui.text("目标分支").text_sm().muted();
                        ui.text_input(&mut form.branch).w_fill();
                    });
                    ui.column().w_fill().gap(4).children(|ui| {
                        ui.text("分组").text_sm().muted();
                        ui.select(&mut form.group, &options).w_fill();
                    });
                });
                ui.row().w_fill().gap(8).items_center().children(|ui| {
                    if ui
                        .button("使用当前分支")
                        .small()
                        .ghost()
                        .icon(IconName::GitBranch)
                        .disabled(current.is_none())
                        .clicked()
                    {
                        use_current = true;
                    }
                    match &current {
                        Some(branch) => {
                            ui.text(format!("当前在 {branch}")).text_sm().muted();
                        }
                        None => {
                            ui.text("HEAD 处于游离状态").text_sm().muted();
                        }
                    }
                });
                ui.checkbox(
                    &mut form.stash,
                    "自动暂存：更新前 stash 已跟踪文件的改动，快进后再恢复",
                );
                ui.text(match &form.updated {
                    Some(stamp) => format!("上次成功更新：{stamp}"),
                    None => "还没有成功更新过".to_string(),
                })
                .text_sm()
                .muted();
                if let Some(error) = &form.error {
                    ui.text(error).text_sm().text_color(theme.danger).w_fill();
                }
                ui.separator();
                ui.row().w_fill().items_center().gap(8).children(|ui| {
                    remove = ui
                        .button("从列表移除")
                        .outline()
                        .icon(IconName::MinusCircle)
                        .clicked();
                    delete = ui
                        .button("删除仓库…")
                        .outline()
                        .danger()
                        .icon(IconName::Trash)
                        .clicked();
                    ui.spacer();
                    cancel = ui.button("取消").ghost().clicked();
                    save = ui.button("保存").primary().icon(IconName::Check).clicked();
                });
            });

        if use_current && let Some(branch) = current {
            form.branch = branch;
        }
        if save {
            match self.submit_edit(&form) {
                Ok(()) => ui.close_dialog(EDIT_DIALOG),
                Err(error) => form.error = Some(error),
            }
        } else if cancel {
            ui.close_dialog(EDIT_DIALOG);
        }
        if remove {
            self.remove_repo(form.id);
            ui.close_dialog(EDIT_DIALOG);
        }
        if delete {
            self.confirm_delete = Some(form.id);
            ui.open_dialog(DELETE_DIALOG);
            ui.close_dialog(EDIT_DIALOG);
            return;
        }
        if ui.is_dialog_open(EDIT_DIALOG) {
            self.edit = Some(form);
        }
    }

    fn group_dialog(&mut self, ui: &mut Ui) {
        let Some(mut form) = self.group_form.take() else {
            return;
        };
        let theme = ui.theme();
        let title = if form.id.is_some() {
            "重命名分组"
        } else {
            "新建分组"
        };
        let mut save = false;
        let mut cancel = false;

        let _ = ui.dialog(GROUP_DIALOG).title(title).children(|ui| {
            ui.column().w_fill().gap(4).children(|ui| {
                ui.text("分组名").text_sm().muted();
                save = ui
                    .text_input(&mut form.name)
                    .placeholder("例如：工作 / 开源 / 学习")
                    .w_fill()
                    .submitted();
            });
            if let Some(error) = &form.error {
                ui.text(error).text_sm().text_color(theme.danger).w_fill();
            }
            ui.row().w_fill().justify_end().gap(8).children(|ui| {
                cancel = ui.button("取消").ghost().clicked();
                save |= ui.button("保存").primary().icon(IconName::Check).clicked();
            });
        });

        if save {
            match self.submit_group(&form) {
                Ok(_) => ui.close_dialog(GROUP_DIALOG),
                Err(error) => form.error = Some(error),
            }
        } else if cancel {
            ui.close_dialog(GROUP_DIALOG);
        }
        if ui.is_dialog_open(GROUP_DIALOG) {
            self.group_form = Some(form);
        }
    }

    fn delete_dialog(&mut self, ui: &mut Ui) {
        let Some(id) = self.confirm_delete else {
            return;
        };
        let Some(repo) = self.config.repo(id).cloned() else {
            self.confirm_delete = None;
            return;
        };
        let name = model::repo_name(&repo.path);
        let confirmed = ui
            .alert_dialog(DELETE_DIALOG, format!("把「{name}」移到废纸篓？"))
            .description(format!(
                "整个目录 {} 会移入废纸篓，还能从那里找回来。",
                repo.path.display()
            ))
            .confirm("移到废纸篓")
            .danger()
            .confirmed();
        if confirmed {
            self.confirm_delete = None;
            self.trash_repo(id);
        } else if !ui.is_dialog_open(DELETE_DIALOG) {
            self.confirm_delete = None;
        }
    }

    fn purge_dialog(&mut self, ui: &mut Ui) {
        let Some((id, reason)) = self.confirm_purge.clone() else {
            return;
        };
        let Some(repo) = self.config.repo(id).cloned() else {
            self.confirm_purge = None;
            return;
        };
        let name = model::repo_name(&repo.path);
        let confirmed = ui
            .alert_dialog(PURGE_DIALOG, format!("永久删除「{name}」？"))
            .description(format!(
                "移入废纸篓失败（{reason}）。永久删除会直接删掉 {} 及其中所有文件，无法恢复。",
                repo.path.display()
            ))
            .confirm("永久删除")
            .danger()
            .confirmed();
        if confirmed {
            self.confirm_purge = None;
            self.purge_repo(id);
        } else if !ui.is_dialog_open(PURGE_DIALOG) {
            self.confirm_purge = None;
        }
    }

    fn group_delete_dialog(&mut self, ui: &mut Ui) {
        let Some(id) = self.confirm_group else {
            return;
        };
        let Some(group) = self.config.group(id) else {
            self.confirm_group = None;
            return;
        };
        let name = group.name.clone();
        let count = self
            .config
            .repos
            .iter()
            .filter(|repo| repo.group == Some(id))
            .count();
        let confirmed = ui
            .alert_dialog(GROUP_DELETE_DIALOG, format!("删除分组「{name}」？"))
            .description(format!(
                "组里的 {count} 个仓库会移到未分组，目录和设置都不受影响。"
            ))
            .confirm("删除分组")
            .danger()
            .confirmed();
        if confirmed {
            self.confirm_group = None;
            self.delete_group(id);
        } else if !ui.is_dialog_open(GROUP_DELETE_DIALOG) {
            self.confirm_group = None;
        }
    }
}

/// The list file's path with the home directory shortened to "~".
fn short_path(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
        && let Ok(rest) = path.strip_prefix(PathBuf::from(home))
    {
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::Work;

    #[test]
    fn a_row_nobody_looked_at_says_so_instead_of_guessing_a_branch() {
        let (label, _) = status_line(None, &Phase::Idle);
        assert_eq!(label, "还没检查");
    }

    #[test]
    fn the_status_line_reads_the_most_urgent_fact_first() {
        let problem = Status {
            problem: Some("目录不存在".into()),
            dirty: true,
            behind: 3,
            ..Status::default()
        };
        assert_eq!(status_line(Some(&problem), &Phase::Idle).0, "目录不存在");

        let dirty = Status {
            dirty: true,
            behind: 3,
            ..Status::default()
        };
        assert_eq!(status_line(Some(&dirty), &Phase::Idle).0, "有未提交的改动");

        let behind = Status {
            branch: Some("main".into()),
            behind: 3,
            ..Status::default()
        };
        assert_eq!(status_line(Some(&behind), &Phase::Idle).0, "落后 3 个提交");

        let clean = Status {
            branch: Some("main".into()),
            ..Status::default()
        };
        assert_eq!(status_line(Some(&clean), &Phase::Idle).0, "已同步");
    }

    #[test]
    fn a_running_or_finished_update_hides_the_inspection_behind_it() {
        let clean = Status {
            branch: Some("main".into()),
            ..Status::default()
        };
        let running = Phase::Running(Work::Update);
        assert_eq!(status_line(Some(&clean), &running).0, "更新中…");
        let fetching = Phase::Running(Work::Fetch);
        assert_eq!(status_line(Some(&clean), &fetching).0, "刷新中…");
        assert_eq!(
            status_line(Some(&clean), &Phase::Succeeded("更新 2 个提交".into())).0,
            "更新 2 个提交"
        );
        assert_eq!(
            status_line(Some(&clean), &Phase::Failed("有未提交的改动".into())).0,
            "失败：有未提交的改动"
        );
    }
}
