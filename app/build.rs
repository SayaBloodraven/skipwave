// On Windows, builds the app's icon (src/icon.rs, the same drawing as the window's) into
// skipwave-app.exe, so Explorer, the Start menu and file dialogs show it rather than Windows'
// blank program icon. Needs the Windows SDK's resource compiler, which the MSVC build tools
// install.

#[allow(dead_code)]
#[path = "src/icon.rs"]
mod icon;

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    #[cfg(windows)]
    {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
        let ico = out.join("skipwave.ico");
        std::fs::write(&ico, icon::ico(&icon::ICO_SIZES)).expect("write the icon");
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico.to_str().expect("a UTF-8 path"))
            .set("FileDescription", "Skipwave, the VARA-compatible modem")
            .set("ProductName", "Skipwave");
        res.compile().expect("build the icon into the program (needs the Windows SDK's rc.exe)");
    }
}
