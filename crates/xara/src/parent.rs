//! Closing with the program that started us. VarAC starts the programs at its "VARA file path"
//! and its monitor path and, when it quits, closes VARA itself, by name: that misses Skipwave.
//! So when another program (not Windows' own shell, as from the Start menu or a double-click)
//! started the app, or the monitor stand-in, it closes when that program does, as VARA would.

use std::ffi::c_void;

type Handle = *mut c_void;

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    exe: [u16; 260],
}

const SNAPPROCESS: u32 = 0x2;
const SYNCHRONIZE: u32 = 0x0010_0000;
const QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const INFINITE: u32 = 0xFFFF_FFFF;
const INVALID: Handle = -1isize as Handle;

#[repr(C)]
#[derive(Default)]
struct FileTime {
    low: u32,
    high: u32,
}

impl FileTime {
    fn get(&self) -> u64 {
        (u64::from(self.high) << 32) | u64::from(self.low)
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    fn Process32FirstW(snap: Handle, e: *mut ProcessEntry) -> i32;
    fn Process32NextW(snap: Handle, e: *mut ProcessEntry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    fn CloseHandle(h: Handle) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentProcess() -> Handle;
    fn GetProcessTimes(h: Handle, c: *mut FileTime, e: *mut FileTime, k: *mut FileTime, u: *mut FileTime) -> i32;
}

/// Every running process: its id, its parent's id and its program name.
fn processes() -> Option<Vec<(u32, u32, String)>> {
    let snap = unsafe { CreateToolhelp32Snapshot(SNAPPROCESS, 0) };
    if snap == INVALID {
        return None;
    }
    let mut e: ProcessEntry = unsafe { std::mem::zeroed() };
    e.size = size_of::<ProcessEntry>() as u32;
    let mut all = Vec::new();
    let mut ok = unsafe { Process32FirstW(snap, &mut e) } != 0;
    while ok {
        let n = e.exe.iter().position(|&c| c == 0).unwrap_or(e.exe.len());
        all.push((e.pid, e.parent, String::from_utf16_lossy(&e.exe[..n])));
        ok = unsafe { Process32NextW(snap, &mut e) } != 0;
    }
    unsafe { CloseHandle(snap) };
    Some(all)
}

/// The process that started this one: its id and program name.
fn parent() -> Option<(u32, String)> {
    let me = unsafe { GetCurrentProcessId() };
    let all = processes()?;
    let parent = all.iter().find(|p| p.0 == me)?.1;
    all.into_iter().find(|p| p.0 == parent).map(|p| (p.0, p.2))
}

/// Whether a program by one of these names (say "skipwave-app.exe") is running; None when the
/// processes cannot be listed.
pub fn running(names: &[&str]) -> Option<bool> {
    Some(processes()?.iter().any(|p| names.iter().any(|n| p.2.eq_ignore_ascii_case(n))))
}

fn created(h: Handle) -> Option<u64> {
    let (mut c, mut e, mut k, mut u) = Default::default();
    (unsafe { GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) } != 0).then(|| c.get())
}

/// Calls `closed` when the program that started the app quits, unless that was Windows' shell
/// (the Start menu, Explorer). Returns the program's name when it watches one.
pub fn watch(closed: impl FnOnce() + Send + 'static) -> Option<String> {
    let (pid, name) = parent()?;
    if name.eq_ignore_ascii_case("explorer.exe") {
        return None;
    }
    let h = unsafe { OpenProcess(SYNCHRONIZE | QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return None;
    }
    // A parent that had already quit may have handed its id on to a newer process.
    if created(h)? > created(unsafe { GetCurrentProcess() })? {
        unsafe { CloseHandle(h) };
        return None;
    }
    let h = h as usize; // (a handle may be waited on from any thread)
    std::thread::Builder::new()
        .name("parent-watch".into())
        .spawn(move || {
            unsafe { WaitForSingleObject(h as Handle, INFINITE) };
            unsafe { CloseHandle(h as Handle) };
            closed();
        })
        .ok()?;
    Some(name)
}
