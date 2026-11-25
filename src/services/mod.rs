//! Native D-Bus services. Each pushes `Msg::Event(name, json)` into the loop,
//! which Lua receives through `ox.on(name, fn)`. Nothing here starts until a
//! config asks for it, so a plain bar never even connects to the bus.

pub mod dbus;
mod mpris;
mod notify;
mod polkit;
mod tray;

use crate::lua::Msg;
use mlua::{Lua, Table};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::sync::OnceLock;
use zbus::blocking::Connection;

static BUS: OnceLock<Option<Connection>> = OnceLock::new();

pub fn bus() -> Option<&'static Connection> {
    BUS.get_or_init(|| match zbus::blocking::connection::Builder::session()
        .and_then(|b| b.method_timeout(std::time::Duration::from_secs(5)).build())
    {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("oxshell: no session bus: {e}");
            None
        }
    })
    .as_ref()
}

/// Run a blocking bus call off the main thread.
pub fn background(f: impl FnOnce(&Connection) + Send + 'static) {
    if let Some(c) = bus() {
        let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || f(c));
    }
}

/// Watch signals matching `rules` (each on its own filtered iterator, so method
/// replies never queue up unread) and run `refresh` on a worker thread whenever
/// one arrives. Bursts are coalesced: one refresh per `settle`.
pub fn watch_signals(
    name: &str,
    conn: Connection,
    rules: Vec<String>,
    settle: std::time::Duration,
    mut on_signal: impl FnMut(&zbus::Message) -> bool + Send + 'static,
    mut refresh: impl FnMut(&Connection) -> bool + Send + 'static,
) {
    let (poke_tx, poke_rx) = std::sync::mpsc::channel::<zbus::Message>();
    for r in rules {
        let c = conn.clone();
        let tx = poke_tx.clone();
        let _ = std::thread::Builder::new().name(format!("{name}-sig")).stack_size(256 * 1024).spawn(move || {
            let Ok(it) = zbus::blocking::MessageIterator::for_match_rule(r.as_str(), &c, Some(256)) else {
                eprintln!("oxshell: cannot watch {r}");
                return;
            };
            for m in it.flatten() {
                if tx.send(m).is_err() {
                    break;
                }
            }
        });
    }
    drop(poke_tx);
    let _ = std::thread::Builder::new().name(name.to_string()).stack_size(256 * 1024).spawn(move || {
        if !refresh(&conn) {
            return;
        }
        while let Ok(m) = poke_rx.recv() {
            let mut relevant = on_signal(&m);
            // coalesce a burst
            std::thread::sleep(settle);
            while let Ok(m) = poke_rx.try_recv() {
                relevant |= on_signal(&m);
            }
            if relevant && !refresh(&conn) {
                break;
            }
        }
    });
}

fn err(e: impl std::fmt::Display) -> mlua::Error {
    mlua::Error::runtime(e.to_string())
}

pub fn install(lua: &Lua, tx: Sender<Msg>) -> mlua::Result<()> {
    let ox: Table = lua.globals().get("ox")?;
    let svc = lua.create_table()?;

    // ── notifications ──
    let t = tx.clone();
    svc.set(
        "notifications",
        lua.create_function(move |_, ()| notify::start(t.clone()).map_err(err))?,
    )?;
    svc.set(
        "notification_closed",
        lua.create_function(|lua, (id, reason): (u32, Option<u32>)| {
            notify::closed(id, reason.unwrap_or(2));
            // free the notification's in-memory image (image-data hint)
            if let Some(h) = lua.app_data_ref::<crate::lua::Host>() {
                h.images.borrow_mut().remove_raw(&format!("notif:{id}"));
            }
            Ok(())
        })?,
    )?;
    svc.set(
        "notification_action",
        lua.create_function(|_, (id, key): (u32, String)| {
            notify::action(id, &key);
            Ok(())
        })?,
    )?;
    // ox.services.notification_reply(id, text): answer a notification with inline_reply = true
    svc.set(
        "notification_reply",
        lua.create_function(|_, (id, text): (u32, String)| {
            notify::replied(id, &text);
            Ok(())
        })?,
    )?;

    // ── polkit agent ──
    let t = tx.clone();
    svc.set("polkit", lua.create_function(move |_, ()| polkit::start(t.clone()).map_err(err))?)?;
    svc.set(
        "polkit_respond",
        lua.create_function(|_, (id, user, password): (u64, String, mlua::LuaString)| {
            polkit::respond(id, user, String::from_utf8_lossy(&password.as_bytes()).into_owned());
            Ok(())
        })?,
    )?;
    svc.set(
        "polkit_cancel",
        lua.create_function(|_, id: u64| {
            polkit::cancel(id);
            Ok(())
        })?,
    )?;
    svc.set(
        "polkit_stop",
        lua.create_function(|_, ()| {
            polkit::stop();
            Ok(())
        })?,
    )?;

    // ── mpris ──
    let t = tx.clone();
    svc.set("mpris", lua.create_function(move |_, ()| mpris::start(t.clone()).map_err(err))?)?;
    svc.set(
        "mpris_call",
        lua.create_function(|_, (bus_name, method): (String, String)| {
            mpris::call(bus_name, method);
            Ok(())
        })?,
    )?;

    svc.set(
        "mpris_seek",
        lua.create_function(|_, (bus_name, delta): (String, f64)| {
            mpris::seek(bus_name, delta);
            Ok(())
        })?,
    )?;
    svc.set(
        "mpris_set_position",
        lua.create_function(|_, (bus_name, track, pos): (String, String, f64)| {
            mpris::set_position(bus_name, track, pos);
            Ok(())
        })?,
    )?;
    svc.set(
        "mpris_set",
        lua.create_function(|lua, (bus_name, prop, v): (String, String, mlua::Value)| {
            let v: serde_json::Value = mlua::LuaSerdeExt::from_value(lua, v)?;
            mpris::set(bus_name, prop, v);
            Ok(())
        })?,
    )?;

    // ── tray ──
    let t = tx.clone();
    svc.set("tray", lua.create_function(move |_, ()| tray::start(t.clone()).map_err(err))?)?;
    svc.set(
        "tray_activate",
        lua.create_function(|_, (service, path, method): (String, String, Option<String>)| {
            tray::activate(service, path, method.unwrap_or_else(|| "Activate".into()));
            Ok(())
        })?,
    )?;
    let t = tx.clone();
    svc.set(
        "tray_menu",
        lua.create_function(move |_, (key, service, menu): (String, String, String)| {
            tray::menu(t.clone(), key, service, menu);
            Ok(())
        })?,
    )?;
    svc.set(
        "tray_menu_click",
        lua.create_function(|_, (service, menu, id): (String, String, i32)| {
            tray::menu_click(service, menu, id);
            Ok(())
        })?,
    )?;

    ox.set("services", svc)?;
    dbus::install(lua, &ox, tx)?;
    Ok(())
}
