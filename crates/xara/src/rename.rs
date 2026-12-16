//! Skipwave was xara, and kept its settings in folders named `xara`: `%APPDATA%\xara` and
//! `%LOCALAPPDATA%\xara` on Windows, `~/.config/xara` and `~/.local/state/xara` elsewhere.
//! The first time Skipwave runs it copies each one to the new name (`xara.conf` becoming
//! `skipwave.conf`), so nothing has to be set up again. The old folders stay as they were.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Once;

/// The programs' name, and their settings folders'.
pub const NAME: &str = "skipwave";
/// The name before.
const OLD: &str = "xara";
/// The settings file in the settings folder.
pub const CONF: &str = "skipwave.conf";
const OLD_CONF: &str = "xara.conf";

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Where the settings folder is: `%APPDATA%` on Windows, `$XDG_CONFIG_HOME` or `~/.config`.
pub fn config_base() -> Option<PathBuf> {
    if cfg!(windows) {
        var("APPDATA")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))
    }
}

/// Where the state folder is: `%LOCALAPPDATA%` on Windows, `$XDG_STATE_HOME` or
/// `~/.local/state`.
pub fn state_base() -> Option<PathBuf> {
    if cfg!(windows) {
        var("LOCALAPPDATA")
    } else {
        var("XDG_STATE_HOME").or_else(|| var("HOME").map(|h| h.join(".local/state")))
    }
}

/// Copies xara's folders to Skipwave's, once per run, where Skipwave has none yet. Says
/// what it copied, or why it could not, on stderr (the log is not set up this early).
pub fn migrate() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        for line in migrate_in(config_base().as_deref(), state_base().as_deref()) {
            eprintln!("{NAME}: {line}");
        }
    });
}

/// [`migrate`] for the given folders; the lines to report.
fn migrate_in(config: Option<&Path>, state: Option<&Path>) -> Vec<String> {
    let mut said = Vec::new();
    let old_state = state.map(|b| b.join(OLD));
    let new_state = state.map(|b| b.join(NAME));
    if let Some(b) = state {
        said.extend(copy_over(b, |_| Ok(())));
    }
    if let Some(b) = config {
        said.extend(copy_over(b, |dir| {
            let old = dir.join(OLD_CONF);
            if !old.exists() {
                return Ok(());
            }
            let mut text = std::fs::read_to_string(&old)?;
            // A state folder named in the settings moves with them.
            if let (Some(o), Some(n)) = (&old_state, &new_state) {
                text = text.replace(&*o.to_string_lossy(), &n.to_string_lossy());
            }
            std::fs::write(dir.join(CONF), text)?;
            std::fs::remove_file(old)
        }));
    }
    said
}

/// Copies `base/xara` to `base/skipwave` if there is no `base/skipwave` yet, through a
/// temporary folder so a failed copy leaves nothing half done; `fix` adjusts the copy first.
fn copy_over(base: &Path, fix: impl Fn(&Path) -> io::Result<()>) -> Option<String> {
    let (old, new) = (base.join(OLD), base.join(NAME));
    if new.exists() || !old.is_dir() {
        return None;
    }
    let tmp = base.join(format!("{NAME}.copying"));
    let _ = std::fs::remove_dir_all(&tmp);
    let r = copy_tree(&old, &tmp).and_then(|()| fix(&tmp)).and_then(|()| std::fs::rename(&tmp, &new));
    Some(match r {
        Ok(()) => format!("copied your settings from {} to {}", old.display(), new.display()),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            format!("could not copy your settings from {} to {}: {e}", old.display(), new.display())
        }
    })
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    // Keep a private folder private (xara warns about a state folder others can write).
    std::fs::set_permissions(to, std::fs::metadata(from)?.permissions())?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let kind = e.file_type()?;
        let dest = to.join(e.file_name());
        if kind.is_dir() {
            copy_tree(&e.path(), &dest)?;
        } else if kind.is_file() {
            std::fs::copy(e.path(), dest)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xaras_folders_are_copied_once_with_the_settings_file_renamed() {
        let root = std::env::temp_dir().join(format!("skipwave-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (config, state) = (root.join("config"), root.join("state"));
        std::fs::create_dir_all(config.join("xara")).unwrap();
        std::fs::create_dir_all(state.join("xara").join("app").join("logs")).unwrap();
        let old_state = state.join("xara");
        std::fs::write(
            config.join("xara").join("xara.conf"),
            format!("call = N0CALL\nstate-dir = {}\n", old_state.display()),
        )
        .unwrap();
        std::fs::write(config.join("xara").join("app.json"), "{}").unwrap();
        std::fs::write(state.join("xara").join("ui-token"), "abc").unwrap();
        std::fs::write(state.join("xara").join("app").join("logs").join("xara.log"), "log").unwrap();

        let said = migrate_in(Some(&config), Some(&state));
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said.iter().all(|l| l.starts_with("copied your settings")), "{said:?}");
        let conf = std::fs::read_to_string(config.join("skipwave").join("skipwave.conf")).unwrap();
        assert_eq!(conf, format!("call = N0CALL\nstate-dir = {}\n", state.join("skipwave").display()));
        assert!(!config.join("skipwave").join("xara.conf").exists());
        assert_eq!(std::fs::read_to_string(config.join("skipwave").join("app.json")).unwrap(), "{}");
        assert_eq!(std::fs::read_to_string(state.join("skipwave").join("ui-token")).unwrap(), "abc");
        assert!(state.join("skipwave").join("app").join("logs").join("xara.log").exists());
        // The old folders are left alone, and a second run copies nothing.
        assert!(config.join("xara").join("xara.conf").exists());
        assert!(migrate_in(Some(&config), Some(&state)).is_empty());
        assert!(!config.join("skipwave.copying").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn nothing_to_copy_says_nothing() {
        let root = std::env::temp_dir().join(format!("skipwave-rename-none-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        assert!(migrate_in(Some(&root), Some(&root)).is_empty());
        assert!(!root.join("skipwave").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
