//! Unix-socket IPC: one JSON array of strings per connection, one reply line back.

use crate::lua::Msg;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn socket_path(id: &str) -> PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(dir).join("oxshell").join(format!("{id}.sock"))
}

pub fn alive(p: &Path) -> bool {
    UnixStream::connect(p).is_ok()
}

pub fn serve(p: &Path, tx: Sender<Msg>) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let _ = std::fs::remove_file(p);
    let l = UnixListener::bind(p)?;
    std::thread::Builder::new().stack_size(128 * 1024).name("ipc".into()).spawn(move || {
        for conn in l.incoming() {
            let Ok(mut c) = conn else { continue };
            let _ = c.set_read_timeout(Some(Duration::from_secs(2)));
            let mut line = String::new();
            if BufReader::new(&c).read_line(&mut line).is_err() {
                continue;
            }
            let args: Vec<String> = serde_json::from_str(line.trim()).unwrap_or_default();
            let (rtx, rrx) = std::sync::mpsc::channel();
            if tx.send(Msg::Ipc(args, rtx)).is_err() {
                break;
            }
            let reply = rrx.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| "error: timeout".into());
            let _ = c.write_all(reply.as_bytes());
            let _ = c.write_all(b"\n");
        }
    })?;
    Ok(())
}

pub fn send(p: &Path, args: &[String]) -> std::io::Result<String> {
    let mut c = UnixStream::connect(p)?;
    c.write_all(serde_json::to_string(args)?.as_bytes())?;
    c.write_all(b"\n")?;
    c.shutdown(std::net::Shutdown::Write)?;
    let mut s = String::new();
    c.read_to_string(&mut s)?;
    Ok(s.trim_end_matches('\n').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay_client_toolkit::reexports::calloop::channel;

    #[test]
    fn roundtrip() {
        let dir = std::env::temp_dir().join(format!("oxshell-ipc-test-{}", std::process::id()));
        let sock = dir.join("t.sock");
        let (tx, rx) = channel::channel::<Msg>();
        serve(&sock, tx).unwrap();
        assert!(alive(&sock));
        // answer on another thread like the event loop would
        std::thread::spawn(move || {
            while let Ok(m) = rx.recv() {
                if let Msg::Ipc(args, reply) = m {
                    let _ = reply.send(args.join("+"));
                }
            }
        });
        let r = send(&sock, &["a".into(), "b c".into(), "ü".into()]).unwrap();
        assert_eq!(r, "a+b c+ü");
        let _ = std::fs::remove_dir_all(dir);
    }
}
