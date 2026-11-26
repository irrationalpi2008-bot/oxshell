//! Wayland client state: layer-shell panels, input routing, frame pacing.

use crate::frame::{self, Area, Frame};
use crate::image::Images;
use crate::lua::{self, Cmd, Host, Kind, Msg, Spec};
use smithay_client_toolkit::reexports::protocols::xdg::shell::client::xdg_positioner;
use crate::text::Text;
use mlua::{Function, IntoLuaMulti, Lua, Table, Value};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData, Region},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure,
        },
        WaylandSurface,
        xdg::{
            XdgPositioner, XdgShell, XdgSurface,
            popup::{Popup, PopupConfigure, PopupHandler},
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::{raw::RawPool, slot::SlotPool, Shm, ShmHandler},
    session_lock::{SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface, SessionLockSurfaceConfigure},
    reexports::calloop::LoopHandle,
    reexports::client::{
        protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
        Connection, QueueHandle,
    },
};
use smithay_client_toolkit::dispatch2::Dispatch2;
use smithay_client_toolkit::reexports::protocols::wp::{
    fractional_scale::v1::client::{wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1, wp_fractional_scale_v1},
    viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
};
use smithay_client_toolkit::reexports::protocols::ext::idle_notify::v1::client::{
    ext_idle_notification_v1::ExtIdleNotificationV1, ext_idle_notifier_v1::ExtIdleNotifierV1,
};
use smithay_client_toolkit::reexports::protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape as CursorShape, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};
use smithay_client_toolkit::reexports::protocols::wp::idle_inhibit::zv1::client::{
    zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1,
};
use smithay_client_toolkit::reexports::protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1;
use smithay_client_toolkit::reexports::protocols_wlr::screencopy::v1::client::zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1;
use smithay_client_toolkit::reexports::protocols::wp::text_input::zv3::client::{
    zwp_text_input_manager_v3::ZwpTextInputManagerV3,
    zwp_text_input_v3::{ContentHint, ContentPurpose},
};
use smithay_client_toolkit::reexports::protocols::ext::background_effect::v1::client::{
    ext_background_effect_manager_v1::ExtBackgroundEffectManagerV1, ext_background_effect_surface_v1::ExtBackgroundEffectSurfaceV1,
};
use smithay_client_toolkit::reexports::client::protocol::wl_data_offer::WlDataOffer;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

enum Surf {
    Layer(LayerSurface),
    Lock(SessionLockSurface),
    Window(Window),
    Popup(Popup),
}

impl Surf {
    fn wl(&self) -> &wl_surface::WlSurface {
        match self {
            Surf::Layer(l) => l.wl_surface(),
            Surf::Lock(l) => l.wl_surface(),
            Surf::Window(w) => w.wl_surface(),
            Surf::Popup(p) => p.wl_surface(),
        }
    }
    fn commit(&self) {
        match self {
            Surf::Layer(l) => l.commit(),
            Surf::Lock(l) => l.wl_surface().commit(),
            Surf::Window(w) => w.commit(),
            Surf::Popup(p) => p.wl_surface().commit(),
        }
    }
    fn layer(&self) -> Option<&LayerSurface> {
        match self {
            Surf::Layer(l) => Some(l),
            _ => None,
        }
    }
}

struct Panel {
    spec: Rc<Spec>,
    layer: Surf,
    output_name: String,
    w: u32,
    h: u32,
    scale: i32,
    configured: bool,
    dirty: bool,
    frame_pending: Option<Instant>,
    areas: Vec<Area>,
    mouse: Option<(f32, f32)>,
    /// left button held since a press on this panel
    down: bool,
    pool: Option<SlotPool>,
    /// fractional scaling: (scale object, viewport) and the preferred scale (0 = unknown)
    frac: Option<(wp_fractional_scale_v1::WpFractionalScaleV1, WpViewport)>,
    fscale: f32,
    /// ops of the last committed frame and the (pw, ph, scale) they were drawn at
    prev_ops: Vec<frame::Op>,
    prev_bounds: Vec<Option<frame::IRect>>,
    prev_geom: (u32, u32, f32),
    /// opacity (0..=255) the current buffer contents were drawn with
    prev_alpha: u32,
    /// persistent front/back buffers (not for lazy panels)
    bufs: Vec<PanelBuf>,
    /// when both buffers were first found held by the compositor
    busy_since: Option<Instant>,
    inhibitor: Option<ZwpIdleInhibitorV1>,
    /// last draw() error, when it was printed, how often it repeated since
    last_error: Option<(String, Instant, u32)>,
    /// background blur object and the region last sent (surface px rects)
    blur: Option<(ExtBackgroundEffectSurfaceV1, Vec<[i32; 4]>)>,
    /// the input region last sent for an input = "areas" panel
    mask: Option<Vec<[i32; 4]>>,
}

struct PanelBuf {
    buf: smithay_client_toolkit::shm::slot::Buffer,
    /// damage accumulated since this buffer was last drawn into
    pending: frame::Damage,
}

impl Drop for Panel {
    fn drop(&mut self) {
        if let Some(i) = self.inhibitor.take() {
            i.destroy();
        }
        if let Some((b, _)) = self.blur.take() {
            b.destroy();
        }
        if let Some((f, vp)) = self.frac.take() {
            vp.destroy();
            f.destroy();
        }
    }
}

impl Panel {
    fn eff_scale(&self) -> f32 {
        if self.frac.is_some() && self.fscale > 0.0 { self.fscale } else { self.scale as f32 }
    }
}

/// user data for globals / objects without events
pub struct NoEvents;
impl<I: smithay_client_toolkit::reexports::client::Proxy> Dispatch2<I, App> for NoEvents {
    fn event(&self, _: &mut App, _: &I, _: I::Event, _: &Connection, _: &QueueHandle<App>) {}
}

/// user data for wp_fractional_scale_v1: which surface it belongs to
pub struct FracData(wl_surface::WlSurface);
impl Dispatch2<wp_fractional_scale_v1::WpFractionalScaleV1, App> for FracData {
    fn event(
        &self,
        app: &mut App,
        _: &wp_fractional_scale_v1::WpFractionalScaleV1,
        ev: wp_fractional_scale_v1::Event,
        _: &Connection,
        _: &QueueHandle<App>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = ev
            && let Some(i) = app.panel_of(&self.0) {
                let s = scale as f32 / 120.0;
                if (app.panels[i].fscale - s).abs() > f32::EPSILON {
                    app.panels[i].fscale = s;
                    app.panels[i].dirty = true;
                }
            }
    }
}

type ExtIdleNotification = ExtIdleNotificationV1;

pub struct App {
    pub lua: Lua,
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    compositor: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,
    qh: QueueHandle<App>,
    loop_handle: LoopHandle<'static, App>,
    specs: HashMap<u64, Rc<Spec>>,
    panels: Vec<Panel>,
    pub text: Rc<RefCell<Text>>,
    pub images: Rc<RefCell<Images>>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    touch: Option<smithay_client_toolkit::reexports::client::protocol::wl_touch::WlTouch>,
    /// the touch point acting as the pointer: (id, surface, last position)
    touch_primary: Option<(i32, wl_surface::WlSurface, (f32, f32))>,
    kb_focus: Option<wl_surface::WlSurface>,
    mods: Modifiers,
    scroll_acc: f64,
    hscroll_acc: f64,
    /// (button, time, position, count) of the last press, for double clicks
    last_click: Option<(u32, Instant, (f32, f32), u32)>,
    dirty_all: bool,
    /// drag capture: (panel surface, area handler table) from a left press on
    /// an area with a `drag` handler; gets drag(x, y) on motion until release
    grab: Option<(wl_surface::WlSurface, Table)>,
    pub exit: bool,
    pub reload: bool,
    lock_state: SessionLockState,
    lock: Option<SessionLock>,
    lock_spec: Option<Rc<Spec>>,
    /// ox.unlock() arrived before the compositor confirmed the lock
    unlock_pending: bool,
    /// a screen-less panel lost its surface; recreate on next flush
    resync: bool,
    viewporter: Option<WpViewporter>,
    frac_mgr: Option<WpFractionalScaleManagerV1>,
    xdg: Option<XdgShell>,
    seat: Option<wl_seat::WlSeat>,
    /// serial of the latest button press / key press (popup grabs need one)
    last_serial: Option<u32>,
    /// surface that received the latest pointer button press
    last_input: Option<wl_surface::WlSurface>,
    pub toplevels: crate::extras::Toplevels,
    pub clip: crate::clipboard::Clip,
    pub dnd: crate::dnd::Dnd,
    /// a wake-up timer for the frame-callback stall fallback is armed
    stall_wake: bool,
    ti_mgr: Option<ZwpTextInputManagerV3>,
    blur_mgr: Option<ExtBackgroundEffectManagerV1>,
    popup_token: u32,
    pub ime: crate::extras::Ime,
    pub workspaces: crate::extras::Workspaces,
    screencopy: Option<ZwlrScreencopyManagerV1>,
    captures: Vec<crate::screencopy::Capture>,
    next_capture: u64,
    idle_mgr: Option<ExtIdleNotifierV1>,
    idles: HashMap<u64, ExtIdleNotification>,
    inhibit_mgr: Option<ZwpIdleInhibitManagerV1>,
    cursor_mgr: Option<WpCursorShapeManagerV1>,
    cursor_dev: Option<WpCursorShapeDeviceV1>,
    /// shape last set and the pointer-enter serial it needs
    cursor: (Option<CursorShape>, u32),
    /// OXSHELL_STATS counters: surface commits, damaged bytes, draw() calls
    pub stats: Stats,
}

#[derive(Default, Clone, Copy)]
pub struct Stats {
    pub frames: u64,
    pub bytes_damaged: u64,
    pub draws: u64,
    /// total / worst time spent in draw() (Lua + rasterisation + commit), microseconds
    pub draw_us: u64,
    pub draw_max_us: u64,
    /// process start -> first committed frame, ms (0 until then)
    pub first_frame_ms: u64,
}

impl App {
    pub fn new(
        globals: &smithay_client_toolkit::reexports::client::globals::GlobalList,
        qh: &QueueHandle<App>,
        loop_handle: LoopHandle<'static, App>,
        lua: Lua,
    ) -> Result<App, Box<dyn std::error::Error>> {
        let compositor = CompositorState::bind(globals, qh)?;
        let layer_shell = LayerShell::bind(globals, qh)?;
        let shm = Shm::bind(globals, qh)?;
        Ok(App {
            lua,
            registry_state: RegistryState::new(globals),
            seat_state: SeatState::new(globals, qh),
            output_state: OutputState::new(globals, qh),
            compositor,
            layer_shell,
            shm,
            qh: qh.clone(),
            loop_handle,
            specs: HashMap::new(),
            panels: vec![],
            text: Rc::new(RefCell::new(Text::new())),
            images: Rc::new(RefCell::new(Images::new())),
            pointer: None,
            keyboard: None,
            touch: None,
            touch_primary: None,
            kb_focus: None,
            mods: Modifiers::default(),
            scroll_acc: 0.0,
            hscroll_acc: 0.0,
            last_click: None,
            dirty_all: true,
            grab: None,
            exit: false,
            reload: false,
            lock_state: SessionLockState::new(globals, qh),
            lock: None,
            lock_spec: None,
            unlock_pending: false,
            resync: false,
            viewporter: globals.bind(qh, 1..=1, NoEvents).ok(),
            frac_mgr: globals.bind(qh, 1..=1, NoEvents).ok(),
            xdg: XdgShell::bind(globals, qh).ok(),
            seat: None,
            last_serial: None,
            last_input: None,
            toplevels: crate::extras::Toplevels {
                mgr: globals.bind::<ZwlrForeignToplevelManagerV1, _, _>(qh, 1..=3, crate::extras::TopMgr).ok(),
                list: vec![],
            },
            screencopy: globals.bind(qh, 1..=3, NoEvents).ok(),
            captures: vec![],
            next_capture: 1,
            workspaces: crate::extras::Workspaces {
                mgr: globals.bind(qh, 1..=1, crate::extras::WsMgr).ok(),
                ..Default::default()
            },
            ti_mgr: globals.bind(qh, 1..=1, NoEvents).ok(),
            blur_mgr: globals.bind(qh, 1..=1, NoEvents).ok(),
            popup_token: 0,
            ime: Default::default(),
            clip: crate::clipboard::Clip::new(globals.bind(qh, 1..=2, NoEvents).ok()),
            stall_wake: false,
            dnd: crate::dnd::Dnd { mgr: globals.bind(qh, 3..=3, NoEvents).ok(), ..Default::default() },
            idle_mgr: globals.bind(qh, 1..=1, NoEvents).ok(),
            idles: HashMap::new(),
            inhibit_mgr: globals.bind(qh, 1..=1, NoEvents).ok(),
            cursor_mgr: globals.bind(qh, 1..=1, NoEvents).ok(),
            cursor_dev: None,
            cursor: (None, 0),
            stats: Stats::default(),
        })
    }

