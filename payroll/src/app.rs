//! The payslip app: the records on disk, the editor form and the actions the interface
//! triggers.

use std::path::PathBuf;

use cpui::{App, Ui};

use crate::format::{
    current_month, money, month_from_index, month_index, parse_money, parse_month,
};
use crate::model::{self, Draft, Entry, SaveError, Store};

/// The dialog key the delete confirmation uses.
pub(crate) const DELETE_DIALOG: &str = "delete-payslip";

/// What the user is typing in the editor.
#[derive(Default)]
pub(crate) struct Form {
    /// The record being edited; None while adding a new one.
    pub id: Option<u64>,
    pub month: String,
    pub gross: String,
    pub social: String,
    pub tax: String,
    pub net: String,
    pub note: String,
}

impl Form {
    /// Empties the form for a new record in `month`.
    fn clear(&mut self, month: String) {
        *self = Form {
            month,
            ..Form::default()
        };
    }

    /// Fills the form from `entry`.
    fn fill(&mut self, entry: &Entry) {
        self.id = Some(entry.id);
        self.month = entry.month.clone();
        self.gross = money(entry.gross);
        self.social = money(entry.social);
        self.tax = money(entry.tax);
        self.net = money(entry.net);
        self.note = entry.note.clone();
    }

    /// The record the form describes, or the first thing wrong with it.
    fn draft(&self) -> Result<Draft, String> {
        let month = parse_month(&self.month)
            .ok_or_else(|| SaveError::InvalidMonth.message().to_string())?;
        let gross = amount("应发工资", &self.gross)?;
        let social = amount("五险一金", &self.social)?;
        let tax = amount("扣税", &self.tax)?;
        let net = if self.net.trim().is_empty() {
            gross - social - tax
        } else {
            amount("到手", &self.net)?
        };
        Ok(Draft {
            id: self.id,
            month,
            gross,
            social,
            tax,
            net,
            note: self.note.trim().to_string(),
        })
    }

    /// The net the other three fields imply, while the net field is left empty.
    pub(crate) fn implied_net(&self) -> Option<i64> {
        if !self.net.trim().is_empty() {
            return None;
        }
        Some(parse_money(&self.gross)? - parse_money(&self.social)? - parse_money(&self.tax)?)
    }
}

/// Reads one amount field of the form, naming it in the error.
fn amount(label: &str, value: &str) -> Result<i64, String> {
    parse_money(value).ok_or_else(|| format!("{label} 要填数字，例如 18,000.00"))
}

/// The whole application: what is on disk, what the form holds and what is selected.
pub struct Payroll {
    pub(crate) store: Store,
    pub(crate) storage: PathBuf,
    pub(crate) form: Form,
    /// The record selected in the table.
    pub(crate) selected: Option<u64>,
    /// The record the delete dialog is asking about.
    pub(crate) pending_delete: Option<u64>,
    /// Problems worth telling the user about; the footer shows the first one.
    pub(crate) warnings: Vec<String>,
    /// A message queued by an action, shown as a toast on the next frame.
    toast: Option<(String, bool)>,
}

impl Default for Payroll {
    fn default() -> Payroll {
        Payroll::new()
    }
}

impl Payroll {
    /// Opens the records on disk, falling back to an empty list with a warning.
    pub fn new() -> Payroll {
        let storage = model::storage_path();
        let store = model::load(&storage);
        Payroll::from_store(store, storage)
    }

    /// The same app on records already in memory, without touching the disk. Tests and
    /// previews use it.
    pub fn from_store(store: Store, storage: PathBuf) -> Payroll {
        let mut app = Payroll {
            form: Form::default(),
            store,
            storage,
            selected: None,
            pending_delete: None,
            warnings: Vec::new(),
            toast: None,
        };
        // Start on the newest record, so the form shows data as soon as the app opens.
        let newest = app.store.latest_month().and_then(|month| {
            app.store
                .entries
                .iter()
                .find(|entry| entry.month == month)
                .map(|entry| entry.id)
        });
        app.load_form(newest);
        app
    }

    /// Fills the form from the record `id`, or empties it for a new one.
    pub(crate) fn load_form(&mut self, id: Option<u64>) {
        match id.and_then(|id| self.store.entry(id).cloned()) {
            Some(entry) => {
                self.form.fill(&entry);
                self.selected = Some(entry.id);
                self.pending_delete = None;
            }
            None => {
                let month = self.suggested_month();
                self.form.clear(month);
                self.selected = None;
            }
        }
    }

    /// The month a new record most likely belongs to: the one after the newest.
    pub(crate) fn suggested_month(&self) -> String {
        match self.store.latest_month().and_then(month_index) {
            Some(index) => month_from_index(index + 1),
            None => current_month(),
        }
    }

    /// Writes what the form holds, and reports what happened.
    pub(crate) fn submit(&mut self) {
        let draft = match self.form.draft() {
            Ok(draft) => draft,
            Err(message) => return self.notify(message, false),
        };
        match self.store.save(draft) {
            Ok(id) => {
                self.persist();
                self.load_form(Some(id));
                let month = self.form.month.clone();
                self.notify(format!("已保存 {month}"), true);
            }
            Err(error) => self.notify(error.message().to_string(), false),
        }
    }

    /// Removes the record `id` and starts a new form.
    pub(crate) fn delete(&mut self, id: u64) {
        let Some(month) = self.store.entry(id).map(|entry| entry.month.clone()) else {
            return;
        };
        self.store.remove(id);
        self.persist();
        self.load_form(None);
        self.notify(format!("已删除 {month}"), true);
    }

    /// Switches the trailing window the totals cover.
    pub(crate) fn set_window(&mut self, months: u32) {
        if self.store.window == months {
            return;
        }
        self.store.window = months;
        self.persist();
    }

    /// Writes the records to disk, remembering the failure instead of hiding it.
    fn persist(&mut self) {
        if let Err(error) = model::save(&self.store, &self.storage) {
            let message = format!("写入 {} 失败：{error}", self.storage.display());
            if !self.warnings.contains(&message) {
                self.warnings.push(message);
            }
        }
    }

    fn notify(&mut self, message: String, ok: bool) {
        self.toast = Some((message, ok));
    }

    /// The line under the title: how many records there are and how fresh they are.
    pub(crate) fn subtitle(&self) -> String {
        match self.store.latest_month() {
            Some(month) => format!("{} 条记录 · 最新一条 {month}", self.store.entries.len()),
            None => "还没有记录".to_string(),
        }
    }

    /// The delete confirmation, shown while `pending_delete` names a record.
    fn dialogs(&mut self, ui: &mut Ui) {
        let Some(id) = self.pending_delete else {
            return;
        };
        let month = self
            .store
            .entry(id)
            .map(|entry| entry.month.clone())
            .unwrap_or_default();
        let confirmed = ui
            .alert_dialog(DELETE_DIALOG, "删除这条记录？")
            .description(format!("{month} 的工资记录会被移除，合计也随之改变。"))
            .confirm("删除")
            .danger()
            .confirmed();
        if confirmed {
            self.pending_delete = None;
            self.delete(id);
        } else if !ui.is_dialog_open(DELETE_DIALOG) {
            self.pending_delete = None;
        }
    }
}

impl App for Payroll {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let rows = self.store.rows();
        self.header(ui);
        self.body(ui, &rows);
        self.footer(ui);
        self.dialogs(ui);
        if let Some((message, ok)) = self.toast.take() {
            let toast = ui.toast(message);
            if ok {
                toast.success();
            } else {
                toast.danger();
            }
        }
    }
}
