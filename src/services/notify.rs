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

/// image-data hint (iiibiiay: w, h, rowstride, has_alpha, bits, channels, data)
/// → ARGB bytes (as tray icons use), box-downscaled to at most `max` px.
fn image_hint(h: &HashMap<String, OwnedValue>, max: u32) -> Option<(u32, u32, Vec<u8>)> {
    let v = ["image-data", "image_data", "icon_data"].iter().find_map(|k| h.get(*k))?;
    let st = zbus::zvariant::Structure::try_from(v.try_clone().ok()?).ok()?;
    let f = st.fields();
    let w = i32::try_from(f.first()?.try_clone().ok()?).ok()?;
    let ht = i32::try_from(f.get(1)?.try_clone().ok()?).ok()?;
    let stride = i32::try_from(f.get(2)?.try_clone().ok()?).ok()?;
    let alpha = bool::try_from(f.get(3)?.try_clone().ok()?).ok()?;
    let channels = i32::try_from(f.get(5)?.try_clone().ok()?).ok()?;
    let data = <Vec<u8>>::try_from(f.get(6)?.try_clone().ok()?).ok()?;
    if w <= 0 || ht <= 0 || w > 4096 || ht > 4096 || !(3..=4).contains(&channels) || (alpha && channels < 4) {
        return None;
    }
    // stride comes from another process: it must cover a row and the data must
    // cover every row (negative / tiny strides would wrap and index out of bounds)
    if stride <= 0 || (stride as i64) < w as i64 * channels as i64 {
        return None;
    }
    let (w, ht, stride, ch) = (w as usize, ht as usize, stride as usize, channels as usize);
    let need = (ht - 1).checked_mul(stride).and_then(|n| n.checked_add(w * ch))?;
    if data.len() < need {
        return None;
    }
    let step = w.max(ht).div_ceil(max as usize).max(1);
    let (ow, oh) = ((w / step).max(1), (ht / step).max(1));
    let mut out = Vec::with_capacity(ow * oh * 4);
    for oy in 0..oh {
        for ox in 0..ow {
            let mut acc = [0usize; 4];
            for dy in 0..step {
                for dx in 0..step {
                    let i = (oy * step + dy).min(ht - 1) * stride + (ox * step + dx).min(w - 1) * ch;
                    acc[0] += data[i] as usize;
                    acc[1] += data[i + 1] as usize;
                    acc[2] += data[i + 2] as usize;
                    acc[3] += if alpha { data[i + 3] as usize } else { 255 };
                }
            }
            let n = step * step;
            out.extend_from_slice(&[(acc[3] / n) as u8, (acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8]);
        }
    }
    Some((ow as u32, oh as u32, out))
}

fn hint_str(h: &HashMap<String, OwnedValue>, k: &str) -> Option<String> {
    h.get(k).and_then(|v| String::try_from(v.try_clone().ok()?).ok())
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<String> {
        // inline-reply: KDE's extension (an "inline-reply" action + NotificationReplied), as Quickshell supports
        ["body", "actions", "body-markup", "icon-static", "persistence", "inline-reply"].iter().map(|s| s.to_string()).collect()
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
        // the "inline-reply" action is not a button: it marks a notification you can answer with text
        let inline_reply = actions.chunks(2).any(|c| c[0] == "inline-reply");
        let acts: Vec<serde_json::Value> = actions
            .chunks(2)
            .filter(|c| c[0] != "inline-reply")
            .map(|c| json!({ "key": c[0], "text": c.get(1).cloned().unwrap_or_default() }))
            .collect();
        // raw image hints (chat avatars etc.) become an in-memory image key
        let image = match image_hint(&hints, 128) {
            Some((w, h, argb)) => {
                let key = format!("notif:{id}");
                let _ = self.tx.lock().unwrap().send(Msg::Pixmap(key.clone(), w, h, argb));
                key
            }
            None => hint_str(&hints, "image-path").or_else(|| hint_str(&hints, "image_path")).unwrap_or_default(),
        };
        let flag = |k: &str| hints.get(k).and_then(|v| bool::try_from(v.try_clone().ok()?).ok()).unwrap_or(false);
        let value = hints.get("value").and_then(|v| i32::try_from(v.try_clone().ok()?).ok());
        // OSD-style stacking: notifications with the same tag replace each other
        let stack_tag = ["x-canonical-private-synchronous", "synchronous", "x-dunst-stack-tag", "private-synchronous"]
            .iter()
            .find_map(|k| hint_str(&hints, k))
            .unwrap_or_default();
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
            "image": image,
            "category": hint_str(&hints, "category").unwrap_or_default(),
            "transient": flag("transient"),
            "resident": flag("resident"),
            "value": value,
            "stack_tag": stack_tag,
            "inline_reply": inline_reply,
            "reply_placeholder": hint_str(&hints, "x-kde-reply-placeholder-text").unwrap_or_default(),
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

pub fn replied(id: u32, text: &str) {
    if let Some(c) = bus() {
        let _ = c.emit_signal(None::<()>, PATH, IFACE, "NotificationReplied", &(id, text));
    }
}

pub fn action(id: u32, key: &str) {
    if let Some(c) = bus() {
        let _ = c.emit_signal(None::<()>, PATH, IFACE, "ActionInvoked", &(id, key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hint(stride: i32, data: Vec<u8>) -> HashMap<String, OwnedValue> {
        let st = zbus::zvariant::StructureBuilder::new()
            .add_field(2i32)
            .add_field(2i32)
            .add_field(stride)
            .add_field(true)
            .add_field(8i32)
            .add_field(4i32)
            .add_field(data)
            .build()
            .unwrap();
        let mut h = HashMap::new();
        h.insert("image-data".to_string(), OwnedValue::try_from(zbus::zvariant::Value::from(st)).unwrap());
        h
    }

    #[test]
    fn image_hint_validates_untrusted_sizes() {
        assert!(image_hint(&hint(-1, vec![0; 8]), 128).is_none(), "negative stride");
        assert!(image_hint(&hint(4, vec![0; 16]), 128).is_none(), "stride shorter than a row");
        assert!(image_hint(&hint(8, vec![0; 15]), 128).is_none(), "data too short");
        let (w, h, argb) = image_hint(&hint(8, vec![200; 16]), 128).unwrap();
        assert_eq!((w, h, argb.len()), (2, 2, 16));
        assert_eq!(&argb[0..4], &[200, 200, 200, 200]);
    }
}
