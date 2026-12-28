//! Local-time offset reporting for log timestamps.

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WinSystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(lpSystemTime: *mut WinSystemTime);
    fn GetSystemTime(lpSystemTime: *mut WinSystemTime);
}

/// Returns the host's current UTC offset in whole minutes east of UTC
/// (for example `480` for UTC+8, `-300` for UTC-5).
///
/// The offset is derived from the difference between the Windows local wall
/// clock and UTC, so daylight-saving transitions are already applied.
#[cfg(windows)]
pub fn local_utc_offset_minutes() -> i32 {
    // SAFETY: both calls write one POD buffer owned by this stack frame and
    // take no other pointers.
    let (local, utc) = unsafe {
        let mut local = WinSystemTime::default();
        let mut utc = WinSystemTime::default();
        GetLocalTime(&mut local);
        GetSystemTime(&mut utc);
        (local, utc)
    };
    let difference_seconds = system_time_to_unix_seconds(local) - system_time_to_unix_seconds(utc);
    // Time-zone offsets are whole minutes; rounding absorbs the one-second
    // boundary that can fall between the two clock reads.
    ((difference_seconds as f64) / 60.0).round() as i32
}

#[cfg(windows)]
fn system_time_to_unix_seconds(time: WinSystemTime) -> i64 {
    civil_to_days(
        i64::from(time.year),
        u32::from(time.month),
        u32::from(time.day),
    ) * 86_400
        + i64::from(time.hour) * 3_600
        + i64::from(time.minute) * 60
        + i64::from(time.second)
}

/// Proleptic Gregorian `(year, month, day)` to days since 1970-01-01.
#[cfg(windows)]
fn civil_to_days(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = (year - era * 400) as u64;
    let month_index = u64::from(if month > 2 { month - 3 } else { month + 9 });
    let day_of_year = (153 * month_index + 2) / 5 + u64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era as i64 - 719_468
}

#[cfg(not(windows))]
pub fn local_utc_offset_minutes() -> i32 {
    0
}

#[cfg(all(test, windows))]
mod tests {
    use super::{civil_to_days, local_utc_offset_minutes};

    #[test]
    fn civil_to_days_matches_known_dates() {
        assert_eq!(civil_to_days(1970, 1, 1), 0);
        assert_eq!(civil_to_days(2024, 2, 29), 19_782);
        assert_eq!(civil_to_days(2026, 12, 28), 20_815);
    }

    #[test]
    fn offset_is_whole_minutes_inside_real_range() {
        let offset = local_utc_offset_minutes();
        assert!((-12 * 60..=14 * 60).contains(&offset), "offset {offset}");
    }
}