    /// Call a Lua function, report errors, schedule a redraw.
    pub fn call<A: IntoLuaMulti>(&mut self, f: &Function, args: A) -> Option<Value> {
        self.dirty_all = true;
        match f.call::<Value>(args) {
            Ok(v) => Some(v),
            Err(e) => {
                eprintln!("oxshell: lua error: {e}");
                None
            }
        }
    }

    /// Fractional-scale + viewport objects for a new surface, if supported.
    fn frac_for(&self, s: &wl_surface::WlSurface) -> Option<(wp_fractional_scale_v1::WpFractionalScaleV1, WpViewport)> {
        let (Some(m), Some(v)) = (self.frac_mgr.as_ref(), self.viewporter.as_ref()) else { return None };
        let f = m.get_fractional_scale(s, &self.qh, FracData(s.clone()));
        let vp = v.get_viewport(s, &self.qh, NoEvents);
        Some((f, vp))
    }

    fn output_name(&self, o: &wl_output::WlOutput) -> String {
        self.output_state.info(o).and_then(|i| i.name).unwrap_or_default()
    }

    pub fn refresh_outputs(&mut self) {
        let names: Vec<String> = self.output_state.outputs().map(|o| self.output_name(&o)).collect();
        let info: Vec<serde_json::Value> = self
            .output_state
            .outputs()
            .filter_map(|o| self.output_state.info(&o))
            .map(|i| {
                let mode = i.modes.iter().find(|m| m.current).or(i.modes.first());
                serde_json::json!({
                    "name": i.name, "description": i.description, "make": i.make, "model": i.model,
                    "x": i.logical_position.map(|p| p.0), "y": i.logical_position.map(|p| p.1),
                    "width": i.logical_size.map(|s| s.0), "height": i.logical_size.map(|s| s.1),
                    "pixel_width": mode.map(|m| m.dimensions.0), "pixel_height": mode.map(|m| m.dimensions.1),
                    "refresh": mode.map(|m| m.refresh_rate as f64 / 1000.0),
                    "scale": i.scale_factor, "physical_mm": [i.physical_size.0, i.physical_size.1],
                    "transform": format!("{:?}", i.transform).to_lowercase(),
                })
            })
            .collect();
        if let Some(mut h) = self.lua.app_data_mut::<Host>() {
            h.outputs = names;
            h.outputs_info = serde_json::Value::Array(info);
        }
    }

    fn create_panel(&mut self, spec: &Rc<Spec>, output: Option<wl_output::WlOutput>) {
        let o = spec.opts.borrow().clone();
        let layer = match o.layer.as_str() {
            "background" => Layer::Background,
            "bottom" => Layer::Bottom,
            "overlay" => Layer::Overlay,
            _ => Layer::Top,
        };
        let surface = self.compositor.create_surface(&self.qh);
        let ls = self.layer_shell.create_layer_surface(&self.qh, surface, layer, Some(o.namespace.clone()), output.as_ref());
        let mut anchor = Anchor::empty();
        for a in o.anchor.split([' ', ',', '|']) {
            anchor |= match a {
                "top" => Anchor::TOP,
                "bottom" => Anchor::BOTTOM,
                "left" => Anchor::LEFT,
                "right" => Anchor::RIGHT,
                "all" | "fill" => Anchor::all(),
                _ => Anchor::empty(),
            };
        }
        ls.set_anchor(anchor);
        let (w, h) = valid_size(anchor, o.width, o.height);
        ls.set_size(w, h);
        let ez = if o.exclusive == -2 {
            let horiz = anchor.contains(Anchor::LEFT) && anchor.contains(Anchor::RIGHT);
            if horiz { o.height as i32 } else { o.width as i32 }
        } else {
            o.exclusive
        };
        ls.set_exclusive_zone(ez);
        ls.set_margin(o.margin[0], o.margin[1], o.margin[2], o.margin[3]);
        ls.set_keyboard_interactivity(match o.keyboard.as_str() {
            "exclusive" => KeyboardInteractivity::Exclusive,
            "ondemand" | "on_demand" => KeyboardInteractivity::OnDemand,
            _ => KeyboardInteractivity::None,
        });
        let scale = output.as_ref().and_then(|o| self.output_state.info(o)).map(|i| i.scale_factor).unwrap_or(1).max(1);
        ls.wl_surface().set_buffer_scale(scale);
        if o.passthrough
            && let Ok(r) = Region::new(&self.compositor) {
                ls.wl_surface().set_input_region(Some(r.wl_region()));
            }
        ls.commit();
        let output_name = output.as_ref().map(|o| self.output_name(o)).unwrap_or_default();
        let frac = self.frac_for(ls.wl_surface());
        self.panels.push(Self::blank_panel(spec, Surf::Layer(ls), output_name, o.width, o.height, scale, frac));
    }

    fn blank_panel(spec: &Rc<Spec>, layer: Surf, output_name: String, w: u32, h: u32, scale: i32,
                   frac: Option<(wp_fractional_scale_v1::WpFractionalScaleV1, WpViewport)>) -> Panel {
        Panel {
            spec: spec.clone(),
            layer,
            output_name,
            w,
            h,
            scale,
            configured: false,
            dirty: true,
            frame_pending: None,
            areas: vec![],
            mouse: None,
            down: false,
            pool: None,
            frac,
            fscale: 0.0,
            prev_ops: vec![],
            prev_bounds: vec![],
            prev_geom: (0, 0, 0.0),
            prev_alpha: 255,
            bufs: vec![],
            busy_since: None,
            inhibitor: None,
            last_error: None,
            blur: None,
            mask: None,
        }
    }

    /// A regular window (xdg_toplevel).
    fn create_window(&mut self, spec: &Rc<Spec>) {
        let Some(xdg) = self.xdg.as_ref() else {
            eprintln!("oxshell: compositor has no xdg_wm_base; ox.window unavailable");
            return;
        };
        let o = spec.opts.borrow().clone();
        let surface = self.compositor.create_surface(&self.qh);
        let win = xdg.create_window(surface, WindowDecorations::RequestServer, &self.qh);
        win.set_title(o.title.clone());
        win.set_app_id(o.app_id.clone());
        win.set_min_size(o.min_size);
        win.commit();
        let frac = self.frac_for(win.wl_surface());
        self.panels.push(Self::blank_panel(spec, Surf::Window(win), String::new(), o.width.max(1), o.height.max(1), 1, frac));
    }

    /// A popup attached to a visible instance of its parent panel; false if
    /// the parent isn't there yet (retried on later flushes).
    fn create_popup(&mut self, spec: &Rc<Spec>) -> bool {
        let Some(xdg) = self.xdg.as_ref() else { return false };
        let o = spec.opts.borrow().clone();
        let Some(pid) = o.parent else { return false };
        // prefer the parent instance under the pointer (hover tooltips), then the
        // one clicked last (bars on several outputs)
        let parent = self
            .panels
            .iter()
            .position(|p| p.spec.id == pid && p.configured && p.mouse.is_some())
            .or_else(|| {
                self.panels
                    .iter()
                    .position(|p| p.spec.id == pid && p.configured && Some(p.layer.wl()) == self.last_input.as_ref())
            })
            .or_else(|| self.panels.iter().position(|p| p.spec.id == pid && p.configured));
        let Some(pi) = parent else { return false };
        let Some(pos) = positioner(xdg, &o) else { return false };
        let surface = self.compositor.create_surface(&self.qh);
        let parent_xdg = match &self.panels[pi].layer {
            Surf::Window(w) => Some(w.xdg_surface().clone()),
            Surf::Popup(p) => Some(p.xdg_surface().clone()),
            _ => None,
        };
        let Ok(popup) = Popup::from_surface(parent_xdg.as_ref(), &pos, &self.qh, surface, xdg) else { return false };
        if let Surf::Layer(l) = &self.panels[pi].layer {
            l.get_popup(popup.xdg_popup());
        }
        if o.grab
            && let (Some(seat), Some(serial)) = (self.seat.as_ref(), self.last_serial) {
                popup.xdg_popup().grab(seat, serial);
            }
        let (scale, output_name) = (self.panels[pi].scale, self.panels[pi].output_name.clone());
        popup.wl_surface().set_buffer_scale(scale);
        popup.wl_surface().commit();
        let frac = self.frac_for(popup.wl_surface());
        self.panels.push(Self::blank_panel(spec, Surf::Popup(popup), output_name, o.width.max(1), o.height.max(1), scale, frac));
        true
    }

    /// Remove panels matching `pred`, destroying popups of removed panels first
    /// (a popup must not outlive its parent surface).
    fn remove_panels(&mut self, pred: impl Fn(&Panel) -> bool) {
        let mut dead: Vec<u64> = self.panels.iter().filter(|p| pred(p)).map(|p| p.spec.id).collect();
        if dead.is_empty() {
            return;
        }
        let parent_of = |p: &Panel| if matches!(p.layer, Surf::Popup(_)) { p.spec.opts.borrow().parent } else { None };
        // every popup below a removed surface goes too (popups of popups included)
        loop {
            let more: Vec<u64> = self
                .panels
                .iter()
                .filter(|p| parent_of(p).is_some_and(|id| dead.contains(&id)) && !dead.contains(&p.spec.id))
                .map(|p| p.spec.id)
                .collect();
            if more.is_empty() {
                break;
            }
            dead.extend(more);
        }
        // xdg-shell wants the topmost popup destroyed first: remove leaves first
        loop {
            let leaf = self.panels.iter().position(|p| {
                matches!(p.layer, Surf::Popup(_))
                    && dead.contains(&p.spec.id)
                    && !self.panels.iter().any(|c| parent_of(c) == Some(p.spec.id))
            });
            match leaf {
                Some(i) => {
                    let p = self.panels.remove(i);
                    // a popup closed because its parent went away is hidden, so
                    // it doesn't pop up again by itself when the parent returns
                    if !pred(&p) {
                        p.spec.visible.set(false);
                    }
                }
                None => break,
            }
        }
        self.panels.retain(|p| !pred(p));
    }

    /// Window title / app id / min size, or a popup's position and size,
    /// changed: apply to the live surfaces (no recreate, no flicker).
    fn update_spec(&mut self, id: u64) {
        let Some(spec) = self.specs.get(&id).cloned() else { return };
        let o = spec.opts.borrow().clone();
        if !spec.visible.get() {
            return;
        }
        if !self.panels.iter().any(|p| p.spec.id == id) {
            return self.sync_spec(id);
        }
        self.popup_token = self.popup_token.wrapping_add(1);
        let token = self.popup_token;
        for p in self.panels.iter_mut().filter(|p| p.spec.id == id) {
            match &p.layer {
                Surf::Window(w) => {
                    w.set_title(o.title.clone());
                    w.set_app_id(o.app_id.clone());
                    w.set_min_size(o.min_size);
                    // min size is double-buffered: make sure a commit follows
                    p.prev_geom = (0, 0, 0.0);
                    p.dirty = true;
                }
                Surf::Popup(pp) => {
                    if let Some(pos) = self.xdg.as_ref().and_then(|x| positioner(x, &o)) {
                        if smithay_client_toolkit::reexports::client::Proxy::version(pp.xdg_popup()) >= 3 {
                            pp.reposition(&pos, token);
                        } else {
                            // no reposition before xdg-shell v3: recreate below
                            p.dirty = true;
                        }
                    }
                }
                _ => {}
            }
        }
        let old_proto = self.panels.iter().any(|p| matches!(&p.layer, Surf::Popup(pp) if p.spec.id == id && smithay_client_toolkit::reexports::client::Proxy::version(pp.xdg_popup()) < 3));
        if old_proto {
            self.sync_spec(id);
        }
    }

