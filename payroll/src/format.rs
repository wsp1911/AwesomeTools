//! Money and month helpers: what the user types in, and what the table prints back.

use chrono::{Datelike, Local};

/// Reads a typed amount and returns it in cents, or `None` when it is not a number.
///
/// Thousands separators, a currency sign and spaces are ignored, so "¥18,000.5" is
/// 1800500. An empty or blank input is zero.
pub fn parse_money(input: &str) -> Option<i64> {
    let cleaned: String = input
        .chars()
        .filter(|c| !matches!(c, ' ' | '\t' | ',' | '，' | '_' | '¥' | '￥'))
        .collect();
    if cleaned.is_empty() {
        return Some(0);
    }

    let digits = match cleaned.strip_prefix('-') {
        Some(rest) => rest,
        None => cleaned.strip_prefix('+').unwrap_or(&cleaned),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }

    let (whole, fraction) = match digits.split_once('.') {
        Some((whole, fraction)) => {
            if fraction.contains('.') || fraction.len() > 2 {
                return None;
            }
            (whole, fraction)
        }
        None => (digits, ""),
    };
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }

    let mut cents: i128 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    if cents > i128::from(i64::MAX) / 100 {
        return None;
    }
    cents *= 100;
    let mut fraction_digits = fraction.chars();
    if let Some(digit) = fraction_digits.next() {
        cents += i128::from(digit.to_digit(10)?) * 10;
    }
    if let Some(digit) = fraction_digits.next() {
        cents += i128::from(digit.to_digit(10)?);
    }
    if cents > i128::from(i64::MAX) {
        return None;
    }

    let cents = cents as i64;
    Some(if cleaned.starts_with('-') {
        -cents
    } else {
        cents
    })
}

/// Prints cents with a thousands separator: `1800000` becomes "18,000.00".
pub fn money(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let cents = cents.unsigned_abs();
    let whole = (cents / 100).to_string();
    let fraction = cents % 100;

    let mut grouped = String::with_capacity(whole.len() + whole.len() / 3);
    for (position, digit) in whole.chars().enumerate() {
        if position > 0 && (whole.len() - position).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{sign}{grouped}.{fraction:02}")
}

/// Prints cents as yuan: `money` with a "¥" in front.
pub fn yuan(cents: i64) -> String {
    format!("¥{}", money(cents))
}

/// Reads a month, in any of the shapes people type, and returns it as "2025-03".
///
/// "2025-3", "2025/03" and "202503" all mean March 2025.
pub fn parse_month(input: &str) -> Option<String> {
    let digits: String = input.chars().filter(char::is_ascii_digit).collect();
    let (year, month) = match digits.len() {
        6 => (
            digits[..4].parse::<i64>().ok()?,
            digits[4..].parse::<i64>().ok()?,
        ),
        _ => {
            let (year, month) = input.split_once(['-', '/', '.'])?;
            (year.trim().parse().ok()?, month.trim().parse().ok()?)
        }
    };
    if !(1970..=2999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    Some(month_from_index(year * 12 + month - 1))
}

/// The month's place in the calendar: "2025-03" is 2025 × 12 + 2, so neighbouring
/// months differ by one and windows can be compared with plain arithmetic.
pub fn month_index(month: &str) -> Option<i64> {
    let (year, month) = month.split_once('-')?;
    let year: i64 = year.trim().parse().ok()?;
    let month: i64 = month.trim().parse().ok()?;
    if !(1..=12).contains(&month) {
        return None;
    }
    Some(year * 12 + month - 1)
}

/// The month at `index`, the inverse of `month_index`.
pub fn month_from_index(index: i64) -> String {
    let year = index.div_euclid(12);
    let month = index.rem_euclid(12) + 1;
    format!("{year:04}-{month:02}")
}

/// The month today falls in, in local time.
pub fn current_month() -> String {
    let today = Local::now().date_naive();
    month_from_index(i64::from(today.year()) * 12 + i64::from(today.month0()))
}

/// A short month for chart labels: "2025-03" becomes "3月".
pub fn month_short(month: &str) -> String {
    match month_index(month) {
        Some(index) => format!("{}月", index.rem_euclid(12) + 1),
        None => month.to_string(),
    }
}

/// A ratio as a percentage with one decimal: 0.8231 becomes "82.3%".
pub fn percent(ratio: f32) -> String {
    format!("{:.1}%", ratio * 100.0)
}

/// What a window of `months` months is called: "近12个月", or "全部" for
/// `crate::model::ALL_MONTHS`.
pub fn window_label(months: u32) -> String {
    if months == crate::model::ALL_MONTHS {
        "全部".to_string()
    } else {
        format!("近{months}个月")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_amounts_people_type() {
        assert_eq!(parse_money("18000"), Some(1_800_000));
        assert_eq!(parse_money("18,000.5"), Some(1_800_050));
        assert_eq!(parse_money("¥18000.50"), Some(1_800_050));
        assert_eq!(parse_money(" 1234.5 "), Some(123_450));
        assert_eq!(parse_money("0.05"), Some(5));
        assert_eq!(parse_money(".5"), Some(50));
        assert_eq!(parse_money("-120"), Some(-12_000));
        assert_eq!(parse_money(""), Some(0));
        assert_eq!(parse_money("   "), Some(0));
    }

    #[test]
    fn rejects_what_is_not_an_amount() {
        assert_eq!(parse_money("abc"), None);
        assert_eq!(parse_money("1.2.3"), None);
        assert_eq!(parse_money("1.234"), None);
        assert_eq!(parse_money("-"), None);
        assert_eq!(parse_money("12a"), None);
    }

    #[test]
    fn prints_grouped_amounts() {
        assert_eq!(money(0), "0.00");
        assert_eq!(money(5), "0.05");
        assert_eq!(money(1_800_000), "18,000.00");
        assert_eq!(money(123_456_789), "1,234,567.89");
        assert_eq!(money(-123_450), "-1,234.50");
        assert_eq!(yuan(1_800_000), "¥18,000.00");
    }

    #[test]
    fn reads_months_in_the_shapes_people_type() {
        for input in ["2025-03", "2025-3", "2025/03", "202503", " 2025-03 "] {
            assert_eq!(parse_month(input), Some("2025-03".to_string()), "{input}");
        }
        assert_eq!(parse_month("2025-13"), None);
        assert_eq!(parse_month("2025"), None);
        assert_eq!(parse_month(""), None);
        assert_eq!(parse_month("25-03"), None);
    }

    #[test]
    fn months_and_indices_round_trip() {
        assert_eq!(month_index("2025-03"), Some(2025 * 12 + 2));
        assert_eq!(month_from_index(2025 * 12 + 2), "2025-03");
        assert_eq!(
            month_from_index(month_index("1999-12").unwrap() + 1),
            "2000-01"
        );
        assert_eq!(month_index("2025-00"), None);
        assert_eq!(month_index("2025"), None);
    }

    #[test]
    fn labels_and_percentages() {
        assert_eq!(month_short("2025-03"), "3月");
        assert_eq!(month_short("2025-12"), "12月");
        assert_eq!(percent(0.8231), "82.3%");
        assert_eq!(window_label(12), "近12个月");
        assert_eq!(window_label(crate::model::ALL_MONTHS), "全部");
    }

    #[test]
    fn today_is_a_month() {
        let month = current_month();
        assert_eq!(parse_month(&month), Some(month));
    }
}
