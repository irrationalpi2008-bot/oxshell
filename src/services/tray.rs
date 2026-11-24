//! System tray (StatusNotifierItem). Acts as the watcher when no one else
//! does, registers as a host, and emits `tray` with the current items.
//! Pixmap icons are shipped to the main thread as raw ARGB (`Msg::Pixmap`).

use super::{background, bus};
use crate::lua::Msg;
use serde_json::json;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zbus::blocking::{MessageIterator, Proxy, fdo::DBusProxy};
use zbus::fdo::RequestNameFlags;
use zbus::message::{Header, Type as MsgType};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_IFACE: &str = "org.kde.StatusNotifierItem";

type Items = Arc<Mutex<Vec<String>>>;

struct Watcher {
    items: Items,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    async fn register_status_notifier_item(
        &self,
        service: String,
        #[zbus(header)] hdr: Header<'_>,
        #[zbus(signal_emitter)] em: SignalEmitter<'_>,
    ) {
        let sender = hdr.sender().map(|s| s.to_string()).unwrap_or_default();
        let full = if service.starts_with('/') {
            format!("{sender}{service}")
        } else {
            format!("{service}/StatusNotifierItem")
        };
        let added = {
            let mut v = self.items.lock().unwrap();
            if v.contains(&full) {
                false
            } else {
                v.push(full.clone());
                true
            }
        };
        if added {
            let _ = Self::status_notifier_item_registered(&em, &full).await;
        }
    }

