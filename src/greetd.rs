//! greetd IPC client: native-endian u32 length + JSON, one request → one reply,
//! over the socket in $GREETD_SOCK. The connection carries the login session's
//! state, so it is kept open between requests.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type Conn = Arc<Mutex<Option<UnixStream>>>;

pub fn roundtrip(s: &mut UnixStream, req: &serde_json::Value) -> std::io::Result<serde_json::Value> {
    let body = serde_json::to_vec(req)?;
    s.write_all(&(body.len() as u32).to_ne_bytes())?;
    s.write_all(&body)?;
    let mut len = [0u8; 4];
    s.read_exact(&mut len)?;
    let n = u32::from_ne_bytes(len) as usize;
    if n > 1 << 20 {
        return Err(std::io::Error::other("greetd reply too large"));
    }
    let mut buf = vec![0u8; n];
    s.read_exact(&mut buf)?;
    serde_json::from_slice(&buf).map_err(std::io::Error::other)
}

/// Send `req` on the shared connection (connecting first if needed). An I/O
/// error drops the connection so the next request starts fresh.
pub fn request(conn: &Conn, req: &serde_json::Value) -> Result<serde_json::Value, String> {
    let mut g = conn.lock().map_err(|_| "greetd: poisoned".to_string())?;
    if g.is_none() {
        let path = std::env::var("GREETD_SOCK").map_err(|_| "GREETD_SOCK is not set (not running under greetd)".to_string())?;
        let s = UnixStream::connect(&path).map_err(|e| format!("greetd: {e}"))?;
        let _ = s.set_read_timeout(Some(Duration::from_secs(60)));
        *g = Some(s);
    }
    let r = roundtrip(g.as_mut().unwrap(), req);
    if r.is_err() {
        *g = None;
    }
    r.map_err(|e| format!("greetd: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn framing_and_session() {
        let dir = std::env::temp_dir().join(format!("oxgreetd-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("g.sock");
        let _ = std::fs::remove_file(&path);
        let l = UnixListener::bind(&path).unwrap();
        let srv = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut read = |c: &mut UnixStream| -> serde_json::Value {
                let mut len = [0u8; 4];
                c.read_exact(&mut len).unwrap();
                let mut b = vec![0u8; u32::from_ne_bytes(len) as usize];
                c.read_exact(&mut b).unwrap();
                serde_json::from_slice(&b).unwrap()
            };
            let send = |c: &mut UnixStream, v: serde_json::Value| {
                let b = serde_json::to_vec(&v).unwrap();
                c.write_all(&(b.len() as u32).to_ne_bytes()).unwrap();
                c.write_all(&b).unwrap();
            };
            assert_eq!(read(&mut c)["type"], "create_session");
            send(&mut c, serde_json::json!({"type": "auth_message", "auth_message_type": "secret", "auth_message": "Password:"}));
            let r = read(&mut c);
            assert_eq!(r["type"], "post_auth_message_response");
            assert_eq!(r["response"], "hunter2");
            send(&mut c, serde_json::json!({"type": "success"}));
        });
        let conn: Conn = Arc::new(Mutex::new(Some(UnixStream::connect(&path).unwrap())));
        let r = request(&conn, &serde_json::json!({"type": "create_session", "username": "u"})).unwrap();
        assert_eq!(r["auth_message_type"], "secret");
        let r = request(&conn, &serde_json::json!({"type": "post_auth_message_response", "response": "hunter2"})).unwrap();
        assert_eq!(r["type"], "success");
        srv.join().unwrap();
        // server gone: the next request fails and drops the connection
        assert!(request(&conn, &serde_json::json!({"type": "cancel_session"})).is_err());
        assert!(conn.lock().unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