    fn do_lock(&mut self, spec: Rc<Spec>) {
        if self.lock.is_some() {
            return;
        }
        match self.lock_state.lock(&self.qh) {
            Ok(l) => {
                self.lock = Some(l);
                self.lock_spec = Some(spec);
                self.unlock_pending = false;
                // create lock surfaces right away: some compositors only confirm
                // the lock once every output has a lock surface
                let outs: Vec<_> = self.output_state.outputs().collect();
                for o in outs {
                    self.add_lock_surface(o);
                }
            }
            Err(e) => {
                eprintln!("oxshell: session lock unavailable: {e}");
                self.emit("lock-failed", serde_json::json!({ "error": e.to_string() }));
            }
        }
    }

    fn add_lock_surface(&mut self, output: wl_output::WlOutput) {
        let (Some(lock), Some(spec)) = (self.lock.as_ref(), self.lock_spec.clone()) else { return };
        let name = self.output_name(&output);
        if self.panels.iter().any(|p| matches!(p.layer, Surf::Lock(_)) && p.output_name == name) {
            return;
        }
        let surface = self.compositor.create_surface(&self.qh);
        let scale = self.output_state.info(&output).map(|i| i.scale_factor).unwrap_or(1).max(1);
        surface.set_buffer_scale(scale);
        let frac = self.frac_for(&surface);
        let ls = lock.create_lock_surface(surface, &output, &self.qh);
        let output_name = self.output_name(&output);
        self.panels.push(Self::blank_panel(&spec, Surf::Lock(ls), output_name, 0, 0, scale, frac));
    }

    /// Exiting while locked would leave the compositor locked with no client.
    fn quit(&mut self) {
        if self.is_locked() {
            eprintln!("oxshell: ignoring quit while the session is locked");
        } else {
            self.exit = true;
        }
    }

    pub fn is_locked(&self) -> bool {
        self.lock.is_some()
    }

    fn do_unlock(&mut self) {
        match self.lock.as_ref() {
            None => return,
            // not confirmed yet: destroying it now could race the `locked` event
            // (protocol error -> disconnected -> session stuck locked). Unlock
            // as soon as the compositor confirms.
            Some(l) if !l.is_locked() => {
                self.unlock_pending = true;
                return;
            }
            Some(_) => {}
        }
        if let Some(l) = self.lock.take() {
            l.unlock();
        }
        self.unlock_pending = false;
        self.panels.retain(|p| !matches!(p.layer, Surf::Lock(_)));
        self.lock_spec = None;
        self.images.borrow_mut().drop_cover();
        trim();
        self.emit("unlocked", serde_json::Value::Null);
    }

    /// Deliver an event to Lua's `ox.on(name, fn)` handlers.
    pub fn emit(&mut self, name: &str, v: serde_json::Value) {
        let Ok(emit) = self.lua.load("return ox.emit").eval::<Function>() else { return };
        let v = mlua::LuaSerdeExt::to_value_with(
            &self.lua,
            &v,
            mlua::serde::SerializeOptions::new().serialize_none_to_null(false).serialize_unit_to_null(false),
        )
        .unwrap_or(Value::Nil);
        self.call(&emit, (name.to_string(), v));
    }

    fn resize_spec(&mut self, id: u64) {
        for p in self.panels.iter_mut().filter(|p| p.spec.id == id) {
            let o = p.spec.opts.borrow();
            let Some(l) = p.layer.layer() else { continue };
            let mut anchor = Anchor::empty();
            for a in o.anchor.split([' ', ',', '|']) {
                anchor |= match a {
                    "top" => Anchor::TOP,
                    "bottom" => Anchor::BOTTOM,
                    "left" => Anchor::LEFT,
                    "right" => Anchor::RIGHT,
                    "all" | "fill" => Anchor::all(),
                    _ => Anchor::empty(),
                };
            }
            let (w, h) = valid_size(anchor, o.width, o.height);
            l.set_size(w, h);
            l.set_margin(o.margin[0], o.margin[1], o.margin[2], o.margin[3]);
            let ez = if o.exclusive == -2 {
                if o.anchor.contains("left") && o.anchor.contains("right") { o.height as i32 } else { o.width as i32 }
            } else {
                o.exclusive
            };
            l.set_exclusive_zone(ez);
            l.commit();
        }
    }

    fn sync_spec(&mut self, id: u64) {
        let before = self.panels.len();
        self.remove_panels(|p| p.spec.id == id);
        if self.panels.len() != before {
            trim();
        }
        let Some(spec) = self.specs.get(&id).cloned() else { return };
        if !spec.visible.get() {
            return;
        }
        let kind = spec.opts.borrow().kind;
        match kind {
            Kind::Window => return self.create_window(&spec),
            Kind::Popup => {
                self.create_popup(&spec);
                return;
            }
            Kind::Layer => {}
        }
        let screen = spec.opts.borrow().screen.clone();
        match screen.as_deref() {
            None | Some("focused") | Some("") => self.create_panel(&spec, None),
            Some(sel) => {
                let outs: Vec<_> = self.output_state.outputs().collect();
                for o in outs {
                    if sel == "all" || self.output_name(&o) == sel {
                        self.create_panel(&spec, Some(o));
                    }
                }
            }
        }
    }

    pub fn flush(&mut self) {
        for _ in 0..8 {
            let cmds = match self.lua.app_data_mut::<Host>() {
                Some(mut h) => std::mem::take(&mut h.cmds),
                None => vec![],
            };
            if cmds.is_empty() {
                break;
            }
            for c in cmds {
                match c {
                    Cmd::Panel(s) => {
                        let id = s.id;
                        self.specs.insert(id, s);
                        self.sync_spec(id);
                    }
                    Cmd::Sync(id) => self.sync_spec(id),
                    Cmd::Resize(id) => self.resize_spec(id),
                    Cmd::Redraw(id) => {
                        for p in self.panels.iter_mut().filter(|p| p.spec.id == id) {
                            p.dirty = true;
                        }
                    }
                    Cmd::Lock(spec) => self.do_lock(spec),
                    Cmd::Unlock => self.do_unlock(),
                    Cmd::Quit => self.quit(),
                    Cmd::Reload => self.reload = true,
                    Cmd::WatchToplevels => self.toplevels_changed(),
                    Cmd::ToplevelAction(id, a) => self.toplevel_action(id, &a),
                    Cmd::Idle(id, ms) => {
                        if let (Some(m), Some(seat)) = (self.idle_mgr.as_ref(), self.seat.as_ref()) {
                            let n = m.get_idle_notification(ms, seat, &self.qh, crate::extras::IdleData(id));
                            if let Some(old) = self.idles.insert(id, n) {
                                old.destroy();
                            }
                        } else {
                            eprintln!("oxshell: ox.idle: compositor has no ext-idle-notify (or no seat yet)");
                        }
                    }
                    Cmd::Update(id) => self.update_spec(id),
                    Cmd::WindowState(id, a) => {
                        for p in self.panels.iter().filter(|p| p.spec.id == id) {
                            if let Surf::Window(w) = &p.layer {
                                match a.as_str() {
                                    "maximize" => w.set_maximized(),
                                    "unmaximize" => w.unset_maximized(),
                                    "fullscreen" => w.set_fullscreen(None),
                                    "unfullscreen" => w.unset_fullscreen(),
                                    "minimize" => w.set_minimized(),
                                    _ => {}
                                }
                            }
                        }
                    }
                    Cmd::WatchWorkspaces => self.workspaces_changed(),
                    Cmd::WorkspaceAction(id, a) => {
                        let ws = &self.workspaces;
                        if let (Some(w), Some(m)) = (ws.list.iter().find(|w| w.id == id), ws.mgr.as_ref())
                            && let Some(h) = w.handle.as_ref() {
                                match a.as_str() {
                                    "activate" | "focus" => h.activate(),
                                    "deactivate" => h.deactivate(),
                                    "remove" => h.remove(),
                                    other => eprintln!("oxshell: ox.workspace: unknown action '{other}'"),
                                }
                                m.commit();
                            }
                    }
                    Cmd::Screenshot { cb, output, key, scale, blur, region } => self.screenshot(cb, output, key, scale, blur, region),
                    Cmd::ClipWatch => {
                        self.clip.watching = true;
                        self.ensure_clip();
                    }
                    Cmd::ClipGet(id, primary, mime) => {
                        self.ensure_clip();
                        if let Some(tx) = self.lua.app_data_ref::<Host>().map(|h| h.tx.clone()) {
                            if self.clip.dev.is_none() {
                                let _ = tx.send(Msg::Callback(id, serde_json::json!([null, "no wlr-data-control support"])));
                            } else {
                                self.clip.get(primary, mime, id, tx);
                            }
                        }
                    }
                    Cmd::DragStart(data, cb) => self.dnd_start(data, cb),
                    Cmd::ClipSet(data, mimes, primary) => {
                        self.ensure_clip();
                        let qh = self.qh.clone();
                        self.clip.set(data, &mimes, primary, &qh);
                    }
                    Cmd::IdleCancel(id) => {
                        if let Some(n) = self.idles.remove(&id) {
                            n.destroy();
                        }
                    }
                }
            }
        }
        // visible popups waiting for their parent to appear
        let waiting: Vec<Rc<Spec>> = self
            .specs
            .values()
            .filter(|s| s.visible.get() && s.opts.borrow().kind == Kind::Popup)
            .filter(|s| !self.panels.iter().any(|p| p.spec.id == s.id))
            .cloned()
            .collect();
        for s in waiting {
            self.create_popup(&s);
        }
        if std::mem::take(&mut self.resync) {
            // visible screen-less panels whose surface the compositor closed
            // (output unplugged / turned off) get a new one
            let missing: Vec<u64> = self
                .specs
                .values()
                .filter(|s| s.visible.get())
                .filter(|s| s.opts.borrow().kind == Kind::Layer)
                .filter(|s| matches!(s.opts.borrow().screen.as_deref(), None | Some("focused") | Some("")))
                .filter(|s| !self.panels.iter().any(|p| p.spec.id == s.id))
                .map(|s| s.id)
                .collect();
            for id in missing {
                self.sync_spec(id);
            }
        }
        if self.dirty_all {
            self.dirty_all = false;
            for p in &mut self.panels {
                let o = p.spec.opts.borrow();
                if !o.lazy && !o.reactive {
                    p.dirty = true;
                }
            }
        }
        // idle inhibitors follow panel:inhibit_idle()
        for p in &mut self.panels {
            let want = p.spec.inhibit.get() && p.configured;
            if want && p.inhibitor.is_none() {
                if let Some(m) = self.inhibit_mgr.as_ref() {
                    p.inhibitor = Some(m.create_inhibitor(p.layer.wl(), &self.qh, NoEvents));
                }
            } else if !want
                && let Some(i) = p.inhibitor.take() {
                    i.destroy();
                }
        }
        self.images.borrow_mut().next_frame();
        let mut wake: Option<std::time::Duration> = None;
        for i in 0..self.panels.len() {
            let p = &self.panels[i];
            let stalled = p.frame_pending.is_some_and(|t| t.elapsed().as_millis() > 1000);
            if p.dirty && p.configured && (p.frame_pending.is_none() || stalled) {
                self.draw(i);
            } else if p.dirty && p.configured && let Some(t) = p.frame_pending {
                // waiting for a frame callback that may never come (a hidden or throttled surface):
                // make sure the loop wakes up when the stall fallback is due, even if nothing else happens
                let left = std::time::Duration::from_millis(1001).saturating_sub(t.elapsed());
                wake = Some(wake.map_or(left, |w| w.min(left)));
            }
        }
        if let Some(d) = wake
            && !self.stall_wake {
                self.stall_wake = true;
                let handle = self.lua.app_data_ref::<Host>().map(|h| h.handle.clone());
                if let Some(h) = handle {
                    let _ = h.insert_source(
                        smithay_client_toolkit::reexports::calloop::timer::Timer::from_duration(d),
                        |_, _, app: &mut App| {
                            app.stall_wake = false;
                            smithay_client_toolkit::reexports::calloop::timer::TimeoutAction::Drop
                        },
                    );
                }
            }
    }

