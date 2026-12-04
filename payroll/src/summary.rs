//! The summary cards and the monthly bars above the table.

use cpui::{Color, Style, Ui};

use crate::app::Payroll;
use crate::format::{month_short, percent, window_label, yuan};
use crate::model::Row;

/// How tall the bar area is, in logical pixels, and how many months it shows.
const TREND_HEIGHT: f32 = 108.0;
const TREND_BARS: usize = 12;

impl Payroll {
    /// Four cards: what the chosen window adds up to, and the newest month's share.
    pub(crate) fn summary(&mut self, ui: &mut Ui) {
        let theme = ui.theme();
        let totals = self.store.window_totals();
        let label = window_label(self.store.window);
        let caption = match self.store.window_range() {
            Some((start, end)) => format!("{start} ~ {end} · {} 条", totals.count),
            None => String::new(),
        };
        let average = format!(
            "月均应发 {} · 到手率 {}",
            yuan(totals.average_gross()),
            share(totals.net, totals.gross)
        );
        let social = format!("占应发 {}", share(totals.social, totals.gross));
        let tax = format!("占应发 {}", share(totals.tax, totals.gross));

        ui.row().w_fill().gap(12).children(|ui| {
            card(
                ui,
                &format!("{label}到手"),
                yuan(totals.net),
                caption,
                theme.accent,
            );
            card(
                ui,
                "应发工资",
                yuan(totals.gross),
                average,
                theme.foreground,
            );
            card(
                ui,
                "五险一金",
                yuan(totals.social),
                social,
                theme.foreground,
            );
            card(ui, "扣税", yuan(totals.tax), tax, theme.foreground);
        });
    }

    /// Bars of the newest months, with the selected record highlighted.
    pub(crate) fn trend(&mut self, ui: &mut Ui, rows: &[Row]) {
        let theme = ui.theme();
        let mut bars: Vec<&Row> = rows.iter().take(TREND_BARS).collect();
        bars.reverse();
        let peak = bars
            .iter()
            .map(|row| row.entry.net.max(0))
            .max()
            .unwrap_or(0)
            .max(1);
        let selected = self.selected;
        let caption = format!("最高 {}", yuan(peak));
        let span = match (bars.first(), bars.last()) {
            (Some(first), Some(last)) => {
                format!("{} ~ {}", first.entry.month, last.entry.month)
            }
            _ => "最近几个月".to_string(),
        };

        ui.card().w_fill().gap(8).children(|ui| {
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.text(format_args!("每月到手 · {span}")).text_sm().muted();
                    ui.text(caption).text_sm().muted();
                });
            ui.row()
                .w_fill()
                .h(TREND_HEIGHT)
                .gap(6)
                .items_end()
                .children(|ui| {
                    for row in &bars {
                        let scaled = row.entry.net.max(0) as f32 / peak as f32;
                        let height = (scaled * (TREND_HEIGHT - 26.0)).max(3.0);
                        let color = if selected == Some(row.entry.id) {
                            theme.accent
                        } else {
                            theme.accent.alpha(0.32)
                        };
                        let month = month_short(&row.entry.month);
                        ui.column()
                            .w_fill()
                            .h_fill()
                            .justify_end()
                            .gap(4)
                            .children(|ui| {
                                ui.container(
                                    Style::column()
                                        .w_fill()
                                        .h(height)
                                        .bg(color)
                                        .rounded(theme.radius_sm),
                                );
                                ui.text(month).text_sm().muted();
                            });
                    }
                });
        });
    }
}

/// One summary card: a label, a big number and a caption under it.
fn card(ui: &mut Ui, label: &str, value: String, caption: String, color: Color) {
    let theme = ui.theme();
    ui.card().w_fill().gap(6).children(|ui| {
        ui.text(label).text_sm().muted();
        ui.text(value)
            .text_size(theme.font_size_heading + 5.0)
            .font_semibold()
            .text_color(color);
        ui.text(caption).text_sm().muted();
    });
}

/// A share as a percentage, or a dash when there is nothing to divide by.
fn share(part: i64, whole: i64) -> String {
    if whole <= 0 {
        "—".to_string()
    } else {
        percent(part as f32 / whole as f32)
    }
}
