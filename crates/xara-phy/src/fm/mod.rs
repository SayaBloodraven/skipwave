pub mod code;
pub mod constellation;
pub mod ctrl;
pub mod frame;
pub mod level;
pub mod rx;
pub mod tx;

use crate::dat::{RecordOrder, RecordTables, fm_dat_ordered, fm_tables_from_dat, fm_tables_with};
use crate::hf::{check_name, info_kind, info_value, read_info};
use crate::rnd::{Draw, SplitMix64, fnv1a64};
use level::FmBandwidth;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

const BOTH: [FmBandwidth; 2] = [FmBandwidth::Narrow, FmBandwidth::Wide];

/// An FM waveform keying other than the one used up to VARA FM 4.3.9:
/// interleaver tables for narrow and wide, and offsets on every control-code
/// seed. There are two kinds, both read from a directory of table files:
///
/// - the keying VARA FM 4.4.1 switches to when its clock reaches 2027. Those
///   tables cannot be generated, so the user supplies them from their own
///   VARA FM 4.4.1 installation. xara does not ship them.
/// - a named keying made by [`Keying::generate`]. The name is the whole
///   definition, so publishing the name publishes the waveform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keying {
    tables: [Vec<RecordTables>; 2],
    seed_bias: u64,
    skip_bias: u64,
}

impl Keying {
    /// Table file for narrow and for wide.
    pub const TABLE_FILES: [&'static str; 2] = ["Binary1.dat", "Binary2.dat"];
    /// What VARA FM 4.4.1 adds, from 2027, to a control-code seed before it
    /// seeds the generator.
    pub const SEED_BIAS_2027: u64 = 933;
    /// What VARA FM 4.4.1 adds, from 2027, to a control-code seed before it
    /// sets how many draws are skipped.
    pub const SKIP_BIAS_2027: u64 = 687;
    /// Same marker file and generator version as HF named keyings.
    pub const INFO_FILE: &'static str = crate::hf::Keying::INFO_FILE;
    pub const GENERATOR: u32 = crate::hf::Keying::GENERATOR;

    /// Parse the two table files. Both VARA's 2027 files and xara's named
    /// keyings store the records last first.
    pub fn from_bytes(narrow: &[u8], wide: &[u8], seed_bias: u64, skip_bias: u64) -> Result<Self, String> {
        let parse = |bw, dat, name: &str| {
            fm_tables_from_dat(bw, dat, RecordOrder::Reverse)
                .map_err(|e| format!("{name}: {e} (is this an FM keying directory?)"))
        };
        Ok(Self {
            tables: [
                parse(FmBandwidth::Narrow, narrow, Self::TABLE_FILES[0])?,
                parse(FmBandwidth::Wide, wide, Self::TABLE_FILES[1])?,
            ],
            seed_bias,
            skip_bias,
        })
    }

    /// Whether `dir` holds a named keying made by xara rather than VARA's files.
    pub fn is_named(dir: &Path) -> bool {
        dir.join(Self::INFO_FILE).is_file()
    }

    /// Read a keying from a directory: either a VARA FM 4.4.1 installation,
    /// or a directory written by [`Keying::write_new`].
    pub fn load(dir: &Path) -> Result<Self, String> {
        let read = |name: &str| {
            let p = dir.join(name);
            std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))
        };
        let (seed_bias, skip_bias) = match Self::is_named(dir) {
            true => {
                let text = read_info(dir)?;
                if info_kind(&text) != "fm" {
                    return Err(format!("{} holds an HF named keying, not an FM one", dir.display()));
                }
                (info_value(&text, "seed-offset")?, info_value(&text, "skip-offset")?)
            }
            false => (Self::SEED_BIAS_2027, Self::SKIP_BIAS_2027),
        };
        Self::from_bytes(&read(Self::TABLE_FILES[0])?, &read(Self::TABLE_FILES[1])?, seed_bias, skip_bias)
    }

    /// Generate the FM keying called `name`. Deterministic, like the HF
    /// generator, and drawn from streams seeded with the FNV-1a hash of
    /// `"xara-keying/<GENERATOR>/<part>/<name>"`.
    ///
    /// Narrow and wide draw from fresh copies of the same streams, as the
    /// keying up to VARA FM 4.3.9 does: the connect frame, levels 1 to 3 and
    /// the broadcast record are then the same on both widths, so a wide and a
    /// narrow station can connect.
    pub fn generate(name: &str) -> Self {
        let stream =
            |part: &str| SplitMix64::new(fnv1a64(format!("xara-keying/{}/{part}/{name}", Self::GENERATOR).as_bytes()));
        let tables = BOTH.map(|bw| fm_tables_with(bw, &mut stream("fm-tables"), &mut stream("fm-broadcast")));
        // Keep clear of 0 (the keying up to 4.3.9) and of VARA's own offsets.
        let seed_bias = 1024 + u64::from(stream("fm-seed-offset").draw(31_000));
        let skip_bias = 1024 + u64::from(stream("fm-skip-offset").draw(31_000));
        Self { tables, seed_bias, skip_bias }
    }

    /// Offsets this keying adds to a control-code seed: for the seed proper,
    /// and for the number of draws skipped after it.
    pub fn biases(&self) -> (u64, u64) {
        (self.seed_bias, self.skip_bias)
    }

    /// The two table files, in the format [`Keying::load`] reads.
    pub fn files(&self) -> [(&'static str, Vec<u8>); 2] {
        let [n, w] = Self::TABLE_FILES;
        [
            (n, fm_dat_ordered(&self.tables[0], RecordOrder::Reverse)),
            (w, fm_dat_ordered(&self.tables[1], RecordOrder::Reverse)),
        ]
    }

    /// Generate the keying called `name` and write it to `dir`, which is
    /// created if needed. Refuses to overwrite any file.
    pub fn write_new(dir: &Path, name: &str) -> Result<Self, String> {
        check_name(name)?;
        let k = Self::generate(name);
        let at = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        std::fs::create_dir_all(dir).map_err(|e| at(dir, e))?;
        let info = format!(
            "# Skipwave named keying. Anyone can rebuild these tables with:\n\
             #   skipwave-keygen --name \"{name}\" --out DIR\n\
             name = {name}\n\
             kind = fm\n\
             generator = {}\n\
             seed-offset = {}\n\
             skip-offset = {}\n",
            Self::GENERATOR,
            k.seed_bias,
            k.skip_bias
        );
        let files = k.files().into_iter().chain([(Self::INFO_FILE, info.into_bytes())]);
        let files: Vec<_> = files.map(|(n, b)| (dir.join(n), b)).collect();
        if let Some((p, _)) = files.iter().find(|(p, _)| p.exists()) {
            return Err(format!("{} already exists; choose an empty directory", p.display()));
        }
        for (p, b) in &files {
            std::fs::write(p, b).map_err(|e| at(p, e))?;
        }
        Ok(k)
    }

    pub(crate) fn tables(&self, bw: FmBandwidth) -> &[RecordTables] {
        &self.tables[bw as usize]
    }
}

