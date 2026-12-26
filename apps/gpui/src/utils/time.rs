//! 时间戳与公历换算由核心提供，历史记录按当时的系统时区展示。

pub use yezi_core::date_utils::{
    format_epoch_secs_ymd as format_utc_date, now_ms as now_epoch_ms, now_secs as now_epoch_secs,
};

const SECS_PER_DAY: i64 = 86_400;

/// Unix 秒 → `YYYY-MM-DD HH:MM`（UTC）。
pub fn format_utc_datetime(epoch_secs: i64) -> String {
    let secs = epoch_secs.rem_euclid(SECS_PER_DAY);
    format!(
        "{} {:02}:{:02}",
        format_utc_date(epoch_secs),
        secs / 3600,
        (secs % 3600) / 60
    )
}

/// History uses the system offset at the recorded instant (including DST).
/// If the system cannot supply an offset, label the unshifted time explicitly.
pub fn format_local_datetime(epoch_secs: i64) -> String {
    let offset = time::OffsetDateTime::from_unix_timestamp(epoch_secs)
        .ok()
        .and_then(|instant| time::UtcOffset::local_offset_at(instant).ok());
    match offset {
        Some(offset) => format_utc_datetime(epoch_secs + i64::from(offset.whole_seconds())),
        None => format!("{} UTC", format_utc_datetime(epoch_secs)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn history_local_time_uses_timezone_at_the_recorded_instant() {
        const CHILD: &str = "YEZI_HISTORY_TZ_CHILD";
        if std::env::var_os(CHILD).is_some() {
            assert_eq!(format_local_datetime(1_700_000_000), "2023-11-14 17:13");
            assert_eq!(format_local_datetime(1_721_065_600), "2024-07-15 13:46");
            return;
        }
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "utils::time::tests::history_local_time_uses_timezone_at_the_recorded_instant",
            ])
            .env(CHILD, "1")
            .env("TZ", "EST5EDT")
            .output()
            .unwrap();
        let output = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && output.contains("1 passed"),
            "{output}"
        );
    }

    #[test]
    fn utc_datetime_handles_negative_seconds_and_leap_days() {
        assert_eq!(format_utc_datetime(-1), "1969-12-31 23:59");
        assert_eq!(format_utc_date(951_782_400), "2000-02-29");
        assert_eq!(format_utc_datetime(1_700_000_000), "2023-11-14 22:13");
        assert_eq!(format_utc_date(-1), "1969-12-31");
    }
}
