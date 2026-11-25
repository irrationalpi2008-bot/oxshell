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
        let num = |k: &str| -> Option<f64> {
            let v: OwnedValue = p.get_property(k).ok()?;
            f64::try_from(v.try_clone().ok()?).ok().or_else(|| i64::try_from(v).ok().map(|i| i as f64))
        };
        let length = meta
            .get("mpris:length")
            .and_then(|v| i64::try_from(v.try_clone().ok()?).ok().or_else(|| u64::try_from(v.try_clone().ok()?).ok().map(|u| u as i64)))
            .map(|us| us as f64 / 1e6);
        let track_id = meta
            .get("mpris:trackid")
            .and_then(|v| zbus::zvariant::OwnedObjectPath::try_from(v.try_clone().ok()?).ok())
            .map(|p| p.to_string());
        let flag = |k: &str| p.get_property::<bool>(k).ok();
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
            // seconds; position is as of `updated` (unix s) — advance it by
            // (now - updated) * rate while playing (players don't signal it)
            "position": num("Position").map(|us| us / 1e6),
            "length": length,
            "rate": num("Rate").unwrap_or(1.0),
            "updated": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0),
            "track_id": track_id,
            "can_seek": flag("CanSeek").unwrap_or(false),
            "can_next": flag("CanGoNext").unwrap_or(false),
            "can_previous": flag("CanGoPrevious").unwrap_or(false),
            "shuffle": flag("Shuffle"),
            "loop": p.get_property::<String>("LoopStatus").ok(),
            "volume": num("Volume"),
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

/// Seek by `delta` seconds (Seek), or to `pos` seconds of `track_id` (SetPosition).
pub fn seek(bus_name: String, delta: f64) {
    background(move |c| {
        let _ = c.call_method(Some(bus_name.as_str()), PATH, Some("org.mpris.MediaPlayer2.Player"), "Seek", &((delta * 1e6) as i64));
    });
}

pub fn set_position(bus_name: String, track_id: String, pos: f64) {
    background(move |c| {
        let Ok(tid) = zbus::zvariant::ObjectPath::try_from(track_id.as_str()) else { return };
        let _ = c.call_method(
            Some(bus_name.as_str()),
            PATH,
            Some("org.mpris.MediaPlayer2.Player"),
            "SetPosition",
            &(tid, (pos * 1e6) as i64),
        );
    });
}

/// Set Shuffle (bool), LoopStatus ("None"|"Track"|"Playlist") or Volume (0..1).
pub fn set(bus_name: String, prop: String, value: serde_json::Value) {
    background(move |c| {
        let v: zbus::zvariant::Value = match (&*prop, &value) {
            ("Shuffle", serde_json::Value::Bool(b)) => (*b).into(),
            ("LoopStatus", serde_json::Value::String(st)) => st.clone().into(),
            ("Volume", v) if v.is_number() => v.as_f64().unwrap_or(0.0).into(),
            _ => return,
        };
        let _ = c.call_method(
            Some(bus_name.as_str()),
            PATH,
            Some("org.freedesktop.DBus.Properties"),
            "Set",
            &("org.mpris.MediaPlayer2.Player", prop.as_str(), v),
        );
    });
}
