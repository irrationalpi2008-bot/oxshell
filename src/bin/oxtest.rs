//! Test helper (not for installing): drive a *nested* compositor's pointer
//! through zwlr_virtual_pointer_v1 so hover / click / drag / wheel can be
//! tested without touching real input devices.
//!
//!   oxtest move X Y | click X Y [left|right|middle] | drag X1 Y1 X2 Y2 [steps]
//!          | wheel X Y up|down [n]
//!          | ime PREEDIT COMMIT   (act as an input method: show PREEDIT, then commit COMMIT)
//!
//! Coordinates are logical pixels of the output; the output's logical size
//! comes from OXTEST_EXTENT="WxH". Refuses to run unless
//! OXTEST_DISPLAY == WAYLAND_DISPLAY (contrib/nested.sh sets both), so it can't
//! move the pointer of the session it was started from by accident.

use smithay_client_toolkit::reexports::client::{
    Connection, Dispatch, QueueHandle,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_pointer, wl_registry, wl_seat},
};
use smithay_client_toolkit::reexports::protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};
use smithay_client_toolkit::reexports::protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
    zwp_input_method_v2::{self, ZwpInputMethodV2},
};
use std::time::{Duration, Instant};

#[derive(Default)]
struct S {
    active: bool,
    dones: u32,
}
impl Dispatch<ZwpInputMethodManagerV2, ()> for S {
    fn event(_: &mut S, _: &ZwpInputMethodManagerV2, _: <ZwpInputMethodManagerV2 as smithay_client_toolkit::reexports::client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<S>) {}
}
impl Dispatch<ZwpInputMethodV2, ()> for S {
    fn event(s: &mut S, _: &ZwpInputMethodV2, ev: zwp_input_method_v2::Event, _: &(), _: &Connection, _: &QueueHandle<S>) {
        match ev {
            zwp_input_method_v2::Event::Activate => s.active = true,
            zwp_input_method_v2::Event::Deactivate => s.active = false,
            zwp_input_method_v2::Event::Done => s.dones += 1,
            zwp_input_method_v2::Event::Unavailable => die("another input method is running"),
            _ => {}
        }
    }
}
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for S {
    fn event(_: &mut S, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<S>) {}
}
impl Dispatch<wl_seat::WlSeat, ()> for S {
    fn event(_: &mut S, _: &wl_seat::WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<S>) {}
}
impl Dispatch<ZwlrVirtualPointerManagerV1, ()> for S {
    fn event(_: &mut S, _: &ZwlrVirtualPointerManagerV1, _: <ZwlrVirtualPointerManagerV1 as smithay_client_toolkit::reexports::client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<S>) {}
}
impl Dispatch<ZwlrVirtualPointerV1, ()> for S {
    fn event(_: &mut S, _: &ZwlrVirtualPointerV1, _: <ZwlrVirtualPointerV1 as smithay_client_toolkit::reexports::client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<S>) {}
}

fn die(m: &str) -> ! {
    eprintln!("oxtest: {m}");
    std::process::exit(2)
}

