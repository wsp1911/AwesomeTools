//! The payslips, the totals a window of them adds up to, and their on-disk form.
//!
//! There is one record per month. A record's total is a trailing sum: every record from
//! the start of the window up to and including that record's month. The newest record's
//! total is what the summary cards show, and each row of the table shows its own.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::format::{month_from_index, month_index, parse_month};

/// The trailing window used until the user picks another: one year.
pub const DEFAULT_WINDOW: u32 = 12;
/// A window of this length sums every record up to its end.
pub const ALL_MONTHS: u32 = 0;

/// One month of pay. Amounts are in cents, so sums stay exact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    /// The month the pay belongs to, "2025-03". Unique: one record per month.
    pub month: String,
    /// Gross pay before deductions: 应发工资.
    pub gross: i64,
    /// The employee's part of 五险一金.
    pub social: i64,
    /// Withheld income tax: 个税.
    pub tax: i64,
    /// What reached the bank account: 到手.
    pub net: i64,
    #[serde(default)]
    pub note: String,
}

/// A record about to be written, from the editor form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    /// The record to replace; `None` adds a new one.
    pub id: Option<u64>,
    pub month: String,
    pub gross: i64,
    pub social: i64,
    pub tax: i64,
    pub net: i64,
    pub note: String,
}

/// Why a draft could not be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// The month is not a month, such as "2025-13".
    InvalidMonth,
    /// Another record already covers that month.
    DuplicateMonth,
}

impl SaveError {
    /// A sentence for the user.
    pub fn message(self) -> &'static str {
        match self {
            SaveError::InvalidMonth => "月份要写成 2025-03 这样",
            SaveError::DuplicateMonth => "这个月份已经有记录，选中表格里那一行再改",
        }
    }
}

/// What a set of records adds up to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub count: u32,
    pub gross: i64,
    pub social: i64,
    pub tax: i64,
    pub net: i64,
}

impl Totals {
    fn plus(mut self, entry: &Entry) -> Totals {
        self.count += 1;
        self.gross += entry.gross;
        self.social += entry.social;
        self.tax += entry.tax;
        self.net += entry.net;
        self
    }

    /// The average of `value` over the records counted, in cents.
    fn average(&self, value: i64) -> i64 {
        if self.count == 0 {
            return 0;
        }
        (value as f64 / f64::from(self.count)).round() as i64
    }

    pub fn average_net(&self) -> i64 {
        self.average(self.net)
    }

    pub fn average_gross(&self) -> i64 {
        self.average(self.gross)
    }
}

/// A record with the total of the window ending at its month.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub entry: Entry,
    pub totals: Totals,
}

/// Every record, newest first, plus the window the user is looking at.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Store {
    pub entries: Vec<Entry>,

    /// The trailing window, in months, or zero for every record.
    #[serde(default = "default_window")]
    pub window: u32,
    #[serde(default)]
    next_id: u64,
}

fn default_window() -> u32 {
    DEFAULT_WINDOW
}

impl Default for Store {
    fn default() -> Self {
        Store::new()
    }
}

impl Store {
    pub fn new() -> Store {
        Store {
            entries: Vec::new(),
            window: DEFAULT_WINDOW,
            next_id: 1,
        }
    }

