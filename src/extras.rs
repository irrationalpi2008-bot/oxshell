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

// ── ext-workspace-v1 ────────────────────────────────────────────────────────

use smithay_client_toolkit::reexports::protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::{self, ExtWorkspaceGroupHandleV1},
    ext_workspace_handle_v1::{self, ExtWorkspaceHandleV1},
    ext_workspace_manager_v1::{self, ExtWorkspaceManagerV1},
};

#[derive(Default)]
pub struct Workspace {
    pub id: u64,
    pub handle: Option<ExtWorkspaceHandleV1>,
    pub wid: String,
    pub name: String,
    pub coords: Vec<u32>,
    pub state: u32,
    pub group: Option<u64>,
}

#[derive(Default)]
pub struct Group {
    pub id: u64,
    pub outputs: Vec<wl_output::WlOutput>,
}

#[derive(Default)]
pub struct Workspaces {
    pub mgr: Option<ExtWorkspaceManagerV1>,
    pub list: Vec<Workspace>,
    pub groups: Vec<Group>,
}

pub struct WsMgr;
pub struct WsData(pub u64);
pub struct GroupData(pub u64);

impl Dispatch2<ExtWorkspaceManagerV1, App> for WsMgr {
    fn event(&self, app: &mut App, _: &ExtWorkspaceManagerV1, ev: ext_workspace_manager_v1::Event, _: &Connection, _: &QueueHandle<App>) {
        use ext_workspace_manager_v1::Event as E;
        match ev {
            E::WorkspaceGroup { workspace_group } => {
                let id = workspace_group.data::<GroupData>().map(|d| d.0).unwrap_or(0);
                app.workspaces.groups.push(Group { id, outputs: vec![] });
            }
            E::Workspace { workspace } => {
                let id = workspace.data::<WsData>().map(|d| d.0).unwrap_or(0);
                app.workspaces.list.push(Workspace { id, handle: Some(workspace), ..Default::default() });
            }
            E::Done => app.workspaces_changed(),
            E::Finished => app.workspaces.mgr = None,
            _ => {}
        }
    }

    fn event_created_child(opcode: u16, qh: &QueueHandle<App>) -> Arc<dyn ObjectData> {
        match opcode {
            ext_workspace_manager_v1::EVT_WORKSPACE_GROUP_OPCODE => {
                qh.make_data::<ExtWorkspaceGroupHandleV1, GroupData>(GroupData(NEXT.fetch_add(1, Ordering::Relaxed)))
            }
            ext_workspace_manager_v1::EVT_WORKSPACE_OPCODE => {
                qh.make_data::<ExtWorkspaceHandleV1, WsData>(WsData(NEXT.fetch_add(1, Ordering::Relaxed)))
            }
            _ => panic!("unexpected child of ext_workspace_manager_v1: {opcode}"),
        }
    }
}

impl Dispatch2<ExtWorkspaceGroupHandleV1, App> for GroupData {
    fn event(&self, app: &mut App, h: &ExtWorkspaceGroupHandleV1, ev: ext_workspace_group_handle_v1::Event, _: &Connection, _: &QueueHandle<App>) {
        use ext_workspace_group_handle_v1::Event as E;
        let gid = self.0;
        let ws = &mut app.workspaces;
        match ev {
            E::OutputEnter { output } => {
                if let Some(g) = ws.groups.iter_mut().find(|g| g.id == gid) {
                    if !g.outputs.contains(&output) {
                        g.outputs.push(output);
                    }
                }
            }
            E::OutputLeave { output } => {
                if let Some(g) = ws.groups.iter_mut().find(|g| g.id == gid) {
                    g.outputs.retain(|o| *o != output);
                }
            }
            E::WorkspaceEnter { workspace } => {
                let wid = workspace.data::<WsData>().map(|d| d.0);
                if let Some(w) = ws.list.iter_mut().find(|w| Some(w.id) == wid) {
                    w.group = Some(gid);
                }
            }
            E::WorkspaceLeave { workspace } => {
                let wid = workspace.data::<WsData>().map(|d| d.0);
                if let Some(w) = ws.list.iter_mut().find(|w| Some(w.id) == wid && w.group == Some(gid)) {
                    w.group = None;
                }
            }
            E::Removed => {
                ws.groups.retain(|g| g.id != gid);
                h.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch2<ExtWorkspaceHandleV1, App> for WsData {
    fn event(&self, app: &mut App, h: &ExtWorkspaceHandleV1, ev: ext_workspace_handle_v1::Event, _: &Connection, _: &QueueHandle<App>) {
        use ext_workspace_handle_v1::Event as E;
        let ws = &mut app.workspaces;
        if let E::Removed = ev {
            ws.list.retain(|w| w.id != self.0);
            h.destroy();
            return;
        }
        let Some(w) = ws.list.iter_mut().find(|w| w.id == self.0) else { return };
        match ev {
            E::Id { id } => w.wid = id,
            E::Name { name } => w.name = name,
            E::Coordinates { coordinates } => {
                w.coords = coordinates.chunks_exact(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect()
            }
            E::State { state } => w.state = state.into_result().map(|s| s.bits()).unwrap_or(0),
            _ => {}
        }
    }
}

// ── text-input-v3 (IME) ─────────────────────────────────────────────────────

use smithay_client_toolkit::reexports::protocols::wp::text_input::zv3::client::zwp_text_input_v3::{
    self, ZwpTextInputV3,
};

/// State collected between `done` events.
#[derive(Default, Clone)]
pub struct ImePending {
    pub preedit: Option<(String, i32, i32)>,
    pub commit: Option<String>,
    pub delete: Option<(u32, u32)>,
}

pub struct TiData;

impl Dispatch2<ZwpTextInputV3, App> for TiData {
    fn event(&self, app: &mut App, _: &ZwpTextInputV3, ev: zwp_text_input_v3::Event, _: &Connection, _: &QueueHandle<App>) {
        use zwp_text_input_v3::Event as E;
        match ev {
            E::Enter { surface } => app.ime_enter(surface),
            E::Leave { .. } => app.ime_leave(),
            E::PreeditString { text, cursor_begin, cursor_end } => {
                app.ime.pending.preedit = text.map(|t| (t, cursor_begin, cursor_end));
            }
            E::CommitString { text } => app.ime.pending.commit = text,
            E::DeleteSurroundingText { before_length, after_length } => {
                app.ime.pending.delete = Some((before_length, after_length))
            }
            E::Done { serial } => app.ime_done(serial),
            _ => {}
        }
    }
}

#[derive(Default)]
pub struct Ime {
    pub ti: Option<ZwpTextInputV3>,
    pub surface: Option<smithay_client_toolkit::reexports::client::protocol::wl_surface::WlSurface>,
    pub pending: ImePending,
    /// commit requests sent (done serials refer to this count)
    pub commits: u32,
    pub rect: Option<[i32; 4]>,
}
