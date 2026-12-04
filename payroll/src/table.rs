//! The month table: one row per record, with the trailing total ending at its month.

use cpui::{Align, TableColumn, Ui};

use crate::app::Payroll;
use crate::format::{money, window_label};
use crate::model::Row;

impl Payroll {
    /// Draws the records newest first and opens the one that is clicked.
    pub(crate) fn table(&mut self, ui: &mut Ui, rows: &[Row]) {
        let theme = ui.theme();
        let trailing = format!("{}到手", window_label(self.store.window));
        let mut selected = self
            .selected
            .and_then(|id| rows.iter().position(|row| row.entry.id == id));
        let before = selected;
        let mut activated = None;

        ui.card().w_fill().h_fill().gap(8).children(|ui| {
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.text("明细").text_sm().muted();
                    ui.text("合计列从每行所在月份往前推，点一行即可修改")
                        .text_sm()
                        .muted();
                });

            let columns = [
                TableColumn::new("月份").w(88),
                TableColumn::new("应发工资").w(122).align(Align::End),
                TableColumn::new("五险一金").w(122).align(Align::End),
                TableColumn::new("扣税").w(104).align(Align::End),
                TableColumn::new("到手").w(122).align(Align::End),
                TableColumn::new(&trailing).w(140).align(Align::End),
                TableColumn::new("月均到手").w(118).align(Align::End),
                TableColumn::new("备注").w_fill(),
            ];

            let response = ui
                .table(&columns, rows.len())
                .h_fill()
                .selected(&mut selected)
                .show(|row, i| {
                    let record = &rows[i];
                    row.text(&record.entry.month);
                    row.text(money(record.entry.gross));
                    row.text(money(record.entry.social));
                    row.text(money(record.entry.tax));
                    row.cell(|ui| {
                        ui.text(money(record.entry.net))
                            .font_semibold()
                            .text_color(theme.accent);
                    });
                    row.text(money(record.totals.net));
                    row.text(money(record.totals.average_net()));
                    if record.entry.note.is_empty() {
                        row.text("—").muted();
                    } else {
                        row.text(&record.entry.note).truncate();
                    }
                });
            activated = response.activated();
        });

        if let Some(index) = activated {
            self.load_form(Some(rows[index].entry.id));
        } else if selected != before
            && let Some(index) = selected
        {
            self.selected = Some(rows[index].entry.id);
        }
    }
}
