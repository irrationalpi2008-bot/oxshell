//! org.freedesktop.Notifications server.

use super::bus;
use crate::lua::Msg;
use serde_json::json;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use zbus::fdo::RequestNameFlags;
use zbus::zvariant::OwnedValue;

const PATH: &str = "/org/freedesktop/Notifications";
const IFACE: &str = "org.freedesktop.Notifications";

struct Server {
    tx: Mutex<Sender<Msg>>,
    next: AtomicU32,
}

fn hint_str(h: &HashMap<String, OwnedValue>, k: &str) -> Option<String> {
    h.get(k).and_then(|v| String::try_from(v.try_clone().ok()?).ok())
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<String> {
        ["body", "actions", "body-markup", "icon-static", "persistence"].iter().map(|s| s.to_string()).collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id > 0 { replaces_id } else { self.next.fetch_add(1, Ordering::Relaxed) };
        let urgency = hints.get("urgency").and_then(|v| u8::try_from(v.try_clone().ok()?).ok()).unwrap_or(1);
        let acts: Vec<serde_json::Value> =
            actions.chunks(2).map(|c| json!({ "key": c[0], "text": c.get(1).cloned().unwrap_or_default() })).collect();
        let ev = json!({
            "id": id,
            "replaces": replaces_id,
            "app": app_name,
            "icon": if app_icon.is_empty() { hint_str(&hints, "image-path").unwrap_or_default() } else { app_icon },
            "summary": summary,
            "body": body,
            "actions": acts,
            "urgency": urgency,
            "timeout": expire_timeout,
            "desktop_entry": hint_str(&hints, "desktop-entry").unwrap_or_default(),
            "time": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        });
        let _ = self.tx.lock().unwrap().send(Msg::Event("notification".into(), ev));
        id
    }

    fn close_notification(&self, id: u32) {
        let _ = self.tx.lock().unwrap().send(Msg::Event("notification-close".into(), json!({ "id": id })));
        closed(id, 3);
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        ("oxshell".into(), "oxshell".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }
}

/// Start serving; returns our unique bus name. Fails softly if another daemon owns the name.
pub fn start(tx: Sender<Msg>) -> Result<String, String> {
    let conn = bus().ok_or("no session bus")?;
    conn.object_server()
        .at(PATH, Server { tx: Mutex::new(tx), next: AtomicU32::new(1) })
        .map_err(|e| e.to_string())?;
    let unique = conn.unique_name().map(|n| n.to_string()).unwrap_or_default();
    match conn.request_name_with_flags(IFACE, RequestNameFlags::DoNotQueue.into()) {
        Ok(_) => Ok(unique),
        Err(e) => {
            eprintln!("oxshell: notifications: {IFACE} is owned by another daemon ({e}); still reachable at {unique}");
            Ok(unique)
        }
    }
}

pub fn closed(id: u32, reason: u32) {
    if let Some(c) = bus() {
        let _ = c.emit_signal(None::<()>, PATH, IFACE, "NotificationClosed", &(id, reason));
    }
}

pub fn action(id: u32, key: &str) {
    if let Some(c) = bus() {
        let _ = c.emit_signal(None::<()>, PATH, IFACE, "ActionInvoked", &(id, key));
    }
}
