//! 时间辅助：Unix 时间戳读取与 Howard Hinnant 民用历算法与系统时区。

use std::time::{SystemTime, UNIX_EPOCH};

const SECS_PER_DAY: i64 = 86_400;

/// 当前 Unix 毫秒时间戳（系统时钟早于纪元时返回 0）。
pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 当前 Unix 秒级时间戳（系统时钟早于纪元时返回 0）。
pub fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 公历 `(年, 月, 日)` → 距 1970-01-01 的天数。
pub fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 距 1970-01-01 的天数 → 公历 `(年, 月, 日)`。
pub fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Unix 秒 → `YYYY-MM-DD`（UTC）。
pub fn format_utc_date(epoch_secs: i64) -> String {
    let (y, m, d) = civil_from_days(epoch_secs.div_euclid(SECS_PER_DAY));
    format!("{y:04}-{m:02}-{d:02}")
}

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
    fn civil_round_trips_across_eras_and_leap_days() {
        for (y, m, d) in [
            (1970, 1, 1),
            (2000, 2, 29),
            (2024, 12, 31),
            (1969, 12, 31),
            (1600, 3, 1),
        ] {
            assert_eq!(civil_from_days(days_from_civil(y, m, d)), (y, m, d));
        }
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(format_utc_datetime(1_700_000_000), "2023-11-14 22:13");
        assert_eq!(format_utc_date(-1), "1969-12-31");
    }
}
