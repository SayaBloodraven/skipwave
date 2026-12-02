#[macro_use]
pub mod log;
pub mod audio;
#[cfg(target_os = "macos")]
mod cf;
pub mod cli;
pub mod daemon;
pub mod flac;
#[cfg(target_os = "macos")]
mod hid;
mod hidraw;
pub mod keying;
pub mod monitor;
#[cfg(windows)]
pub mod parent;
pub mod ptt;
pub mod record;
pub mod rename;
pub mod resample;
pub mod rxtext;
pub mod signals;
pub mod station;
#[cfg(windows)]
pub mod supervise;
pub mod tnc;
pub mod wav;
#[cfg(windows)]
pub mod winserial;

pub const DEFAULT_ADDR: &str = "127.0.0.1";
pub const HF_SPAN_HZ: u32 = 3000;
pub const FM_SPAN_HZ: u32 = 6000;

#[cfg(target_os = "linux")]
pub(crate) type Ioctl = libc::Ioctl;
#[cfg(all(unix, not(target_os = "linux")))]
pub(crate) type Ioctl = libc::c_ulong;

pub(crate) fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
