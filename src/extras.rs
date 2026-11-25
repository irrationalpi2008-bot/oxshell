//! Smaller Wayland protocols exposed to Lua: foreign toplevels (window list +
//! actions), idle notifications, idle inhibitors, cursor shapes.

use crate::app::App;
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::reexports::client::{Connection, Proxy, QueueHandle, backend::ObjectData, protocol::wl_output};
use smithay_client_toolkit::reexports::protocols::ext::idle_notify::v1::client::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use smithay_client_toolkit::reexports::protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub struct Toplevel {
    pub id: u64,
    pub handle: Option<ZwlrForeignToplevelHandleV1>,
    pub title: String,
    pub app_id: String,
    pub outputs: Vec<wl_output::WlOutput>,
    pub maximized: bool,
    pub minimized: bool,
    pub activated: bool,
    pub fullscreen: bool,
    pub parent: Option<u64>,
    /// first `done` seen (only then is it reported)
    pub ready: bool,
}

#[derive(Default)]
pub struct Toplevels {
    pub mgr: Option<ZwlrForeignToplevelManagerV1>,
    pub list: Vec<Toplevel>,
}

impl Toplevels {
    pub fn get(&mut self, id: u64) -> Option<&mut Toplevel> {
        self.list.iter_mut().find(|t| t.id == id)
    }
}

pub struct TopMgr;
pub struct TopData(pub u64);

impl Dispatch2<ZwlrForeignToplevelManagerV1, App> for TopMgr {
    fn event(&self, app: &mut App, _: &ZwlrForeignToplevelManagerV1, ev: zwlr_foreign_toplevel_manager_v1::Event, _: &Connection, _: &QueueHandle<App>) {
        match ev {
            zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } => {
                let id = toplevel.data::<TopData>().map(|d| d.0).unwrap_or(0);
                app.toplevels.list.push(Toplevel { id, handle: Some(toplevel), ..Default::default() });
            }
            zwlr_foreign_toplevel_manager_v1::Event::Finished => {
                app.toplevels.mgr = None;
            }
            _ => {}
        }
    }

    fn event_created_child(opcode: u16, qh: &QueueHandle<App>) -> Arc<dyn ObjectData> {
        match opcode {
            zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => {
                qh.make_data::<ZwlrForeignToplevelHandleV1, TopData>(TopData(NEXT.fetch_add(1, Ordering::Relaxed)))
            }
            _ => panic!("unexpected child of zwlr_foreign_toplevel_manager_v1: {opcode}"),
        }
    }
}

impl Dispatch2<ZwlrForeignToplevelHandleV1, App> for TopData {
    fn event(&self, app: &mut App, h: &ZwlrForeignToplevelHandleV1, ev: zwlr_foreign_toplevel_handle_v1::Event, _: &Connection, _: &QueueHandle<App>) {
        use zwlr_foreign_toplevel_handle_v1::Event as E;
        if let E::Closed = ev {
            app.toplevels.list.retain(|t| t.id != self.0);
            h.destroy();
            app.toplevels_changed();
            return;
        }
        let parent = if let E::Parent { parent } = &ev { Some(parent.as_ref().and_then(|p| p.data::<TopData>()).map(|d| d.0)) } else { None };
        let Some(t) = app.toplevels.get(self.0) else { return };
        match ev {
            E::Title { title } => t.title = title,
            E::AppId { app_id } => t.app_id = app_id,
            E::OutputEnter { output } => {
                if !t.outputs.contains(&output) {
                    t.outputs.push(output)
                }
            }
            E::OutputLeave { output } => t.outputs.retain(|o| *o != output),
            E::State { state } => {
                let st: Vec<u32> = state.chunks_exact(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect();
                t.maximized = st.contains(&0);
                t.minimized = st.contains(&1);
                t.activated = st.contains(&2);
                t.fullscreen = st.contains(&3);
            }
            E::Parent { .. } => t.parent = parent.flatten(),
            E::Done => {
                t.ready = true;
                app.toplevels_changed();
            }
            _ => {}
        }
    }
}

/// user data for ext_idle_notification_v1: the Lua-side id
pub struct IdleData(pub u64);

impl Dispatch2<ExtIdleNotificationV1, App> for IdleData {
    fn event(&self, app: &mut App, _: &ExtIdleNotificationV1, ev: ext_idle_notification_v1::Event, _: &Connection, _: &QueueHandle<App>) {
        match ev {
            ext_idle_notification_v1::Event::Idled => app.idle_event(self.0, "idle"),
            ext_idle_notification_v1::Event::Resumed => app.idle_event(self.0, "resume"),
            _ => {}
        }
    }
}
