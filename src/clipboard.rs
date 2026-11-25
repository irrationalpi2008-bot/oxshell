//! Clipboard through wlr-data-control: read / set / watch the selection (and
//! primary selection) without a focused surface or wl-copy/wl-paste processes.

use crate::app::App;
use crate::lua::Msg;
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use smithay_client_toolkit::reexports::client::{Connection, Proxy, QueueHandle, backend::ObjectData};
use smithay_client_toolkit::reexports::protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT: AtomicU64 = AtomicU64::new(1);

pub const TEXT_MIMES: &[&str] = &["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "TEXT", "STRING"];
const MAX: usize = 64 << 20;

#[derive(Default)]
pub struct Clip {
    pub mgr: Option<ZwlrDataControlManagerV1>,
    pub dev: Option<ZwlrDataControlDeviceV1>,
    /// mime types announced for each live offer
    offers: HashMap<u64, Vec<String>>,
    selection: Option<ZwlrDataControlOfferV1>,
    primary: Option<ZwlrDataControlOfferV1>,
    /// data we offer, by source id
    sources: HashMap<u64, (ZwlrDataControlSourceV1, Arc<Vec<u8>>)>,
    pub watching: bool,
}

pub struct DevData;
pub struct OfferData(pub u64);
pub struct SrcData(pub u64);

fn oid(o: &ZwlrDataControlOfferV1) -> u64 {
    o.data::<OfferData>().map(|d| d.0).unwrap_or(0)
}

impl Clip {
    pub fn new(mgr: Option<ZwlrDataControlManagerV1>) -> Clip {
        Clip { mgr, ..Default::default() }
    }

    pub fn mimes(&self, primary: bool) -> Vec<String> {
        let o = if primary { &self.primary } else { &self.selection };
        o.as_ref().and_then(|o| self.offers.get(&oid(o)).cloned()).unwrap_or_default()
    }

    /// Ask the owner for the selection as `mime` (or the best text type) and
    /// deliver it to Lua callback `id` as (text, mime) or (nil, err).
    pub fn get(&self, primary: bool, mime: Option<String>, id: u64, tx: Sender<Msg>) {
        let fail = |e: &str| {
            let _ = tx.send(Msg::Callback(id, serde_json::json!([null, e])));
        };
        let o = if primary { &self.primary } else { &self.selection };
        let Some(offer) = o.as_ref() else { return fail("clipboard is empty") };
        let have = self.offers.get(&oid(offer)).cloned().unwrap_or_default();
        let mime = match mime {
            Some(m) if have.contains(&m) => m,
            Some(m) => return fail(&format!("clipboard has no {m}")),
            None => match TEXT_MIMES.iter().find(|m| have.iter().any(|h| h == *m)) {
                Some(m) => m.to_string(),
                None => return fail("clipboard holds no text"),
            },
        };
        let mut fds = [0i32; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return fail("pipe failed");
        }
        let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        // the request dups the fd; our write end must close so EOF can arrive
        offer.receive(mime.clone(), w.as_fd());
        drop(w);
        let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
            let r = read_all(r);
            let args = match r {
                Ok(b) => serde_json::json!([String::from_utf8_lossy(&b), mime]),
                Err(e) => serde_json::json!([null, e]),
            };
            let _ = tx.send(Msg::Callback(id, args));
        });
    }

    /// Become the selection owner for `data` offered as `mimes`.
    pub fn set(&mut self, data: Vec<u8>, mimes: &[String], primary: bool, qh: &QueueHandle<App>) {
        let (Some(mgr), Some(dev)) = (self.mgr.as_ref(), self.dev.as_ref()) else { return };
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let src = mgr.create_data_source(qh, SrcData(id));
        for m in mimes {
            src.offer(m.clone());
        }
        if primary {
            dev.set_primary_selection(Some(&src));
        } else {
            dev.set_selection(Some(&src));
        }
        self.sources.insert(id, (src, Arc::new(data)));
    }
}

/// Write `data` to a pipe, giving up after `limit`.
pub fn write_timeout(fd: OwnedFd, data: &[u8], limit: Duration) {
    use std::os::fd::AsRawFd;
    let raw = fd.as_raw_fd();
    unsafe {
        let fl = libc::fcntl(raw, libc::F_GETFL);
        libc::fcntl(raw, libc::F_SETFL, fl | libc::O_NONBLOCK);
    }
    let mut f = std::fs::File::from(fd);
    let start = Instant::now();
    let mut off = 0;
    while off < data.len() {
        let left = limit.saturating_sub(start.elapsed());
        if left.is_zero() {
            return;
        }
        let mut p = libc::pollfd { fd: raw, events: libc::POLLOUT, revents: 0 };
        if unsafe { libc::poll(&mut p, 1, left.as_millis() as i32) } <= 0 {
            continue;
        }
        match f.write(&data[off..]) {
            Ok(n) => off += n,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted) => {}
            Err(_) => return,
        }
    }
}

