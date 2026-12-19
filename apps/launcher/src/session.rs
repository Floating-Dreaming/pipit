use std::time::{Duration, Instant};

/// Minimum interval before an automatic background file snapshot refresh runs
/// when the launcher is shown again.
pub const FILE_REFRESH_COOLDOWN: Duration = Duration::from_secs(120);

/// Returns `true` when the launcher should trigger an incremental file index
/// refresh on show.
pub fn should_refresh_files(
    files_enabled: bool,
    in_flight: bool,
    last_refresh: Option<Instant>,
    now: Instant,
) -> bool {
    if !files_enabled || in_flight {
        return false;
    }
    match last_refresh {
        None => true,
        Some(prev) => now.saturating_duration_since(prev) >= FILE_REFRESH_COOLDOWN,
    }
}

/// Returns `true` when volatile snapshots (open windows / running processes)
/// should be purged on hide to keep hidden memory minimal.
pub fn should_clear_volatile_on_hide(windows_page_open: bool) -> bool {
    !windows_page_open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_refresh_respects_enabled_in_flight_and_cooldown() {
        let now = Instant::now();
        assert!(!should_refresh_files(false, false, None, now));
        assert!(!should_refresh_files(true, true, None, now));
        assert!(should_refresh_files(true, false, None, now));
        assert!(!should_refresh_files(
            true,
            false,
            Some(now - Duration::from_secs(30)),
            now
        ));
        assert!(should_refresh_files(
            true,
            false,
            Some(now - FILE_REFRESH_COOLDOWN),
            now
        ));
    }

    #[test]
    fn volatile_snapshots_clear_unless_windows_page_is_retained() {
        assert!(should_clear_volatile_on_hide(false));
        assert!(!should_clear_volatile_on_hide(true));
    }
}