    fn draw(&mut self, i: usize) {
        let (spec, w, h, scale, output, mouse, down) = {
            let p = &self.panels[i];
            (p.spec.clone(), p.w, p.h, p.eff_scale(), p.output_name.clone(), p.mouse, p.down)
        };
        if w == 0 || h == 0 {
            return;
        }
        self.stats.draws += 1;
        let t0 = Instant::now();
        let frame = Frame {
            w: w as f32,
            h: h as f32,
            scale,
            output,
            mouse,
            down,
            clip: None,
            clip_stack: vec![],
            xf: vec![],
            groups: vec![],
            input: vec![],
            drag: self.dnd.cur.as_ref().filter(|c| self.panel_of(&c.surface) == Some(i)).map(|c| {
                let mimes = c.offer.as_ref().and_then(|o| self.dnd.offers.get(&crate::dnd::oid(o))).cloned().unwrap_or_default();
                (c.x as f32, c.y as f32, c.accepted.is_some(), mimes)
            }),
            ime_cursor: None,
            ops: vec![],
            areas: vec![],
            text: self.text.clone(),
            images: self.images.clone(),
        };
        let mut draw_err = None;
        let frame = (|| -> mlua::Result<Frame> {
            let ud = self.lua.create_userdata(frame)?;
            let f: Function = self.lua.registry_value(&spec.draw)?;
            if let Err(e) = f.call::<()>(ud.clone()) {
                draw_err = Some(e.to_string());
            }
            ud.take::<Frame>().map(|mut f| {
                f.finish();
                f
            })
        })();
        if let Some(e) = draw_err {
            // a broken draw() runs on every redraw: report each distinct error
            // once, then at most every 10 s with a repeat count
            let p = &mut self.panels[i];
            let now = Instant::now();
            match &mut p.last_error {
                Some((m, t, n)) if *m == e && t.elapsed().as_secs() < 10 => *n += 1,
                last => {
                    let rep = match last {
                        Some((m, _, n)) if *m == e && *n > 0 => format!(" (repeated {n} times)"),
                        _ => String::new(),
                    };
                    eprintln!("oxshell: draw error: {e}{rep}");
                    *last = Some((e, now, 0));
                }
            }
            // keep showing the last good frame rather than a half-drawn one
            if p.prev_geom.0 > 0 {
                p.dirty = false;
                return;
            }
        }
        let frame = match frame {
            Ok(f) => f,
            Err(e) => {
                eprintln!("oxshell: frame error: {e}");
                return;
            }
        };
        self.ime_rect(i, frame.ime_cursor);
        let (pw, ph) = ((w as f32 * scale).round() as u32, (h as f32 * scale).round() as u32);
        // input = "areas": the input region is what takes input this frame (areas + ui:input rects). It rides
        // along with this frame's commit; only an otherwise unchanged frame commits just for it.
        let mut mask_changed = false;
        if self.panels[i].spec.opts.borrow().input_areas {
            let mut rects: Vec<[i32; 4]> = frame
                .areas
                .iter()
                .map(|a| [a.x, a.y, a.w, a.h])
                .chain(frame.input.iter().copied())
                .map(|r| [r[0].floor() as i32, r[1].floor() as i32, r[2].ceil().max(0.0) as i32 + 1, r[3].ceil().max(0.0) as i32 + 1])
                .filter(|r| r[2] > 0 && r[3] > 0)
                .collect();
            rects.sort_unstable();
            rects.dedup();
            if self.panels[i].mask.as_ref() != Some(&rects)
                && let Ok(reg) = Region::new(&self.compositor) {
                    for r in &rects {
                        reg.add(r[0], r[1], r[2], r[3]);
                    }
                    self.panels[i].layer.wl().set_input_region(Some(reg.wl_region()));
                    self.panels[i].mask = Some(rects);
                    mask_changed = true;
                }
        } else if self.panels[i].mask.is_some() && !self.panels[i].spec.opts.borrow().passthrough {
            // switched back to input = "all": the whole surface takes input again
            self.panels[i].layer.wl().set_input_region(None);
            self.panels[i].mask = None;
            mask_changed = true;
        }
        let p = &mut self.panels[i];
        let alpha = (p.spec.opts.borrow().opacity * 255.0).round() as u32;
        let blur_same = blur_want(p, w, h, self.blur_mgr.is_some()) == p.blur.as_ref().map(|(_, r)| r.clone()) && alpha == p.prev_alpha;
        if blur_same && p.prev_geom == (pw, ph, scale) && frame::same_ops(&p.prev_ops, &frame.ops) {
            // nothing visible changed: no rasterize, no commit, no frame
            // callback (idle panels go fully quiet). Handlers may be new
            // closures, so the hit areas are still replaced.
            p.areas = frame.areas;
            p.dirty = false;
            if mask_changed {
                p.layer.wl().commit();   // the new input region, with no new buffer
            }
            return;
        }
        let need = pw as usize * ph as usize * 4;
        let (ipw, iph) = (pw as i32, ph as i32);
        let lazy = p.spec.opts.borrow().lazy;
        let geom_same = p.prev_geom == (pw, ph, scale);
        let bounds = frame::op_bounds(&frame.ops, scale, &mut self.text.borrow_mut(), ipw, iph);
        // what changed since the last committed frame (= what the compositor must repaint)
        let damage = if lazy || !geom_same || alpha != p.prev_alpha {
            frame::Damage::Full
        } else {
            frame::diff(&p.prev_ops, &p.prev_bounds, &frame.ops, &bounds, ipw, iph)
        };
        if damage == frame::Damage::none() && blur_same {
            // ops changed but nothing visible did (e.g. only off-panel or fully
            // clipped ops): same as an identical frame
            p.areas = frame.areas;
            p.prev_ops = frame.ops;
            p.prev_bounds = bounds;
            p.dirty = false;
            if mask_changed {
                p.layer.wl().commit();
            }
            return;
        }
        if !geom_same || lazy {
            // old buffers have the wrong size (or lazy panels keep none);
            // dropping a buffer the compositor still holds only destroys it on release
            p.bufs.clear();
            p.pool = None;
        }
        if lazy {
            // Rarely redrawn (wallpapers): a fresh pool each time, so the old
            // buffer's memory is freed once the compositor releases it instead
            // of the pool growing to hold two full-screen buffers forever.
            p.pool = SlotPool::new(need, &self.shm).ok();
        } else if p.pool.is_none() {
            // room for front + back; SlotPool grows by itself if a third is needed
            p.pool = SlotPool::new(need * 2, &self.shm).ok();
        }
        // a return before the buffer commit must not lose a new input region: forget it so the next draw
        // sets it again
        if mask_changed {
            p.mask = None;
        }
        let Some(pool) = p.pool.as_mut() else { return };
        // Pick a buffer the compositor has released (canvas() is None while it
        // holds one): repaint this frame's damage plus whatever changed since
        // that buffer was last drawn (buffer age).
        let idx = p.bufs.iter().position(|b| b.buf.canvas(pool).is_some());
        let idx = match idx {
            Some(i) => Some(i),
            None if !lazy && p.bufs.len() < 2 => {
                match pool.create_buffer(ipw, iph, ipw * 4, wl_shm::Format::Argb8888) {
                    Ok((buf, _)) => {
                        p.bufs.push(PanelBuf { buf, pending: frame::Damage::Full });
                        Some(p.bufs.len() - 1)
                    }
                    Err(_) => None,
                }
            }
            None if !lazy && p.busy_since.is_none_or(|t| t.elapsed().as_millis() < 300) => {
                // both held: wait for a wl_buffer.release (it wakes the loop and
                // the next flush retries) rather than growing the pool
                p.busy_since.get_or_insert_with(Instant::now);
                return;
            }
            None => None,
        };
        p.busy_since = None;
        let repaint = match idx {
            Some(i) => {
                let mut r = std::mem::replace(&mut p.bufs[i].pending, frame::Damage::none());
                r.add(&damage, ipw, iph);
                r
            }
            None => frame::Damage::Full,
        };
        for (j, b) in p.bufs.iter_mut().enumerate() {
            if Some(j) != idx {
                b.pending.add(&damage, ipw, iph);
            }
        }
        let pool = p.pool.as_mut().unwrap();
        let temp;
        let (buffer, canvas) = match idx {
            Some(i) => (&p.bufs[i].buf, p.bufs[i].buf.canvas(pool).unwrap()),
            None => {
                // lazy panel, or both buffers held for too long: a one-off buffer,
                // dropped after attach (destroyed once the compositor releases it)
                let Ok((buf, canvas)) = pool.create_buffer(ipw, iph, ipw * 4, wl_shm::Format::Argb8888) else {
                    eprintln!("oxshell: shm buffer alloc failed");
                    return;
                };
                temp = buf;
                (&temp, canvas)
            }
        };
        frame::render_with_opacity(&frame, &bounds, canvas, ipw, iph, &repaint, alpha);
        let surf = p.layer.wl();
        match &p.frac {
            Some((_, vp)) => {
                surf.set_buffer_scale(1);
                vp.set_destination(w as i32, h as i32);
            }
            None => surf.set_buffer_scale(p.scale),
        }
        for r in damage.rects(ipw, iph) {
            surf.damage_buffer(r[0], r[1], r[2] - r[0], r[3] - r[1]);
        }
        if self.stats.frames == 0 {
            self.stats.first_frame_ms = crate::START.get().map(|t| t.elapsed().as_millis() as u64).unwrap_or(0);
        }
        self.stats.frames += 1;
        self.stats.bytes_damaged += damage.bytes(ipw, iph);
        let us = t0.elapsed().as_micros() as u64;
        self.stats.draw_us += us;
        self.stats.draw_max_us = self.stats.draw_max_us.max(us);
        if let Some(mut h) = self.lua.app_data_mut::<Host>() {
            h.stats = self.stats;
        }
        surf.frame(&self.qh, FrameCallbackData(surf.clone()));
        // background blur: double-buffered state, goes out with this commit
        let want = blur_want(p, w, h, self.blur_mgr.is_some());
        let have = p.blur.as_ref().map(|(_, r)| r.clone());
        if want != have {
            match (want, self.blur_mgr.as_ref()) {
                (Some(rects), Some(m)) => {
                    let eff = match p.blur.take() {
                        Some((e, _)) => e,
                        None => m.get_background_effect(surf, &self.qh, NoEvents),
                    };
                    if let Ok(reg) = Region::new(&self.compositor) {
                        for r in &rects {
                            reg.add(r[0], r[1], r[2], r[3]);
                        }
                        eff.set_blur_region(Some(reg.wl_region()));
                    }
                    p.blur = Some((eff, rects));
                }
                (None, _) => {
                    if let Some((e, _)) = p.blur.take() {
                        e.set_blur_region(None);
                        e.destroy();
                    }
                }
                (Some(_), None) => {}
            }
        }
        let _ = buffer.attach_to(surf);
        p.layer.commit();
        p.areas = frame.areas;
        // Keeping the ops would be the only thing keeping an uncached image
        // (e.g. a full-screen wallpaper) alive: don't, and give up frame
        // skipping for that panel instead.
        let unique_img = frame.ops.iter().any(|o| matches!(o, frame::Op::Image { img, .. } if Rc::strong_count(img) == 1));
        p.prev_ops = if unique_img { vec![] } else { frame.ops };
        p.prev_bounds = if unique_img { vec![] } else { bounds };
        p.prev_geom = if unique_img { (0, 0, 0.0) } else { (pw, ph, scale) };
        p.prev_alpha = alpha;
        p.dirty = false;
        if p.spec.opts.borrow().lazy {
            trim();
        }
        p.frame_pending = Some(Instant::now());
    }

