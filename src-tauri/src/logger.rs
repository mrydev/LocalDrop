//! Minimal file logger (also mirrors to stderr in debug builds).
//! Rotates when the file grows past ~5 MB. Timestamps are UTC.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

struct Logger {
    file: Mutex<File>,
    path: PathBuf,
}

static LOGGER: OnceLock<Logger> = OnceLock::new();

pub fn init(dir: PathBuf, debug: bool) {
    let log_dir = dir.join("logs");
    let _ = std::fs::create_dir_all(&log_dir);
    let path = log_dir.join("localdrop.log");
    // Rotate if too big
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 5 * 1024 * 1024 {
            let _ = std::fs::rename(&path, log_dir.join("localdrop.log.1"));
        }
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .expect("cannot open log file");
    let _ = LOGGER.set(Logger {
        file: Mutex::new(file),
        path,
    });
    log::set_max_level(if debug {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Info
    });
}

pub fn log_path() -> Option<PathBuf> {
    LOGGER.get().map(|l| l.path.clone())
}

pub fn set_debug(debug: bool) {
    log::set_max_level(if debug {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Info
    });
}

/// Registers the logger with the `log` facade. Must be called after `init`.
pub fn install() {
    if let Some(l) = LOGGER.get() {
        let _ = log::set_logger(l);
    }
}

/// UTC timestamp "YYYY-MM-DD HH:MM:SS.mmm" without external crates.
fn timestamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as i64;
    let ms = now.subsec_millis();
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let (y, mo, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        y, mo, d, h, m, s, ms
    )
}

/// Howard Hinnant's civil-from-days algorithm.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        // The mDNS daemon logs an ERROR every time it fails to multicast on
        // an unreachable interface (e.g. a VPN adapter). That is environment
        // noise, not an application failure; skip it.
        if record.target().starts_with("mdns_sd::service_daemon")
            && record.level() <= log::Level::Error
        {
            return;
        }
        let line = format!(
            "{} {:>5} [{}] {}\n",
            timestamp(),
            record.level().to_string(),
            record.target(),
            record.args()
        );
        if let Ok(mut f) = self.file.lock() {
            let _ = f.write_all(line.as_bytes());
        }
        #[cfg(debug_assertions)]
        {
            eprint!("{}", line);
        }
    }

    fn flush(&self) {
        if let Ok(mut f) = self.file.lock() {
            let _ = f.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1)); // 2024-01-01
        assert_eq!(civil_from_days(20_650), (2026, 7, 16)); // 2026-07-16
    }
}
