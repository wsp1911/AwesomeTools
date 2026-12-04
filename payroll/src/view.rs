//! The frame around everything: header, body, editor form and footer.

use std::path::{Path, PathBuf};

use cpui::{IconName, Sizing, Ui};

use crate::app::{DELETE_DIALOG, Payroll};
use crate::format::yuan;
use crate::model::{ALL_MONTHS, Row};

/// The trailing windows the header offers, in months.
const WINDOWS: [(u32, &str); 5] = [
    (3, "近3月"),
    (6, "近6月"),
    (12, "近1年"),
    (24, "近2年"),
    (ALL_MONTHS, "全部"),
];

impl Payroll {
    /// Title, the window choice and the button that starts a new record.
    pub(crate) fn header(&mut self, ui: &mut Ui) {
        let mut choice = Some(self.store.window);
        let mut changed = false;
        let mut add = false;
        let subtitle = self.subtitle();

        ui.column().w_fill().children(|ui| {
            ui.row()
                .w_fill()
                .px(20)
                .py(14)
                .gap(12)
                .items_center()
                .children(|ui| {
                    ui.icon(IconName::Wallet).size(22);
                    ui.column().gap(2).children(|ui| {
                        ui.heading("工资单");
                        ui.text(subtitle).text_sm().muted();
                    });
                    ui.spacer();
                    ui.text("统计区间").text_sm().muted();
                    changed = ui.toggle_group(&mut choice).small().children(|group| {
                        for (months, label) in WINDOWS {
                            group.item(months, label);
                        }
                    });
                    add = ui.button("新增").primary().icon(IconName::Plus).clicked();
                });
            ui.separator();
        });

        if changed && let Some(months) = choice {
            self.set_window(months);
        }
        if add {
            self.load_form(None);
        }
    }

    /// The summary, the trend bars, the table and the form below them.
    pub(crate) fn body(&mut self, ui: &mut Ui, rows: &[Row]) {
        let empty = rows.is_empty();
        ui.column().fill().gap(12).px(20).py(14).children(|ui| {
            if empty {
                ui.column().fill().center().children(|ui| {
                    ui.empty("还没有工资记录")
                        .icon(IconName::Receipt)
                        .description("在下面填第一笔：月份、应发工资、五险一金和扣税，回车保存。");
                });
            } else {
                self.summary(ui);
                self.trend(ui, rows);
                self.table(ui, rows);
            }
            self.form(ui);
        });
    }

    /// The editor: one row of fields and the three buttons that act on them.
    pub(crate) fn form(&mut self, ui: &mut Ui) {
        let editing = self.form.id.is_some();
        let hint = match self.form.implied_net() {
            Some(cents) => format!("自动 {}", yuan(cents)),
            None => "留空自动计算".to_string(),
        };
        let mut submitted = false;
        let mut save = false;
        let mut fresh = false;
        let mut remove = false;

        ui.card().w_fill().gap(10).children(|ui| {
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.text(if editing {
                        "编辑记录"
                    } else {
                        "新增记录"
                    })
                    .font_semibold();
                    ui.text("到手留空时按 应发 − 五险一金 − 扣税 计算")
                        .text_sm()
                        .muted();
                });
            ui.row().w_fill().gap(10).items_end().children(|ui| {
                submitted |= input(ui, 116, "月份", &mut self.form.month, "2025-03");
                submitted |= input(ui, 130, "应发工资", &mut self.form.gross, "0.00");
                submitted |= input(ui, 130, "五险一金", &mut self.form.social, "0.00");
                submitted |= input(ui, 110, "扣税", &mut self.form.tax, "0.00");
                submitted |= input(ui, 130, "到手", &mut self.form.net, &hint);
                submitted |= input(
                    ui,
                    Sizing::FILL,
                    "备注",
                    &mut self.form.note,
                    "如：含年终奖",
                );
                ui.row().gap(8).children(|ui| {
                    save = ui.button("保存").primary().icon(IconName::Check).clicked();
                    fresh = ui.button("新建").outline().icon(IconName::Plus).clicked();
                    if editing {
                        remove = ui.button("删除").outline().icon(IconName::Trash).clicked();
                    }
                });
            });
        });

        if save || submitted {
            self.submit();
        }
        if fresh {
            self.load_form(None);
        }
        if remove && let Some(id) = self.form.id {
            self.pending_delete = Some(id);
            ui.open_dialog(DELETE_DIALOG);
        }
    }

    /// Where the records are kept, or the first problem with the file.
    pub(crate) fn footer(&mut self, ui: &mut Ui) {
        let theme = ui.theme();
        let count = self.store.entries.len();
        let total = yuan(self.store.grand_totals().net);
        let path = short_path(&self.storage);
        let warning = self.warnings.first().cloned();

        ui.column().w_fill().children(|ui| {
            ui.separator();
            ui.row()
                .w_fill()
                .px(20)
                .py(8)
                .gap(12)
                .items_center()
                .children(|ui| {
                    ui.text(format_args!("{count} 条记录 · 累计到手 {total}"))
                        .text_sm()
                        .muted();
                    ui.spacer();
                    match warning {
                        Some(warning) => {
                            ui.text(warning).text_sm().text_color(theme.danger);
                        }
                        None => {
                            ui.text(format_args!("记录保存在 {path}")).text_sm().muted();
                        }
                    }
                });
        });
    }
}

/// One labelled text field of the form; reports whether Enter was pressed in it.
fn input(
    ui: &mut Ui,
    width: impl Into<Sizing>,
    label: &str,
    value: &mut String,
    placeholder: &str,
) -> bool {
    let mut submitted = false;
    ui.column().w(width).gap(4).children(|ui| {
        ui.text(label).text_sm().muted();
        submitted = ui.text_input(value).placeholder(placeholder).submitted();
    });
    submitted
}

/// The record path with the home directory shortened to "~".
fn short_path(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
        && let Ok(rest) = path.strip_prefix(PathBuf::from(home))
    {
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}
