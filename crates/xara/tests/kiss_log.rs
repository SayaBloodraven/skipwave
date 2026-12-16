//! A broadcast handed to the KISS host is written to the log in full, so what VarAC was
//! given can be compared with another modem's copy.

mod common;
use common::Lab;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::thread;
use xara_host::kiss::KissServer;

fn kiss_client(k: &KissServer) -> (TcpStream, Arc<Mutex<Vec<u8>>>) {
    let s = TcpStream::connect(k.addr).unwrap();
    let got: Arc<Mutex<Vec<u8>>> = Default::default();
    let (g, mut r) = (got.clone(), s.try_clone().unwrap());
    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n @ 1..) = r.read(&mut buf) {
            g.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    (s, got)
}

#[test]
fn a_received_broadcast_is_logged_in_full() {
    let path = std::env::temp_dir().join(format!("xara-kiss-log-{}.log", std::process::id()));
    let _ = std::fs::remove_file(&path);
    xara::log::open(&path).unwrap();
    let mut lab = Lab::new(2);
    for t in &mut lab.tnc {
        t.set_kiss(KissServer::bind("127.0.0.1", 0).unwrap());
    }
    let mut a = lab.attach(0);
    let (mut ka, _) = kiss_client(lab.tnc[0].kiss().unwrap());
    let (_kb, kb) = kiss_client(lab.tnc[1].kiss().unwrap());
    lab.settle();
    a.send("IGNOREKISSDCD ON");
    // "He\"l\\lo\r", data frame (cmd 0x02)
    ka.write_all(&[0xC0, 0x02, b'H', b'e', b'"', b'l', b'\\', b'l', b'o', b'\r', 0xC0]).unwrap();
    let k = kb.clone();
    assert!(lab.run_until(15.0, |_| k.lock().unwrap().len() >= 11), "B's KISS client got nothing");
    let log = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    let lines: Vec<&str> = log.lines().filter(|l| l.contains("< KISS cmd")).collect();
    assert_eq!(lines.len(), 1, "{log}");
    assert!(lines[0].ends_with(r#"< KISS cmd 02 8 B "He\"l\\lo\r""#), "{}", lines[0]);
}
