//! Shared file logging: devtools-style readable lines into a daily-rolling
//! file under an app's logs dir, plus stderr. Each app prefix keeps its daily
//! files for the last 30 UTC days and prunes older ones. Best effort — an
//! unwritable dir keeps stderr-only logging.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use tracing_appender::rolling::{Builder, Rotation};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Days of daily log files kept for one app prefix.
const RETENTION_DAYS: i64 = 30;
const SECONDS_PER_DAY: u64 = 24 * 60 * 60;

/// Log to `<dir>/<prefix>.log.<date>` and stderr, filtered by `RUST_LOG` or
/// `info`. Files outside the last 30 UTC days are removed first, and a rolling
/// count bound covers a long-running process. Returns the worker guard the
/// app must hold for the life of the process, or None when the dir was not
/// creatable.
pub fn init(dir: &Path, file_prefix: &str) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    let file_layer = std::fs::create_dir_all(dir).ok().and_then(|()| {
        prune_expired_logs(dir, file_prefix, SystemTime::now());
        let appender = Builder::new()
            .rotation(Rotation::DAILY)
            .filename_prefix(format!("{file_prefix}.log"))
            // The count prune leaves one slot for the file about to be
            // created; the extra slot keeps a full 30-day window on a
            // same-day restart.
            .max_log_files(RETENTION_DAYS as usize + 1)
            .build(dir)
            .ok()?;
        let (writer, guard) = tracing_appender::non_blocking(appender);
        Some((
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(writer),
            guard,
        ))
    });

    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));

    let registry = tracing_subscriber::registry().with(filter).with(
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(std::io::stderr),
    );
    match file_layer {
        Some((layer, guard)) => {
            registry.with(layer).init();
            Some(guard)
        }
        None => {
            registry.init();
            None
        }
    }
}

/// Removes this app's dated files whose UTC day is 30 or more days before
/// `now`, keeping today and the previous 29 days.
fn prune_expired_logs(dir: &Path, file_prefix: &str, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let today = day_number(now);
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(day) = owned_log_day(name, file_prefix) else {
            continue;
        };
        if today.saturating_sub(day) >= RETENTION_DAYS {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn day_number(now: SystemTime) -> i64 {
    now.duration_since(UNIX_EPOCH)
        .map(|elapsed| (elapsed.as_secs() / SECONDS_PER_DAY) as i64)
        .unwrap_or(0)
}

/// The UTC day of `<prefix>.log.YYYY-MM-DD` and the pre-kit
/// `<prefix>YYYYMMDD.log`, or None for any other file.
fn owned_log_day(name: &str, file_prefix: &str) -> Option<i64> {
    let rest = name.strip_prefix(file_prefix)?;
    if let Some(date) = rest.strip_prefix(".log.") {
        let bytes = date.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return None;
        }
        return days_from_civil(
            digits(&bytes[..4])?,
            digits(&bytes[5..7])? as u32,
            digits(&bytes[8..])? as u32,
        );
    }
    let compact = rest.strip_suffix(".log")?;
    let bytes = compact.as_bytes();
    if bytes.len() != 8 {
        return None;
    }
    days_from_civil(
        digits(&bytes[..4])?,
        digits(&bytes[4..6])? as u32,
        digits(&bytes[6..])? as u32,
    )
}

fn digits(bytes: &[u8]) -> Option<i64> {
    if !bytes.iter().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(
        bytes
            .iter()
            .fold(0_i64, |value, byte| value * 10 + i64::from(byte - b'0')),
    )
}

/// Days since 1970-01-01 for a valid UTF-8 calendar date, else None.
fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    if !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let month_days: [u32; 12] = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if day > month_days[(month - 1) as usize] {
        return None;
    }
    let abbreviated_year = if month <= 2 { year - 1 } else { year };
    let era = if abbreviated_year >= 0 {
        abbreviated_year
    } else {
        abbreviated_year - 399
    } / 400;
    let year_of_era = abbreviated_year - era * 400;
    let month_offset: i64 = if month > 2 {
        i64::from(month - 3)
    } else {
        i64::from(month + 9)
    };
    let day_of_year = (153 * month_offset + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    Some(era * 146_097 + day_of_era - 719_468)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::Duration;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "warpui-kit-platform-logging-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch log dir");
        dir
    }

    fn write_file(dir: &Path, name: &str) {
        fs::write(dir.join(name), name).expect("write log");
    }

    fn fixed_now() -> SystemTime {
        // 2026-12-23 00:00:00 UTC.
        UNIX_EPOCH + Duration::from_secs(1_797_984_000)
    }

    #[test]
    fn prune_removes_only_this_prefixes_expired_daily_logs() {
        let dir = scratch("prune");
        let now = fixed_now();
        write_file(&dir, "warpagent-.log.2024-01-01");
        write_file(&dir, "warpagent-20240101.log");
        write_file(&dir, "warpagent-.log.2026-12-01");
        write_file(&dir, "warpnotes-.log.2024-01-01");
        write_file(&dir, "warpagent-.log.notes");
        write_file(&dir, "warpagent-.log.2026-09-01.bak");
        write_file(&dir, "warpagent.log.2026-09-01");

        prune_expired_logs(&dir, "warpagent-", now);

        assert!(!dir.join("warpagent-.log.2024-01-01").exists());
        assert!(!dir.join("warpagent-20240101.log").exists());
        assert!(dir.join("warpagent-.log.2026-12-01").exists());
        assert!(dir.join("warpnotes-.log.2024-01-01").exists());
        assert!(dir.join("warpagent-.log.notes").exists());
        assert!(dir.join("warpagent-.log.2026-09-01.bak").exists());
        assert!(dir.join("warpagent.log.2026-09-01").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_last_thirty_utc_days_are_kept_and_older_ones_removed() {
        let dir = scratch("boundary");
        let now = fixed_now();
        write_file(&dir, "warpagent-.log.2026-11-23");
        write_file(&dir, "warpagent-.log.2026-11-24");

        prune_expired_logs(&dir, "warpagent-", now);

        assert!(!dir.join("warpagent-.log.2026-11-23").exists());
        assert!(
            dir.join("warpagent-.log.2026-11-24").exists(),
            "2026-11-24 is 29 days before 2026-12-23"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_invalid_date_is_not_deleted() {
        let dir = scratch("invalid");
        write_file(&dir, "warpagent-.log.2026-02-30");
        write_file(&dir, "warpagent-99999999.log");

        prune_expired_logs(&dir, "warpagent-", fixed_now());

        assert!(dir.join("warpagent-.log.2026-02-30").exists());
        assert!(dir.join("warpagent-99999999.log").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_dir_is_ignored() {
        let dir = scratch("missing");
        prune_expired_logs(&dir.join("absent"), "warpagent-", SystemTime::now());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn init_prunes_expired_files_and_opens_todays_log() {
        let dir = scratch("init");
        write_file(&dir, "warpagent-.log.2024-01-01");

        let guard = init(&dir, "warpagent-");
        assert!(guard.is_some(), "writable logs dir returns a worker guard");
        assert!(!dir.join("warpagent-.log.2024-01-01").exists());
        assert!(
            fs::read_dir(&dir)
                .unwrap()
                .filter_map(|entry| entry.ok())
                .any(|entry| entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("warpagent-.log.")),
            "the rolling appender created today's file"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