    fn panel_of(&self, s: &wl_surface::WlSurface) -> Option<usize> {
        self.panels.iter().position(|p| p.layer.wl() == s)
    }

    fn fire_scroll(&mut self, i: usize, dx: f64, dy: f64, notched: bool) {
        let Some((mx, my)) = self.panels[i].mouse else { return };
        let f = self.panels[i]
            .areas
            .iter()
            .rev()
            .filter(|a| a.contains(mx, my))
            .find_map(|a| frame::handler(&self.lua, a, "scroll"));
        if let Some(f) = f {
            self.panels[i].dirty = true;
            let mods = self.mods_table();   // Shift+wheel scrolls sideways in ox.flick
            self.call(&f, (dx, dy, notched, mx, my, mods));
        }
    }

    fn mods_table(&self) -> Option<mlua::Table> {
        let m = self.lua.create_table().ok()?;
        let _ = m.set("ctrl", self.mods.ctrl);
        let _ = m.set("alt", self.mods.alt);
        let _ = m.set("shift", self.mods.shift);
        let _ = m.set("super", self.mods.logo);
        Some(m)
    }

    fn fire(&mut self, i: usize, name: &str, arg: Value) -> bool {
        let count = if name == "click" || name == "background" { self.last_click.map(|c| c.3).unwrap_or(1) } else { 1 };
        let Some((mx, my)) = self.panels[i].mouse else { return false };
        let f = self.panels[i]
            .areas
            .iter()
            .rev()
            .filter(|a| a.contains(mx, my))
            .find_map(|a| frame::handler(&self.lua, a, name));
        if let Some(f) = f {
            // input always redraws the panel it hit (reactive/lazy panels too)
            self.panels[i].dirty = true;
            // click handlers get the keyboard modifiers as a 5th argument (multi-select: Ctrl / Shift click)
            let mods = if name == "click" { self.mods_table() } else { None };
            self.call(&f, (arg, mx, my, count, mods));
            true
        } else {
            false
        }
    }

    pub fn on_msg(&mut self, m: Msg) {
        match m {
            Msg::Ipc(args, reply) => {
                let r = self.ipc(&args);
                let _ = reply.send(r);
            }
            Msg::Callback(id, args) => {
                if let Some((f, a)) = lua::callback_msg(&self.lua, id, &args) {
                    self.call(&f, a);
                }
            }
            Msg::Dropped(cb, data, mime, x, y) => {
                if let Some((f, _)) = lua::callback_msg(&self.lua, cb, &serde_json::Value::Null) {
                    let args = match data {
                        Ok(b) => self.lua.create_string(&b).map(|s| (Value::String(s), mime, x, y)),
                        Err(e) => self.lua.create_string(&e).map(|s| (Value::Nil, String::from_utf8_lossy(s.as_bytes().as_ref()).into_owned(), x, y)),
                    };
                    if let Ok(a) = args {
                        self.call(&f, a);
                    }
                }
            }
            Msg::DndFinish(id) => {
                if let Some(o) = self.dnd.finishing.remove(&id) {
                    o.finish();
                    o.destroy();
                }
                self.dnd.offers.remove(&id);
            }
            Msg::PrunePixmaps(prefix, keep) => self.images.borrow_mut().prune_raw(&prefix, &keep),
            Msg::Pixmap(key, w, h, data) => {
                self.images.borrow_mut().insert_argb(&key, w, h, &data);
                self.dirty_all = true;
            }
            Msg::Event(name, v) => self.emit(&name, v),
            m => {
                if let Some((f, args)) = lua::proc_msg(&self.lua, &m) {
                    self.call(&f, args);
                }
            }
        }
    }

    fn ipc(&mut self, args: &[String]) -> String {
        let (Some(target), fname) = (args.first(), args.get(1).map(|s| s.as_str()).unwrap_or("")) else {
            return "error: usage: msg <target> <function> [args...]".into();
        };
        if target == "shell" {
            return match fname {
                "reload" => {
                    self.reload = true;
                    "ok".into()
                }
                "quit" => {
                    if self.is_locked() {
                        "error: session is locked; unlock first".into()
                    } else {
                        self.exit = true;
                        "ok".into()
                    }
                }
                "ping" => "pong".into(),
                "stats" => {
                    let rss = std::fs::read_to_string("/proc/self/statm")
                        .ok()
                        .and_then(|m| m.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()))
                        .map(|p| p * unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as u64 / 1024);
                    let s = self.stats;
                    serde_json::json!({
                        "frames": s.frames, "bytes_damaged": s.bytes_damaged, "draws": s.draws,
                        "draw_avg_us": s.draw_us.checked_div(s.frames).unwrap_or(0), "draw_max_us": s.draw_max_us, "first_frame_ms": s.first_frame_ms,
                        "rss_kb": rss, "panels": self.panels.len(),
                        "lua_kb": self.lua.used_memory() / 1024,
                    })
                    .to_string()
                }
                "eval" => {
                    let code = args[2..].join(" ");
                    self.dirty_all = true;
                    match self.lua.load(&code).set_name("=eval").eval::<Value>() {
                        Ok(v) => to_reply(&self.lua, v),
                        Err(e) => format!("error: {e}"),
                    }
                }
                _ => "error: shell: reload | quit | ping | stats | eval <lua>".into(),
            };
        }
        let tbl: Option<Table> = self
            .lua
            .app_data_ref::<Host>()
            .and_then(|h| h.ipc.get(target).and_then(|k| self.lua.registry_value(k).ok()));
        let Some(tbl) = tbl else {
            let names: Vec<String> = self.lua.app_data_ref::<Host>().map(|h| h.ipc.keys().cloned().collect()).unwrap_or_default();
            return format!("error: no ipc target '{target}' (have: shell {})", names.join(" "));
        };
        let Ok(Some(f)) = tbl.get::<Option<Function>>(fname) else {
            let fns: Vec<String> = tbl.pairs::<String, Value>().filter_map(|r| r.ok()).map(|(k, _)| k).collect();
            return format!("error: {target} has no function '{fname}' (have: {})", fns.join(" "));
        };
        let rest: Vec<String> = args[2..].to_vec();
        self.dirty_all = true;
        match f.call::<Value>(mlua::Variadic::from_iter(rest)) {
            Ok(v) => to_reply(&self.lua, v),
            Err(e) => format!("error: {e}"),
        }
    }
}

fn positioner(xdg: &XdgShell, o: &crate::lua::PanelOpts) -> Option<XdgPositioner> {
    let pos = XdgPositioner::new(xdg).ok()?;
    pos.set_size(o.width.max(1) as i32, o.height.max(1) as i32);
    pos.set_anchor_rect(o.rect[0], o.rect[1], o.rect[2], o.rect[3]);
    pos.set_anchor(edge_anchor(&o.anchor));
    pos.set_gravity(edge_gravity(&o.gravity));
    pos.set_offset(o.offset.0, o.offset.1);
    pos.set_constraint_adjustment(
        xdg_positioner::ConstraintAdjustment::FlipX
            | xdg_positioner::ConstraintAdjustment::FlipY
            | xdg_positioner::ConstraintAdjustment::SlideX
            | xdg_positioner::ConstraintAdjustment::SlideY,
    );
    Some(pos)
}

/// Blur rects a panel asks for (surface coordinates), None = no blur.
fn blur_want(p: &Panel, w: u32, h: u32, supported: bool) -> Option<Vec<[i32; 4]>> {
    // without ext-background-effect there is nothing to set: wanting blur
    // must not make every frame look "changed"
    if !supported {
        return None;
    }
    p.spec.opts.borrow().blur.clone().map(|r| if r.is_empty() { vec![[0, 0, w as i32, h as i32]] } else { r })
}

fn edge_anchor(s: &str) -> xdg_positioner::Anchor {
    use xdg_positioner::Anchor as A;
    let (t, b, l, r) = (s.contains("top"), s.contains("bottom"), s.contains("left"), s.contains("right"));
    match (t, b, l, r) {
        (true, _, true, _) => A::TopLeft,
        (true, _, _, true) => A::TopRight,
        (_, true, true, _) => A::BottomLeft,
        (_, true, _, true) => A::BottomRight,
        (true, ..) => A::Top,
        (_, true, ..) => A::Bottom,
        (_, _, true, _) => A::Left,
        (_, _, _, true) => A::Right,
        _ => A::None,
    }
}

fn edge_gravity(s: &str) -> xdg_positioner::Gravity {
    use xdg_positioner::Gravity as G;
    let (t, b, l, r) = (s.contains("top"), s.contains("bottom"), s.contains("left"), s.contains("right"));
    match (t, b, l, r) {
        (true, _, true, _) => G::TopLeft,
        (true, _, _, true) => G::TopRight,
        (_, true, true, _) => G::BottomLeft,
        (_, true, _, true) => G::BottomRight,
        (true, ..) => G::Top,
        (_, true, ..) => G::Bottom,
        (_, _, true, _) => G::Left,
        (_, _, _, true) => G::Right,
        _ => G::None,
    }
}

/// Layer-shell forbids a 0 size unless both opposite edges are anchored.
fn valid_size(anchor: Anchor, w: u32, h: u32) -> (u32, u32) {
    let w = if w == 0 && !(anchor.contains(Anchor::LEFT) && anchor.contains(Anchor::RIGHT)) { 1 } else { w };
    let h = if h == 0 && !(anchor.contains(Anchor::TOP) && anchor.contains(Anchor::BOTTOM)) { 1 } else { h };
    (w, h)
}

/// Hand freed heap pages back to the kernel (glibc keeps them otherwise).
pub fn trim() {
    unsafe {
        libc::malloc_trim(0);
    }
}

fn to_reply(lua: &Lua, v: Value) -> String {
    match v {
        Value::Nil => String::new(),
        Value::String(s) => s.to_string_lossy(),
        Value::Table(_) => mlua::LuaSerdeExt::from_value::<serde_json::Value>(lua, v).map(|j| j.to_string()).unwrap_or_default(),
        v => v.to_string().unwrap_or_default(),
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, s: &wl_surface::WlSurface, f: i32) {
        if let Some(i) = self.panel_of(s) {
            self.panels[i].scale = f.max(1);
            self.panels[i].dirty = true;
        }
    }
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, s: &wl_surface::WlSurface, _: u32) {
        if let Some(i) = self.panel_of(s) {
            self.panels[i].frame_pending = None;
        }
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, o: wl_output::WlOutput) {
        self.refresh_outputs();
        self.resync = true;
        if self.lock.is_some() {
            self.add_lock_surface(o.clone());
        }
        let name = self.output_name(&o);
        let specs: Vec<_> = self.specs.values().cloned().collect();
        for s in specs {
            let sel = s.opts.borrow().screen.clone();
            if s.visible.get() && (sel.as_deref() == Some("all") || sel.as_deref() == Some(name.as_str())) {
                self.create_panel(&s, Some(o.clone()));
            }
        }
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.refresh_outputs();
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, o: wl_output::WlOutput) {
        let name = self.output_name(&o);
        self.remove_panels(|p| matches!(p.layer, Surf::Layer(_) | Surf::Lock(_)) && !p.output_name.is_empty() && p.output_name == name);
        self.refresh_outputs();
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        self.remove_panels(|p| p.layer.layer() == Some(layer));
        self.resync = true;
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface, c: LayerSurfaceConfigure, _: u32) {
        if let Some(p) = self.panels.iter_mut().find(|p| p.layer.layer() == Some(layer)) {
            let o = p.spec.opts.borrow();
            p.w = if c.new_size.0 > 0 { c.new_size.0 } else { o.width.max(1) };
            p.h = if c.new_size.1 > 0 { c.new_size.1 } else { o.height.max(1) };
            p.configured = true;
            p.dirty = true;
            p.frame_pending = None;
            // always answer a configure with a commit: forget the last frame so
            // the next draw is neither skipped nor partial
            p.prev_geom = (0, 0, 0.0);
        }
    }
}

