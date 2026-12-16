use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

static NAME: OnceLock<&'static str> = OnceLock::new();
static QUIET: AtomicBool = AtomicBool::new(false);
static LOGGING: AtomicBool = AtomicBool::new(false);
static FILE: Mutex<Option<File>> = Mutex::new(None);
type Sink = Box<dyn Fn(&str) + Send + Sync>;
static SINK: Mutex<Option<Sink>> = Mutex::new(None);

/// Also hands every line the console gets to `f`, for an app embedding the modem.
pub fn set_sink(f: impl Fn(&str) + Send + Sync + 'static) {
    *SINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
}

pub fn init(name: &'static str, quiet: bool) {
    let _ = NAME.set(name);
    QUIET.store(quiet, Ordering::Relaxed);
    xara_host::set_log(say);
    log_panics();
}

/// Writes panics to the log file too: a windowed program's stderr goes nowhere, and a panic
/// that ends it leaves no Windows crash report, so without this it would vanish without a word.
fn log_panics() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let thread = std::thread::current();
            let what = format!("{}: PANIC in thread {}: {info}", name(), thread.name().unwrap_or("(unnamed)"));
            // (try_lock: the panic may have come from a thread writing the log)
            if let Ok(mut f) = FILE.try_lock() {
                if let Some(f) = f.as_mut() {
                    let _ = f.write_all(
                        format!(
                            "{} {what}
",
                            stamp(SystemTime::now())
                        )
                        .as_bytes(),
                    );
                }
            }
            prev(info);
        }));
    });
}

pub fn open(path: &Path) -> io::Result<()> {
    let f = OpenOptions::new().create(true).append(true).open(path)?;
    *FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    LOGGING.store(true, Ordering::Relaxed);
    Ok(())
}

pub fn to_file() -> bool {
    LOGGING.load(Ordering::Relaxed)
}

pub fn line(console: bool, args: fmt::Arguments) {
    if console {
        let _ = writeln!(io::stderr().lock(), "{args}");
        if let Some(f) = SINK.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            f(&args.to_string());
        }
    }
    if !to_file() {
        return;
    }
    if let Some(f) = FILE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = f.write_all(format!("{} {args}\n", stamp(SystemTime::now())).as_bytes());
    }
}

fn name() -> &'static str {
    NAME.get().copied().unwrap_or("skipwave")
}

pub fn write(info: bool, args: fmt::Arguments) {
    let console = !(info && QUIET.load(Ordering::Relaxed));
    line(console, format_args!("{}: {args}", name()));
}

pub fn note(args: fmt::Arguments) {
    if to_file() {
        line(false, format_args!("{}: {args}", name()));
    }
}

pub fn console(args: fmt::Arguments) {
    line_console(format_args!("{}: {args}", name()));
}

fn line_console(args: fmt::Arguments) {
    let _ = writeln!(io::stderr().lock(), "{args}");
    if let Some(f) = SINK.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        f(&args.to_string());
    }
}

fn say(args: fmt::Arguments) {
    write(false, args);
}

fn stamp(t: SystemTime) -> String {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    let (days, s) = (d.as_secs() / 86400, d.as_secs() % 86400);
    let (y, m, day) = civil(days);
    format!("{y:04}-{m:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z", s / 3600, s / 60 % 60, s % 60, d.subsec_millis())
}

fn civil(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (era * 400 + yoe + u64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

#[macro_export]
macro_rules! say {
    ($($a:tt)*) => {
        $crate::log::write(false, format_args!($($a)*))
    };
}

#[macro_export]
macro_rules! info {
    ($($a:tt)*) => {
        $crate::log::write(true, format_args!($($a)*))
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(secs: u64, ms: u64) -> String {
        stamp(UNIX_EPOCH + Duration::from_secs(secs) + Duration::from_millis(ms))
    }

    #[test]
    fn stamps_are_utc_iso_with_milliseconds() {
        assert_eq!(at(0, 0), "1970-01-01T00:00:00.000Z");
        assert_eq!(at(1_709_210_096, 789), "2024-02-29T12:34:56.789Z");
        assert_eq!(at(4_107_542_400, 5), "2100-03-01T00:00:00.005Z");
        assert_eq!(at(4_107_542_399, 999), "2100-02-28T23:59:59.999Z");
    }
}
