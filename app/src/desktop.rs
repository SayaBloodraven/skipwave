//! Linux desktop integration: the app's entry in the applications menu (with its icon,
//! which Wayland desktops take from the entry matching the window's app id, not from the
//! window), and "open Skipwave when I log in" through the XDG autostart folder.

use std::path::PathBuf;

pub const AVAILABLE: bool = true;
const APP_ID: &str = "skipwave-app";

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from)
}

fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map_or_else(|| home().join(".local/share"), PathBuf::from)
}

fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home().join(".config"), PathBuf::from)
}

/// The desktop entry for this program, started with `extra` arguments.
fn entry(extra: &str) -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!(
        "[Desktop Entry]\nType=Application\nName=Skipwave\nGenericName=VARA-compatible modem\n\
         Comment=The Skipwave modem for VARA clients such as VarAC, Openslot and Winlink\n\
         Keywords=ham;radio;VARA;modem;HF;FM;Winlink;VarAC;\nExec=\"{}\"{extra}\nIcon={APP_ID}\n\
         Terminal=false\nCategories=HamRadio;Network;\nStartupWMClass={APP_ID}\n",
        exe.display()
    ))
}

/// Put the menu entry and its icons in place (again when the program has moved).
pub fn install() {
    let Some(text) = entry("") else { return };
    let apps = data_home().join("applications");
    let file = apps.join(format!("{APP_ID}.desktop"));
    if std::fs::read_to_string(&file).is_ok_and(|t| t == text) {
        return;
    }
    for size in [16u32, 32, 48, 64, 128, 256] {
        let dir = data_home().join(format!("icons/hicolor/{size}x{size}/apps"));
        if std::fs::create_dir_all(&dir).is_ok() {
            let _ = std::fs::write(
                dir.join(format!("{APP_ID}.png")),
                crate::icon::png(size, &crate::icon::icon_rgba(size, true)),
            );
        }
    }
    if std::fs::create_dir_all(&apps).is_ok() {
        let _ = std::fs::write(&file, text);
    }
}

fn autostart_file() -> PathBuf {
    config_home().join("autostart").join(format!("{APP_ID}.desktop"))
}

/// Does Skipwave open at login?
pub fn login_item() -> bool {
    autostart_file().exists()
}

/// Open Skipwave at login (with the modem started, as the user set it up), or not.
pub fn set_login_item(on: bool) {
    let f = autostart_file();
    if on {
        if let (Some(text), Some(dir)) = (entry(""), f.parent()) {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(&f, text);
        }
    } else {
        let _ = std::fs::remove_file(&f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_is_well_formed() {
        let p = crate::icon::png(16, &crate::icon::icon_rgba(16, true));
        assert_eq!(&p[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&p[12..16], b"IHDR");
        assert_eq!(u32::from_be_bytes(p[16..20].try_into().unwrap()), 16);
        assert!(p.ends_with(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]));
    }
}