impl App {
    fn ime_panel(&self) -> Option<usize> {
        let s = self.ime.surface.as_ref()?;
        let i = self.panel_of(s)?;
        self.panels[i].spec.on_ime.borrow().is_some().then_some(i)
    }

    /// Keyboard focus entered a surface: enable the IME there if its panel
    /// has an `ime` handler.
    pub fn ime_enter(&mut self, surface: wl_surface::WlSurface) {
        self.ime.surface = Some(surface);
        self.ime.rect = None;
        if self.ime_panel().is_some()
            && let Some(ti) = self.ime.ti.as_ref() {
                ti.enable();
                ti.set_content_type(ContentHint::None, ContentPurpose::Normal);
                ti.commit();
                self.ime.commits += 1;
            }
    }

    pub fn ime_leave(&mut self) {
        if self.ime_panel().is_some()
            && let Some(ti) = self.ime.ti.as_ref() {
                ti.disable();
                ti.commit();
                self.ime.commits += 1;
            }
        self.ime.surface = None;
        self.ime.pending = Default::default();
    }

    /// Apply one `done`: hand preedit / commit / delete to the panel's `ime`.
    pub fn ime_done(&mut self, _serial: u32) {
        let p = std::mem::take(&mut self.ime.pending);
        let Some(i) = self.ime_panel() else { return };
        let f: Option<Function> = self.panels[i].spec.on_ime.borrow().as_ref().and_then(|k| self.lua.registry_value(k).ok());
        let Some(f) = f else { return };
        let Ok(t) = self.lua.create_table() else { return };
        if let Some(c) = &p.commit {
            let _ = t.set("commit", c.as_str());
        }
        match &p.preedit {
            Some((text, b, e)) => {
                let _ = t.set("preedit", text.as_str());
                let _ = t.set("preedit_cursor", vec![*b, *e]);
            }
            None => {
                let _ = t.set("preedit", "");
            }
        }
        if let Some((b, a)) = p.delete {
            let _ = t.set("delete_before", b);
            let _ = t.set("delete_after", a);
        }
        self.panels[i].dirty = true;
        self.call(&f, t);
    }

    /// After a draw: tell the IME where the text cursor is (once it changes).
    fn ime_rect(&mut self, i: usize, r: Option<[f32; 4]>) {
        let Some(r) = r else { return };
        if self.ime.surface.as_ref() != Some(self.panels[i].layer.wl()) {
            return;
        }
        let r = [r[0].round() as i32, r[1].round() as i32, r[2].round().max(1.0) as i32, r[3].round().max(1.0) as i32];
        if self.ime.rect == Some(r) {
            return;
        }
        self.ime.rect = Some(r);
        if let Some(ti) = self.ime.ti.as_ref() {
            ti.set_cursor_rectangle(r[0], r[1], r[2], r[3]);
            ti.commit();
            self.ime.commits += 1;
        }
    }

    fn screenshot(&mut self, cb: u64, output: Option<String>, key: String, scale: f32, blur: u32, region: Option<[i32; 4]>) {
        let fail = |app: &App, e: &str| {
            if let Some(tx) = app.lua.app_data_ref::<Host>().map(|h| h.tx.clone()) {
                let _ = tx.send(Msg::Callback(cb, serde_json::json!([null, e])));
            }
        };
        let Some(mgr) = self.screencopy.as_ref() else { return fail(self, "compositor has no wlr-screencopy") };
        let out = self.output_state.outputs().find(|o| output.as_deref().is_none_or(|n| self.output_name(o) == n));
        let Some(out) = out else { return fail(self, "no such output") };
        let id = self.next_capture;
        self.next_capture += 1;
        let transform = self.output_state.info(&out).map(|i| i.transform).unwrap_or(wl_output::Transform::Normal);
        let frame = match region {
            // logical coordinates within the output
            Some([x, y, w, h]) => mgr.capture_output_region(0, &out, x, y, w, h, &self.qh, crate::screencopy::FrameData(id)),
            None => mgr.capture_output(0, &out, &self.qh, crate::screencopy::FrameData(id)),
        };
        self.captures.push(crate::screencopy::Capture {
            id, cb, key, scale, blur, frame, fmt: None, y_invert: false, transform, pool: None, buffer: None,
        });
    }

    pub fn capture(&mut self, id: u64) -> Option<&mut crate::screencopy::Capture> {
        self.captures.iter_mut().find(|c| c.id == id)
    }

    /// The compositor described the buffer: allocate it and ask for the copy.
    pub fn capture_copy(&mut self, id: u64) {
        let shm = &self.shm;
        let Some(c) = self.captures.iter_mut().find(|c| c.id == id) else { return };
        if c.buffer.is_some() {
            return;
        }
        // no ARGB/XRGB8888 shm offer (or no memory): fail instead of waiting
        // forever for a ready/failed that never comes
        let Some((fmt, w, h, stride)) = c.fmt else { return self.capture_done(id, false) };
        let Ok(mut pool) = RawPool::new((stride * h) as usize, shm) else { return self.capture_done(id, false) };
        let buf = pool.create_buffer(0, w as i32, h as i32, stride as i32, fmt, NoEvents, &self.qh);
        c.frame.copy(&buf);
        c.pool = Some(pool);
        c.buffer = Some(buf);
    }

    pub fn capture_done(&mut self, id: u64, ok: bool) {
        let Some(i) = self.captures.iter().position(|c| c.id == id) else { return };
        let mut c = self.captures.remove(i);
        let cb = c.cb;
        c.frame.destroy();
        let tx = self.lua.app_data_ref::<Host>().map(|h| h.tx.clone());
        let mut result = Err("capture failed".to_string());
        if ok
            && let (Some((fmt, w, h, stride)), Some(pool)) = (c.fmt, c.pool.as_mut()) {
                {
                    let data: &[u8] = &pool.mmap()[..];
                    let opaque = fmt == wl_shm::Format::Xrgb8888;
                    if let Some(pm) = crate::screencopy::to_pixmap(data, w, h, stride, opaque, c.y_invert, c.scale) {
                        let mut pm = crate::screencopy::apply_transform(pm, c.transform);
                        crate::screencopy::blur(&mut pm, c.blur);
                        if let Ok(p) = std::env::var("OXSHELL_DEBUG_SCREENCOPY")
                            && p.ends_with(".png") {
                                let _ = pm.save_png(&p);
                            }
                        self.images.borrow_mut().insert_pixmap(&c.key, pm);
                        result = Ok(c.key.clone());
                    }
                }
            }
        if let Some(b) = c.buffer.take() {
            b.destroy();
        }
        drop(c);
        trim();
        if let Some(tx) = tx {
            let args = match result {
                Ok(k) => serde_json::json!([k, null]),
                Err(e) => serde_json::json!([null, e]),
            };
            let _ = tx.send(Msg::Callback(cb, args));
        }
    }

    /// The topmost area under (x, y) of panel i with a `drop` handler: (handler, accepted mime types).
    fn dnd_area(&self, i: usize, x: f32, y: f32) -> Option<(Function, Vec<String>)> {
        for a in self.panels[i].areas.iter().rev() {
            if !a.contains(x, y) {
                continue;
            }
            let Ok(t) = self.lua.registry_value::<Table>(&a.handlers) else { continue };
            let Ok(Some(f)) = t.get::<Option<Function>>("drop") else { continue };
            let mimes = t.get::<Option<Vec<String>>>("drop_mimes").ok().flatten().unwrap_or_else(|| {
                ["text/uri-list", "text/plain;charset=utf-8", "text/plain", "UTF8_STRING"].iter().map(|s| s.to_string()).collect()
            });
            return Some((f, mimes));
        }
        None
    }

    /// Re-evaluate the drag over our surface: accept the first mime the area under the pointer wants.
    fn dnd_update(&mut self) {
        let Some(cur) = self.dnd.cur.as_ref() else { return };
        let Some(i) = self.panel_of(&cur.surface) else { return };
        let have = cur.offer.as_ref().and_then(|o| self.dnd.offers.get(&crate::dnd::oid(o))).cloned().unwrap_or_default();
        let want = self.dnd_area(i, cur.x as f32, cur.y as f32).and_then(|(_, m)| m.into_iter().find(|m| have.contains(m)));
        let cur = self.dnd.cur.as_mut().unwrap();
        if let Some(o) = cur.offer.as_ref() {
            o.accept(cur.serial, want.clone());
            use smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction;
            if want.is_some() {
                o.set_actions(DndAction::Copy | DndAction::Move, DndAction::Copy);
            } else {
                o.set_actions(DndAction::empty(), DndAction::empty());
            }
        }
        cur.accepted = want;
        self.panels[i].dirty = true;   // ui:drag() highlights follow the pointer
    }

    pub fn dnd_enter(&mut self, serial: u32, surface: wl_surface::WlSurface, x: f64, y: f64, offer: Option<WlDataOffer>) {
        if let Some(old) = self.dnd.cur.take()
            && let Some(o) = old.offer {
                self.dnd.offers.remove(&crate::dnd::oid(&o));
                o.destroy();
            }
        self.dnd.cur = Some(crate::dnd::Drag { offer, surface, x, y, serial, accepted: None });
        self.dnd_update();
    }

    pub fn dnd_motion(&mut self, x: f64, y: f64) {
        if let Some(c) = self.dnd.cur.as_mut() {
            c.x = x;
            c.y = y;
        }
        self.dnd_update();
    }

    pub fn dnd_leave(&mut self) {
        if let Some(c) = self.dnd.cur.take() {
            if let Some(i) = self.panel_of(&c.surface) {
                self.panels[i].dirty = true;
            }
            if let Some(o) = c.offer {
                self.dnd.offers.remove(&crate::dnd::oid(&o));
                o.destroy();
            }
        }
    }

