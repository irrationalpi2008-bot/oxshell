//! MPRIS media players: watches the bus, emits `mpris` with a list of players.

use super::{background, bus};
use crate::lua::Msg;
use serde_json::json;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use zbus::blocking::{MessageIterator, Proxy, fdo::DBusProxy};
use zbus::message::Type as MsgType;
use zbus::zvariant::OwnedValue;

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";

fn s(v: &OwnedValue) -> Option<String> {
    String::try_from(v.try_clone().ok()?).ok()
}

fn snapshot(conn: &zbus::blocking::Connection) -> serde_json::Value {
    let mut out = vec![];
    let Ok(dbus) = DBusProxy::new(conn) else { return json!([]) };
    let Ok(names) = dbus.list_names() else { return json!([]) };
    for n in names.iter().filter(|n| n.as_str().starts_with(PREFIX)) {
        let Ok(p) = Proxy::new(conn, n.as_str(), PATH, "org.mpris.MediaPlayer2.Player") else { continue };
        let status: String = p.get_property("PlaybackStatus").unwrap_or_default();
        let meta: HashMap<String, OwnedValue> = p.get_property("Metadata").unwrap_or_default();
        let artist = meta
            .get("xesam:artist")
            .and_then(|v| <Vec<String>>::try_from(v.try_clone().ok()?).ok())
            .map(|a| a.join(", "))
            .unwrap_or_default();
        let identity = Proxy::new(conn, n.as_str(), PATH, "org.mpris.MediaPlayer2")
            .ok()
            .and_then(|r| r.get_property::<String>("Identity").ok())
            .unwrap_or_default();
        out.push(json!({
            "bus": n.as_str(),
            "name": n.as_str().trim_start_matches(PREFIX),
            "identity": identity,
            "status": status,
            "playing": status == "Playing",
            "title": meta.get("xesam:title").and_then(s).unwrap_or_default(),
            "artist": artist,
            "album": meta.get("xesam:album").and_then(s).unwrap_or_default(),
            "art": meta.get("mpris:artUrl").and_then(s).unwrap_or_default(),
        }));
    }
    json!(out)
}

pub fn start(tx: Sender<Msg>) -> Result<bool, String> {
    let conn = bus().ok_or("no session bus")?.clone();
    let dbus = DBusProxy::new(&conn).map_err(|e| e.to_string())?;
    let rules = [
        "type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='/org/mpris/MediaPlayer2'",
        "type='signal',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0namespace='org.mpris.MediaPlayer2'",
    ];
    for r in rules {
        if let Ok(rule) = zbus::MatchRule::try_from(r) {
            dbus.add_match_rule(rule).map_err(|e| e.to_string())?;
        }
    }
    std::thread::Builder::new()
        .name("mpris".into())
        .stack_size(256 * 1024)
        .spawn(move || {
            let _ = tx.send(Msg::Event("mpris".into(), snapshot(&conn)));
            let it = MessageIterator::from(&conn);
            let mut last = Instant::now() - Duration::from_secs(1);
            for m in it {
                let Ok(m) = m else { continue };
                if m.message_type() != MsgType::Signal {
                    continue;
                }
                let h = m.header();
                let relevant = match (h.interface().map(|i| i.as_str()), h.member().map(|m| m.as_str())) {
                    (Some("org.freedesktop.DBus.Properties"), Some("PropertiesChanged")) => {
                        h.path().is_some_and(|p| p.as_str() == PATH)
                    }
                    (Some("org.freedesktop.DBus"), Some("NameOwnerChanged")) => m
                        .body()
                        .deserialize::<(String, String, String)>()
                        .is_ok_and(|(n, _, _)| n.starts_with(PREFIX)),
                    _ => false,
                };
                if !relevant {
                    continue;
                }
                // coalesce bursts (players often send several property changes at once)
                if last.elapsed() < Duration::from_millis(50) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                last = Instant::now();
                if tx.send(Msg::Event("mpris".into(), snapshot(&conn))).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(true)
}

pub fn call(bus_name: String, method: String) {
    background(move |c| {
        let _ = c.call_method(Some(bus_name.as_str()), PATH, Some("org.mpris.MediaPlayer2.Player"), method.as_str(), &());
    });
}