    async fn register_status_notifier_host(&self, _service: String, #[zbus(signal_emitter)] em: SignalEmitter<'_>) {
        let _ = Self::status_notifier_host_registered(&em).await;
    }

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items.lock().unwrap().clone()
    }
    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(em: &SignalEmitter<'_>, service: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_item_unregistered(em: &SignalEmitter<'_>, service: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn status_notifier_host_registered(em: &SignalEmitter<'_>) -> zbus::Result<()>;
}

fn split(full: &str) -> (String, String) {
    match full.find('/') {
        Some(i) => (full[..i].to_string(), full[i..].to_string()),
        None => (full.to_string(), "/StatusNotifierItem".to_string()),
    }
}

fn icon_from_theme_path(dir: &str, name: &str) -> Option<String> {
    if dir.is_empty() || name.is_empty() {
        return None;
    }
    for ext in ["svg", "png"] {
        let p = format!("{dir}/{name}.{ext}");
        if std::path::Path::new(&p).is_file() {
            return Some(p);
        }
    }
    // some apps ship a full theme tree in IconThemePath
    for sub in ["hicolor/scalable/apps", "hicolor/48x48/apps", "hicolor/32x32/apps", "hicolor/22x22/apps"] {
        for ext in ["svg", "png"] {
            let p = format!("{dir}/{sub}/{name}.{ext}");
            if std::path::Path::new(&p).is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn snapshot(conn: &zbus::blocking::Connection, list: &[String], tx: &Sender<Msg>) -> serde_json::Value {
    let mut out = vec![];
    for full in list {
        let (service, path) = split(full);
        let Ok(p) = Proxy::new(conn, service.as_str(), path.as_str(), ITEM_IFACE) else { continue };
        let id: String = p.get_property("Id").unwrap_or_default();
        let title: String = p.get_property("Title").unwrap_or_default();
        let status: String = p.get_property("Status").unwrap_or_default();
        let icon_name: String = p.get_property("IconName").unwrap_or_default();
        let theme_path: String = p.get_property("IconThemePath").unwrap_or_default();
        let item_is_menu: bool = p.get_property("ItemIsMenu").unwrap_or(false);
        let menu: String = p
            .get_property::<OwnedObjectPath>("Menu")
            .map(|m| m.to_string())
            .unwrap_or_default();
        let key = format!("tray:{full}");
        let mut icon = icon_from_theme_path(&theme_path, &icon_name).unwrap_or_else(|| icon_name.clone());
        if icon_name.is_empty() {
            if let Ok(pix) = p.get_property::<Vec<(i32, i32, Vec<u8>)>>("IconPixmap") {
                // pick the size closest to 32px
                if let Some((w, h, data)) = pix
                    .into_iter()
                    .filter(|(w, h, d)| *w > 0 && *h > 0 && d.len() >= (*w * *h * 4) as usize)
                    .min_by_key(|(w, _, _)| (w - 32).abs())
                {
                    let _ = tx.send(Msg::Pixmap(key.clone(), w as u32, h as u32, data));
                    icon = key.clone();
                }
            }
        }
        out.push(json!({
            "key": key, "service": service, "path": path, "id": id, "title": title,
            "status": status, "icon": icon, "menu": menu, "item_is_menu": item_is_menu,
        }));
    }
    json!(out)
}

pub fn start(tx: Sender<Msg>) -> Result<bool, String> {
    let conn = bus().ok_or("no session bus")?.clone();
    let items: Items = Arc::new(Mutex::new(vec![]));
    let own = conn.request_name_with_flags(WATCHER, RequestNameFlags::DoNotQueue.into()).is_ok();
    if own {
        conn.object_server()
            .at(WATCHER_PATH, Watcher { items: items.clone() })
            .map_err(|e| e.to_string())?;
    }
    let host = format!("org.kde.StatusNotifierHost-{}", std::process::id());
    let _ = conn.request_name_with_flags(host.as_str(), RequestNameFlags::DoNotQueue.into());
    if !own {
        let _ = conn.call_method(Some(WATCHER), WATCHER_PATH, Some(WATCHER), "RegisterStatusNotifierHost", &(host.as_str(),));
    }
    let dbus = DBusProxy::new(&conn).map_err(|e| e.to_string())?;
    for r in [
        "type='signal',interface='org.kde.StatusNotifierWatcher'",
        "type='signal',interface='org.kde.StatusNotifierItem'",
        "type='signal',interface='org.freedesktop.DBus',member='NameOwnerChanged'",
    ] {
        if let Ok(rule) = zbus::MatchRule::try_from(r) {
            let _ = dbus.add_match_rule(rule);
        }
    }

    std::thread::Builder::new()
        .name("tray".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            let current = |conn: &zbus::blocking::Connection| -> Vec<String> {
                if own {
                    items.lock().unwrap().clone()
                } else {
                    Proxy::new(conn, WATCHER, WATCHER_PATH, WATCHER)
                        .ok()
                        .and_then(|p| p.get_property::<Vec<String>>("RegisteredStatusNotifierItems").ok())
                        .unwrap_or_default()
                }
            };
            let _ = tx.send(Msg::Event("tray".into(), snapshot(&conn, &current(&conn), &tx)));
            let mut last = Instant::now() - Duration::from_secs(1);
            for m in MessageIterator::from(&conn) {
                let Ok(m) = m else { continue };
                if m.message_type() != MsgType::Signal {
                    continue;
                }
                let h = m.header();
                let iface = h.interface().map(|i| i.to_string()).unwrap_or_default();
                let relevant = match iface.as_str() {
                    "org.kde.StatusNotifierWatcher" | "org.kde.StatusNotifierItem" => true,
                    "org.freedesktop.DBus" => {
                        // an item's owner vanished
                        match m.body().deserialize::<(String, String, String)>() {
                            Ok((name, _old, new)) if new.is_empty() => {
                                let prefix = format!("{name}/");
                                let mut v = items.lock().unwrap();
                                let before = v.len();
                                let gone: Vec<String> = v.iter().filter(|s| s.starts_with(&prefix)).cloned().collect();
                                v.retain(|s| !s.starts_with(&prefix));
                                let changed = v.len() != before;
                                drop(v);
                                if own {
                                    for g in gone {
                                        let _ = conn.emit_signal(
                                            None::<()>,
                                            WATCHER_PATH,
                                            WATCHER,
                                            "StatusNotifierItemUnregistered",
                                            &(g.as_str(),),
                                        );
                                    }
                                }
                                changed || !own
                            }
                            _ => false,
                        }
                    }
                    _ => false,
                };
                if !relevant {
                    continue;
                }
                if last.elapsed() < Duration::from_millis(80) {
                    std::thread::sleep(Duration::from_millis(80));
                }
                last = Instant::now();
                let list = current(&conn);
                if tx.send(Msg::Event("tray".into(), snapshot(&conn, &list, &tx))).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(own)
}

pub fn activate(service: String, path: String, method: String) {
    background(move |c| {
        let r = c.call_method(Some(service.as_str()), path.as_str(), Some(ITEM_IFACE), method.as_str(), &(0i32, 0i32));
        if let Err(e) = r {
            eprintln!("oxshell: tray {method} failed: {e}");
        }
    });
}

// ── DBusMenu ────────────────────────────────────────────────────────────────

fn prop_str(p: &HashMap<String, OwnedValue>, k: &str) -> Option<String> {
    p.get(k).and_then(|v| String::try_from(v.try_clone().ok()?).ok())
}
fn prop_bool(p: &HashMap<String, OwnedValue>, k: &str) -> Option<bool> {
    p.get(k).and_then(|v| bool::try_from(v.try_clone().ok()?).ok())
}
fn prop_i32(p: &HashMap<String, OwnedValue>, k: &str) -> Option<i32> {
    p.get(k).and_then(|v| i32::try_from(v.try_clone().ok()?).ok())
}

type Node = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

fn walk(node: Node, depth: u32, out: &mut Vec<serde_json::Value>) {
    let (id, props, children) = node;
    if depth > 0 {
        let visible = prop_bool(&props, "visible").unwrap_or(true);
        if !visible {
            return;
        }
        let ty = prop_str(&props, "type").unwrap_or_default();
        let label = prop_str(&props, "label").unwrap_or_default().replace("__", "\u{0}").replace('_', "").replace('\u{0}', "_");
        let toggle = prop_str(&props, "toggle-type").unwrap_or_default();
        let state = prop_i32(&props, "toggle-state").unwrap_or(-1);
        let submenu = prop_str(&props, "children-display").as_deref() == Some("submenu") || !children.is_empty();
        out.push(json!({
            "id": id,
            "label": label,
            "separator": ty == "separator",
            "enabled": prop_bool(&props, "enabled").unwrap_or(true),
            "toggle": toggle,
            "checked": state == 1,
            "submenu": submenu,
            "depth": depth - 1,
        }));
    }
    for c in children {
        let Ok(v) = c.try_clone() else { continue };
        let v: Value = v.into();
        let v = match v {
            Value::Value(inner) => *inner,
            v => v,
        };
        if let Ok(n) = <Node>::try_from(v) {
            walk(n, depth + 1, out);
        }
    }
}

pub fn menu(tx: Sender<Msg>, key: String, service: String, menu: String) {
    background(move |c| {
        let iface = Some("com.canonical.dbusmenu");
        let _ = c.call_method(Some(service.as_str()), menu.as_str(), iface, "AboutToShow", &(0i32,));
        let reply = c.call_method(
            Some(service.as_str()),
            menu.as_str(),
            iface,
            "GetLayout",
            &(0i32, -1i32, Vec::<String>::new()),
        );
        let mut items = vec![];
        match reply {
            Ok(m) => match m.body().deserialize::<(u32, Node)>() {
                Ok((_rev, root)) => walk(root, 0, &mut items),
                Err(e) => eprintln!("oxshell: tray menu parse: {e}"),
            },
            Err(e) => eprintln!("oxshell: tray menu: {e}"),
        }
        let _ = tx.send(Msg::Event(
            "tray-menu".into(),
            json!({ "key": key, "service": service, "menu": menu, "items": items }),
        ));
    });
}

pub fn menu_click(service: String, menu: String, id: i32) {
    background(move |c| {
        let _ = c.call_method(
            Some(service.as_str()),
            menu.as_str(),
            Some("com.canonical.dbusmenu"),
            "Event",
            &(id, "clicked", Value::I32(0), 0u32),
        );
    });
}
