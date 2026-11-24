//! MPRIS media players: watches the bus, emits `mpris` with a list of players.

use super::{background, bus};
use crate::lua::Msg;
use serde_json::json;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::collections::HashMap;
use std::time::Duration;
use zbus::blocking::{Proxy, fdo::DBusProxy};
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
    super::watch_signals(
        "mpris",
        conn,
        vec![
            format!("type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='{PATH}'"),
            "type='signal',interface='org.freedesktop.DBus',member='NameOwnerChanged',arg0namespace='org.mpris.MediaPlayer2'".into(),
        ],
        Duration::from_millis(60),
        |_| true,
        move |c| tx.send(Msg::Event("mpris".into(), snapshot(c))).is_ok(),
    );
    Ok(true)
}

pub fn call(bus_name: String, method: String) {
    background(move |c| {
        let _ = c.call_method(Some(bus_name.as_str()), PATH, Some("org.mpris.MediaPlayer2.Player"), method.as_str(), &());
    });
}
