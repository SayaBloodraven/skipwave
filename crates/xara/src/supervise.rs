//! Restart on Windows. Unix replaces the running program (exec), which closes every port and
//! device at once. Windows cannot, and a new xara started beside the old one finds the old
//! one's ports still open. So on Windows `xara` is a small supervisor that runs the modem as
//! a child process on the same console: a restart is the child exiting with `RESTART`, which
//! frees everything, and the supervisor starting a fresh child. The child is in a job object
//! that ends it if the supervisor itself is ended, so it never outlives it.

use std::ffi::OsString;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::process::{Command, ExitStatus};
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, TRUE};
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::core::BOOL;

/// Set in the child: it is the modem, not the supervisor.
pub const WORKER_ENV: &str = "XARA_WORKER";
/// Where the child leaves what the next child inherits (UI token, record part).
pub const HANDOFF_ENV: &str = "XARA_HANDOFF";
/// The child's exit code for "start me again".
pub const RESTART: i32 = 76;

/// How long a console close, logoff or shutdown waits for the child to stop.
const CLOSE_GRACE: Duration = Duration::from_secs(5);

pub fn is_worker() -> bool {
    std::env::var_os(WORKER_ENV).is_some()
}

/// What one child hands the next: environment variables to set.
pub fn hand_off(vars: &[(&str, String)]) -> io::Result<()> {
    let path = std::env::var_os(HANDOFF_ENV).ok_or_else(|| io::Error::other("not started by a supervisor"))?;
    let text: String = vars.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    std::fs::write(path, text)
}

fn take_handoff(path: &PathBuf) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let _ = std::fs::remove_file(path);
    text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// Console events go to every process on the console; the child stops on them, and the
/// supervisor only waits for it.
unsafe extern "system" fn wait_for_child(event: u32) -> BOOL {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};
    if event != CTRL_C_EVENT && event != CTRL_BREAK_EVENT {
        // Close, logoff and shutdown end us when this returns: let the child stop first.
        std::thread::sleep(CLOSE_GRACE);
    }
    TRUE
}

struct Job(HANDLE);

impl Job {
    fn new() -> io::Result<Self> {
        // SAFETY: no name and default security; the handle is closed in Drop.
        let h = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = Self(h);
        // SAFETY: an all-zero limit structure is valid; we set one flag in it.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = std::mem::size_of_val(&info) as u32;
        // SAFETY: job is a live job handle and info is the structure the class names.
        if unsafe { SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const info).cast(), size) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    fn assign(&self, child: &std::process::Child) -> io::Result<()> {
        // SAFETY: both handles are live; the child stays in the job until it exits.
        if unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle() as HANDLE) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateJobObjectW and is closed only here.
        unsafe { CloseHandle(self.0) };
    }
}

fn code(s: ExitStatus) -> i32 {
    s.code().unwrap_or(1)
}

/// Runs xara as a child until it exits other than to restart; returns its exit code.
pub fn supervise() -> i32 {
    // SAFETY: wait_for_child is a valid handler for the life of the process.
    unsafe { SetConsoleCtrlHandler(Some(wait_for_child), TRUE) };
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            eprintln!("skipwave: {e}");
            return 1;
        }
    };
    let job = Job::new().map_err(|e| eprintln!("skipwave: job object: {e}")).ok();
    let handoff = std::env::temp_dir().join(format!("xara-handoff-{}.txt", std::process::id()));
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mut carry: Vec<(String, String)> = Vec::new();
    loop {
        let _ = std::fs::remove_file(&handoff);
        let mut c = Command::new(&exe);
        c.args(&args).env(WORKER_ENV, "1").env(HANDOFF_ENV, &handoff);
        for (k, v) in carry.drain(..) {
            c.env(k, v);
        }
        let mut child = match c.spawn() {
            Ok(ch) => ch,
            Err(e) => {
                eprintln!("skipwave: starting the modem: {e}");
                return 1;
            }
        };
        if let Some(j) = &job {
            let _ = j.assign(&child);
        }
        let status = match child.wait() {
            Ok(s) => s,
            Err(e) => {
                eprintln!("skipwave: {e}");
                return 1;
            }
        };
        if code(status) != RESTART {
            let _ = std::fs::remove_file(&handoff);
            return code(status);
        }
        carry = take_handoff(&handoff);
    }
}