/// Read a pipe to EOF with a 3 s overall timeout and a size cap.
pub fn read_all(r: OwnedFd) -> Result<Vec<u8>, String> {
    let mut f = std::fs::File::from(r);
    let start = Instant::now();
    let mut out = vec![];
    let mut buf = [0u8; 65536];
    loop {
        let mut p = libc::pollfd { fd: std::os::fd::AsRawFd::as_raw_fd(&f), events: libc::POLLIN, revents: 0 };
        let left = Duration::from_secs(3).saturating_sub(start.elapsed());
        if left.is_zero() {
            return Err("clipboard owner did not answer".into());
        }
        if unsafe { libc::poll(&mut p, 1, left.as_millis() as i32) } <= 0 {
            continue;
        }
        match f.read(&mut buf) {
            Ok(0) => return Ok(out),
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() > MAX {
                    return Err("clipboard content too large".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

impl Dispatch2<ZwlrDataControlDeviceV1, App> for DevData {
    fn event(&self, app: &mut App, _: &ZwlrDataControlDeviceV1, ev: zwlr_data_control_device_v1::Event, _: &Connection, _: &QueueHandle<App>) {
        use zwlr_data_control_device_v1::Event as E;
        let c = &mut app.clip;
        let drop_offer = |c: &mut Clip, o: Option<ZwlrDataControlOfferV1>| {
            if let Some(o) = o {
                let still = c.selection.as_ref() == Some(&o) || c.primary.as_ref() == Some(&o);
                if !still {
                    c.offers.remove(&oid(&o));
                    o.destroy();
                }
            }
        };
        match ev {
            E::DataOffer { id } => {
                c.offers.insert(oid(&id), vec![]);
            }
            E::Selection { id } => {
                let old = std::mem::replace(&mut c.selection, id);
                drop_offer(c, old);
                app.clipboard_changed(false);
            }
            E::PrimarySelection { id } => {
                let old = std::mem::replace(&mut c.primary, id);
                drop_offer(c, old);
                app.clipboard_changed(true);
            }
            E::Finished => {
                if let Some(d) = c.dev.take() {
                    d.destroy();
                }
                for o in [c.selection.take(), c.primary.take()].into_iter().flatten() {
                    o.destroy();
                }
                c.offers.clear();
            }
            _ => {}
        }
    }

    fn event_created_child(opcode: u16, qh: &QueueHandle<App>) -> Arc<dyn ObjectData> {
        match opcode {
            zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => {
                qh.make_data::<ZwlrDataControlOfferV1, OfferData>(OfferData(NEXT.fetch_add(1, Ordering::Relaxed)))
            }
            _ => panic!("unexpected child of zwlr_data_control_device_v1: {opcode}"),
        }
    }
}

impl Dispatch2<ZwlrDataControlOfferV1, App> for OfferData {
    fn event(&self, app: &mut App, _: &ZwlrDataControlOfferV1, ev: zwlr_data_control_offer_v1::Event, _: &Connection, _: &QueueHandle<App>) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = ev {
            app.clip.offers.entry(self.0).or_default().push(mime_type);
        }
    }
}

impl Dispatch2<ZwlrDataControlSourceV1, App> for SrcData {
    fn event(&self, app: &mut App, src: &ZwlrDataControlSourceV1, ev: zwlr_data_control_source_v1::Event, _: &Connection, _: &QueueHandle<App>) {
        match ev {
            zwlr_data_control_source_v1::Event::Send { fd, .. } => {
                if let Some((_, data)) = app.clip.sources.get(&self.0) {
                    let data = data.clone();
                    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
                        // a reader that never reads must not pin this thread forever
                        write_timeout(fd, &data, Duration::from_secs(5));
                    });
                }
            }
            zwlr_data_control_source_v1::Event::Cancelled => {
                app.clip.sources.remove(&self.0);
                src.destroy();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pipe() -> (OwnedFd, OwnedFd) {
        let mut fds = [0i32; 2];
        assert_eq!(unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) }, 0);
        unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) }
    }

    #[test]
    fn pipe_read_and_write_with_timeouts() {
        // writer → reader, larger than a pipe buffer
        let (r, w) = pipe();
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let d2 = data.clone();
        let t = std::thread::spawn(move || write_timeout(w, &d2, Duration::from_secs(5)));
        assert_eq!(read_all(r).unwrap(), data);
        t.join().unwrap();
        // a writer that never closes: the reader gives up after ~3 s
        let (r, w) = pipe();
        let start = Instant::now();
        assert!(read_all(r).is_err());
        assert!(start.elapsed() >= Duration::from_secs(3));
        drop(w);
        // a reader that never reads: the writer gives up (instead of blocking forever)
        let (r, w) = pipe();
        let start = Instant::now();
        write_timeout(w, &vec![0u8; 1 << 20], Duration::from_millis(300));
        assert!(start.elapsed() < Duration::from_secs(2));
        drop(r);
    }
}
