//! Wayland drag-and-drop (wl_data_device): panels as drop targets (`drop` area handlers) and as
//! drag sources (`ox.drag`). The panel / area logic lives in App (dnd_* methods); this file holds
//! the protocol objects and their event plumbing.

use crate::app::App;
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::reexports::client::protocol::{
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::WlDataDeviceManager,
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::{self, WlDataSource},
    wl_surface::WlSurface,
};
use smithay_client_toolkit::reexports::client::{Connection, Proxy, QueueHandle, backend::ObjectData};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Default)]
pub struct Dnd {
    pub mgr: Option<WlDataDeviceManager>,
    pub dev: Option<WlDataDevice>,
    /// mime types announced for each live offer
    pub offers: HashMap<u64, Vec<String>>,
    /// the drag currently over one of our surfaces
    pub cur: Option<Drag>,
    /// dropped offers whose data is still being read (finished afterwards)
    pub finishing: HashMap<u64, WlDataOffer>,
    /// our own drag (ox.drag), if one is running
    pub src: Option<Source>,
}

pub struct Drag {
    pub offer: Option<WlDataOffer>,
    pub surface: WlSurface,
    pub x: f64,
    pub y: f64,
    pub serial: u32,
    /// mime the area under the pointer accepted (None = not droppable there)
    pub accepted: Option<String>,
}

pub struct Source {
    pub src: WlDataSource,
    /// mime -> bytes
    pub data: Arc<HashMap<String, Vec<u8>>>,
    /// Lua callback for the outcome: fn(ok, action)
    pub cb: Option<u64>,
    pub action: &'static str,
}

pub struct DevData;
pub struct OfferData(pub u64);
pub struct SrcData;

pub fn oid(o: &WlDataOffer) -> u64 {
    o.data::<OfferData>().map(|d| d.0).unwrap_or(0)
}

impl Dispatch2<WlDataDevice, App> for DevData {
    fn event(&self, app: &mut App, _: &WlDataDevice, ev: wl_data_device::Event, _: &Connection, _: &QueueHandle<App>) {
        use wl_data_device::Event as E;
        match ev {
            E::DataOffer { id } => {
                app.dnd.offers.insert(oid(&id), vec![]);
            }
            E::Enter { serial, surface, x, y, id } => app.dnd_enter(serial, surface, x, y, id),
            E::Motion { x, y, .. } => app.dnd_motion(x, y),
            E::Leave => app.dnd_leave(),
            E::Drop => app.dnd_drop(),
            // the clipboard goes through wlr-data-control; this device only does drag and drop
            E::Selection { id: Some(o) } => {
                app.dnd.offers.remove(&oid(&o));
                o.destroy();
            }
            _ => {}
        }
    }

    fn event_created_child(opcode: u16, qh: &QueueHandle<App>) -> Arc<dyn ObjectData> {
        match opcode {
            wl_data_device::EVT_DATA_OFFER_OPCODE => {
                qh.make_data::<WlDataOffer, OfferData>(OfferData(NEXT.fetch_add(1, Ordering::Relaxed)))
            }
            _ => panic!("unexpected child of wl_data_device: {opcode}"),
        }
    }
}

impl Dispatch2<WlDataOffer, App> for OfferData {
    fn event(&self, app: &mut App, _: &WlDataOffer, ev: wl_data_offer::Event, _: &Connection, _: &QueueHandle<App>) {
        if let wl_data_offer::Event::Offer { mime_type } = ev {
            app.dnd.offers.entry(self.0).or_default().push(mime_type);
        }
    }
}

impl Dispatch2<WlDataSource, App> for SrcData {
    fn event(&self, app: &mut App, src: &WlDataSource, ev: wl_data_source::Event, _: &Connection, _: &QueueHandle<App>) {
        use wl_data_source::Event as E;
        match ev {
            E::Send { mime_type, fd } => {
                let data = app.dnd.src.as_ref().filter(|s| &s.src == src).and_then(|s| s.data.get(&mime_type).cloned());
                if let Some(data) = data {
                    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
                        crate::clipboard::write_timeout(fd, &data, std::time::Duration::from_secs(5));
                    });
                }
            }
            E::Action { dnd_action } => {
                if let Some(s) = app.dnd.src.as_mut().filter(|s| &s.src == src) {
                    s.action = match dnd_action.into_result().map(|a| a.bits()).unwrap_or(0) {
                        1 => "copy",
                        2 => "move",
                        4 => "ask",
                        _ => "none",
                    };
                }
            }
            E::DndFinished => app.dnd_source_done(src, true),
            E::Cancelled => app.dnd_source_done(src, false),
            _ => {}
        }
    }
}
