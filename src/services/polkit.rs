//! polkit authentication agent (org.freedesktop.PolicyKit1.AuthenticationAgent)
//! on the system bus. Requests go to Lua as `ox.on("polkit", req)`; Lua answers
//! with `polkit_respond(id, password)`, which runs polkit-agent-helper-1 (the
//! setuid helper does the PAM conversation), or `polkit_cancel(id)`.

use crate::lua::Msg;
use serde_json::json;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use zbus::zvariant::{OwnedValue, Value};

const PATH: &str = "/org/oxshell/PolicyKit1/AuthenticationAgent";

struct Pending {
    cookie: String,
    done: async_channel::Sender<bool>,
}

static PENDING: Mutex<Option<HashMap<u64, Pending>>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);
static TX: OnceLock<Mutex<Sender<Msg>>> = OnceLock::new();
static CONN: OnceLock<zbus::blocking::Connection> = OnceLock::new();

fn emit(name: &str, v: serde_json::Value) {
    if let Some(tx) = TX.get() {
        let _ = tx.lock().unwrap().send(Msg::Event(name.into(), v));
    }
}

fn finish(id: u64, ok: bool) -> bool {
    let p = PENDING.lock().unwrap().as_mut().and_then(|m| m.remove(&id));
    match p {
        Some(p) => {
            let _ = p.done.try_send(ok);
            true
        }
        None => false,
    }
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
enum PolkitError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Cancelled(String),
}

fn user_name(uid: u32) -> Option<String> {
    unsafe {
        let pw = libc::getpwuid(uid);
        if pw.is_null() {
            return None;
        }
        Some(std::ffi::CStr::from_ptr((*pw).pw_name).to_string_lossy().into_owned())
    }
}

struct Agent;

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Agent {
    async fn begin_authentication(
        &self,
        action_id: String,
        message: String,
        icon_name: String,
        details: HashMap<String, String>,
        cookie: String,
        identities: Vec<(String, HashMap<String, OwnedValue>)>,
    ) -> Result<(), PolkitError> {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let (done, wait) = async_channel::bounded(1);
        PENDING.lock().unwrap().get_or_insert_with(HashMap::new).insert(id, Pending { cookie, done });
        // users that may authenticate (unix-user identities), e.g. root or wheel members
        let users: Vec<String> = identities
            .iter()
            .filter(|(kind, _)| kind == "unix-user")
            .filter_map(|(_, d)| d.get("uid").and_then(|v| u32::try_from(v).ok()))
            .filter_map(user_name)
            .collect();
        emit(
            "polkit",
            json!({ "id": id, "action_id": action_id, "message": message, "icon": icon_name,
                    "details": details, "users": users }),
        );
        match wait.recv().await {
            Ok(true) => Ok(()),
            _ => Err(PolkitError::Cancelled("cancelled by the user".into())),
        }
    }

    async fn cancel_authentication(&self, cookie: String) {
        let id = PENDING
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.iter().find(|(_, p)| p.cookie == cookie).map(|(id, _)| *id));
        if let Some(id) = id {
            finish(id, false);
            emit("polkit-cancel", json!({ "id": id }));
        }
    }
}

fn session_subject() -> Result<(String, HashMap<String, Value<'static>>), String> {
    let sid = std::env::var("XDG_SESSION_ID").map_err(|_| "XDG_SESSION_ID not set".to_string())?;
    let mut d = HashMap::new();
    d.insert("session-id".to_string(), Value::from(sid));
    Ok(("unix-session".into(), d))
}

/// Register as the session's authentication agent (once).
pub fn start(tx: Sender<Msg>) -> Result<bool, String> {
    if CONN.get().is_some() {
        return Ok(true);
    }
    let _ = TX.set(Mutex::new(tx));
    let conn = zbus::blocking::Connection::system().map_err(|e| format!("polkit: no system bus: {e}"))?;
    conn.object_server().at(PATH, Agent).map_err(|e| e.to_string())?;
    let subject = session_subject()?;
    let locale = std::env::var("LANG").unwrap_or_else(|_| "C".into());
    conn.call_method(
        Some("org.freedesktop.PolicyKit1"),
        "/org/freedesktop/PolicyKit1/Authority",
        Some("org.freedesktop.PolicyKit1.Authority"),
        "RegisterAuthenticationAgent",
        &(subject, locale, zbus::zvariant::ObjectPath::try_from(PATH).unwrap()),
    )
    .map_err(|e| format!("polkit: register failed: {e}"))?;
    let _ = CONN.set(conn);
    Ok(true)
}

