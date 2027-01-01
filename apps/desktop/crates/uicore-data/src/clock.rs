//! The clock the documents bind: `/time` (`HH:MM` or, by [`set_hours`],
//! `H:MM PM`, local), `/date`
//! (`yyyy-mm-dd`, local) and `/dateText` (the calendar applet's words for
//! the same day, #EDE-43). `EDE_SHELL_CLOCK` pins the time (the goldens,
//! #EDE-11) and `EDE_SHELL_DATE` the date.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{json, Value};

/// #AOS-15: the person's 12-hour clock (`[clock] hours`); 24 until told.
static TWELVE: AtomicBool = AtomicBool::new(false);

/// `12` = every time from here on reads `3:05 PM`; anything else `15:05`.
pub fn set_hours(hours: u8) {
    TWELVE.store(hours == 12, Ordering::Relaxed);
}

/// `hour:minute` as `twelve` says it.
pub fn words(hour: i32, minute: i32, twelve: bool) -> String {
    if !twelve {
        return format!("{hour:02}:{minute:02}");
    }
    let half = if hour < 12 { "AM" } else { "PM" };
    format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
}

fn shown(hour: i32, minute: i32) -> String {
    words(hour, minute, TWELVE.load(Ordering::Relaxed))
}

/// The local time; `EDE_SHELL_CLOCK` (`HH:MM`) pins it.
pub fn time() -> String {
    time_as(TWELVE.load(Ordering::Relaxed))
}

/// The local time as a 12- or a 24-hour clock shows it (Settings' sample).
pub fn time_as(twelve: bool) -> String {
    if let Some(fixed) = std::env::var_os("EDE_SHELL_CLOCK").filter(|v| !v.is_empty()) {
        let fixed = fixed.to_string_lossy().into_owned();
        let parts = fixed.split_once(':').and_then(|(h, m)| Some((h.parse().ok()?, m.parse().ok()?)));
        return parts.map_or(fixed, |(h, m)| words(h, m, twelve));
    }
    let tm = local();
    words(tm.tm_hour, tm.tm_min, twelve)
}

/// `yyyy-mm-dd` local date; `EDE_SHELL_DATE` pins it.
pub fn date() -> String {
    if let Some(fixed) = std::env::var_os("EDE_SHELL_DATE").filter(|v| !v.is_empty()) {
        return fixed.to_string_lossy().into_owned();
    }
    let tm = local();
    format!("{:04}-{:02}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday)
}

/// Local for a unix time, as [`time`] writes now: cut to the minute.
pub fn time_at(epoch: i64) -> String {
    let tm = local_at(epoch);
    shown(tm.tm_hour, tm.tm_min)
}

/// `yyyy-mm-dd` and the time, local, for a unix time (a history entry).
pub fn stamp(epoch: i64) -> String {
    let tm = local_at(epoch);
    format!("{:04}-{:02}-{:02} {}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, shown(tm.tm_hour, tm.tm_min))
}

/// `/dateText`: `{weekday, date, long}` for [`date`] (`Friday`,
/// `6 November 2026`, `Friday, 6 November 2026`), in English; a pinned
/// date gives its own words.
pub fn date_text() -> Value {
    date_words(&date())
}

/// The words for a `yyyy-mm-dd` (an unparsable one: empty strings).
pub fn date_words(ymd: &str) -> Value {
    let mut parts = ymd.split('-').map(|p| p.parse::<i64>().ok());
    let (Some(Some(y)), Some(Some(m)), Some(Some(d))) = (parts.next(), parts.next(), parts.next()) else {
        return json!({"weekday": "", "date": "", "long": ""});
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return json!({"weekday": "", "date": "", "long": ""});
    }
    const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    // Sakamoto's day of the week, 0 = Sunday.
    const T: [i64; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let yy = if m < 3 { y - 1 } else { y };
    let dow = (yy + yy / 4 - yy / 100 + yy / 400 + T[(m - 1) as usize] + d).rem_euclid(7);
    let weekday = WEEKDAYS[dow as usize];
    let date = format!("{d} {} {y}", MONTHS[(m - 1) as usize]);
    json!({"weekday": weekday, "date": date, "long": format!("{weekday}, {date}")})
}

fn local_at(epoch: i64) -> libc::tm {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t: libc::time_t = epoch as libc::time_t;
    // SAFETY: localtime_r writes into the tm we own.
    unsafe {
        libc::localtime_r(&t, &mut tm);
    }
    tm
}

fn local() -> libc::tm {
    // SAFETY: time() with a null pointer only returns; localtime_r writes
    // into the tm we own.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        libc::localtime_r(&now, &mut tm);
    }
    tm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_as_both_clocks_say_it() {
        assert_eq!(words(15, 5, false), "15:05");
        assert_eq!(words(0, 0, false), "00:00");
        assert_eq!(words(15, 5, true), "3:05 PM");
        assert_eq!(words(0, 7, true), "12:07 AM");
        assert_eq!(words(12, 0, true), "12:00 PM");
        assert_eq!(words(11, 59, true), "11:59 AM");
    }

    #[test]
    fn the_words_of_a_date() {
        assert_eq!(date_words("2026-11-06"), json!({"weekday": "Friday", "date": "6 November 2026", "long": "Friday, 6 November 2026"}));
        assert_eq!(date_words("2024-02-29")["weekday"], "Thursday");
        assert_eq!(date_words("2000-01-01")["long"], "Saturday, 1 January 2000");
        assert_eq!(date_words("nope")["weekday"], "");
    }
}