    pub fn dnd_drop(&mut self) {
        let Some(mut c) = self.dnd.cur.take() else { return };
        let Some(offer) = c.offer.take() else { return };
        let id = crate::dnd::oid(&offer);
        let discard = |app: &mut App, offer: WlDataOffer| {
            app.dnd.offers.remove(&id);
            offer.destroy();
        };
        let (Some(i), Some(mime)) = (self.panel_of(&c.surface), c.accepted.clone()) else { return discard(self, offer) };
        self.panels[i].dirty = true;
        let Some((f, _)) = self.dnd_area(i, c.x as f32, c.y as f32) else { return discard(self, offer) };
        let Some(tx) = self.lua.app_data_ref::<Host>().map(|h| h.tx.clone()) else { return discard(self, offer) };
        let Ok(cb) = lua::register_callback(&self.lua, Some(f), false) else { return discard(self, offer) };
        let mut fds = [0i32; 2];
        // SAFETY: plain pipe creation; both ends are owned right below
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            lua::forget_callback(&self.lua, cb);
            return discard(self, offer);
        }
        use std::os::fd::{AsFd, FromRawFd, OwnedFd};
        let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        offer.receive(mime.clone(), w.as_fd());
        drop(w);
        self.dnd.finishing.insert(id, offer);
        let (x, y) = (c.x, c.y);
        let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
            // raw bytes: images and other binary types arrive intact
            let _ = tx.send(Msg::Dropped(cb, crate::clipboard::read_all(r), mime, x, y));
            let _ = tx.send(Msg::DndFinish(id));
        });
    }

    fn dnd_start(&mut self, data: Vec<(String, Vec<u8>)>, cb: Option<u64>) {
        let fail = |app: &App, why: &str| {
            if let (Some(cb), Some(tx)) = (cb, app.lua.app_data_ref::<Host>().map(|h| h.tx.clone())) {
                let _ = tx.send(Msg::Callback(cb, serde_json::json!([false, why])));
            }
        };
        let (Some(mgr), Some(dev), Some(surf), Some(serial)) =
            (self.dnd.mgr.as_ref(), self.dnd.dev.as_ref(), self.last_input.clone(), self.last_serial)
        else {
            return fail(self, "no drag source available (needs wl_data_device and a pointer press)");
        };
        if data.is_empty() {
            return fail(self, "nothing to drag");
        }
        // one drag per press: a `drag` handler may call ox.drag on several motion events before the
        // command queue runs; only the first starts a drag (the pointer grab ends with it)
        if self.grab.is_none() {
            return fail(self, "a drag is already running for this press");
        }
        if let Some(old) = self.dnd.src.take() {
            old.src.destroy();
        }
        let src = mgr.create_data_source(&self.qh, crate::dnd::SrcData);
        for (m, _) in &data {
            src.offer(m.clone());
        }
        use smithay_client_toolkit::reexports::client::protocol::wl_data_device_manager::DndAction;
        src.set_actions(DndAction::Copy | DndAction::Move);
        dev.start_drag(Some(&src), &surf, None, serial);
        // the compositor owns the pointer now: our own drag handlers end here (release runs)
        self.end_grab(None);
        self.dnd.src = Some(crate::dnd::Source { src, data: std::sync::Arc::new(data.into_iter().collect()), cb, action: "none" });
    }

    pub fn dnd_source_done(&mut self, src: &smithay_client_toolkit::reexports::client::protocol::wl_data_source::WlDataSource, ok: bool) {
        if self.dnd.src.as_ref().is_some_and(|s| &s.src == src)
            && let Some(s) = self.dnd.src.take()
            && let (Some(cb), Some(tx)) = (s.cb, self.lua.app_data_ref::<Host>().map(|h| h.tx.clone()))
        {
            let _ = tx.send(Msg::Callback(cb, serde_json::json!([ok, if ok { s.action } else { "none" }])));
        }
        src.destroy();
    }

    fn ensure_clip(&mut self) {
        if self.clip.dev.is_none()
            && let (Some(m), Some(seat)) = (self.clip.mgr.as_ref(), self.seat.as_ref()) {
                self.clip.dev = Some(m.get_data_device(seat, &self.qh, crate::clipboard::DevData));
            }
    }

    pub fn clipboard_changed(&mut self, primary: bool) {
        if self.clip.watching {
            let mimes = self.clip.mimes(primary);
            self.emit("clipboard", serde_json::json!({ "primary": primary, "mimes": mimes }));
        }
    }

    /// Report ext-workspace state to Lua (if it asked) after `done`.
    pub fn workspaces_changed(&mut self) {
        let ws = &self.workspaces;
        let mut list: Vec<(Vec<u32>, String, serde_json::Value)> = ws
            .list
            .iter()
            .map(|w| {
                let outs: Vec<String> = w
                    .group
                    .and_then(|g| ws.groups.iter().find(|x| x.id == g))
                    .map(|g| g.outputs.iter().map(|o| self.output_name(o)).collect())
                    .unwrap_or_default();
                (
                    w.coords.clone(),
                    w.name.clone(),
                    serde_json::json!({
                        "id": w.id, "wid": w.wid, "name": w.name, "coords": w.coords,
                        "active": w.state & 1 != 0, "urgent": w.state & 2 != 0, "hidden": w.state & 4 != 0,
                        "outputs": outs,
                    }),
                )
            })
            .collect();
        // compositor order: by coordinates, then name
        list.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let list: Vec<serde_json::Value> = list.into_iter().map(|x| x.2).collect();
        let watching = match self.lua.app_data_mut::<Host>() {
            Some(mut h) => {
                h.workspaces = serde_json::Value::Array(list.clone());
                h.watch_workspaces
            }
            None => false,
        };
        if watching {
            self.emit("workspaces", serde_json::Value::Array(list));
        }
    }

    /// Report the toplevel list to Lua (if it asked) after a `done` / close.
    pub fn toplevels_changed(&mut self) {
        let list: Vec<serde_json::Value> = self
            .toplevels
            .list
            .iter()
            .filter(|t| t.ready)
            .map(|t| {
                serde_json::json!({
                    "id": t.id, "title": t.title, "app_id": t.app_id,
                    "activated": t.activated, "maximized": t.maximized,
                    "minimized": t.minimized, "fullscreen": t.fullscreen,
                    "outputs": t.outputs.iter().map(|o| self.output_name(o)).collect::<Vec<_>>(),
                    "parent": t.parent,
                })
            })
            .collect();
        let watching = match self.lua.app_data_mut::<Host>() {
            Some(mut h) => {
                h.toplevels = serde_json::Value::Array(list.clone());
                h.watch_toplevels
            }
            None => false,
        };
        if watching {
            self.emit("toplevels", serde_json::Value::Array(list));
        }
    }

    fn toplevel_action(&mut self, id: u64, action: &str) {
        let seat = self.seat.clone();
        let Some(t) = self.toplevels.get(id) else { return };
        let Some(h) = t.handle.as_ref() else { return };
        match action {
            "activate" | "focus" => {
                if let Some(seat) = seat.as_ref() {
                    h.activate(seat);
                }
            }
            "close" => h.close(),
            "minimize" => h.set_minimized(),
            "unminimize" => h.unset_minimized(),
            "maximize" => h.set_maximized(),
            "unmaximize" => h.unset_maximized(),
            "fullscreen" => h.set_fullscreen(None),
            "unfullscreen" => h.unset_fullscreen(),
            other => eprintln!("oxshell: ox.toplevel: unknown action '{other}'"),
        }
    }

    pub fn idle_event(&mut self, id: u64, which: &str) {
        let f: Option<Function> = self.lua.app_data_ref::<Host>().and_then(|h| {
            let t: Table = self.lua.registry_value(h.idle_handlers.get(&id)?).ok()?;
            t.get::<Option<Function>>(which).ok().flatten()
        });
        if let Some(f) = f {
            self.call(&f, ());
        }
    }

    /// Pointer cursor: "pointer" (hand) over areas with click/drag handlers or
    /// the area's own `cursor = "text" | "pointer" | "default" | ...`.
    fn update_cursor(&mut self, i: usize) {
        let Some(mgr) = self.cursor_mgr.as_ref() else { return };
        let Some(ptr) = self.pointer.as_ref() else { return };
        let dev = self.cursor_dev.get_or_insert_with(|| mgr.get_pointer(ptr, &self.qh, NoEvents)).clone();
        let shape = match self.panels[i].mouse {
            None => CursorShape::Default,
            Some((mx, my)) => {
                let t = self.panels[i]
                    .areas
                    .iter()
                    .rev()
                    .filter(|a| a.contains(mx, my))
                    .filter_map(|a| self.lua.registry_value::<Table>(&a.handlers).ok())
                    .find(|t| ["click", "drag", "cursor"].iter().any(|k| t.contains_key(*k).unwrap_or(false)));
                match t {
                    None => CursorShape::Default,
                    Some(t) => match t.get::<Option<String>>("cursor").ok().flatten().as_deref() {
                        Some("text") => CursorShape::Text,
                        Some("default") => CursorShape::Default,
                        Some("grab") => CursorShape::Grab,
                        Some("move") => CursorShape::Move,
                        Some("crosshair") => CursorShape::Crosshair,
                        Some("not-allowed") => CursorShape::NotAllowed,
                        Some("ew-resize") => CursorShape::EwResize,
                        Some("ns-resize") => CursorShape::NsResize,
                        _ => CursorShape::Pointer,
                    },
                }
            }
        };
        if self.cursor.0 != Some(shape) {
            dev.set_shape(self.cursor.1, shape);
            self.cursor.0 = Some(shape);
        }
    }

    fn closed_by_compositor(&mut self, s: &wl_surface::WlSurface) {
        let Some(i) = self.panel_of(s) else { return };
        let spec = self.panels[i].spec.clone();
        spec.visible.set(false);
        let id = spec.id;
        self.sync_spec(id);
        let f: Option<Function> = spec.on_close.borrow().as_ref().and_then(|k| self.lua.registry_value(k).ok());
        if let Some(f) = f {
            self.call(&f, ());
        }
    }
}

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, w: &Window) {
        // close() decides; without one the window is hidden (p:show() reopens it)
        let Some(i) = self.panel_of(w.wl_surface()) else { return };
        let spec = self.panels[i].spec.clone();
        let f: Option<Function> = spec.on_close.borrow().as_ref().and_then(|k| self.lua.registry_value(k).ok());
        match f {
            Some(f) => {
                self.call(&f, ());
            }
            None => {
                spec.visible.set(false);
                self.sync_spec(spec.id);
            }
        }
    }
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, w: &Window, c: WindowConfigure, _: u32) {
        if let Some(p) = self.panels.iter_mut().find(|p| p.layer.wl() == w.wl_surface()) {
            let o = p.spec.opts.borrow();
            p.w = c.new_size.0.map(|v| v.get()).unwrap_or(if p.configured { p.w } else { o.width.max(1) });
            p.h = c.new_size.1.map(|v| v.get()).unwrap_or(if p.configured { p.h } else { o.height.max(1) });
            drop(o);
            p.configured = true;
            p.dirty = true;
            p.frame_pending = None;
            p.prev_geom = (0, 0, 0.0);
        }
    }
}

impl PopupHandler for App {
    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &Popup, c: PopupConfigure) {
        if let Some(p) = self.panels.iter_mut().find(|p| p.layer.wl() == popup.wl_surface()) {
            p.w = c.width.max(1) as u32;
            p.h = c.height.max(1) as u32;
            p.configured = true;
            p.dirty = true;
            p.frame_pending = None;
            p.prev_geom = (0, 0, 0.0);
        }
    }
    fn done(&mut self, _: &Connection, _: &QueueHandle<Self>, popup: &Popup) {
        let s = popup.wl_surface().clone();
        self.closed_by_compositor(&s);
    }
}