/// Stop being the agent (also happens when the process exits).
pub fn stop() {
    if let (Some(conn), Ok(subject)) = (CONN.get(), session_subject()) {
        let _ = conn.call_method(
            Some("org.freedesktop.PolicyKit1"),
            "/org/freedesktop/PolicyKit1/Authority",
            Some("org.freedesktop.PolicyKit1.Authority"),
            "UnregisterAuthenticationAgent",
            &(subject, zbus::zvariant::ObjectPath::try_from(PATH).unwrap()),
        );
    }
}

fn helper_path() -> String {
    if let Ok(p) = std::env::var("OXSHELL_POLKIT_HELPER") {
        return p;
    }
    for p in ["/usr/lib/polkit-1/polkit-agent-helper-1", "/usr/libexec/polkit-agent-helper-1", "/usr/lib/policykit-1/polkit-agent-helper-1"] {
        if std::path::Path::new(p).exists() {
            return p.into();
        }
    }
    "polkit-agent-helper-1".into()
}

/// Run the helper for `user` with `password` on a worker thread. Emits
/// "polkit-message" {id, kind, text} for PAM info/errors and "polkit-done"
/// {id, ok}; on failure the request stays open so Lua can retry.
pub fn respond(id: u64, user: String, password: String) {
    let cookie = PENDING.lock().unwrap().as_ref().and_then(|m| m.get(&id).map(|p| p.cookie.clone()));
    let Some(cookie) = cookie else { return };
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        let mut password = password.into_bytes();
        let ok = run_helper(id, &helper_path(), &user, &cookie, &password).unwrap_or(false);
        password.iter_mut().for_each(|b| *b = 0);
        if ok {
            finish(id, true);
        }
        emit("polkit-done", json!({ "id": id, "ok": ok }));
    });
}

fn run_helper(id: u64, helper: &str, user: &str, cookie: &str, password: &[u8]) -> std::io::Result<bool> {
    let mut child = Command::new(helper)
        .arg(user)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    // polkit >= 0.121 reads the cookie from stdin
    writeln!(stdin, "{cookie}")?;
    let out = BufReader::new(child.stdout.take().unwrap());
    let mut ok = false;
    let mut answered = false;
    for line in out.lines() {
        let line = line?;
        if line.starts_with("PAM_PROMPT_ECHO_OFF") || line.starts_with("PAM_PROMPT_ECHO_ON") {
            if answered {
                // a second prompt (e.g. OTP) isn't supported: give up
                break;
            }
            stdin.write_all(password)?;
            stdin.write_all(b"\n")?;
            stdin.flush()?;
            answered = true;
        } else if let Some(t) = line.strip_prefix("PAM_ERROR_MSG ") {
            emit("polkit-message", json!({ "id": id, "kind": "error", "text": t }));
        } else if let Some(t) = line.strip_prefix("PAM_TEXT_INFO ") {
            emit("polkit-message", json!({ "id": id, "kind": "info", "text": t }));
        } else if line == "SUCCESS" {
            ok = true;
            break;
        } else if line == "FAILURE" {
            break;
        }
    }
    drop(stdin);
    let _ = child.wait();
    Ok(ok)
}

/// Lua gave up (dialog closed).
pub fn cancel(id: u64) {
    finish(id, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_conversation() {
        // a fake helper speaking the same protocol: checks cookie + password
        let dir = std::env::temp_dir().join(format!("oxpolkit-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let h = dir.join("helper.sh");
        std::fs::write(
            &h,
            "#!/bin/sh\nread cookie\n[ \"$1\" = alice ] || { echo FAILURE; exit 1; }\necho 'PAM_TEXT_INFO hello'\n\
             echo 'PAM_PROMPT_ECHO_OFF Password: '\nread pw\n\
             if [ \"$cookie\" = c00kie ] && [ \"$pw\" = s3cret ]; then echo SUCCESS; else echo 'PAM_ERROR_MSG wrong'; echo FAILURE; fi\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&h, std::fs::Permissions::from_mode(0o755)).unwrap();
        let hp = h.to_str().unwrap();
        assert!(run_helper(1, hp, "alice", "c00kie", b"s3cret").unwrap());
        assert!(!run_helper(1, hp, "alice", "c00kie", b"nope").unwrap());
        assert!(!run_helper(1, hp, "bob", "c00kie", b"s3cret").unwrap());
        assert!(!run_helper(1, hp, "alice", "other", b"s3cret").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
