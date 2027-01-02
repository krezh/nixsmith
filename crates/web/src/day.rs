use js_sys::Date;
use wasm_bindgen::JsValue;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A day where the reader is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day {
    year: u32,
    month: u32,
    day: u32,
}

impl Day {
    pub fn of(time: i64) -> Self {
        let date = date(time);
        Self {
            year: date.get_full_year(),
            month: date.get_month(),
            day: date.get_date(),
        }
    }

    /// Such as `Today` or `3 December`.
    pub fn name(self, now: i64) -> String {
        if self == Self::of(now) {
            return "Today".into();
        }
        let yesterday = date(now);
        yesterday.set_date(yesterday.get_date().wrapping_sub(1));
        if self == Self::of((yesterday.get_time() / 1000.0) as i64) {
            return "Yesterday".into();
        }
        let month = MONTHS.get(self.month as usize).copied().unwrap_or_default();
        match self.year == Self::of(now).year {
            true => format!("{} {month}", self.day),
            false => format!("{} {month} {}", self.day, self.year),
        }
    }
}

/// Such as `09:05`.
pub fn time_of_day(time: i64) -> String {
    let date = date(time);
    format!("{:02}:{:02}", date.get_hours(), date.get_minutes())
}

fn date(time: i64) -> Date {
    Date::new(&JsValue::from_f64(time as f64 * 1000.0))
}
