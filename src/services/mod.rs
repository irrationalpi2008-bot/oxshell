//! Native services (D-Bus etc.). Each pushes `Msg::Event(name, json)` into the
//! loop, which Lua receives through `ox.on(name, fn)`.

use crate::lua::Msg;
use smithay_client_toolkit::reexports::calloop::channel::Sender;

pub fn install(_lua: &mlua::Lua, _tx: Sender<Msg>) -> mlua::Result<()> {
    Ok(())
}