impl SessionLockHandler for App {
    fn locked(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        let outs: Vec<_> = self.output_state.outputs().collect();
        for o in outs {
            self.add_lock_surface(o);
        }
        self.emit("locked", serde_json::Value::Null);
        if self.unlock_pending {
            self.do_unlock();
        }
    }
    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        // compositor refused (another locker active) or ended the lock
        let was_locked = self.panels.iter().any(|p| matches!(p.layer, Surf::Lock(_)));
        self.lock = None;
        self.lock_spec = None;
        self.unlock_pending = false;
        self.panels.retain(|p| !matches!(p.layer, Surf::Lock(_)));
        self.emit(if was_locked { "unlocked" } else { "lock-failed" }, serde_json::Value::Null);
    }
    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: SessionLockSurface,
        c: SessionLockSurfaceConfigure,
        _: u32,
    ) {
        if let Some(p) = self.panels.iter_mut().find(|p| p.layer.wl() == surface.wl_surface()) {
            p.w = c.new_size.0.max(1);
            p.h = c.new_size.1.max(1);
            p.configured = true;
            p.dirty = true;
            p.frame_pending = None;
            // always answer a configure with a commit: forget the last frame so
            // the next draw is neither skipped nor partial
            p.prev_geom = (0, 0, 0.0);
        }
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, cap: Capability) {
        if self.seat.is_none() {
            self.seat = Some(seat.clone());
            // the clipboard device needs a roundtrip before it knows the
            // current selection: create it up front, not on first use
            self.ensure_clip();
            if let Some(m) = self.dnd.mgr.as_ref() {
                self.dnd.dev = Some(m.get_data_device(&seat, qh, crate::dnd::DevData));
            }
            if let Some(m) = self.ti_mgr.as_ref() {
                self.ime.ti = Some(m.get_text_input(&seat, qh, crate::extras::TiData));
            }
        }
        if cap == Capability::Keyboard && self.keyboard.is_none() {
            self.keyboard = self
                .seat_state
                .get_keyboard_with_repeat(
                    qh,
                    &seat,
                    None,
                    self.loop_handle.clone(),
                    Box::new(|app: &mut App, _, ev| app.key(ev)),
                )
                .ok();
        }
        if cap == Capability::Touch && self.touch.is_none() {
            self.touch = self.seat_state.get_touch(qh, &seat).ok();
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seat_state.get_pointer(qh, &seat).ok();
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, cap: Capability) {
        if cap == Capability::Keyboard
            && let Some(k) = self.keyboard.take() {
                k.release();
            }
        if cap == Capability::Touch {
            if let Some(t) = self.touch.take() {
                t.release();
            }
            self.touch_primary = None;
        }
        if cap == Capability::Pointer {
            // the cursor-shape device belongs to the old pointer
            if let Some(d) = self.cursor_dev.take() {
                d.destroy();
            }
            self.cursor = (None, 0);
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        s: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        self.kb_focus = Some(s.clone());
    }
    fn leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: &wl_surface::WlSurface, _: u32) {
        self.kb_focus = None;
    }
    fn press_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, serial: u32, ev: KeyEvent) {
        self.last_serial = Some(serial);
        self.key(ev);
    }
    fn repeat_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        self.key(ev);
    }
    fn release_key(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_keyboard::WlKeyboard, _: u32, ev: KeyEvent) {
        let Some(s) = self.kb_focus.clone() else { return };
        let Some(i) = self.panel_of(&s) else { return };
        let f: Option<Function> =
            self.panels[i].spec.on_key_up.borrow().as_ref().and_then(|k| self.lua.registry_value(k).ok());
        let Some(f) = f else { return };
        self.panels[i].dirty = true;
        let name = ev.keysym.name().map(|n| n.trim_start_matches("XK_").to_string()).unwrap_or_default();
        let mods = self.lua.create_table().ok();
        if let Some(m) = &mods {
            let _ = m.set("ctrl", self.mods.ctrl);
            let _ = m.set("alt", self.mods.alt);
            let _ = m.set("shift", self.mods.shift);
            let _ = m.set("super", self.mods.logo);
        }
        self.call(&f, (name, mods));
    }
    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        m: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.mods = m;
    }
}

impl App {
    fn key(&mut self, ev: KeyEvent) {
        let Some(s) = self.kb_focus.clone() else { return };
        let Some(i) = self.panel_of(&s) else { return };
        let f: Option<Function> =
            self.panels[i].spec.on_key.borrow().as_ref().and_then(|k| self.lua.registry_value(k).ok());
        let Some(f) = f else { return };
        self.panels[i].dirty = true;
        let name = ev.keysym.name().map(|n| n.trim_start_matches("XK_").to_string()).unwrap_or_default();
        let text = ev.utf8.clone().filter(|t| !t.chars().any(|c| c.is_control()));
        let mods = self.lua.create_table().ok();
        if let Some(m) = &mods {
            let _ = m.set("ctrl", self.mods.ctrl);
            let _ = m.set("alt", self.mods.alt);
            let _ = m.set("shift", self.mods.shift);
            let _ = m.set("super", self.mods.logo);
        }
        self.call(&f, (name, text, mods));
    }
}

impl App {
    fn end_grab(&mut self, pos: Option<(f32, f32)>) {
        if let Some((_, t)) = self.grab.take()
            && let Ok(Some(f)) = t.get::<Option<Function>>("release") {
                let (x, y) = pos.unzip();
                self.call(&f, (x, y));
            }
    }
}

impl PointerHandler for App {
    fn pointer_frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_pointer::WlPointer, events: &[PointerEvent]) {
        for ev in events {
            let Some(i) = self.panel_of(&ev.surface) else { continue };
            let pos = (ev.position.0 as f32, ev.position.1 as f32);
            match ev.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    if let PointerEventKind::Enter { serial } = ev.kind {
                        self.cursor = (None, serial);
                    }
                    self.panels[i].mouse = Some(pos);
                    self.panels[i].dirty = true;
                    self.update_cursor(i);
                    let drag = match &self.grab {
                        Some((s, t)) if *s == ev.surface => t.get::<Option<Function>>("drag").ok().flatten(),
                        _ => None,
                    };
                    if let Some(f) = drag {
                        self.call(&f, (pos.0, pos.1));
                    }
                }
                PointerEventKind::Leave { .. } => {
                    // the compositor keeps an implicit grab while a button is
                    // held, so leave usually means the button is up or the
                    // surface went away: end any drag
                    self.panels[i].mouse = None;
                    self.panels[i].down = false;
                    self.panels[i].dirty = true;
                    self.end_grab(None);
                }
                PointerEventKind::Release { button, .. } => {
                    if button == 0x110 {
                        self.panels[i].down = false;
                        self.panels[i].dirty = true;
                        self.end_grab(Some(pos));
                    }
                }
                PointerEventKind::Press { button, serial, .. } => {
                    self.last_serial = Some(serial);
                    // same button, within 400 ms and 5 px: count up (double/triple click)
                    let n = match self.last_click {
                        Some((b, t, (px, py), n))
                            if b == button && t.elapsed().as_millis() < 400 && (px - pos.0).abs() < 5.0 && (py - pos.1).abs() < 5.0 =>
                        {
                            n + 1
                        }
                        _ => 1,
                    };
                    self.last_click = Some((button, Instant::now(), pos, n));
                    self.last_input = Some(ev.surface.clone());
                    self.panels[i].mouse = Some(pos);
                    if button == 0x110 {
                        self.panels[i].down = true;
                        self.panels[i].dirty = true;
                        // topmost area under the pointer with a drag handler
                        let t = self.panels[i]
                            .areas
                            .iter()
                            .rev()
                            .filter(|a| a.contains(pos.0, pos.1))
                            .filter_map(|a| self.lua.registry_value::<Table>(&a.handlers).ok())
                            .find(|t| t.contains_key("drag").unwrap_or(false));
                        if let Some(t) = t {
                            if let Ok(f) = t.get::<Function>("drag") {
                                self.call(&f, (pos.0, pos.1));
                            }
                            self.grab = Some((ev.surface.clone(), t));
                        }
                    }
                    let b = match button {
                        0x110 => "left",
                        0x111 => "right",
                        0x112 => "middle",
                        0x113 => "back",
                        0x114 => "forward",
                        _ => "other",
                    };
                    let v = Value::String(self.lua.create_string(b).unwrap());
                    if !self.fire(i, "click", v) {
                        // clicks on empty space of a keyboard panel: let Lua close it
                        let v = Value::String(self.lua.create_string(b).unwrap());
                        self.fire(i, "background", v);
                    }
                }
                PointerEventKind::Axis { vertical, horizontal, .. } => {
                    let steps = |a: &smithay_client_toolkit::seat::pointer::AxisScroll| {
                        if a.value120 != 0 {
                            a.value120 as f64 / 120.0
                        } else if a.discrete != 0 {
                            a.discrete as f64
                        } else {
                            a.absolute / 15.0
                        }
                    };
                    // `scroll` handlers get the raw distance: pixels from touchpads,
                    // or notches (notched = true) from wheels
                    let notched = vertical.value120 != 0 || vertical.discrete != 0 || horizontal.value120 != 0 || horizontal.discrete != 0;
                    let (dx, dy) = if notched { (steps(&horizontal), steps(&vertical)) } else { (horizontal.absolute, vertical.absolute) };
                    if dx != 0.0 || dy != 0.0 {
                        self.fire_scroll(i, dx, dy, notched);
                    }
                    self.scroll_acc += steps(&vertical);
                    self.hscroll_acc += steps(&horizontal);
                    while self.scroll_acc.abs() >= 1.0 {
                        let dir = if self.scroll_acc > 0.0 { "down" } else { "up" };
                        self.scroll_acc -= self.scroll_acc.signum();
                        let v = Value::String(self.lua.create_string(dir).unwrap());
                        self.fire(i, "wheel", v);
                    }
                    while self.hscroll_acc.abs() >= 1.0 {
                        let dir = if self.hscroll_acc > 0.0 { "right" } else { "left" };
                        self.hscroll_acc -= self.hscroll_acc.signum();
                        let v = Value::String(self.lua.create_string(dir).unwrap());
                        self.fire(i, "wheel", v);
                    }
                }
            }
        }
    }
}

// Touch: the first finger acts like a left-button pointer (tap = click,
// moving = drag); other fingers are ignored.
impl smithay_client_toolkit::seat::touch::TouchHandler for App {
    fn down(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &smithay_client_toolkit::reexports::client::protocol::wl_touch::WlTouch,
        serial: u32,
        _: u32,
        surface: wl_surface::WlSurface,
        id: i32,
        position: (f64, f64),
    ) {
        if self.touch_primary.is_some() {
            return;
        }
        let Some(i) = self.panel_of(&surface) else { return };
        let pos = (position.0 as f32, position.1 as f32);
        self.touch_primary = Some((id, surface.clone(), pos));
        self.last_serial = Some(serial);
        self.last_input = Some(surface.clone());
        self.last_click = Some((0x110, Instant::now(), pos, 1));
        self.panels[i].mouse = Some(pos);
        self.panels[i].down = true;
        self.panels[i].dirty = true;
        let t = self.panels[i]
            .areas
            .iter()
            .rev()
            .filter(|a| a.contains(pos.0, pos.1))
            .filter_map(|a| self.lua.registry_value::<Table>(&a.handlers).ok())
            .find(|t| t.contains_key("drag").unwrap_or(false));
        if let Some(t) = t {
            if let Ok(f) = t.get::<Function>("drag") {
                self.call(&f, (pos.0, pos.1));
            }
            self.grab = Some((surface.clone(), t));
        }
        let v = Value::String(self.lua.create_string("left").unwrap());
        if !self.fire(i, "click", v) {
            let v = Value::String(self.lua.create_string("left").unwrap());
            self.fire(i, "background", v);
        }
    }

    fn up(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &smithay_client_toolkit::reexports::client::protocol::wl_touch::WlTouch, _: u32, _: u32, id: i32) {
        let Some((tid, surface, pos)) = self.touch_primary.clone() else { return };
        if tid != id {
            return;
        }
        self.touch_primary = None;
        self.end_grab(Some(pos));
        if let Some(i) = self.panel_of(&surface) {
            self.panels[i].down = false;
            self.panels[i].mouse = None; // no hover after the finger lifts
            self.panels[i].dirty = true;
        }
    }

    fn motion(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &smithay_client_toolkit::reexports::client::protocol::wl_touch::WlTouch, _: u32, id: i32, position: (f64, f64)) {
        let Some((tid, surface, _)) = self.touch_primary.clone() else { return };
        if tid != id {
            return;
        }
        let pos = (position.0 as f32, position.1 as f32);
        self.touch_primary = Some((tid, surface.clone(), pos));
        if let Some(i) = self.panel_of(&surface) {
            self.panels[i].mouse = Some(pos);
            self.panels[i].dirty = true;
        }
        let drag = match &self.grab {
            Some((s, t)) if *s == surface => t.get::<Option<Function>>("drag").ok().flatten(),
            _ => None,
        };
        if let Some(f) = drag {
            self.call(&f, (pos.0, pos.1));
        }
    }

    fn shape(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &smithay_client_toolkit::reexports::client::protocol::wl_touch::WlTouch, _: i32, _: f64, _: f64) {}
    fn orientation(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &smithay_client_toolkit::reexports::client::protocol::wl_touch::WlTouch, _: i32, _: f64) {}

    fn cancel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &smithay_client_toolkit::reexports::client::protocol::wl_touch::WlTouch) {
        if let Some((_, surface, _)) = self.touch_primary.take() {
            self.end_grab(None);
            if let Some(i) = self.panel_of(&surface) {
                self.panels[i].down = false;
                self.panels[i].mouse = None;
                self.panels[i].dirty = true;
            }
        }
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_registry!(App);

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

smithay_client_toolkit::delegate_dispatch2!(App);