static KEYING: OnceLock<Keying> = OnceLock::new();
static KEYING_READ: AtomicBool = AtomicBool::new(false);

pub(crate) fn keying() -> Option<&'static Keying> {
    KEYING_READ.store(true, Ordering::SeqCst);
    KEYING.get()
}

/// Switch this process to another FM keying. Must be called once, before any FM
/// modem, codebook or table is built: the choice is fixed for the life of the
/// process, as it is in VARA.
pub fn install_keying(k: Keying) -> Result<(), String> {
    if KEYING_READ.load(Ordering::SeqCst) {
        return Err("the FM waveform tables are already in use".into());
    }
    KEYING.set(k).map_err(|_| "a keying is already installed".to_string())
}

/// Whether a keying other than the one used up to VARA FM 4.3.9 is active:
/// VARA FM 4.4.1's 2027 keying or a named one.
pub fn keying_2027() -> bool {
    keying().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dat::fm_tables;
    use crate::fm::level::Record;

    #[test]
    fn named_fm_keyings() {
        let a = Keying::generate("NET-7");
        assert_eq!(a, Keying::generate("NET-7"), "generation is deterministic");
        let b = Keying::generate("NET-8");
        for (k, n) in [(&a, "NET-7"), (&b, "NET-8")] {
            let (s, p) = k.biases();
            assert!(s >= 1024 && p >= 1024 && s != p, "{n}: {s} {p}");
        }
        for bw in BOTH {
            let i = bw as usize;
            for (r, ((x, y), g)) in a.tables[i].iter().zip(&b.tables[i]).zip(fm_tables(bw)).enumerate() {
                assert_ne!(x.chan, y.chan, "{bw:?} record {r}: names give different tables");
                assert_ne!(x.chan, g.chan, "{bw:?} record {r}: not the legacy keying");
                assert_eq!((x.chan.len(), x.turbo.len(), x.other.len()), (g.chan.len(), g.turbo.len(), g.other.len()));
            }
        }
        // The connect frame, levels 1-3 and broadcast are shared by both
        // widths, as in the legacy keying; the rest differ.
        let [n, w] = &a.tables;
        for r in [0, 1, 2, 3, Record::Broadcast.index()] {
            assert_eq!(n[r], w[r], "record {r}");
        }
        for r in 4..=15 {
            assert_ne!(n[r].chan, w[r].chan, "record {r}");
        }

        let [(_, n), (_, w)] = a.files();
        let (s, p) = a.biases();
        assert_eq!(Keying::from_bytes(&n, &w, s, p), Ok(a.clone()));

        let dir = std::env::temp_dir().join(format!("xara-fm-keying-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!Keying::is_named(&dir));
        assert_eq!(Keying::write_new(&dir, "NET-7"), Ok(a.clone()));
        assert!(Keying::is_named(&dir));
        assert_eq!(Keying::load(&dir), Ok(a));
        assert!(Keying::write_new(&dir, "NET-8").unwrap_err().contains("already exists"));
        let e = crate::hf::Keying::load(&dir).unwrap_err();
        assert!(e.contains("FM named keying"), "{e}");
        std::fs::remove_dir_all(&dir).unwrap();

        crate::hf::Keying::write_new(&dir, "NET-7").unwrap();
        let e = Keying::load(&dir).unwrap_err();
        assert!(e.contains("HF named keying"), "{e}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Pins the FM part of generator version 1, like `generator_v1_is_stable`
    /// does for HF.
    #[test]
    fn fm_generator_v1_is_stable() {
        let k = Keying::generate("NET-7");
        let (s, p) = k.biases();
        let sum = k.files().iter().map(|(_, b)| fnv1a64(b)).fold(s << 16 | p, |a, h| a.rotate_left(7) ^ h);
        assert_eq!((Keying::GENERATOR, sum), (1, PINNED_FM_NET_7), "sum {sum:#x}");
    }

    const PINNED_FM_NET_7: u64 = 0x724b_885f_015c_9aeb;
}
