//! Native D-Bus services. Each pushes `Msg::Event(name, json)` into the loop,
//! which Lua receives through `ox.on(name, fn)`. Nothing here starts until a
//! config asks for it, so a plain bar never even connects to the bus.

pub mod dbus;
mod mpris;
mod notify;
mod tray;

use crate::lua::Msg;
use mlua::{Lua, Table};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::sync::OnceLock;
use zbus::blocking::Connection;

static BUS: OnceLock<Option<Connection>> = OnceLock::new();

pub fn bus() -> Option<&'static Connection> {
    BUS.get_or_init(|| match Connection::session() {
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
        lua.create_function(|_, (id, reason): (u32, Option<u32>)| {
            notify::closed(id, reason.unwrap_or(2));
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