fn main() {
    let disp = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    if disp.is_empty() || std::env::var("OXTEST_DISPLAY").ok().as_deref() != Some(disp.as_str()) {
        die("refusing: OXTEST_DISPLAY must equal WAYLAND_DISPLAY (use contrib/nested.sh pointer ...)");
    }
    let (ew, eh) = std::env::var("OXTEST_EXTENT")
        .ok()
        .and_then(|e| e.split_once('x').and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?))))
        .unwrap_or_else(|| die("OXTEST_EXTENT=WxH missing"));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize| -> f64 { args.get(i).and_then(|s| s.parse().ok()).unwrap_or_else(|| die("bad number")) };

    let conn = Connection::connect_to_env().unwrap_or_else(|e| die(&e.to_string()));
    let (globals, mut q) = registry_queue_init::<S>(&conn).unwrap_or_else(|e| die(&e.to_string()));
    let qh = q.handle();
    let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=7, ()).unwrap_or_else(|_| die("no seat"));
    let mgr: ZwlrVirtualPointerManagerV1 =
        globals.bind(&qh, 1..=2, ()).unwrap_or_else(|_| die("compositor has no virtual pointer"));
    let p = mgr.create_virtual_pointer(Some(&seat), &qh, ());
    let t0 = Instant::now();
    let now = || t0.elapsed().as_millis() as u32;
    let flush = |q: &mut smithay_client_toolkit::reexports::client::EventQueue<S>| {
        let _ = q.roundtrip(&mut S::default());
        std::thread::sleep(Duration::from_millis(30));
    };
    let mv = |x: f64, y: f64| {
        p.motion_absolute(now(), x.max(0.0) as u32, y.max(0.0) as u32, ew, eh);
        p.frame();
    };
    let btn = |b: u32, down: bool| {
        p.button(now(), b, if down { wl_pointer::ButtonState::Pressed } else { wl_pointer::ButtonState::Released });
        p.frame();
    };
    let code = |s: Option<&String>| match s.map(|s| s.as_str()) {
        None | Some("left") => 0x110,
        Some("right") => 0x111,
        Some("middle") => 0x112,
        _ => die("button: left|right|middle"),
    };
    if args.first().map(|s| s.as_str()) == Some("ime") {
        let mgr: ZwpInputMethodManagerV2 =
            globals.bind(&qh, 1..=1, ()).unwrap_or_else(|_| die("compositor has no input-method-v2"));
        let im = mgr.get_input_method(&seat, &qh, ());
        let mut st = S::default();
        let t0 = Instant::now();
        while !(st.active && st.dones > 0) {
            if t0.elapsed() > Duration::from_secs(5) {
                die("no text input got activated (is a text field focused?)");
            }
            let _ = q.blocking_dispatch(&mut st);
        }
        let pre = args.get(1).cloned().unwrap_or_default();
        let commit = args.get(2).cloned().unwrap_or_default();
        im.set_preedit_string(pre.clone(), pre.len() as i32, pre.len() as i32);
        im.commit(st.dones);
        let _ = q.roundtrip(&mut st);
        std::thread::sleep(Duration::from_millis(600));
        im.set_preedit_string(String::new(), 0, 0);
        im.commit_string(commit);
        im.commit(st.dones);
        let _ = q.roundtrip(&mut st);
        std::thread::sleep(Duration::from_millis(200));
        im.destroy();
        let _ = q.roundtrip(&mut st);
        return;
    }
    match args.first().map(|s| s.as_str()) {
        Some("move") => {
            mv(num(1), num(2));
            flush(&mut q);
        }
        Some("click") => {
            mv(num(1), num(2));
            flush(&mut q);
            let b = code(args.get(3));
            btn(b, true);
            flush(&mut q);
            btn(b, false);
            flush(&mut q);
        }
        Some("drag") => {
            let (x1, y1, x2, y2) = (num(1), num(2), num(3), num(4));
            let steps = args.get(5).and_then(|s| s.parse::<u32>().ok()).unwrap_or(10).max(1);
            mv(x1, y1);
            flush(&mut q);
            btn(0x110, true);
            flush(&mut q);
            for i in 1..=steps {
                let t = i as f64 / steps as f64;
                mv(x1 + (x2 - x1) * t, y1 + (y2 - y1) * t);
                // no roundtrip per step (a compositor-owned drag-and-drop grab answers slowly): send and
                // pace like a real pointer
                let _ = q.flush();
                std::thread::sleep(std::time::Duration::from_millis(12));
            }
            // let the target's drag-and-drop accept reach the compositor before letting go
            flush(&mut q);
            std::thread::sleep(std::time::Duration::from_millis(250));
            btn(0x110, false);
            flush(&mut q);
        }
        Some("dclick") => {
            mv(num(1), num(2));
            flush(&mut q);
            // no roundtrips in between: a nested compositor can take long to answer
            for _ in 0..2 {
                btn(0x110, true);
                btn(0x110, false);
            }
            flush(&mut q);
        }
        Some("pxscroll") => {
            // touchpad-style: finger source, pixel deltas, no notches
            mv(num(1), num(2));
            flush(&mut q);
            let total = num(3);
            for _ in 0..4 {
                p.axis_source(wl_pointer::AxisSource::Finger);
                p.axis(now(), wl_pointer::Axis::VerticalScroll, total / 4.0);
                p.frame();
            }
            p.axis_source(wl_pointer::AxisSource::Finger);
            p.axis_stop(now(), wl_pointer::Axis::VerticalScroll);
            p.frame();
            flush(&mut q);
        }
        Some("hwheel") => {
            mv(num(1), num(2));
            flush(&mut q);
            let dir = if args.get(3).map(|s| s.as_str()) == Some("left") { -1 } else { 1 };
            p.axis_source(wl_pointer::AxisSource::Wheel);
            p.axis_discrete(now(), wl_pointer::Axis::HorizontalScroll, 15.0 * dir as f64, dir);
            p.frame();
            flush(&mut q);
        }
        Some("wheel") => {
            mv(num(1), num(2));
            flush(&mut q);
            let dir = if args.get(3).map(|s| s.as_str()) == Some("up") { -1 } else { 1 };
            let n = args.get(4).and_then(|s| s.parse::<i32>().ok()).unwrap_or(1);
            for _ in 0..n {
                p.axis_source(wl_pointer::AxisSource::Wheel);
                p.axis_discrete(now(), wl_pointer::Axis::VerticalScroll, 15.0 * dir as f64, dir);
                p.frame();
                flush(&mut q);
            }
        }
        _ => die("usage: oxtest move X Y | click X Y [btn] | drag X1 Y1 X2 Y2 [steps] | wheel X Y up|down [n]"),
    }
    p.destroy();
    let _ = q.roundtrip(&mut S::default());
}
