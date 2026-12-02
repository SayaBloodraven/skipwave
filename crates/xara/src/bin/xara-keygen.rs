use std::path::PathBuf;
use std::process::ExitCode;
use xara::cli::{self, Usage};
use xara::keying;
use xara_phy::fm::Keying as FmKeying;
use xara_phy::hf::Keying;

const USAGE: Usage = Usage {
    name: "skipwave-keygen",
    synopsis: "usage: skipwave-keygen --name NAME --out DIR",
    tagline: "make the table files for a named HF and FM keying",
    sections: &["skipwave-keygen"],
};

fn parse() -> Result<Option<(String, PathBuf)>, String> {
    let (mut name, mut out) = (None, None);
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        if cli::meta(&k, &USAGE) {
            return Ok(None);
        }
        let mut v = || it.next().ok_or(format!("{k} needs a value"));
        match k.as_str() {
            "--name" => name = Some(v()?),
            "--out" => out = Some(PathBuf::from(v()?)),
            _ => return Err(format!("unknown option {k}")),
        }
    }
    let name = name.ok_or("--name is required")?;
    xara_phy::hf::check_name(&name)?;
    Ok(Some((name, out.ok_or("--out is required")?)))
}

/// Refuse before writing anything, so a failure never leaves half a keying.
fn check_empty(dirs: &[PathBuf]) -> Result<(), String> {
    for d in dirs {
        if std::fs::read_dir(d).is_ok_and(|mut it| it.next().is_some()) {
            return Err(format!("{} already exists and is not empty; choose another --out", d.display()));
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let (name, out) = match parse() {
        Ok(Some(a)) => a,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("skipwave-keygen: {e}\n{}", USAGE.synopsis);
            return ExitCode::from(2);
        }
    };
    let (hf, fm) = (out.join(keying::HF_SUBDIR), out.join(keying::FM_SUBDIR));
    let written = check_empty(&[hf.clone(), fm.clone()])
        .and_then(|()| Keying::write_new(&hf, &name))
        .and_then(|h| FmKeying::write_new(&fm, &name).map(|f| (h, f)));
    match written {
        Ok((h, f)) => {
            let (s, p) = f.biases();
            println!("keying {name:?} (generator {}) written to {}", Keying::GENERATOR, out.display());
            println!("  HF: {}  (control seed offset {})", hf.display(), h.seed_bias());
            println!("  FM: {}  (control seed offsets {s}/{p})", fm.display());
            println!("use them with:");
            println!("  --hf-keying-dir {}", hf.display());
            println!("  --fm-keying-dir {}", fm.display());
            println!("the name is the whole definition: publish it and anyone can rebuild these tables.");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("skipwave-keygen: {e}");
            ExitCode::FAILURE
        }
    }
}
