//! Windows PTT: RTS or DTR on a COM port (serialport), and CM108/CM119 GPIO found by USB id
//! (hidapi). Windows has no hidraw nodes, so CM108 is by `VID:PID` only, as on macOS.

use std::io;

use serialport::SerialPort;

use crate::ptt::{Ptt, cm108_report};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Rts,
    Dtr,
}

/// `COM1`..`COM256`, with or without the `\\.\` prefix Windows wants for COM10 and up.
pub fn is_serial_port(s: &str) -> bool {
    let s = s.strip_prefix(r"\\.\").unwrap_or(s);
    let Some(n) = s.get(..3).filter(|p| p.eq_ignore_ascii_case("com")).map(|_| &s[3..]) else { return false };
    !n.starts_with('0') && n.parse::<u16>().is_ok_and(|n| (1..=256).contains(&n))
}

pub struct Serial {
    port: Box<dyn SerialPort>,
    path: String,
    line: Line,
}

impl Serial {
    pub fn open(path: &str, line: Line) -> io::Result<Self> {
        if !is_serial_port(path) {
            return Err(io::Error::other(format!("{path} is not a serial port (expected COMn)")));
        }
        let port = serialport::new(path, 9600).open().map_err(|e| {
            let kind = match e.kind {
                serialport::ErrorKind::NoDevice => io::ErrorKind::NotFound,
                serialport::ErrorKind::Io(k) => k,
                _ => io::ErrorKind::Other,
            };
            let busy = if kind == io::ErrorKind::PermissionDenied {
                " (is another program, such as the radio's CAT control, using it?)"
            } else {
                ""
            };
            io::Error::new(kind, format!("{path}: {e}{busy}"))
        })?;
        let mut s = Self { port, path: path.into(), line };
        s.lines(false, false)?;
        Ok(s)
    }

    fn lines(&mut self, rts: bool, dtr: bool) -> io::Result<()> {
        let err = |e: serialport::Error| io::Error::other(format!("{}: {e}", self.path));
        self.port.write_request_to_send(rts).map_err(err)?;
        self.port.write_data_terminal_ready(dtr).map_err(err)
    }
}

impl Ptt for Serial {
    fn set(&mut self, on: bool) -> io::Result<()> {
        match self.line {
            Line::Rts => self.lines(on, false),
            Line::Dtr => self.lines(false, on),
        }
    }

    fn describe(&self) -> String {
        format!("{} on {} (other line held low)", if self.line == Line::Rts { "RTS" } else { "DTR" }, self.path)
    }
}

pub fn cm108_usb(vendor: u16, product: u16, gpio: u8) -> io::Result<Box<dyn Ptt>> {
    let ids = format!("{vendor:04x}:{product:04x}");
    let api = hidapi::HidApi::new().map_err(|e| io::Error::other(format!("HID: {e}")))?;
    let mut paths: Vec<_> = api
        .device_list()
        .filter(|d| d.vendor_id() == vendor && d.product_id() == product)
        .map(|d| d.path().to_owned())
        .collect();
    paths.dedup();
    let path = match paths.len() {
        0 => return Err(io::Error::new(io::ErrorKind::NotFound, format!("no USB HID device {ids} found"))),
        1 => paths.remove(0),
        n => return Err(io::Error::other(format!("{n} USB HID devices match {ids}; unplug all but one"))),
    };
    let dev = api.open_path(&path).map_err(|e| io::Error::other(format!("opening USB HID device {ids}: {e}")))?;
    let mut c = Cm108Usb { dev, id: (vendor, product), gpio };
    c.set(false)?;
    Ok(Box::new(c))
}

struct Cm108Usb {
    dev: hidapi::HidDevice,
    id: (u16, u16),
    gpio: u8,
}

impl Ptt for Cm108Usb {
    fn set(&mut self, on: bool) -> io::Result<()> {
        self.dev.write(&cm108_report(self.gpio, on)).map(drop).map_err(|e| io::Error::other(format!("HID: {e}")))
    }

    fn describe(&self) -> String {
        format!("CM108 GPIO{} on USB {:04x}:{:04x}", self.gpio, self.id.0, self.id.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn com_port_names() {
        for ok in ["COM1", "com3", "COM12", r"\\.\COM12", "COM256"] {
            assert!(is_serial_port(ok), "{ok}");
        }
        for bad in ["", "COM", "COM0", "COM01", "COM257", "/dev/ttyUSB0", "NUL", "COM3:", "LPT1"] {
            assert!(!is_serial_port(bad), "{bad}");
        }
    }
}