    pub fn entry(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// The newest month on file.
    pub fn latest_month(&self) -> Option<&str> {
        self.entries.first().map(|entry| entry.month.as_str())
    }

    /// Writes `draft`: a new record, or an update of the one it names.
    pub fn save(&mut self, draft: Draft) -> Result<u64, SaveError> {
        let month = parse_month(&draft.month).ok_or(SaveError::InvalidMonth)?;
        let taken = self
            .entries
            .iter()
            .any(|entry| entry.month == month && Some(entry.id) != draft.id);
        if taken {
            return Err(SaveError::DuplicateMonth);
        }

        let id = match draft.id.filter(|id| self.entry(*id).is_some()) {
            Some(id) => {
                let entry = self
                    .entries
                    .iter_mut()
                    .find(|entry| entry.id == id)
                    .expect("the record was found above");
                entry.month = month;
                entry.gross = draft.gross;
                entry.social = draft.social;
                entry.tax = draft.tax;
                entry.net = draft.net;
                entry.note = draft.note;
                id
            }
            None => {
                let id = self.next_id.max(1);
                self.next_id = id + 1;
                self.entries.push(Entry {
                    id,
                    month,
                    gross: draft.gross,
                    social: draft.social,
                    tax: draft.tax,
                    net: draft.net,
                    note: draft.note,
                });
                id
            }
        };
        self.reconcile();
        Ok(id)
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        self.entries.len() != before
    }

    /// Sums the `months` months ending at `end_month`, inclusive. A month without a
    /// record simply adds nothing.
    pub fn totals(&self, end_month: &str, months: u32) -> Totals {
        let Some(end) = month_index(end_month) else {
            return Totals::default();
        };
        let start = window_start(end, months);
        self.entries
            .iter()
            .filter(|entry| {
                month_index(&entry.month).is_some_and(|index| index >= start && index <= end)
            })
            .fold(Totals::default(), |totals, entry| totals.plus(entry))
    }

    /// The totals of the window as chosen, ending at the newest record.
    pub fn window_totals(&self) -> Totals {
        match self.latest_month() {
            Some(month) => self.totals(month, self.window),
            None => Totals::default(),
        }
    }

    /// The totals of every record on file.
    pub fn grand_totals(&self) -> Totals {
        self.entries
            .iter()
            .fold(Totals::default(), |totals, entry| totals.plus(entry))
    }

    /// The first and last month the window covers, for captions.
    pub fn window_range(&self) -> Option<(String, String)> {
        let end_month = self.latest_month()?;
        let end = month_index(end_month)?;
        let start = if self.window == ALL_MONTHS {
            month_index(&self.entries.last()?.month)?
        } else {
            window_start(end, self.window)
        };
        Some((month_from_index(start), end_month.to_string()))
    }

    /// Every record, newest first, with the trailing total of its own month.
    pub fn rows(&self) -> Vec<Row> {
        self.entries
            .iter()
            .map(|entry| Row {
                entry: entry.clone(),
                totals: self.totals(&entry.month, self.window),
            })
            .collect()
    }

    /// Sorts the records newest first and keeps the next id ahead of them.
    fn reconcile(&mut self) {
        self.entries.sort_by(
            |a, b| match (month_index(&a.month), month_index(&b.month)) {
                (Some(a), Some(b)) => b.cmp(&a),
                _ => b.month.cmp(&a.month),
            },
        );
        let highest = self.entries.iter().map(|entry| entry.id).max().unwrap_or(0);
        self.next_id = self.next_id.max(highest + 1);
    }
}

/// The first month of the window ending at `end`, inclusive.
fn window_start(end: i64, months: u32) -> i64 {
    if months == ALL_MONTHS {
        i64::MIN
    } else {
        end - i64::from(months.max(1)) + 1
    }
}

/// Where the records live: a per-platform application data directory.
pub fn storage_path() -> PathBuf {
    app_data_dir().join("payslips.json")
}

#[cfg(target_os = "macos")]
fn app_data_dir() -> PathBuf {
    home_dir()
        .join("Library")
        .join("Application Support")
        .join("AwesomeTools")
        .join("payroll")
}

#[cfg(target_os = "windows")]
fn app_data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(home_dir)
        .join("AwesomeTools")
        .join("payroll")
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn app_data_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local").join("share"))
        .join("awesome-tools")
        .join("payroll")
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Reads the records, falling back to an empty store when the file is missing or
/// unreadable, so a broken file never blocks startup.
pub fn load(path: &Path) -> Store {
    let Ok(raw) = fs::read_to_string(path) else {
        return Store::new();
    };
    match serde_json::from_str::<Store>(&raw) {
        Ok(mut store) => {
            store.reconcile();
            store
        }
        Err(_) => Store::new(),
    }
}

/// Writes through a temporary file, so an interrupted write cannot truncate the records.
pub fn save(store: &Store, path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let encoded = serde_json::to_vec_pretty(store).map_err(io::Error::other)?;
    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, encoded)?;
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_file(tag: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "payroll-test-{}-{tag}-{unique}.json",
            std::process::id()
        ))
    }

    /// A store holding one record per (month, net) pair, gross twice the net.
    fn store_with(records: &[(&str, i64)]) -> Store {
        let mut store = Store::new();
        for (month, net) in records {
            store
                .save(Draft {
                    id: None,
                    month: (*month).to_string(),
                    gross: net * 2,
                    social: net / 10,
                    tax: net / 20,
                    net: *net,
                    note: String::new(),
                })
                .expect("save");
        }
        store
    }

    #[test]
    fn keeps_records_newest_first() {
        let store = store_with(&[("2025-01", 100), ("2025-03", 300), ("2024-12", 50)]);
        let months: Vec<&str> = store.entries.iter().map(|e| e.month.as_str()).collect();
        assert_eq!(months, ["2025-03", "2025-01", "2024-12"]);
        assert_eq!(store.latest_month(), Some("2025-03"));
    }

    #[test]
    fn refuses_a_second_record_for_the_same_month() {
        let mut store = store_with(&[("2025-03", 100)]);
        let draft = Draft {
            id: None,
            month: "2025-3".to_string(),
            gross: 1,
            social: 0,
            tax: 0,
            net: 1,
            note: String::new(),
        };
        assert_eq!(store.save(draft), Err(SaveError::DuplicateMonth));
        assert_eq!(store.entries.len(), 1);
    }

    #[test]
    fn rejects_a_month_that_is_not_a_month() {
        let mut store = Store::new();
        let draft = Draft {
            id: None,
            month: "2025-13".to_string(),
            gross: 1,
            social: 0,
            tax: 0,
            net: 1,
            note: String::new(),
        };
        assert_eq!(store.save(draft), Err(SaveError::InvalidMonth));
        assert!(store.entries.is_empty());
    }

    #[test]
    fn updates_a_record_and_keeps_its_id() {
        let mut store = store_with(&[("2025-01", 100), ("2025-02", 200)]);
        let id = store.entries[0].id;
        store
            .save(Draft {
                id: Some(id),
                month: "2025-04".to_string(),
                gross: 1_000,
                social: 100,
                tax: 50,
                net: 850,
                note: "含奖金".to_string(),
            })
            .expect("update");

        assert_eq!(store.entries.len(), 2);
        let updated = store.entry(id).expect("still there");
        assert_eq!(updated.month, "2025-04");
        assert_eq!(updated.net, 850);
        assert_eq!(updated.note, "含奖金");
        assert_eq!(store.latest_month(), Some("2025-04"));
    }

    #[test]
    fn trailing_totals_cover_the_window_and_skip_empty_months() {
        let store = store_with(&[("2024-02", 200), ("2025-01", 300)]);
        // Two months ending in January cover December and January only.
        let narrow = store.totals("2025-01", 2);
        assert_eq!(narrow.count, 1);
        assert_eq!(narrow.net, 300);
        // A year back reaches February 2024.
        let year = store.totals("2025-01", 12);
        assert_eq!(year.count, 2);
        assert_eq!(year.net, 500);
        assert_eq!(year.average_net(), 250);
        // Nothing before the window's own month.
        assert_eq!(store.totals("2025-02", 1).count, 0);
    }

    #[test]
    fn all_months_sums_everything_before_the_end() {
        let store = store_with(&[("2020-01", 10), ("2024-06", 20), ("2025-01", 30)]);
        let totals = store.totals("2025-01", ALL_MONTHS);
        assert_eq!(totals.count, 3);
        assert_eq!(totals.net, 60);
        // The end still bounds the sum.
        assert_eq!(store.totals("2024-06", ALL_MONTHS).net, 30);
    }

    #[test]
    fn rows_carry_the_total_ending_at_their_month() {
        let mut store = store_with(&[("2024-01", 100), ("2024-06", 200), ("2024-07", 300)]);
        store.window = 6;
        let rows = store.rows();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].entry.month, "2024-07");
        // Six months back from July is February, so June and July count.
        assert_eq!(rows[0].totals.net, 500);
        assert_eq!(rows[0].totals.count, 2);
        // June's window reaches January, and July is still ahead of it.
        assert_eq!(rows[1].totals.net, 300);
        assert_eq!(rows[2].totals.net, 100);
        assert_eq!(store.window_totals(), rows[0].totals);
        assert_eq!(store.grand_totals().net, 600);
    }

    #[test]
    fn window_range_follows_the_window() {
        let mut store = store_with(&[("2024-05", 100), ("2025-03", 200)]);
        store.window = 12;
        assert_eq!(
            store.window_range(),
            Some(("2024-04".to_string(), "2025-03".to_string()))
        );
        store.window = ALL_MONTHS;
        assert_eq!(
            store.window_range(),
            Some(("2024-05".to_string(), "2025-03".to_string()))
        );
        assert_eq!(Store::new().window_range(), None);
    }

    #[test]
    fn removing_a_record_takes_it_out_of_the_totals() {
        let mut store = store_with(&[("2025-01", 100), ("2025-02", 200)]);
        let id = store.entries[0].id;
        assert!(store.remove(id));
        assert!(!store.remove(id));
        assert_eq!(store.grand_totals().net, 100);
    }

    #[test]
    fn save_and_load_round_trip() {
        let path = temp_file("roundtrip");
        let mut store = store_with(&[("2025-01", 100), ("2025-02", 200)]);
        store.window = 24;

        save(&store, &path).expect("save");
        let loaded = load(&path);
        assert_eq!(loaded.entries, store.entries);
        assert_eq!(loaded.window, 24);

        // A record added after the reload gets a fresh id.
        let mut loaded = loaded;
        loaded
            .save(Draft {
                id: None,
                month: "2025-03".to_string(),
                gross: 300,
                social: 0,
                tax: 0,
                net: 300,
                note: String::new(),
            })
            .expect("save");
        assert_eq!(loaded.entries.len(), 3);
        assert_eq!(loaded.entries[0].month, "2025-03");
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn missing_or_corrupt_file_starts_empty() {
        let path = temp_file("missing");
        assert!(load(&path).entries.is_empty());

        fs::write(&path, b"{ not json").expect("write");
        let loaded = load(&path);
        assert!(loaded.entries.is_empty());
        assert_eq!(loaded.window, DEFAULT_WINDOW);
        let _ = fs::remove_file(&path);
    }
}
