//! Choice of waveform keying, shared by `xara` and `xara-monitor`.
//!
//! VARA HF 4.9.1 and VARA FM 4.4.1 switch to a new keying when the clock
//! reaches 2027. The tables for it cannot be generated and are not shipped
//! with xara: the user copies them from their own installation into a
//! directory and names it with `--hf-keying-dir` or `--fm-keying-dir`. The two
//! are separate options so that one config file serves both modes.
//!
//! Either option may instead point at a named keying made by `xara-keygen`,
//! which writes `hf_keying` and `fm_keying` under the directory it is given.
//! That is the user's explicit choice of waveform, so it applies whatever the
//! date, unless `--waveform legacy` is given.

use std::path::Path;
use std::str::FromStr;
use xara_phy::hf::Keying;

pub const KEYING_YEAR: i32 = 2027;
pub const HF_DIR: &str = "--hf-keying-dir";
pub const FM_DIR: &str = "--fm-keying-dir";
/// Where `xara-keygen` puts each keying under the directory it is given.
pub const HF_SUBDIR: &str = "hf_keying";
pub const FM_SUBDIR: &str = "fm_keying";

/// `--waveform`: which keying to use. `Auto` follows VARA's own rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Auto,
    Legacy,
    Y2027,
}

impl FromStr for Choice {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "auto" => Ok(Choice::Auto),
            "legacy" => Ok(Choice::Legacy),
            "2027" => Ok(Choice::Y2027),
            w => Err(format!("bad waveform {w} (auto, legacy or 2027)")),
        }
    }
}

impl Choice {
    pub fn wants_2027(self, year: i32) -> bool {
        match self {
            Choice::Auto => year >= KEYING_YEAR,
            Choice::Legacy => false,
            Choice::Y2027 => true,
        }
    }

    /// Reject `--waveform 2027` without the keying directory for the mode in
    /// use (`opt` names its option) at option-parsing time.
    pub fn check(self, dir: Option<&Path>, opt: &str) -> Result<(), String> {
        match (self, dir) {
            (Choice::Y2027, None) => Err(format!("--waveform 2027 needs {opt}")),
            _ => Ok(()),
        }
    }
}

#[cfg(windows)]
fn local_year() -> i32 {
    let mut t = unsafe { std::mem::zeroed() };
    // SAFETY: GetLocalTime only writes the SYSTEMTIME we pass.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    i32::from(t.wYear)
}

#[cfg(unix)]
fn local_year() -> i32 {
    // SAFETY: time() accepts a null pointer, and localtime_r() only writes to the tm we pass.
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() { 1970 } else { tm.tm_year + 1900 }
    }
}

/// Pick the HF keying for this process. Call once, before any HF modem,
/// monitor or codebook is built. Returns whether the 2027 keying is active.
pub fn select(dir: Option<&Path>, choice: Choice) -> Result<bool, String> {
    let year = local_year();
    let named = dir.is_some_and(Keying::is_named);
    match (dir, choice.wants_2027(year) || (named && choice != Choice::Legacy)) {
        (Some(dir), true) => {
            let k = Keying::load(dir).map_err(|e| format!("{HF_DIR}: {e}"))?;
            let what = if named { "named keying" } else { "2027 keying" };
            say!("HF waveform: {what}, tables from {} (control seed offset {})", dir.display(), k.seed_bias());
            xara_phy::hf::install_keying(k)?;
            Ok(true)
        }
        (None, true) => {
            say!(
                "warning: it is {year}; VARA HF 4.9.1 and later use a new waveform from {KEYING_YEAR}. \
                 set {HF_DIR} to interoperate with them (see README)"
            );
            Ok(false)
        }
        (_, false) => Ok(false),
    }
}

/// Pick the FM keying for this process. Call once, before any FM modem or
/// codebook is built. Returns whether a keying other than the legacy one is
/// active.
///
/// `dir` (`--fm-keying-dir`) holds either the VARA FM 4.4.1 tables or an FM
/// named keying.
pub fn select_fm(dir: Option<&Path>, choice: Choice) -> Result<bool, String> {
    use xara_phy::fm::Keying as FmKeying;
    let year = local_year();
    let named = dir.is_some_and(FmKeying::is_named);
    match (dir, choice.wants_2027(year) || (named && choice != Choice::Legacy)) {
        (Some(dir), true) => {
            let k = FmKeying::load(dir).map_err(|e| format!("{FM_DIR}: {e}"))?;
            let what = if named { "named keying" } else { "2027 keying" };
            let (s, p) = k.biases();
            say!("FM waveform: {what}, tables from {} (control seed offsets {s}/{p})", dir.display());
            xara_phy::fm::install_keying(k)?;
            Ok(true)
        }
        (None, true) => {
            say!(
                "warning: it is {year}; VARA FM 4.4.1 and later use a new waveform from {KEYING_YEAR}. \
                 set {FM_DIR} to interoperate with them (see README)"
            );
            Ok(false)
        }
        (_, false) => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choice() {
        assert_eq!("auto".parse(), Ok(Choice::Auto));
        assert_eq!("Legacy".parse(), Ok(Choice::Legacy));
        assert_eq!("2027".parse(), Ok(Choice::Y2027));
        assert!("2026".parse::<Choice>().is_err());
        assert!(!Choice::Auto.wants_2027(2026));
        assert!(Choice::Auto.wants_2027(2027));
        assert!(!Choice::Legacy.wants_2027(2030));
        assert!(Choice::Y2027.wants_2027(2026));
        assert_eq!(Choice::Y2027.check(None, FM_DIR), Err("--waveform 2027 needs --fm-keying-dir".into()));
        assert!(Choice::Y2027.check(Some(Path::new("/x")), HF_DIR).is_ok());
        assert!(Choice::Auto.check(None, HF_DIR).is_ok());
    }

    #[test]
    fn fm_rejects_what_it_cannot_load() {
        let dir = std::env::temp_dir().join(format!("xara-fm-keying-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(select_fm(Some(&dir), Choice::Legacy), Ok(false));
        assert_eq!(select_fm(None, Choice::Legacy), Ok(false));
        let e = select_fm(Some(&dir), Choice::Y2027).unwrap_err();
        assert!(e.contains("Binary1.dat"), "{e}");
        // The right names with the wrong content, as in a VARA HF directory.
        for f in xara_phy::fm::Keying::TABLE_FILES {
            std::fs::write(dir.join(f), [0u8; 64]).unwrap();
        }
        let e = select_fm(Some(&dir), Choice::Y2027).unwrap_err();
        assert!(e.contains("FM keying directory"), "{e}");
        // An HF named keying (no kind line means HF) is refused in FM mode.
        std::fs::write(dir.join(Keying::INFO_FILE), "seed-offset = 2000\n").unwrap();
        let e = select_fm(Some(&dir), Choice::Auto).unwrap_err();
        assert!(e.contains("HF named keying"), "{e}");
        assert_eq!(select_fm(Some(&dir), Choice::Legacy), Ok(false));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
