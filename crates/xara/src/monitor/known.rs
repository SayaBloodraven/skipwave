//! The stations the monitor has heard name themselves, kept across restarts.
//!
//! VARA sends an answering station's call only as a hash: the monitor can name it only when
//! that call has been heard in the clear (a CQ, a caller's session header, a VarAC beacon).
//! Every such call is kept in a small file, with its grid square when a beacon gave one and
//! when it was last heard, and loaded at start, so the regulars of a frequency are named from
//! the first link after a restart instead of showing as `#XXXXXX` until heard again. Only
//! calls stations send of themselves are kept, never callsign-shaped pieces of other text.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How often a changed list is written out.
const SAVE_EVERY: Duration = Duration::from_secs(60);
/// The file's name, in Skipwave's state folder.
pub const FILE: &str = "heard-calls.txt";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Entry {
    grid: String,
    last: u64,
}

pub struct Known {
    path: Option<PathBuf>,
    calls: BTreeMap<String, Entry>,
    dirty: bool,
    saved: Instant,
}

/// The shared file in Skipwave's state folder (`%LOCALAPPDATA%\skipwave`,
/// `~/.local/state/skipwave`), the same for the app, the console modem and the monitor.
pub fn default_path() -> Option<PathBuf> {
    crate::rename::state_base().map(|b| b.join(crate::rename::NAME).join(FILE))
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A call as kept: upper case, and shaped like an amateur call (letters and digits, a digit
/// inside, a letter last; a grid square such as EM79 is not one), with an optional SSID.
fn clean(call: &str) -> Option<String> {
    let c = call.trim().to_ascii_uppercase();
    let (base, ssid) = c.split_once('-').map_or((c.as_str(), None), |(b, s)| (b, Some(s)));
    let b = base.as_bytes();
    let shaped = (3..=7).contains(&b.len())
        && b.iter().all(u8::is_ascii_alphanumeric)
        && b.last().is_some_and(u8::is_ascii_alphabetic)
        && b[1..b.len() - 1].iter().any(u8::is_ascii_digit);
    let ssid_ok = ssid.is_none_or(|s| (1..=2).contains(&s.len()) && s.bytes().all(|x| x.is_ascii_alphanumeric()));
    (shaped && ssid_ok).then_some(c)
}

impl Default for Known {
    fn default() -> Self {
        Self::none()
    }
}

impl Known {
    /// No file: remembers for this run only (tests, and when there is no state folder).
    pub fn none() -> Self {
        Self { path: None, calls: BTreeMap::new(), dirty: false, saved: Instant::now() }
    }

    /// The list at `path`, empty if there is none yet; unreadable lines are skipped.
    pub fn load(path: PathBuf) -> Self {
        let mut k = Self { path: Some(path.clone()), ..Self::none() };
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                for line in text.lines() {
                    let mut f = line.split('\t');
                    let (Some(call), grid, last) = (f.next().and_then(clean), f.next(), f.next()) else { continue };
                    let grid = grid.unwrap_or_default().trim().to_ascii_uppercase();
                    let last = last.and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                    k.calls.insert(call, Entry { grid, last });
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => say!("monitor: heard calls {}: {e}", path.display()),
        }
        k
    }

    /// The calls kept, to name stations with.
    pub fn calls(&self) -> impl Iterator<Item = &str> {
        self.calls.keys().map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.calls.len()
    }

    pub fn is_empty(&self) -> bool {
        self.calls.is_empty()
    }

    /// Notes `call`, heard naming itself, with its grid square when one came with it.
    pub fn note(&mut self, call: &str, grid: Option<&str>) {
        self.note_at(call, grid, now_secs());
    }

    fn note_at(&mut self, call: &str, grid: Option<&str>, at: u64) {
        let Some(call) = clean(call) else { return };
        let e = self.calls.entry(call).or_default();
        if let Some(g) = grid.map(str::to_ascii_uppercase).filter(|g| !g.is_empty() && *g != e.grid) {
            e.grid = g;
            self.dirty = true;
        }
        // Last-heard times are kept to the hour: a busy frequency does not rewrite the file
        // for every beacon of the same stations.
        if at / 3600 != e.last / 3600 {
            e.last = at;
            self.dirty = true;
        }
    }

    /// Writes the list out when it changed and a minute has passed, or now with `force`.
    pub fn save(&mut self, force: bool) {
        let Some(path) = &self.path else { return };
        if !self.dirty || (!force && self.saved.elapsed() < SAVE_EVERY) {
            return;
        }
        self.saved = Instant::now();
        match write(path, &self.calls) {
            Ok(()) => self.dirty = false,
            Err(e) => say!("monitor: saving heard calls {}: {e}", path.display()),
        }
    }
}

fn write(path: &Path, calls: &BTreeMap<String, Entry>) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut text = String::from("# stations heard naming themselves: call, grid square, last heard (Unix time)\n");
    for (call, e) in calls {
        text.push_str(&format!("{call}\t{}\t{}\n", e.grid, e.last));
    }
    // Through a temporary file, so a crash mid-write keeps the old list.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_kept_across_a_restart() {
        let dir = std::env::temp_dir().join(format!("skipwave-known-{}", std::process::id()));
        let path = dir.join(FILE);
        let _ = std::fs::remove_dir_all(&dir);
        let mut k = Known::load(path.clone());
        assert!(k.is_empty());
        k.note_at("kq4wuh", Some("fm05jl"), 7200);
        k.note_at("TG9SO", None, 7200);
        k.note_at("FM4TI-4", None, 7300);
        k.note_at("not a call", None, 7200);
        k.note_at("EM79", None, 7200);
        k.save(true);
        let k2 = Known::load(path.clone());
        assert_eq!(k2.calls().collect::<Vec<_>>(), ["FM4TI-4", "KQ4WUH", "TG9SO"]);
        assert_eq!(k2.calls["KQ4WUH"], Entry { grid: "FM05JL".into(), last: 7200 });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_same_stations_again_within_the_hour_change_nothing() {
        let mut k = Known::none();
        k.note_at("K4SUE", Some("EM84"), 3600);
        k.dirty = false;
        k.note_at("K4SUE", Some("em84"), 3700);
        assert!(!k.dirty, "same grid, same hour");
        k.note_at("K4SUE", None, 7300);
        assert!(k.dirty, "a new hour");
        assert_eq!(k.calls["K4SUE"].grid, "EM84", "a beacon's grid is kept when a CQ comes without one");
    }
}
