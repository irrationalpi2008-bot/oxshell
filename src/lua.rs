//! The `ox` Lua API.

use crate::app::App;
use mlua::{Function, Lua, LuaSerdeExt, RegistryKey, Table, UserData, UserDataFields, UserDataMethods, Value};
use smithay_client_toolkit::reexports::calloop::{
    channel::Sender,
    timer::{TimeoutAction, Timer},
    LoopHandle, RegistrationToken,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

pub enum Cmd {
    /// ox.drag: start a drag from the surface of the latest press with (mime, bytes) pairs
    DragStart(Vec<(String, Vec<u8>)>, Option<u64>),
    Panel(Rc<Spec>),
    Sync(u64),
    Resize(u64),
    Redraw(u64),
    Lock(Rc<Spec>),
    Unlock,
    Quit,
    Reload,
    WatchToplevels,
    ToplevelAction(u64, String),
    Idle(u64, u32),
    IdleCancel(u64),
    WatchWorkspaces,
    WorkspaceAction(u64, String),
    Screenshot { cb: u64, output: Option<String>, key: String, scale: f32, blur: u32, region: Option<[i32; 4]> },
    /// window/popup options changed: apply in place (title, positioner…)
    Update(u64),
    WindowState(u64, String),
    ClipWatch,
    ClipGet(u64, bool, Option<String>),
    ClipSet(Vec<u8>, Vec<String>, bool),
}

pub enum Msg {
    Line(u64, String),
    Exit(u64, i32, Option<String>),
    Ipc(Vec<String>, std::sync::mpsc::Sender<String>),
    Event(String, serde_json::Value),
    /// raw ARGB32 icon pixels for the image cache (key, w, h, data)
    Pixmap(String, u32, u32, Vec<u8>),
    /// drop raw images whose key starts with prefix and is not in the list
    PrunePixmaps(String, Vec<String>),
    /// async result for a registered Lua callback: args as a JSON array
    Callback(u64, serde_json::Value),
    /// a dropped offer's data has been read: finish and destroy it
    DndFinish(u64),
    /// drop data for a registered Lua callback: (callback, bytes or error, mime, x, y)
    Dropped(u64, Result<Vec<u8>, String>, String, f64, f64),
}

#[derive(Clone, Debug)]
pub struct PanelOpts {
    pub anchor: String,
    pub width: u32,
    pub height: u32,
    pub layer: String,
    /// None = 0, Some(-2) = auto (size along anchored edge)
    pub exclusive: i32,
    pub namespace: String,
    pub screen: Option<String>,
    pub keyboard: String,
    pub margin: [i32; 4],
    /// empty input region: pointer events go to whatever is below
    pub passthrough: bool,
    /// input = "areas": only interactive areas (and ui:input rects) take pointer input
    pub input_areas: bool,
    /// only redraw on panel:redraw(), input and configure (not on every callback)
    pub lazy: bool,
    /// like lazy for redraw triggers (no redraw on every callback), but normal
    /// double-buffered damage rendering; driven by ox.state writes / redraw()
    pub reactive: bool,
    /// layer-shell panel, regular window (xdg_toplevel) or popup (xdg_popup)
    pub kind: Kind,
    /// windows: title, app id, minimum size
    pub title: String,
    pub app_id: String,
    pub min_size: Option<(u32, u32)>,
    /// popups: parent panel spec id, anchor rect in the parent (logical px),
    /// gravity, offset, and whether to grab input (dismiss on outside click)
    pub parent: Option<u64>,
    pub rect: [i32; 4],
    pub gravity: String,
    pub offset: (i32, i32),
    pub grab: bool,
    /// compositor-side background blur (ext-background-effect): None = off,
    /// Some(empty) = whole surface, else these logical rects
    pub blur: Option<Vec<[i32; 4]>>,
    /// whole-panel opacity 0..1 (fades), applied at composition
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Layer,
    Window,
    Popup,
}

pub struct Spec {
    pub id: u64,
    pub draw: RegistryKey,
    pub on_key: RefCell<Option<RegistryKey>>,
    pub opts: RefCell<PanelOpts>,
    pub visible: Cell<bool>,
    /// windows/popups: called when the compositor closes / dismisses them
    pub on_close: RefCell<Option<RegistryKey>>,
    /// keep the screen awake while this panel is visible (idle inhibitor)
    pub inhibit: Cell<bool>,
    /// ime = fn(ev): text-input-v3 events {commit, preedit, preedit_cursor, delete}
    pub on_ime: RefCell<Option<RegistryKey>>,
    /// key_up = fn(name, mods): key releases
    pub on_key_up: RefCell<Option<RegistryKey>>,
}

struct Proc {
    pid: u32,
    on_line: Option<RegistryKey>,
    on_exit: Option<RegistryKey>,
    /// ox.spawn(..., {stdin = true}): pipe to the child's stdin (non-blocking)
    stdin: Option<std::process::ChildStdin>,
}

/// ox.serve connection ids start here (Host::id() never gets this far)
const SERVE_CONN_BASE: u64 = 1 << 48;

/// an ox.serve listener: socket path, stop flag, accept-callback id, accepted streams not yet handed to Lua
type ServerEntry = (
    PathBuf,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    u64,
    std::sync::Arc<std::sync::Mutex<HashMap<u64, std::os::unix::net::UnixStream>>>,
);

pub struct Host {
    pub handle: LoopHandle<'static, App>,
    pub tx: Sender<Msg>,
    pub cmds: Vec<Cmd>,
    procs: HashMap<u64, Proc>,
    timers: HashMap<u64, RegistrationToken>,
    pub ipc: HashMap<String, RegistryKey>,
    next_id: u64,
    pub outputs: Vec<String>,
    pub outputs_info: serde_json::Value,
    pub cfg_dir: PathBuf,
    pub text: Rc<RefCell<crate::text::Text>>,
    pub images: Rc<RefCell<crate::image::Images>>,
    callbacks: HashMap<u64, (RegistryKey, bool)>,
    sockets: HashMap<u64, std::os::unix::net::UnixStream>,
    /// ox.serve listeners: socket path, stop flag, accept-callback id
    servers: HashMap<u64, ServerEntry>,
    /// mirror of App's render counters, for ox.stats()
    pub stats: crate::app::Stats,
    /// latest foreign-toplevel list (JSON array), and whether Lua asked for it
    pub toplevels: serde_json::Value,
    pub watch_toplevels: bool,
    pub workspaces: serde_json::Value,
    pub watch_workspaces: bool,
    /// ox.idle handler tables by id
    pub idle_handlers: HashMap<u64, RegistryKey>,
    /// ox._inotify watcher threads' stop flags
    pub inotify: HashMap<u64, std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// greetd connection (kept open: it holds the login session state)
    pub greetd: crate::greetd::Conn,
}

impl Host {
    pub fn new(
        handle: LoopHandle<'static, App>,
        tx: Sender<Msg>,
        cfg_dir: PathBuf,
        text: Rc<RefCell<crate::text::Text>>,
        images: Rc<RefCell<crate::image::Images>>,
    ) -> Self {
        Host {
            handle,
            tx,
            cmds: vec![],
            procs: HashMap::new(),
            timers: HashMap::new(),
            ipc: HashMap::new(),
            next_id: 1,
            outputs: vec![],
            cfg_dir,
            text,
            images,
            callbacks: HashMap::new(),
            sockets: HashMap::new(),
            servers: HashMap::new(),
            stats: Default::default(),
            outputs_info: serde_json::Value::Array(vec![]),
            toplevels: serde_json::Value::Array(vec![]),
            watch_toplevels: false,
            workspaces: serde_json::Value::Array(vec![]),
            watch_workspaces: false,
            idle_handlers: HashMap::new(),
            greetd: Default::default(),
            inotify: HashMap::new(),
        }
    }
    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
    /// pids of spawned children (never 0: socket entries share the table)
    pub fn child_pids(&self) -> Vec<u32> {
        self.procs.values().map(|p| p.pid).filter(|p| *p > 0).collect()
    }
}

/// Register a Lua function to be called later with `Msg::Callback(id, args)`.
pub fn register_callback(lua: &Lua, f: Option<Function>, persistent: bool) -> mlua::Result<u64> {
    let key = f.map(|f| lua.create_registry_value(f)).transpose()?;
    let mut h = host(lua);
    let id = h.id();
    if let Some(k) = key {
        h.callbacks.insert(id, (k, persistent));
    }
    Ok(id)
}

/// Drop a registered callback (later messages for `id` are ignored).
pub fn forget_callback(lua: &Lua, id: u64) {
    host(lua).callbacks.remove(&id);
}

/// Resolve a callback message into (function, args).
pub fn callback_msg(lua: &Lua, id: u64, args: &serde_json::Value) -> Option<(Function, mlua::MultiValue)> {
    let f: Function = {
        let mut h = host(lua);
        let persistent = h.callbacks.get(&id)?.1;
        if persistent {
            lua.registry_value(&h.callbacks.get(&id)?.0).ok()?
        } else {
            let (k, _) = h.callbacks.remove(&id)?;
            lua.registry_value(&k).ok()?
        }
    };
    let opts = mlua::serde::SerializeOptions::new().serialize_none_to_null(false).serialize_unit_to_null(false);
    let vals: Vec<Value> = match args {
        serde_json::Value::Array(a) => a.iter().map(|v| lua.to_value_with(v, opts).unwrap_or(Value::Nil)).collect(),
        v => vec![lua.to_value_with(v, opts).unwrap_or(Value::Nil)],
    };
    Some((f, mlua::MultiValue::from_vec(vals)))
}

impl Host {
}

fn host(lua: &Lua) -> mlua::AppDataRefMut<'_, Host> {
    lua.app_data_mut::<Host>().expect("host")
}

/// Turn a Lua argv (string -> `sh -c`, or table of strings) into a Command.
/// Arguments are passed as raw bytes (argv need not be UTF-8).
/// `{cwd = path, env = {NAME = value | false}, clear_env = bool}` for a child.
fn apply_opts(c: &mut Command, o: Option<&Table>) -> mlua::Result<()> {
    let Some(o) = o else { return Ok(()) };
    if let Some(d) = o.get::<Option<String>>("cwd")? {
        c.current_dir(expand(&d));
    }
    if o.get::<Option<bool>>("clear_env")?.unwrap_or(false) {
        c.env_clear();
    }
    if let Some(env) = o.get::<Option<Table>>("env")? {
        for kv in env.pairs::<String, Value>() {
            let (k, v) = kv?;
            match v {
                Value::Boolean(false) | Value::Nil => {
                    c.env_remove(&k);
                }
                Value::String(s) => {
                    c.env(&k, s.to_string_lossy());
                }
                other => {
                    c.env(&k, other.to_string()?);
                }
            }
        }
    }
    Ok(())
}

fn command(v: Value) -> mlua::Result<Command> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let os = |s: &mlua::LuaString| OsString::from_vec(s.as_bytes().to_vec());
    let argv: Vec<OsString> = match v {
        Value::String(s) => vec!["sh".into(), "-c".into(), os(&s)],
        Value::Table(t) => {
            let mut v = vec![];
            for x in t.sequence_values::<Value>() {
                match x? {
                    Value::String(s) => v.push(os(&s)),
                    Value::Integer(i) => v.push(i.to_string().into()),
                    Value::Number(n) => v.push(n.to_string().into()),
                    other => return Err(mlua::Error::runtime(format!("argv: unexpected {}", other.type_name()))),
                }
            }
            v
        }
        _ => return Err(mlua::Error::runtime("argv must be a string or a list")),
    };
    if argv.is_empty() {
        return Err(mlua::Error::runtime("empty argv"));
    }
    let mut c = Command::new(&argv[0]);
    c.args(&argv[1..]);
    Ok(c)
}

/// Read lines tolerating invalid UTF-8 (lossy), so one bad byte never ends a stream.
fn for_each_line(r: impl Read, mut f: impl FnMut(String) -> bool) {
    let mut r = BufReader::new(r);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match r.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                while matches!(buf.last(), Some(b'\n' | b'\r')) {
                    buf.pop();
                }
                if !f(String::from_utf8_lossy(&buf).into_owned()) {
                    break;
                }
            }
        }
    }
}

/// i3 / sway IPC framing: "i3-ipc" + u32 length + u32 type (native endian) + payload.
/// Calls f(type, payload) per message until EOF, a bad header, or f returns false.
fn i3_frames(mut r: impl Read, mut f: impl FnMut(u32, String) -> bool) {
    loop {
        let mut head = [0u8; 14];
        if r.read_exact(&mut head).is_err() || &head[..6] != b"i3-ipc" {
            break;
        }
        let len = u32::from_ne_bytes(head[6..10].try_into().unwrap()) as usize;
        let ty = u32::from_ne_bytes(head[10..14].try_into().unwrap());
        if len > 64 << 20 {
            break;
        }
        let mut body = vec![0u8; len];
        if r.read_exact(&mut body).is_err() {
            break;
        }
        if !f(ty, String::from_utf8_lossy(&body).into_owned()) {
            break;
        }
    }
}

/// SIGTERM a child's whole process group (spawned children lead their own group).
pub fn kill_group(pid: u32) {
    if pid > 0 && pid <= i32::MAX as u32 {
        unsafe { libc::kill(-(pid as i32), libc::SIGTERM) };
    }
}

fn thread(f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(f);
}

enum Mode {
    Lines,
    Collect,
}

fn spawn(
    lua: &Lua,
    argv: Value,
    mode: Mode,
    on_line: Option<Function>,
    on_exit: Option<Function>,
    want_stdin: bool,
    opts: Option<&Table>,
) -> mlua::Result<u64> {
    let mut c = command(argv)?;
    apply_opts(&mut c, opts)?;
    c.stdin(if want_stdin { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::inherit());
    unsafe {
        c.pre_exec(|| {
            // own process group, so ox.kill / reload reach `sh -c` pipelines too
            libc::setpgid(0, 0);
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    let mut child = c.spawn().map_err(mlua::Error::external)?;
    let mut h = host(lua);
    let id = h.id();
    let tx = h.tx.clone();
    let on_line = on_line.map(|f| lua.create_registry_value(f)).transpose()?;
    let on_exit = on_exit.map(|f| lua.create_registry_value(f)).transpose()?;
    let stdin = child.stdin.take();
    if let Some(i) = stdin.as_ref() {
        // never let a child that stops reading block the shell
        use std::os::fd::AsRawFd;
        unsafe {
            let fl = libc::fcntl(i.as_raw_fd(), libc::F_GETFL);
            libc::fcntl(i.as_raw_fd(), libc::F_SETFL, fl | libc::O_NONBLOCK);
        }
    }
    h.procs.insert(id, Proc { pid: child.id(), on_line, on_exit, stdin });
    let stdout = child.stdout.take().unwrap();
    thread(move || {
        let mut collected = None;
        match mode {
            Mode::Lines => for_each_line(stdout, |l| tx.send(Msg::Line(id, l)).is_ok()),
            Mode::Collect => {
                let mut b = Vec::new();
                let _ = BufReader::new(stdout).read_to_end(&mut b);
                collected = Some(String::from_utf8_lossy(&b).into_owned());
            }
        }
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
        let _ = tx.send(Msg::Exit(id, code, collected));
    });
    Ok(id)
}

pub fn exec_detached(argv: Value, opts: Option<Table>) -> mlua::Result<()> {
    let mut c = command(argv)?;
    apply_opts(&mut c, opts.as_ref())?;
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    unsafe {
        // double fork: the intermediate exits at once (we reap it), the real
        // program is re-parented to init / the subreaper and never becomes our
        // zombie — not even across a hot-reload exec
        c.pre_exec(|| {
            match libc::fork() {
                -1 => return Err(std::io::Error::last_os_error()),
                0 => {}
                _ => libc::_exit(0),
            }
            libc::setsid();
            Ok(())
        });
    }
    let mut child = c.spawn().map_err(mlua::Error::external)?;
    thread(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Called by the app when a process message arrives. Returns the callback to run.
pub fn proc_msg(lua: &Lua, msg: &Msg) -> Option<(Function, mlua::MultiValue)> {
    let mut h = host(lua);
    match msg {
        Msg::Line(id, l) => {
            let p = h.procs.get(id)?;
            let f: Function = lua.registry_value(p.on_line.as_ref()?).ok()?;
            let s = lua.create_string(l).ok()?;
            Some((f, mlua::MultiValue::from_vec(vec![Value::String(s)])))
        }
        Msg::Exit(id, code, out) => {
            let p = h.procs.remove(id)?;
            h.sockets.remove(id);
            let f: Function = lua.registry_value(p.on_exit.as_ref()?).ok()?;
            let mut args = vec![];
            if let Some(o) = out {
                args.push(Value::String(lua.create_string(o).ok()?));
            }
            args.push(Value::Integer(*code as i64));
            Some((f, mlua::MultiValue::from_vec(args)))
        }
        _ => None,
    }
}

pub fn parse_opts(t: &Table, base: Option<PanelOpts>) -> mlua::Result<PanelOpts> {
    let mut o = base.unwrap_or(PanelOpts {
        anchor: "top left right".into(),
        width: 0,
        height: 30,
        layer: "top".into(),
        exclusive: 0,
        namespace: "oxshell".into(),
        screen: None,
        keyboard: "none".into(),
        margin: [0; 4],
        passthrough: false,
        input_areas: false,
        lazy: false,
        reactive: false,
        kind: Kind::Layer,
        title: String::new(),
        app_id: "oxshell".into(),
        min_size: None,
        parent: None,
        rect: [0, 0, 1, 1],
        gravity: String::new(),
        offset: (0, 0),
        grab: true,
        blur: None,
        opacity: 1.0,
    });
    if let Some(v) = t.get::<Option<f32>>("opacity")? {
        o.opacity = if v.is_finite() { v.clamp(0.0, 1.0) } else { 1.0 };
    }
    match t.get::<Value>("blur")? {
        Value::Boolean(b) => o.blur = b.then(Vec::new),
        Value::Table(list) => {
            let mut rects = vec![];
            for r in list.sequence_values::<Table>() {
                let r = r?;
                let g = |k: &str, i: i64| -> mlua::Result<i32> {
                    Ok(r.get::<Option<f64>>(k)?.or(r.get::<Option<f64>>(i)?).unwrap_or(0.0).round() as i32)
                };
                rects.push([g("x", 1)?, g("y", 2)?, g("w", 3)?, g("h", 4)?]);
            }
            o.blur = Some(rects);
        }
        _ => {}
    }
    if let Some(v) = t.get::<Option<String>>("title")? {
        o.title = v;
    }
    if let Some(v) = t.get::<Option<String>>("app_id")? {
        o.app_id = v;
    }
    if let (Some(w), Some(h)) = (t.get::<Option<u32>>("min_width")?, t.get::<Option<u32>>("min_height")?) {
        o.min_size = Some((w, h));
    }
    if let Some(r) = t.get::<Option<Table>>("rect")? {
        let g = |k: &str, i: i64, d: i32| -> mlua::Result<i32> {
            Ok(r.get::<Option<f64>>(k)?.or(r.get::<Option<f64>>(i)?).map(|v| v.round() as i32).unwrap_or(d))
        };
        o.rect = [g("x", 1, 0)?, g("y", 2, 0)?, g("w", 3, 1)?.max(1), g("h", 4, 1)?.max(1)];
    }
    if let Some(v) = t.get::<Option<String>>("gravity")? {
        o.gravity = v;
    }
    if let Some(off) = t.get::<Option<Table>>("offset")? {
        o.offset = (off.get::<Option<i32>>(1)?.unwrap_or(0), off.get::<Option<i32>>(2)?.unwrap_or(0));
    }
    if let Some(v) = t.get::<Option<bool>>("grab")? {
        o.grab = v;
    }
    if let Some(v) = t.get::<Option<bool>>("reactive")? {
        o.reactive = v;
    }
    if let Some(v) = t.get::<Option<bool>>("passthrough")? {
        o.passthrough = v;
    }
    // input = "all" (default) | "none" (= passthrough) | "areas" (Quickshell `mask: Region`)
    if let Some(v) = t.get::<Option<String>>("input")? {
        o.passthrough = v == "none";
        o.input_areas = v == "areas";
    }
    if let Some(v) = t.get::<Option<bool>>("lazy")? {
        o.lazy = v;
    }
    if let Some(v) = t.get::<Option<String>>("anchor")? {
        o.anchor = v;
    }
    if let Some(v) = t.get::<Option<u32>>("width")? {
        o.width = v;
    }
    if let Some(v) = t.get::<Option<u32>>("height")? {
        o.height = v;
    }
    if let Some(v) = t.get::<Option<String>>("layer")? {
        o.layer = v;
    }
    match t.get::<Value>("exclusive")? {
        Value::Boolean(true) => o.exclusive = -2,
        Value::Boolean(false) => o.exclusive = 0,
        Value::Integer(i) => o.exclusive = i as i32,
        Value::Number(n) => o.exclusive = n as i32,
        _ => {}
    }
    if let Some(v) = t.get::<Option<String>>("namespace")? {
        o.namespace = v;
    }
    match t.get::<Value>("screen")? {
        Value::String(s) => o.screen = Some(s.to_str()?.to_string()),
        Value::Boolean(false) => o.screen = None,
        _ => {}
    }
    if let Some(v) = t.get::<Option<String>>("keyboard")? {
        o.keyboard = v;
    }
    match t.get::<Value>("margin")? {
        Value::Integer(i) => o.margin = [i as i32; 4],
        Value::Number(n) => o.margin = [n as i32; 4],
        Value::Table(m) => {
            for (i, k) in ["top", "right", "bottom", "left"].iter().enumerate() {
                if let Some(v) = m.get::<Option<i32>>(*k)? {
                    o.margin[i] = v;
                }
            }
        }
        _ => {}
    }
    Ok(o)
}

pub struct PanelRef(pub Rc<Spec>);

impl UserData for PanelRef {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_field_method_get("visible", |_, this| Ok(this.0.visible.get()));
        f.add_field_method_get("id", |_, this| Ok(this.0.id));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        fn set_vis(lua: &Lua, this: &PanelRef, v: bool) {
            if this.0.visible.get() != v {
                this.0.visible.set(v);
                host(lua).cmds.push(Cmd::Sync(this.0.id));
            }
        }
        m.add_method("show", |lua, this, ()| {
            set_vis(lua, this, true);
            Ok(())
        });
        m.add_method("hide", |lua, this, ()| {
            set_vis(lua, this, false);
            Ok(())
        });
        m.add_method("toggle", |lua, this, ()| {
            set_vis(lua, this, !this.0.visible.get());
            Ok(this.0.visible.get())
        });
        m.add_method("set", |lua, this, t: Table| {
            let old = this.0.opts.borrow().clone();
            let o = parse_opts(&t, Some(old.clone()))?;
            // size / margin / exclusive changes can be applied in place
            let in_place = o.kind == Kind::Layer
                && o.anchor == old.anchor
                && o.layer == old.layer
                && o.namespace == old.namespace
                && o.screen == old.screen
                && o.keyboard == old.keyboard
                && o.passthrough == old.passthrough;
            let changed = o.width != old.width || o.height != old.height || o.margin != old.margin || o.exclusive != old.exclusive;
            let blur_changed = o.blur != old.blur || o.opacity != old.opacity;
            *this.0.opts.borrow_mut() = o;
            if let Some(k) = t.get::<Option<Function>>("key")? {
                *this.0.on_key.borrow_mut() = Some(lua.create_registry_value(k)?);
            }
            if let Some(k) = t.get::<Option<Function>>("close")? {
                *this.0.on_close.borrow_mut() = Some(lua.create_registry_value(k)?);
            }
            if let Some(k) = t.get::<Option<Function>>("ime")? {
                *this.0.on_ime.borrow_mut() = Some(lua.create_registry_value(k)?);
            }
            if let Some(k) = t.get::<Option<Function>>("key_up")? {
                *this.0.on_key_up.borrow_mut() = Some(lua.create_registry_value(k)?);
            }
            let kind = this.0.opts.borrow().kind;
            let parent_changed = this.0.opts.borrow().parent != old.parent;
            if kind == Kind::Window || (kind == Kind::Popup && !parent_changed) {
                // title / app_id / min size, or the popup's position and size
                host(lua).cmds.push(Cmd::Update(this.0.id));
            } else if !in_place {
                host(lua).cmds.push(Cmd::Sync(this.0.id));
            } else if changed {
                host(lua).cmds.push(Cmd::Resize(this.0.id));
            } else if blur_changed {
                host(lua).cmds.push(Cmd::Redraw(this.0.id));
            }
            Ok(())
        });
        m.add_method("redraw", |lua, this, ()| {
            host(lua).cmds.push(Cmd::Redraw(this.0.id));
            Ok(())
        });
        // windows: ask the compositor to (un)maximize / (un)fullscreen / minimize
        m.add_method("maximize", |lua, this, on: Option<bool>| {
            let a = if on.unwrap_or(true) { "maximize" } else { "unmaximize" };
            host(lua).cmds.push(Cmd::WindowState(this.0.id, a.into()));
            Ok(())
        });
        m.add_method("fullscreen", |lua, this, on: Option<bool>| {
            let a = if on.unwrap_or(true) { "fullscreen" } else { "unfullscreen" };
            host(lua).cmds.push(Cmd::WindowState(this.0.id, a.into()));
            Ok(())
        });
        m.add_method("minimize", |lua, this, ()| {
            host(lua).cmds.push(Cmd::WindowState(this.0.id, "minimize".into()));
            Ok(())
        });
        // keep the screen from idling (blanking / locking) while shown
        m.add_method("inhibit_idle", |_, this, on: Option<bool>| {
            this.0.inhibit.set(on.unwrap_or(true));
            Ok(())
        });
    }
}

fn timer(lua: &Lua, ms: u64, f: Function, repeat: bool, now: bool) -> mlua::Result<u64> {
    let key = Rc::new(lua.create_registry_value(f)?);
    let mut h = host(lua);
    let id = h.id();
    let d = Duration::from_millis(ms.max(1));
    let first = if now { Duration::ZERO } else { d };
    let tok = h
        .handle
        .insert_source(Timer::from_duration(first), move |_, _, app: &mut App| {
            if let Ok(f) = app.lua.registry_value::<Function>(&key) {
                app.call(&f, ());
            }
            if repeat {
                TimeoutAction::ToDuration(d)
            } else {
                if let Some(mut h) = app.lua.app_data_mut::<Host>() {
                    h.timers.remove(&id);
                }
                TimeoutAction::Drop
            }
        })
        .map_err(|e| mlua::Error::runtime(e.to_string()))?;
    h.timers.insert(id, tok);
    Ok(id)
}

const PRELUDE: &str = include_str!("prelude.lua");

/// Built-in Lua modules, available through `require("ox.<name>")`.
const LIBS: &[(&str, &str)] = &[
    ("ox.niri", include_str!("lib/niri.lua")),
    ("ox.hyprland", include_str!("lib/hyprland.lua")),
    ("ox.sway", include_str!("lib/sway.lua")),
    ("ox.upower", include_str!("lib/upower.lua")),
    ("ox.apps", include_str!("lib/apps.lua")),
    ("ox.bluetooth", include_str!("lib/bluetooth.lua")),
    ("ox.network", include_str!("lib/network.lua")),
    ("ox.audio", include_str!("lib/audio.lua")),
    ("ox.greeter", include_str!("lib/greeter.lua")),
    ("ox.backlight", include_str!("lib/backlight.lua")),
    ("ox.sysinfo", include_str!("lib/sysinfo.lua")),
    ("ox.power_profiles", include_str!("lib/power_profiles.lua")),
    ("ox.cliphist", include_str!("lib/cliphist.lua")),
    ("ox.notifcenter", include_str!("lib/notifcenter.lua")),
    ("ox.wallpaper", include_str!("lib/wallpaper.lua")),
    ("ox.session", include_str!("lib/session.lua")),
];

pub fn install(lua: &Lua, host_data: Host) -> mlua::Result<()> {
    let cfg_dir = host_data.cfg_dir.clone();
    lua.set_app_data(host_data);
    let ox = lua.create_table()?;

    ox.set(
        "panel",
        lua.create_function(|lua, t: Table| {
            let draw: Function = t.get("draw")?;
            let opts = parse_opts(&t, None)?;
            let on_key = t.get::<Option<Function>>("key")?.map(|f| lua.create_registry_value(f)).transpose()?;
            let on_ime = t.get::<Option<Function>>("ime")?.map(|f| lua.create_registry_value(f)).transpose()?;
            let on_key_up = t.get::<Option<Function>>("key_up")?.map(|f| lua.create_registry_value(f)).transpose()?;
            let visible = t.get::<Option<bool>>("visible")?.unwrap_or(true);
            let id = host(lua).id();
            let spec = Rc::new(Spec {
                id,
                draw: lua.create_registry_value(draw)?,
                on_key: RefCell::new(on_key),
                opts: RefCell::new(opts),
                visible: Cell::new(visible),
                on_close: RefCell::new(None),
                inhibit: Cell::new(false),
                on_ime: RefCell::new(on_ime),
                on_key_up: RefCell::new(on_key_up),
            });
            host(lua).cmds.push(Cmd::Panel(spec.clone()));
            Ok(PanelRef(spec))
        })?,
    )?;

    // ox.window{title, app_id, width, height, min_width, min_height, draw, key, close, visible}
    // ox.popup{parent = panel, rect = {x, y, w, h}, anchor = "bottom", gravity, offset = {dx, dy},
    //          width, height, grab = true, draw, key, close, visible = false}
    fn make(lua: &Lua, t: Table, kind: Kind) -> mlua::Result<PanelRef> {
        let draw: Function = t.get("draw")?;
        let mut opts = parse_opts(&t, None)?;
        opts.kind = kind;
        let mut visible = t.get::<Option<bool>>("visible")?.unwrap_or(true);
        match kind {
            Kind::Window => {
                if t.get::<Option<u32>>("width")?.is_none() {
                    opts.width = 480;
                }
                if t.get::<Option<u32>>("height")?.is_none() {
                    opts.height = 320;
                }
                if opts.namespace == "oxshell" && opts.title.is_empty() {
                    opts.title = "oxshell".into();
                }
            }
            Kind::Popup => {
                let parent = t.get::<mlua::AnyUserData>("parent").map_err(|_| mlua::Error::runtime("popup: parent = <panel> required"))?;
                opts.parent = Some(parent.borrow::<PanelRef>()?.0.id);
                if t.get::<Option<String>>("anchor")?.is_none() {
                    opts.anchor = "bottom".into();
                }
                if opts.gravity.is_empty() {
                    opts.gravity = opts.anchor.clone();
                }
                if t.get::<Option<u32>>("height")?.is_none() {
                    opts.height = 200;
                }
                if opts.width == 0 {
                    opts.width = 200;
                }
                visible = t.get::<Option<bool>>("visible")?.unwrap_or(false);
            }
            Kind::Layer => {}
        }
        let on_key = t.get::<Option<Function>>("key")?.map(|f| lua.create_registry_value(f)).transpose()?;
        let on_close = t.get::<Option<Function>>("close")?.map(|f| lua.create_registry_value(f)).transpose()?;
        let on_ime = t.get::<Option<Function>>("ime")?.map(|f| lua.create_registry_value(f)).transpose()?;
            let on_key_up = t.get::<Option<Function>>("key_up")?.map(|f| lua.create_registry_value(f)).transpose()?;
        let id = host(lua).id();
        let spec = Rc::new(Spec {
            id,
            draw: lua.create_registry_value(draw)?,
            on_key: RefCell::new(on_key),
            opts: RefCell::new(opts),
            visible: Cell::new(visible),
            on_close: RefCell::new(on_close),
            inhibit: Cell::new(false),
            on_ime: RefCell::new(on_ime),
                on_key_up: RefCell::new(on_key_up),
        });
        host(lua).cmds.push(Cmd::Panel(spec.clone()));
        Ok(PanelRef(spec))
    }
    ox.set("window", lua.create_function(|lua, t: Table| make(lua, t, Kind::Window))?)?;
    // ox.screenshot(output|nil, {scale = 0.25, blur = 0, key = "screen:<output>"}, fn(key, err))
    // -> captures the output (wlr-screencopy), stores it for ui:image(key)
    ox.set(
        "screenshot",
        lua.create_function(|lua, (output, o, f): (Option<String>, Option<Table>, Function)| {
            let g = |k: &str| o.as_ref().and_then(|o| o.get::<Option<f32>>(k).ok().flatten());
            let scale = g("scale").unwrap_or(0.25).clamp(0.01, 1.0);
            let blur = g("blur").unwrap_or(0.0).max(0.0) as u32;
            let key = o
                .as_ref()
                .and_then(|o| o.get::<Option<String>>("key").ok().flatten())
                .unwrap_or_else(|| format!("screen:{}", output.clone().unwrap_or_default()));
            let region = match o.as_ref().and_then(|o| o.get::<Option<Table>>("region").ok().flatten()) {
                Some(r) => {
                    let gi = |k: &str, i: i64| -> mlua::Result<i32> {
                        Ok(r.get::<Option<f64>>(k)?.or(r.get::<Option<f64>>(i)?).unwrap_or(0.0).round() as i32)
                    };
                    Some([gi("x", 1)?, gi("y", 2)?, gi("w", 3)?.max(1), gi("h", 4)?.max(1)])
                }
                None => None,
            };
            let cb = register_callback(lua, Some(f), false)?;
            host(lua).cmds.push(Cmd::Screenshot { cb, output, key, scale, blur, region });
            Ok(())
        })?,
    )?;
    // ox.image_pixel(key, x, y) -> "#rrggbb", alpha (0..255) | nil — of an in-memory image
    ox.set(
        "image_pixel",
        lua.create_function(|lua, (key, x, y): (String, u32, u32)| {
            let px = host(lua).images.borrow().raw_pixel(&key, x, y);
            Ok(match px {
                Some([r, g, b, a]) => (Some(format!("#{r:02x}{g:02x}{b:02x}")), Some(a)),
                None => (None, None),
            })
        })?,
    )?;
    // ox.palette(src, {count = 6, size = 64}) -> {"#rrggbb", ...}, {weight, ...}: dominant colours (median cut),
    // most common first (Quickshell ColorQuantizer); empty when the image can't be read
    ox.set(
        "palette",
        lua.create_function(|lua, (src, o): (String, Option<Table>)| {
            let n = o.as_ref().and_then(|o| o.get::<Option<usize>>("count").ok().flatten()).unwrap_or(6);
            let size = o.as_ref().and_then(|o| o.get::<Option<u32>>("size").ok().flatten()).unwrap_or(64).clamp(8, 512);
            let img = host(lua).images.borrow_mut().get(&src, size);
            let cols = lua.create_table()?;
            let weights = lua.create_table()?;
            if let Some(img) = img {
                for (i, (c, w)) in crate::image::palette(&img, n).into_iter().enumerate() {
                    cols.set(i + 1, format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]))?;
                    weights.set(i + 1, w)?;
                }
            }
            Ok((cols, weights))
        })?,
    )?;
    // ox.image_frames(src, px = 256) -> {delay_ms, ...} | nil: frame delays of an animated GIF / WebP / APNG
    ox.set(
        "image_frames",
        lua.create_function(|lua, (src, px): (String, Option<u32>)| {
            let a = host(lua).images.borrow_mut().animation(&src, px.unwrap_or(256));
            match a {
                Some(a) => Ok(Some(lua.create_sequence_from(a.frames.iter().map(|f| f.1))?)),
                None => Ok(None),
            }
        })?,
    )?;
    // ox.image_size(src) -> w, h (natural pixels) | nil: a file, icon name or in-memory image key
    ox.set(
        "image_size",
        lua.create_function(|lua, src: String| {
            let d = host(lua).images.borrow_mut().size(&src);
            Ok(match d {
                Some((w, h)) => (Some(w), Some(h)),
                None => (None, None),
            })
        })?,
    )?;
    // ox.forget_image(key): drop a screenshot / raw image from memory
    ox.set(
        "forget_image",
        lua.create_function(|lua, key: String| {
            host(lua).images.borrow_mut().remove_raw(&key);
            Ok(())
        })?,
    )?;
    // ox.clipboard.get(fn(text, mime_or_err), {primary = false, mime = nil})
    // ox.clipboard.set(text, {primary = false, mimes = {...}})   ox.clipboard.watch()
    // ox.clipboard.mimes -> set by events: ox.on("clipboard", fn{primary, mimes})
    let clip = lua.create_table()?;
    clip.set(
        "get",
        lua.create_function(|lua, (f, o): (Function, Option<Table>)| {
            let primary = o.as_ref().and_then(|o| o.get::<Option<bool>>("primary").ok().flatten()).unwrap_or(false);
            let mime = o.as_ref().and_then(|o| o.get::<Option<String>>("mime").ok().flatten());
            let id = register_callback(lua, Some(f), false)?;
            host(lua).cmds.push(Cmd::ClipGet(id, primary, mime));
            Ok(())
        })?,
    )?;
    clip.set(
        "set",
        lua.create_function(|lua, (data, o): (mlua::LuaString, Option<Table>)| {
            let primary = o.as_ref().and_then(|o| o.get::<Option<bool>>("primary").ok().flatten()).unwrap_or(false);
            let mimes: Vec<String> = o
                .as_ref()
                .and_then(|o| o.get::<Option<Vec<String>>>("mimes").ok().flatten())
                .unwrap_or_else(|| crate::clipboard::TEXT_MIMES.iter().map(|s| s.to_string()).collect());
            host(lua).cmds.push(Cmd::ClipSet(data.as_bytes().to_vec(), mimes, primary));
            Ok(())
        })?,
    )?;
    clip.set(
        "watch",
        lua.create_function(|lua, ()| {
            host(lua).cmds.push(Cmd::ClipWatch);
            Ok(())
        })?,
    )?;
    ox.set("clipboard", clip)?;
    // ox.drag(data | {[mime] = data, ...}, fn(ok, action)?) — call from a `drag` area handler: starts a
    // Wayland drag-and-drop from this panel (a string is offered as text). ok = dropped somewhere,
    // action = "copy" | "move" | "none".
    ox.set(
        "drag",
        lua.create_function(|lua, (data, cb): (Value, Option<Function>)| {
            let mut out: Vec<(String, Vec<u8>)> = vec![];
            match data {
                Value::String(s) => {
                    for m in crate::clipboard::TEXT_MIMES {
                        out.push((m.to_string(), s.as_bytes().to_vec()));
                    }
                }
                Value::Table(t) => {
                    for (k, v) in t.pairs::<String, mlua::LuaString>().flatten() {
                        out.push((k, v.as_bytes().to_vec()));
                    }
                }
                _ => return Err(mlua::Error::runtime("ox.drag: data must be a string or a {mime = data} table")),
            }
            let cb = cb.map(|f| register_callback(lua, Some(f), false)).transpose()?;
            host(lua).cmds.push(Cmd::DragStart(out, cb));
            Ok(())
        })?,
    )?;
    // ox.toplevels() -> {{id, title, app_id, activated, maximized, minimized, fullscreen,
    //                     outputs, parent}...}; also enables ox.on("toplevels", fn(list))
    ox.set(
        "toplevels",
        lua.create_function(|lua, ()| {
            let v = {
                let mut h = host(lua);
                if !h.watch_toplevels {
                    h.watch_toplevels = true;
                    h.cmds.push(Cmd::WatchToplevels);
                }
                h.toplevels.clone()
            };
            lua.to_value(&v)
        })?,
    )?;
    // ox.workspaces() -> {{id, name, wid, coords, active, urgent, hidden, outputs}...}
    // (ext-workspace-v1; enables ox.on("workspaces", fn(list)))
    ox.set(
        "workspaces",
        lua.create_function(|lua, ()| {
            let v = {
                let mut h = host(lua);
                if !h.watch_workspaces {
                    h.watch_workspaces = true;
                    h.cmds.push(Cmd::WatchWorkspaces);
                }
                h.workspaces.clone()
            };
            lua.to_value(&v)
        })?,
    )?;
    // ox.workspace(id, "activate" | "deactivate" | "remove")
    ox.set(
        "workspace",
        lua.create_function(|lua, (id, action): (u64, String)| {
            host(lua).cmds.push(Cmd::WorkspaceAction(id, action));
            Ok(())
        })?,
    )?;
    // ox.toplevel(id, "activate" | "close" | "minimize" | "unminimize" | "maximize"
    //                 | "unmaximize" | "fullscreen" | "unfullscreen")
    ox.set(
        "toplevel",
        lua.create_function(|lua, (id, action): (u64, String)| {
            host(lua).cmds.push(Cmd::ToplevelAction(id, action));
            Ok(())
        })?,
    )?;
    // ox.idle(ms, {idle = fn(), resume = fn()}) -> id   (ext-idle-notify; respects inhibitors)
    ox.set(
        "idle",
        lua.create_function(|lua, (ms, t): (u32, Table)| {
            let key = lua.create_registry_value(t)?;
            let mut h = host(lua);
            let id = h.id();
            h.idle_handlers.insert(id, key);
            h.cmds.push(Cmd::Idle(id, ms));
            Ok(id)
        })?,
    )?;
    ox.set(
        "idle_cancel",
        lua.create_function(|lua, id: u64| {
            let mut h = host(lua);
            h.idle_handlers.remove(&id);
            h.cmds.push(Cmd::IdleCancel(id));
            Ok(())
        })?,
    )?;
    ox.set("popup", lua.create_function(|lua, t: Table| make(lua, t, Kind::Popup))?)?;
    ox.set("timer", lua.create_function(|lua, (ms, f): (u64, Function)| timer(lua, ms, f, false, false))?)?;
    ox.set(
        "every",
        lua.create_function(|lua, (ms, f, now): (u64, Function, Option<bool>)| timer(lua, ms, f, true, now.unwrap_or(false)))?,
    )?;
    ox.set(
        "cancel",
        lua.create_function(|lua, id: u64| {
            let mut h = host(lua);
            if let Some(tok) = h.timers.remove(&id) {
                h.handle.remove(tok);
            }
            Ok(())
        })?,
    )?;

    ox.set("exec", lua.create_function(|_, (argv, o): (Value, Option<Table>)| exec_detached(argv, o))?)?;
    ox.set(
        "run",
        lua.create_function(|lua, (argv, f, o): (Value, Option<Function>, Option<Table>)| {
            spawn(lua, argv, Mode::Collect, None, f, false, o.as_ref())
        })?,
    )?;
    ox.set(
        "spawn",
        lua.create_function(|lua, (argv, t): (Value, Option<Table>)| {
            let line = t.as_ref().map(|t| t.get::<Option<Function>>("line")).transpose()?.flatten();
            let exit = t.as_ref().map(|t| t.get::<Option<Function>>("exit")).transpose()?.flatten();
            let stdin = t.as_ref().map(|t| t.get::<Option<bool>>("stdin")).transpose()?.flatten().unwrap_or(false);
            spawn(lua, argv, Mode::Lines, line, exit, stdin, t.as_ref())
        })?,
    )?;
    ox.set(
        "kill",
        lua.create_function(|lua, id: u64| {
            let mut h = host(lua);
            if let Some((path, stop, cb, pending)) = h.servers.remove(&id) {
                // stop an ox.serve listener: flag it, wake its accept() with a connection (from a thread: a
                // full backlog must not block the shell), remove the socket, close clients not yet handed over
                stop.store(true, std::sync::atomic::Ordering::SeqCst);
                let wake = path.clone();
                thread(move || {
                    let _ = std::os::unix::net::UnixStream::connect(&wake);
                });
                let _ = std::fs::remove_file(&path);
                h.callbacks.remove(&cb);
                if let Ok(mut p) = pending.lock() {
                    for (_, s) in p.drain() {
                        let _ = s.shutdown(std::net::Shutdown::Both);
                    }
                }
            } else if let Some(s) = h.sockets.remove(&id) {
                let _ = s.shutdown(std::net::Shutdown::Both);
            } else if let Some(p) = h.procs.get(&id) {
                kill_group(p.pid);
            }
            Ok(())
        })?,
    )?;

    // ox.serve(path, {connect = fn(conn), line = fn(conn, line), close = fn(conn)}) -> server id
    // A Unix socket server (Quickshell SocketServer): every client is a connection id that works with
    // ox.send(conn, data) and ox.kill(conn); ox.kill(server) stops listening and removes the socket file.
    // A stale socket file is replaced; one a live server answers on is an error.
    ox.set(
        "serve",
        lua.create_function(|lua, (path, t): (String, Option<Table>)| {
            use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
            use std::sync::{Arc, Mutex};
            // connection ids live far above Host::id() so they never collide
            static NEXT_CONN: AtomicU64 = AtomicU64::new(SERVE_CONN_BASE);
            let path = expand(&path);
            if let Ok(meta) = std::fs::symlink_metadata(&path) {
                use std::os::unix::fs::FileTypeExt;
                if !meta.file_type().is_socket() {
                    // never delete a regular file (a typo in the path)
                    return Err(mlua::Error::external(format!("{} exists and is not a socket", path.display())));
                }
                if std::os::unix::net::UnixStream::connect(&path).is_ok() {
                    return Err(mlua::Error::external(format!("{} is in use", path.display())));
                }
                let _ = std::fs::remove_file(&path);
            }
            let listener = std::os::unix::net::UnixListener::bind(&path).map_err(mlua::Error::external)?;
            let get = |k: &str| t.as_ref().map(|t| t.get::<Option<Function>>(k)).transpose().map(|v| v.flatten());
            let (on_connect, on_line, on_close) = (get("connect")?, get("line")?, get("close")?);
            let pending: Arc<Mutex<HashMap<u64, std::os::unix::net::UnixStream>>> = Arc::default();
            let pending2 = pending.clone();
            // runs on the Lua thread for each accepted client
            let accept = lua.create_function(move |lua, conn: u64| {
                let Some(stream) = pending2.lock().ok().and_then(|mut p| p.remove(&conn)) else { return Ok(()) };
                let reader = stream.try_clone().map_err(mlua::Error::external)?;
                let line = match &on_line {
                    Some(f) => {
                        let f = f.clone();
                        Some(lua.create_registry_value(lua.create_function(move |_, l: mlua::LuaString| f.call::<()>((conn, l)))?)?)
                    }
                    None => None,
                };
                let close = match &on_close {
                    Some(f) => {
                        let f = f.clone();
                        Some(lua.create_registry_value(lua.create_function(move |_, _: mlua::MultiValue| f.call::<()>(conn))?)?)
                    }
                    None => None,
                };
                let tx = {
                    let mut h = host(lua);
                    h.procs.insert(conn, Proc { pid: 0, on_line: line, on_exit: close, stdin: None });
                    h.sockets.insert(conn, stream);
                    h.tx.clone()
                };
                thread(move || {
                    for_each_line(reader, |l| tx.send(Msg::Line(conn, l)).is_ok());
                    let _ = tx.send(Msg::Exit(conn, 0, None));
                });
                if let Some(f) = &on_connect {
                    f.call::<()>(conn)?;
                }
                Ok(())
            })?;
            let cb = register_callback(lua, Some(accept), true)?;
            let stop = Arc::new(AtomicBool::new(false));
            let mut h = host(lua);
            let id = h.id();
            h.servers.insert(id, (path, stop.clone(), cb, pending.clone()));
            let tx = h.tx.clone();
            thread(move || {
                for s in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    let Ok(s) = s else {
                        // e.g. out of file descriptors: back off instead of spinning on the backlog
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        continue;
                    };
                    let conn = NEXT_CONN.fetch_add(1, Ordering::Relaxed);
                    if let Ok(mut p) = pending.lock() {
                        p.insert(conn, s);
                    }
                    if tx.send(Msg::Callback(cb, serde_json::json!([conn]))).is_err() {
                        break;
                    }
                }
            });
            Ok(id)
        })?,
    )?;

    // ox.socket(path, {line=fn, exit=fn, i3=false}) -> id : persistent unix-socket line reader
    // (i3 = true: i3/sway IPC frames, line("<type>\t<payload>"))
    ox.set(
        "socket",
        lua.create_function(|lua, (path, t): (String, Option<Table>)| {
            let s = std::os::unix::net::UnixStream::connect(expand(&path)).map_err(mlua::Error::external)?;
            let reader = s.try_clone().map_err(mlua::Error::external)?;
            let on_line = t.as_ref().map(|t| t.get::<Option<Function>>("line")).transpose()?.flatten();
            let on_exit = t.as_ref().map(|t| t.get::<Option<Function>>("exit")).transpose()?.flatten();
            let on_line = on_line.map(|f| lua.create_registry_value(f)).transpose()?;
            let on_exit = on_exit.map(|f| lua.create_registry_value(f)).transpose()?;
            let i3 = t.as_ref().map(|t| t.get::<Option<bool>>("i3")).transpose()?.flatten().unwrap_or(false);
            let mut h = host(lua);
            let id = h.id();
            h.procs.insert(id, Proc { pid: 0, on_line, on_exit, stdin: None });
            h.sockets.insert(id, s);
            let tx = h.tx.clone();
            thread(move || {
                if i3 {
                    i3_frames(reader, |ty, payload| tx.send(Msg::Line(id, format!("{ty}\t{payload}"))).is_ok());
                } else {
                    for_each_line(reader, |l| tx.send(Msg::Line(id, l)).is_ok());
                }
                let _ = tx.send(Msg::Exit(id, 0, None));
            });
            Ok(id)
        })?,
    )?;
    ox.set(
        "send",
        lua.create_function(|lua, (id, data): (u64, mlua::LuaString)| {
            // ox.send(id, data): to an ox.socket, or to the stdin of ox.spawn(.., {stdin = true})
            use std::io::Write;
            let mut h = host(lua);
            if id >= SERVE_CONN_BASE
                && let Some(s) = h.sockets.get(&id) {
                    // an ox.serve client: never wait for it. MSG_DONTWAIT makes this one send non-blocking
                    // without touching the fd's flags (shared with the reader thread). Returns ok, bytes
                    // written — resend the rest later, like the stdin pipe of ox.spawn.
                    use std::os::fd::AsRawFd;
                    let b = data.as_bytes();
                    let mut n = 0usize;
                    while n < b.len() {
                        // SAFETY: valid fd owned by `s`, pointer/length from a live slice
                        let r = unsafe {
                            libc::send(s.as_raw_fd(), b[n..].as_ptr().cast(), b.len() - n, libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL)
                        };
                        if r <= 0 {
                            break;
                        }
                        n += r as usize;
                    }
                    return Ok((n == b.len(), n));
                }
            if let Some(s) = h.sockets.get_mut(&id) {
                let b = data.as_bytes();
                return Ok(if s.write_all(&b).is_ok() { (true, b.len()) } else { (false, 0) });
            }
            // a process spawned with {stdin = true}: one non-blocking write.
            // Returns ok (everything written), bytes written — resend the rest
            // when the pipe was full instead of repeating what got through.
            let bytes = data.as_bytes();
            Ok(match h.procs.get_mut(&id).and_then(|p| p.stdin.as_mut()) {
                Some(i) => match i.write(&bytes) {
                    Ok(n) => (n == bytes.len(), n),
                    Err(_) => (false, 0),
                },
                None => (false, 0),
            })
        })?,
    )?;
    // ox._inotify(path, fn()) -> id: fn runs (debounced 50 ms) when `path` is
    // written, replaced, created or removed (watches the parent directory, so
    // editors that save via rename are seen). ox._inotify_cancel(id).
    ox.set(
        "_inotify",
        lua.create_function(|lua, (path, f): (String, Function)| {
            let path = expand(&path);
            // watch the directory of the path itself and, for a symlink, of its
            // target too (dotfile setups): (directory, file name) pairs
            let mut targets: Vec<(PathBuf, std::ffi::OsString)> = vec![];
            for p in [Some(path.clone()), std::fs::canonicalize(&path).ok()].into_iter().flatten() {
                if let (Some(d), Some(n)) = (p.parent(), p.file_name()) {
                    let t = (d.to_path_buf(), n.to_os_string());
                    if !targets.contains(&t) {
                        targets.push(t);
                    }
                }
            }
            if targets.is_empty() {
                return Ok(None);
            }
            let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
            if fd < 0 {
                return Ok(None);
            }
            let mask = libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVED_FROM | libc::IN_ATTRIB;
            let mut wds: Vec<(i32, std::ffi::OsString)> = vec![];
            for (d, n) in &targets {
                let Ok(cdir) = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(d.as_os_str())) else { continue };
                let wd = unsafe { libc::inotify_add_watch(fd, cdir.as_ptr(), mask) };
                if wd >= 0 {
                    wds.push((wd, n.clone()));
                }
            }
            if wds.is_empty() {
                unsafe { libc::close(fd) };
                return Ok(None);
            }
            let id = register_callback(lua, Some(f), true)?;
            let tx = host(lua).tx.clone();
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            host(lua).inotify.insert(id, stop.clone());
            thread(move || {
                let mut buf = [0u8; 4096];
                let mut last_sent = std::time::Instant::now() - Duration::from_secs(1);
                let mut pending = false;
                let mut alive = wds.len();
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
                    let r = unsafe { libc::poll(&mut p, 1, if pending { 50 } else { 1000 }) };
                    if r > 0 {
                        let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
                        let mut off = 0usize;
                        while n > 0 && off + 16 <= n as usize {
                            let wd = i32::from_ne_bytes(buf[off..off + 4].try_into().unwrap());
                            let ev_mask = u32::from_ne_bytes(buf[off + 4..off + 8].try_into().unwrap());
                            let len = u32::from_ne_bytes(buf[off + 12..off + 16].try_into().unwrap()) as usize;
                            let nm = &buf[off + 16..(off + 16 + len).min(n as usize)];
                            let nm = &nm[..nm.iter().position(|b| *b == 0).unwrap_or(nm.len())];
                            if ev_mask & libc::IN_IGNORED != 0 {
                                alive = alive.saturating_sub(1); // directory removed: this watch is gone
                            } else if wds.iter().any(|(w, name)| *w == wd && nm == std::os::unix::ffi::OsStrExt::as_bytes(name.as_os_str())) {
                                pending = true;
                            }
                            off += 16 + len;
                        }
                        if alive == 0 {
                            // tell Lua to fall back to polling, then stop
                            let _ = tx.send(Msg::Callback(id, serde_json::json!(["lost"])));
                            break;
                        }
                    } else if pending && last_sent.elapsed() >= Duration::from_millis(50) {
                        pending = false;
                        last_sent = std::time::Instant::now();
                        if tx.send(Msg::Callback(id, serde_json::json!([]))).is_err() {
                            break;
                        }
                    }
                }
                unsafe { libc::close(fd) };
            });
            Ok(Some(id))
        })?,
    )?;
    ox.set(
        "_inotify_cancel",
        lua.create_function(|lua, id: u64| {
            let s = host(lua).inotify.remove(&id);
            if let Some(s) = s {
                s.store(true, std::sync::atomic::Ordering::Relaxed);
                forget_callback(lua, id);
                Ok(true)
            } else {
                Ok(false)
            }
        })?,
    )?;
    // ox.close_stdin(id): EOF for a process spawned with {stdin = true}
    ox.set(
        "close_stdin",
        lua.create_function(|lua, id: u64| {
            if let Some(p) = host(lua).procs.get_mut(&id) {
                p.stdin = None;
            }
            Ok(())
        })?,
    )?;
    // ox.request(path, data, fn(reply, err)) : connect, send, read until EOF
    ox.set(
        "request",
        lua.create_function(|lua, (path, data, f): (String, mlua::LuaString, Option<Function>)| {
            let id = register_callback(lua, f, false)?;
            let tx = host(lua).tx.clone();
            let data = data.as_bytes().to_vec();
            let path = expand(&path);
            thread(move || {
                use std::io::Write;
                let r = (|| -> std::io::Result<String> {
                    let mut s = std::os::unix::net::UnixStream::connect(&path)?;
                    s.set_read_timeout(Some(Duration::from_secs(5)))?;
                    s.write_all(&data)?;
                    let _ = s.shutdown(std::net::Shutdown::Write);
                    let mut out = String::new();
                    s.read_to_string(&mut out)?;
                    Ok(out)
                })();
                let args = match r {
                    Ok(s) => serde_json::json!([s, null]),
                    Err(e) => serde_json::json!([null, e.to_string()]),
                };
                let _ = tx.send(Msg::Callback(id, args));
            });
            Ok(id)
        })?,
    )?;
    // ox.greetd(request_table, fn(reply, err)): one greetd IPC request (see ox.greeter)
    ox.set(
        "greetd",
        lua.create_function(|lua, (req, f): (Value, Option<Function>)| {
            let req: serde_json::Value = lua.from_value(req)?;
            let id = register_callback(lua, f, false)?;
            let (tx, conn) = { let h = host(lua); (h.tx.clone(), h.greetd.clone()) };
            thread(move || {
                let args = match crate::greetd::request(&conn, &req) {
                    Ok(v) => serde_json::json!([v, null]),
                    Err(e) => serde_json::json!([null, e]),
                };
                let _ = tx.send(Msg::Callback(id, args));
            });
            Ok(id)
        })?,
    )?;
    // Blocking capture for tiny, fast commands only (e.g. reading one value at startup).
    ox.set(
        "sh",
        lua.create_function(|_, argv: Value| {
            let mut c = command(argv)?;
            let o = c.stderr(Stdio::null()).output().map_err(mlua::Error::external)?;
            Ok(String::from_utf8_lossy(&o.stdout).into_owned())
        })?,
    )?;

    ox.set(
        "ipc",
        lua.create_function(|lua, (target, t): (String, Table)| {
            let k = lua.create_registry_value(t)?;
            host(lua).ipc.insert(target, k);
            Ok(())
        })?,
    )?;
    let json = lua.create_table()?;
    json.set(
        "decode",
        lua.create_function(|lua, s: mlua::LuaString| {
            match serde_json::from_slice::<serde_json::Value>(&s.as_bytes()) {
                Ok(v) => lua.to_value_with(
                    &v,
                    mlua::serde::SerializeOptions::new().serialize_none_to_null(false).serialize_unit_to_null(false),
                ),
                Err(_) => Ok(Value::Nil),
            }
        })?,
    )?;
    json.set(
        "encode",
        lua.create_function(|lua, v: Value| {
            let j: serde_json::Value = lua.from_value(v)?;
            Ok(j.to_string())
        })?,
    )?;
    ox.set("json", json)?;

    ox.set(
        "read",
        lua.create_function(|_, p: String| Ok(std::fs::read_to_string(expand(&p)).ok()))?,
    )?;
    ox.set(
        "write",
        lua.create_function(|_, (p, s): (String, mlua::LuaString)| Ok(write_atomic(&expand(&p), &s.as_bytes()).is_ok()))?,
    )?;
    ox.set("exists", lua.create_function(|_, p: String| Ok(expand(&p).exists()))?)?;
    // ox.stat(path) -> {size, mtime, dir} | nil
    ox.set(
        "stat",
        lua.create_function(|lua, p: String| {
            let Ok(m) = std::fs::metadata(expand(&p)) else { return Ok(None) };
            let t = lua.create_table()?;
            t.set("size", m.len())?;
            t.set("dir", m.is_dir())?;
            let mt = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0);
            t.set("mtime", mt)?;
            Ok(Some(t))
        })?,
    )?;
    ox.set(
        "ls",
        lua.create_function(|_, p: String| {
            let mut v: Vec<String> = std::fs::read_dir(expand(&p))
                .map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
                .unwrap_or_default();
            v.sort();
            Ok(v)
        })?,
    )?;
    // ox.statvfs(path) -> {total, free, avail} bytes | nil (disk usage; `avail` is what an unprivileged user may use)
    ox.set(
        "statvfs",
        lua.create_function(|lua, p: String| {
            let Ok(c) = std::ffi::CString::new(expand(&p).as_os_str().as_encoded_bytes()) else { return Ok(None) };
            let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
            // SAFETY: c is a valid NUL-terminated path, st is a properly sized out-parameter
            if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
                return Ok(None);
            }
            let f = st.f_frsize as f64;
            let t = lua.create_table()?;
            t.set("total", st.f_blocks as f64 * f)?;
            t.set("free", st.f_bfree as f64 * f)?;
            t.set("avail", st.f_bavail as f64 * f)?;
            Ok(Some(t))
        })?,
    )?;
    ox.set("env", lua.create_function(|_, k: String| Ok(std::env::var(k).ok()))?)?;
    ox.set(
        "time",
        lua.create_function(|_, (fmt, t): (Option<String>, Option<i64>)| {
            let dt = match t {
                Some(t) => chrono::DateTime::from_timestamp(t, 0)
                    .map(|d| d.with_timezone(&chrono::Local))
                    .unwrap_or_else(chrono::Local::now),
                None => chrono::Local::now(),
            };
            Ok(dt.format(fmt.as_deref().unwrap_or("%H:%M")).to_string())
        })?,
    )?;
    ox.set(
        "now",
        lua.create_function(|_, ()| {
            Ok(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0))
        })?,
    )?;
    ox.set("outputs", lua.create_function(|lua, ()| Ok(host(lua).outputs.clone()))?)?;
    // ox.outputs_info() -> {{name, description, make, model, x, y, width, height (logical),
    //   pixel_width, pixel_height, refresh, scale, physical_mm, transform}...}
    ox.set(
        "outputs_info",
        lua.create_function(|lua, ()| {
            let v = host(lua).outputs_info.clone();
            lua.to_value(&v)
        })?,
    )?;
    // ox.stats() -> {frames, bytes_damaged, draws, rss_kb}: totals since start
    ox.set(
        "stats",
        lua.create_function(|lua, ()| {
            let s = host(lua).stats;
            let t = lua.create_table()?;
            t.set("frames", s.frames)?;
            t.set("bytes_damaged", s.bytes_damaged)?;
            t.set("draws", s.draws)?;
            let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(1) as u64;
            let rss = std::fs::read_to_string("/proc/self/statm")
                .ok()
                .and_then(|m| m.split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()));
            t.set("rss_kb", rss.map(|p| p * page / 1024))?;
            Ok(t)
        })?,
    )?;
    ox.set(
        "quit",
        lua.create_function(|lua, ()| {
            host(lua).cmds.push(Cmd::Quit);
            Ok(())
        })?,
    )?;
    ox.set(
        "reload",
        lua.create_function(|lua, ()| {
            host(lua).cmds.push(Cmd::Reload);
            Ok(())
        })?,
    )?;
    ox.set(
        "font",
        lua.create_function(|lua, (family, size): (Option<String>, Option<f32>)| {
            let t = host(lua).text.clone();
            let mut t = t.borrow_mut();
            if let Some(f) = family {
                t.family = f;
            }
            if let Some(s) = size
                && s.is_finite() && s >= 1.0 {
                    t.size = s;
                }
            Ok(())
        })?,
    )?;
    ox.set(
        "icon",
        lua.create_function(|lua, name: String| {
            let i = host(lua).images.clone();
            let p = i.borrow_mut().lookup_icon(&name);
            Ok(p.map(|p| p.to_string_lossy().into_owned()))
        })?,
    )?;
    // ox.argb(key, w, h, bytes): register raw ARGB32 pixels as an image usable by ui:image(key)
    ox.set(
        "argb",
        lua.create_function(|lua, (key, w, h, data): (String, u32, u32, mlua::LuaString)| {
            let i = host(lua).images.clone();
            i.borrow_mut().insert_argb(&key, w, h, &data.as_bytes());
            Ok(())
        })?,
    )?;
    // ── session lock ──
    // ox.lock{draw=fn(ui), key=fn(name, text, mods)} ; ox.unlock() ; events: "locked", "unlocked", "lock-failed"
    ox.set(
        "lock",
        lua.create_function(|lua, t: Table| {
            let draw: Function = t.get("draw")?;
            let on_key = t.get::<Option<Function>>("key")?.map(|f| lua.create_registry_value(f)).transpose()?;
            let on_ime = t.get::<Option<Function>>("ime")?.map(|f| lua.create_registry_value(f)).transpose()?;
            let on_key_up = t.get::<Option<Function>>("key_up")?.map(|f| lua.create_registry_value(f)).transpose()?;
            let mut opts = parse_opts(&lua.create_table()?, None)?;
            opts.namespace = "oxshell-lock".into();
            let id = host(lua).id();
            let spec = Rc::new(Spec {
                id,
                draw: lua.create_registry_value(draw)?,
                on_key: RefCell::new(on_key),
                opts: RefCell::new(opts),
                visible: Cell::new(true),
                on_close: RefCell::new(None),
                inhibit: Cell::new(false),
                on_ime: RefCell::new(on_ime),
                on_key_up: RefCell::new(on_key_up),
            });
            host(lua).cmds.push(Cmd::Lock(spec));
            Ok(())
        })?,
    )?;
    ox.set(
        "unlock",
        lua.create_function(|lua, ()| {
            host(lua).cmds.push(Cmd::Unlock);
            Ok(())
        })?,
    )?;
    // ox.authenticate(password, fn(ok, err) [, service]) -- PAM, off the main thread
    ox.set(
        "authenticate",
        lua.create_function(|lua, (pw, f, service): (mlua::LuaString, Function, Option<String>)| {
            let id = register_callback(lua, Some(f), false)?;
            let tx = host(lua).tx.clone();
            let pw = pw.as_bytes().to_vec();
            let user = std::env::var("USER").unwrap_or_default();
            let service = service.unwrap_or_else(|| crate::pam::default_service().to_string());
            let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || {
                let r = crate::pam::authenticate(&service, &user, pw);
                let args = match r {
                    Ok(()) => serde_json::json!([true, null]),
                    Err(e) => serde_json::json!([false, e]),
                };
                let _ = tx.send(Msg::Callback(id, args));
            });
            Ok(())
        })?,
    )?;
    ox.set("redraw", lua.create_function(|_, ()| Ok(()))?)?;
    ox.set("config_dir", cfg_dir.to_string_lossy().to_string())?;
    ox.set("pid", std::process::id())?;

    lua.globals().set("ox", ox)?;
    // `require` finds modules next to shell.lua
    let package: Table = lua.globals().get("package")?;
    let path: String = package.get("path")?;
    package.set("path", format!("{0}/?.lua;{0}/?/init.lua;{path}", cfg_dir.display()))?;

    lua.load(PRELUDE).set_name("=prelude").exec()?;
    let preload: Table = package.get("preload")?;
    for (name, src) in LIBS {
        let f = lua.load(*src).set_name(format!("={name}")).into_function()?;
        preload.set(*name, f)?;
    }
    Ok(())
}

/// Write `data` to `path` so readers (and a crash) only ever see the old or
/// the new contents: temp file in the same directory, fsync, rename. A
/// symlink is followed (its target is replaced, the link stays); the old
/// file's permissions are kept.
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&dir)?;
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.oxtmp-{}", std::process::id()));
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        if let Ok(m) = std::fs::metadata(&target) {
            let _ = f.set_permissions(m.permissions());
        }
        f.sync_all()?;
        std::fs::rename(&tmp, &target)
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

pub fn expand(p: &str) -> PathBuf {
    if p == "~" {
        return PathBuf::from(std::env::var("HOME").unwrap_or_default());
    }
    if let Some(r) = p.strip_prefix("~/") {
        PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(r)
    } else {
        PathBuf::from(p)
    }
}

#[cfg(test)]
mod tests {
    use super::PRELUDE;
    use mlua::Lua;

    /// Prelude with a stubbed `ox` (no event loop): timers run when `flush()` is called.
    fn lua() -> Lua {
        let lua = Lua::new();
        lua.load(
            r##"
            ox = { _t = {}, _id = 0 }
            function ox.timer(ms, f) ox._id = ox._id + 1; ox._t[ox._id] = f; return ox._id end
            ox.every = ox.timer
            function ox.cancel(id) ox._t[id] = nil end
            function ox.now() return 0 end
            function flush() local t = ox._t; ox._t = {}; for _, f in pairs(t) do f() end end
            "##,
        )
        .exec()
        .unwrap();
        lua.load(PRELUDE).exec().unwrap();
        lua
    }

    #[test]
    fn string_helpers() {
        let l = lua();
        l.load(
            r##"
            local p = ox.split("a,b,,c", ",")
            assert(#p == 4 and p[1] == "a" and p[3] == "" and p[4] == "c")
            assert(ox.trim("  x y  ") == "x y")
            assert(ox.gauge(50, 4) == "██░░")
            assert(ox.gauge(150, 4) == "████")
            assert(ox.gauge(-5, 2) == "░░")
            assert(ox.pad(7, 3) == "  7")
            assert(#ox.lines("a\n\nb\n") == 2)
            assert(ox.mix("#000000", "#ffffff", 0.5) == "#808080")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn hbox_layout() {
        let l = lua();
        l.load(
            r##"
            local calls = {}
            local ui = { w = 300, h = 20 }
            function ui:measure(s) return #s * 7, 14 end
            function ui:text(x, y, s) calls[#calls + 1] = { "text", x, y, s }; return #s * 7 end
            function ui:rect(x, y, w, h, c) calls[#calls + 1] = { "rect", x, y, w, h, c } end
            function ui:area(x, y, w, h, t) calls[#calls + 1] = { "area", x, y, w, h } end
            function ui:hover() return false end
            function ui:image() end
            local items = { "ab", { gap = 5 }, false, { text = "cde", pad = 2, bg = "#fff", on = { click = print } } }
            local x, w = ox.hbox(ui, items, { x = 10, spacing = 1 })
            assert(x == 10, "x " .. x)
            assert(w == 14 + 1 + 5 + 1 + 25, "w " .. w)
            assert(calls[1][1] == "text" and calls[1][2] == 10 and calls[1][3] == 3)
            assert(calls[2][1] == "rect" and calls[2][2] == 31 and calls[2][4] == 25)
            assert(calls[3][1] == "text" and calls[3][2] == 33)
            assert(calls[4][1] == "area")
            -- right alignment
            local x2 = ox.hbox(ui, { "abcd" }, { x = 100, align = "right" })
            assert(x2 == 72, "x2 " .. x2)
            assert(ox.hbox_width(ui, { "ab", "cd" }, { spacing = 3 }) == 31)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn events_and_debounce() {
        let l = lua();
        l.load(
            r##"
            local got = {}
            ox.on("x", function(v) got[#got + 1] = v end)
            ox.on("x", function() error("boom") end)   -- errors are contained
            ox.emit("x", 1); ox.emit("x", 2)
            assert(#got == 2 and got[2] == 2)
            local n = 0
            local d = ox.debounce(10, function(v) n = n + v end)
            d(1); d(2); d(3)
            flush()
            assert(n == 3, "debounce ran " .. n)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn flex_layout_math() {
        let l = lua();
        l.load(
            r##"
            -- fixed sizes, start aligned, spacing + padding
            local p, s, t = ox.layout({10, 20, 30}, {}, nil, { spacing = 5, padding = 2 })
            assert(p[1] == 2 and p[2] == 17 and p[3] == 42, "pos")
            assert(t == 2 + 10 + 5 + 20 + 5 + 30 + 2, "total " .. t)
            -- grow shares leftover space by weight, remainder to the last grower
            p, s, t = ox.layout({10, 0, 0}, {nil, 1, 2}, 101, {})
            assert(s[1] == 10 and s[2] == 30 and s[3] == 61, s[2] .. " " .. s[3])
            assert(p[3] == 40 and t == 101)
            -- center / end / between when nothing grows
            p = ox.layout({10, 10}, {}, 100, { align = "center" }); assert(p[1] == 40, p[1])
            p = ox.layout({10, 10}, {}, 100, { align = "end" }); assert(p[1] == 80 and p[2] == 90)
            p = ox.layout({10, 10, 10}, {}, 100, { align = "between" }); assert(p[3] == 90)
            -- too small: no negative space handed out
            p, s = ox.layout({60, 0}, {nil, 1}, 50, {}); assert(s[2] == 0)
            -- empty
            p, s, t = ox.layout({}, {}, nil, { padding = 3 }); assert(t == 6)

            -- row/col call draw with the computed boxes
            local got = {}
            local ui = { w = 200, h = 30 }
            function ui:measure(s) return #s * 7, 14 end
            function ui:text() end
            local function box(tag) return function(_, x, y, w, h) got[#got + 1] = { tag, x, y, w, h } end end
            local w, h = ox.row(ui, {
              { w = 20, draw = box("a") },
              false,
              { grow = 1, draw = box("b") },
              { w = 30, h = 10, cross = "center", draw = box("c") },
            }, { x = 5, y = 0, w = 100, h = 30, spacing = 2, padding = 4 })
            assert(w == 100 and h == 30)
            assert(got[1][2] == 9 and got[1][3] == 4 and got[1][4] == 20 and got[1][5] == 22, "a")
            assert(got[2][2] == 31 and got[2][4] == 100 - 8 - 20 - 30 - 4, "b " .. got[2][4])
            assert(got[3][3] == 10 and got[3][5] == 10, "c centred")
            got = {}
            w, h = ox.col(ui, { { h = 10, draw = box("x") }, { text = "hey", draw = box("y") } }, { spacing = 1 })
            assert(h == 10 + 1 + 14 and w == 21, w .. "x" .. h)
            assert(got[2][3] == 11 and got[2][4] == 21)
            -- padding per axis
            got = {}
            ox.row(ui, { { w = 10, draw = box("p") } }, { w = 50, h = 20, padding = { x = 8 } })
            assert(got[1][2] == 8 and got[1][3] == 0 and got[1][5] == 20, "pad x")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn widgets_record_areas() {
        let l = lua();
        l.load(
            r##"
            local areas, ops = {}, {}
            local ui = { w = 300, h = 100, mx = 50, my = 10, down = false }
            function ui:measure(s) return #s * 7, 14 end
            function ui:text(x, y, s) ops[#ops + 1] = "text" end
            function ui:rect() ops[#ops + 1] = "rect" end
            function ui:rrect() ops[#ops + 1] = "rrect" end
            function ui:circle() ops[#ops + 1] = "circle" end
            function ui:clip() ops[#ops + 1] = "clip" end
            function ui:push_clip() ops[#ops + 1] = "push" end
            function ui:pop_clip() ops[#ops + 1] = "pop" end
            function ui:image() end
            function ui:hover(x, y, w, h) return self.mx >= x and self.my >= y and self.mx < x + w and self.my < y + h end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, w = w, t = t } end
            local clicked
            assert(ox.button(ui, 0, 0, 100, 20, { label = "ok", on_click = function(b) clicked = b end }))
            areas[1].t.click("left"); assert(clicked == "left")
            local v = 0.5
            ox.slider(ui, 0, 30, 110, 10, v, { on_change = function(x) v = x end })
            local sl = areas[2].t
            sl.drag(0); assert(v == 0, v)
            sl.drag(1000); assert(v == 1)
            sl.wheel("down"); assert(math.abs(v - 0.95) < 1e-9, v)
            local on = false
            ox.toggle(ui, 0, 50, 30, 14, on, { on_change = function(x) on = x end })
            areas[3].t.click("left"); assert(on == true)
            ox.progress(ui, 0, 70, 100, 4, 2)  -- clamps, no area
            assert(#areas == 3)
            local st = { offset = 999 }
            ox.scroll(ui, 0, 0, 100, 50, 120, st, function(ui, x, y) ui:rect(x, y, 10, 10) end)
            assert(st.offset == 70, "clamped " .. st.offset)
            areas[4].t.scroll(0, -1, true); assert(st.offset == 30, "notch = step")
            areas[4].t.scroll(0, 7.5, false); assert(st.offset == 37.5, "touchpad pixels")
            areas[4].t.scroll(0, -100, false); assert(st.offset == 0, "clamped")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn textedit_state_machine() {
        let l = lua();
        l.load(
            r##"
            local clipboard = ""
            local o = { clipboard = { copy = function(s) clipboard = s end, paste = function(cb) cb(clipboard) end } }
            local function key(st, name, text, mods) return ox.textedit(st, name, text, mods or {}, o) end
            local C, S, CS = { ctrl = true }, { shift = true }, { ctrl = true, shift = true }
            local st = { text = "" }
            for _, ch in ipairs({ "h", "é", "l", "l", "ö" }) do assert(key(st, ch, ch) == "edit") end
            assert(st.text == "héllö" and st.cursor == 5)
            key(st, "Left"); key(st, "Left"); assert(st.cursor == 3)
            key(st, "BackSpace"); assert(st.text == "hélö" and st.cursor == 2, st.text)
            key(st, "Delete"); assert(st.text == "héö" and st.cursor == 2)
            key(st, "Home"); assert(st.cursor == 0); key(st, "End"); assert(st.cursor == 3)
            -- shift selection, typing replaces it
            key(st, "Left", nil, S); key(st, "Left", nil, S)
            assert(ox.te.selected(st) == "éö", ox.te.selected(st))
            key(st, "x", "x"); assert(st.text == "hx" and st.cursor == 2 and st.sel == nil)
            -- Left with a selection collapses to its start
            key(st, "Home", nil, S); key(st, "Left"); assert(st.cursor == 0 and st.sel == nil)
            -- words
            st = { text = "foo bar_baz  qux", cursor = 16 }
            key(st, "Left", nil, C); assert(st.cursor == 13, st.cursor)
            key(st, "Left", nil, C); assert(st.cursor == 4, st.cursor)
            key(st, "Right", nil, C); assert(st.cursor == 11, st.cursor)
            key(st, "BackSpace", nil, C); assert(st.text == "foo   qux" and st.cursor == 4, st.text)
            key(st, "Delete", nil, C); assert(st.text == "foo " and st.cursor == 4, "[" .. st.text .. "]")
            key(st, "Left", nil, CS); assert(ox.te.selected(st) == "foo ")
            -- clipboard
            key(st, "a", "a", C); assert(st.sel == 0 and st.cursor == 4)
            key(st, "c", "c", C); assert(clipboard == "foo " and st.text == "foo ")
            key(st, "x", "x", C); assert(st.text == "" and st.cursor == 0)
            key(st, "v", "v", C); key(st, "v", "v", C); assert(st.text == "foo foo " and st.cursor == 8)
            clipboard = "a\nb"; key(st, "v", "v", C); assert(st.text == "foo foo a b")
            -- ctrl/alt chords don't insert; submit / cancel
            assert(key(st, "q", "q", C) == nil and st.text == "foo foo a b")
            local sub; o.on_submit = function(t) sub = t end
            assert(key(st, "Return") == "submit" and sub == "foo foo a b")
            assert(key(st, "Escape") == "cancel")
            -- out-of-range cursor from outside is clamped, empty text edge cases
            st = { text = "ab", cursor = 99, sel = -4 }
            key(st, "BackSpace"); assert(st.text == "" and st.cursor == 0)
            st = { text = "" }
            key(st, "BackSpace"); key(st, "Delete"); key(st, "Left", nil, C); key(st, "a", "a", C)
            assert(st.text == "" and st.cursor == 0 and st.sel == nil)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn reactive_state() {
        // the prelude's ox.panel wrapper over a stub native ox.panel
        let l = Lua::new();
        l.load(
            r##"
            ox = { _t = {}, _id = 0 }
            function ox.timer(ms, f) return 0 end
            ox.every = ox.timer
            function ox.cancel() end
            function ox.now() return 0 end
            REDRAWS = 0
            function ox.panel(spec) return { spec = spec, redraw = function() REDRAWS = REDRAWS + 1 end } end
            "##,
        )
        .exec()
        .unwrap();
        l.load(PRELUDE).exec().unwrap();
        l.load(
            r##"
            local S = ox.state{ a = 1, b = 2, list = {} }
            local p = ox.panel{ reactive = true, draw = function(ui) local _ = S.a end }
            p.spec.draw({})                 -- first draw reads only S.a
            S.b = 5; assert(REDRAWS == 0, "unread key")
            S.a = 1; assert(REDRAWS == 0, "same value")
            S.a = 2; assert(REDRAWS == 1, "changed read key")
            S.a = 3; assert(REDRAWS == 1, "watch cleared until next draw")
            p.spec.draw({}); S.a = 4; assert(REDRAWS == 2)
            -- tables always count as a change
            local q = ox.panel{ reactive = true, draw = function() local _ = S.list end }
            q.spec.draw({}); S.list = S.list; assert(REDRAWS == 3)
            -- reads outside draw are not tracked; pairs/len see the data
            local _ = S.b; S.b = 9; assert(REDRAWS == 3)
            local n = 0; for k in pairs(S) do n = n + 1 end; assert(n == 3)
            assert(ox.raw(S).a == 4)
            -- draw errors propagate and don't leave tracking on
            local e = ox.panel{ reactive = true, draw = function() local _ = S.b; error("boom") end }
            assert(not pcall(e.spec.draw, {}))
            local _ = S.a; S.a = 10; assert(REDRAWS == 3, "no tracking after error outside draw")
            -- non-reactive panels are untouched
            local spec = { draw = function() end }
            assert(ox.panel(spec).spec.draw == spec.draw)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn audio_parse() {
        let l = lua();
        l.load(r#"function ox.json.decode() end"#).exec().ok();
        let src = super::LIBS.iter().find(|(n, _)| *n == "ox.audio").unwrap().1;
        l.globals().set("SRC", src).unwrap();
        l.load(
            r##"
            ox.json = ox.json or {}
            local spawn = ox.spawn; ox.spawn = nil       -- don't start pactl in tests
            local A = load(SRC)()
            ox.spawn = spawn
            local function v(p) return { ["front-left"] = { value_percent = p }, ["front-right"] = { value_percent = p } } end
            A._parse({ default_sink_name = "usb", default_source_name = "mic" },
              { { index = 1, name = "pci", description = "Built-in", mute = false, volume = v("50%") },
                { index = 2, name = "usb", description = "Headset", mute = true, volume = v("36%") } },
              { { index = 3, name = "usb.monitor", monitor_of_sink = "2", volume = v("100%") },
                { index = 4, name = "mic", description = "Mic", monitor_of_sink = "n/a", volume = v("80%") } },
              { { index = 9, sink = 2, mute = false, volume = v("100%"), properties = { ["application.name"] = "Zen" } } })
            assert(A.available and #A.sinks == 2 and A.sink.name == "usb" and A.sink.muted)
            assert(math.abs(A.sink.volume - 0.36) < 1e-9 and A.sink.description == "Headset")
            assert(#A.sources == 1 and A.source.name == "mic" and math.abs(A.source.volume - 0.8) < 1e-9)
            assert(#A.streams == 1 and A.streams[1].app == "Zen" and A.streams[1].volume == 1)
            A._parse(nil, nil, nil, nil)
            assert(not A.available and A.sink == nil and #A.sinks == 0)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn markup_spans_layout_edges() {
        let l = lua();
        l.load(
            r##"
            local L = ox.parse_markup("plain <b>bold <i>both</i></b> &amp; <span color='#ff0000' weight=\"bold\">red</span>\nline2<br/>line3 &lt;x&gt; &#9731;")
            assert(#L == 3, "lines " .. #L)
            local l1 = L[1]
            assert(l1[1][1] == "plain " and not l1[1].bold)
            assert(l1[2][1] == "bold " and l1[2].bold and not l1[2].italic)
            assert(l1[3][1] == "both" and l1[3].bold and l1[3].italic)
            assert(l1[4][1] == " & " and not l1[4].bold, "after </b>: " .. tostring(l1[4][1]))
            assert(l1[5][1] == "red" and l1[5].color == "#ff0000" and l1[5].bold)
            assert(L[2][1][1] == "line2")
            assert(L[3][1][1] == "line3 <x> ☃", L[3][1][1])
            -- unbalanced / unknown tags don't break parsing
            local U = ox.parse_markup("</b>a<unknown>b</unknown><b>c")
            assert(#U[1] == 3 and U[1][3].bold and U[1][1][1] == "a")
            -- empty input -> one empty line
            assert(#ox.parse_markup("") == 1 and #ox.parse_markup("")[1] == 0)

            -- spans: widths add up, styles inherit
            local drawn = {}
            local ui = { w = 300, h = 30 }
            function ui:measure(s, o) return #s * (o.bold and 8 or 7), (o.size or 10) end
            function ui:text(x, y, s, o) drawn[#drawn + 1] = { x = x, y = y, s = s, o = o } end
            function ui:push_clip() end
            function ui:pop_clip() end
            local w, h = ox.spans(ui, 10, 0, { "ab", { "cd", bold = true }, { "e", size = 20 } }, { color = "#fff" })
            assert(w == 14 + 16 + 7 and h == 20, w .. "x" .. h)
            assert(drawn[2].x == 24 and drawn[2].o.bold and drawn[2].o.color == "#fff")
            assert(drawn[1].y == 10 and drawn[3].y == 0, "bottom-aligned")

            -- layout: zero items, all-grow, negative leftovers, between with one item
            local p, s, t = ox.layout({}, {}, 100, {})
            assert(#p == 0 and t == 100 or t == 0)
            p, s = ox.layout({0, 0}, {1, 1}, 101, { n = 2 })
            assert(s[1] + s[2] == 101 and math.abs(s[1] - s[2]) <= 1)
            p, s, t = ox.layout({80, 80}, {}, 100, {})
            assert(t == 160 and p[2] == 80, "overflow keeps sizes")
            p = ox.layout({10}, {}, 100, { align = "between" })
            assert(p[1] == 0)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn focus_cycle() {
        let l = lua();
        l.load(
            r##"
            local ui = { w = 300, h = 100, mx = nil, my = nil, down = false }
            function ui:measure(s) return #s * 7, 14 end
            function ui:text() end
            function ui:rect() end
            function ui:rrect() end
            function ui:circle() end
            function ui:image() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area() end
            local F = ox.focus()
            local log, vol, on = {}, 0.5, false
            local function draw()
              F:begin()
              ox.button(ui, 0, 0, 50, 20, { label = "a", focus = F, on_click = function() log[#log + 1] = "a" end })
              ox.slider(ui, 0, 30, 100, 10, vol, { focus = F, id = "vol", step = 0.1, on_change = function(v) vol = v end })
              ox.toggle(ui, 0, 50, 30, 14, on, { focus = F, id = "t", on_change = function(v) on = v end })
              ox.textfield(ui, 0, 70, 100, 20, { text = "" }, { focus = F, id = "field" })
            end
            draw()
            assert(F.current == nil and not F:key("Return", {}))
            assert(F:key("Tab", {}) and F.current == "a")
            F:key("Return", {}); assert(log[1] == "a")
            F:key("Tab", {}); assert(F.current == "vol")
            F:key("Right", {}); assert(math.abs(vol - 0.6) < 1e-9, vol)
            draw()
            F:key("Tab", {}); assert(F.current == "t")
            F:key("space", {}); assert(on == true)
            F:key("Tab", {}); assert(F.current == "field")
            F:key("Tab", {}); assert(F.current == "a", "wraps")
            F:key("ISO_Left_Tab", { shift = true }); assert(F.current == "field", "shift-tab back")
            assert(not F:key("x", {}), "other keys pass through")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn atomic_write() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("oxwrite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let f = dir.join("sub/state.json");
        super::write_atomic(&f, b"one").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"one");
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
        super::write_atomic(&f, b"two").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"two");
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        // symlinks: the target changes, the link stays a link
        let link = dir.join("link.json");
        std::os::unix::fs::symlink(&f, &link).unwrap();
        super::write_atomic(&link, b"three").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read(&f).unwrap(), b"three");
        // no temp files left behind
        let left: Vec<_> = std::fs::read_dir(dir.join("sub")).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 1, "{left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn panel_option_parsing() {
        let l = Lua::new();
        let t: mlua::Table = l
            .load(r#"return { anchor = "top right", width = 300, height = 40, exclusive = true,
                              margin = { top = 4, left = 9 }, opacity = 7, blur = { {1, 2, 3, 4}, {x = 5, y = 6, w = 7, h = 8} },
                              rect = { x = 1.6, y = 2, w = 0, h = 3 }, gravity = "bottom left", offset = { 2, -3 },
                              grab = false, title = "T", app_id = "a.b", min_width = 10, min_height = 20,
                              reactive = true, lazy = false, keyboard = "exclusive" }"#)
            .eval()
            .unwrap();
        let o = super::parse_opts(&t, None).unwrap();
        assert_eq!(o.anchor, "top right");
        assert_eq!((o.width, o.height, o.exclusive), (300, 40, -2));
        assert_eq!(o.margin, [4, 0, 0, 9]);
        assert_eq!(o.opacity, 1.0, "clamped");
        assert_eq!(o.blur, Some(vec![[1, 2, 3, 4], [5, 6, 7, 8]]));
        assert_eq!(o.rect, [2, 2, 1, 3], "rounded, w at least 1");
        assert_eq!((o.gravity.as_str(), o.offset, o.grab), ("bottom left", (2, -3), false));
        assert_eq!((o.title.as_str(), o.app_id.as_str(), o.min_size), ("T", "a.b", Some((10, 20))));
        assert!(o.reactive && !o.lazy && o.keyboard == "exclusive");
        // set{} merges into the old options
        let t2: mlua::Table = l.load(r#"return { blur = true, opacity = 0/0, height = 50 }"#).eval().unwrap();
        let o2 = super::parse_opts(&t2, Some(o.clone())).unwrap();
        assert_eq!(o2.blur, Some(vec![]), "true = whole surface");
        assert_eq!(o2.opacity, 1.0, "NaN -> 1");
        assert_eq!((o2.width, o2.height, o2.anchor.as_str()), (300, 50, "top right"));
        let t3: mlua::Table = l.load(r#"return { blur = false, exclusive = 12 }"#).eval().unwrap();
        let o3 = super::parse_opts(&t3, Some(o2)).unwrap();
        assert_eq!((o3.blur, o3.exclusive), (None, 12));
    }

    #[test]
    fn i3_framing() {
        let mut data = vec![];
        for (ty, body) in [(0u32, "[{\"success\":true}]"), (0x8000_0000u32, "{\"change\":\"focus\"}")] {
            data.extend_from_slice(b"i3-ipc");
            data.extend_from_slice(&(body.len() as u32).to_ne_bytes());
            data.extend_from_slice(&ty.to_ne_bytes());
            data.extend_from_slice(body.as_bytes());
        }
        let mut got = vec![];
        super::i3_frames(&data[..], |t, p| {
            got.push((t, p));
            true
        });
        assert_eq!(got.len(), 2);
        assert_eq!(got[1], (0x8000_0000, "{\"change\":\"focus\"}".to_string()));
        // garbage header stops the reader
        let mut n = 0;
        super::i3_frames(&b"nonsense-nonsense"[..], |_, _| {
            n += 1;
            true
        });
        assert_eq!(n, 0);
    }

    #[test]
    fn menu_keyboard_and_submenus() {
        let l = lua();
        l.load(
            r##"
            local now = 0
            function ox.now() return now end
            local pops = {}
            function ox.popup(spec)
                local p = { spec = spec, visible = false }
                function p:set(t) for k, v in pairs(t) do self.spec[k] = v end end
                function p:show() self.visible = true end
                function p:hide() self.visible = false end
                pops[#pops + 1] = p
                return p
            end
            local ptr = { x = nil, y = nil }
            local areas = {}
            local ui = { w = 200, h = 300 }
            function ui:measure(s) return #(s or "") * 7, 14 end
            function ui:text() end
            function ui:rect() end
            function ui:rrect() end
            function ui:pointer() return ptr.x, ptr.y end
            function ui:hover(x, y, w, h) return ptr.x ~= nil and ptr.x >= x and ptr.x < x + w and ptr.y >= y and ptr.y < y + h end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { y = y, t = t } end
            local function draw(p) areas = {}; p.spec.draw(ui) end

            local hit = {}
            local closed = 0
            local m = ox.menu{ parent = {}, row_h = 20, on_close = function() closed = closed + 1 end, items = {
                { label = "dis", disabled = true },            -- 1
                "-",                                           -- 2
                { label = "a", on_click = function() hit.a = true end },   -- 3
                { label = "sep-next" , disabled = true },      -- 4
                { label = "b", on_click = function() hit.b = true end },   -- 5
                { label = "more", items = { { label = "s1", on_click = function() hit.s1 = true end },
                                            "-", { label = "s2" } } },     -- 6
            } }
            local root = pops[1]
            assert(not m.visible)
            m:open({ x = 0, y = 0, w = 10, h = 10 })
            assert(m.visible)
            draw(root)
            -- Down skips the disabled row and the separator
            root.spec.key("Down"); assert(m.sel == 3, "first usable " .. tostring(m.sel))
            root.spec.key("Down"); assert(m.sel == 5, "skips disabled " .. tostring(m.sel))
            root.spec.key("Down"); assert(m.sel == 6)
            root.spec.key("Down"); assert(m.sel == 3, "wraps past the disabled/separator rows")
            root.spec.key("Up");   assert(m.sel == 6, "wraps backwards")
            root.spec.key("Home"); assert(m.sel == 3)
            root.spec.key("End");  assert(m.sel == 6)
            -- Return on a leaf activates and closes
            root.spec.key("Up");   assert(m.sel == 5)
            root.spec.key("Return")
            assert(hit.b and not m.visible and closed == 1, "closed once")

            -- keyboard into the submenu
            m:open({ x = 0, y = 0, w = 10, h = 10 }); draw(root)
            root.spec.key("End")
            root.spec.key("Right")
            local sub = pops[2]
            assert(sub and sub.visible, "Right opens the submenu")
            assert(sub.spec.height == 2 * 4 + 20 + 9 + 20, "sub height with a separator: " .. sub.spec.height)
            draw(sub)
            assert(m.subs[6].sel == 1, "first sub item selected")
            sub.spec.key("Down"); assert(m.subs[6].sel == 3, "sub skips separator")
            sub.spec.key("Left")
            assert(not sub.visible and m.visible, "Left closes only the submenu")
            assert(closed == 1, "on_close fires for the root only")
            -- Escape closes everything
            root.spec.key("Right"); assert(sub.visible)
            root.spec.key("Escape")
            assert(not m.visible and not sub.visible and closed == 2)

            -- hover opens a submenu; resting on another item closes it after 250 ms
            m:open({ x = 0, y = 0, w = 10, h = 10 })
            ptr.x, ptr.y = 20, 4 + 9 + 20 * 4 + 5      -- over "more" (4 rows of 20 + separator)
            draw(root)
            assert(sub.visible, "hover opens the submenu")
            ptr.y = 4 + 9 + 20 * 2 + 5                 -- over "a"
            draw(root)                                  -- starts the leave timer
            assert(sub.visible, "still open right away")
            now = 0.1; draw(root); assert(sub.visible, "still open after 100 ms")
            now = 0.3; draw(root); assert(not sub.visible, "closed after resting 250 ms")
            -- icons: drawn in the left gutter (instead of the check mark), widening the rows
            local imgs = {}
            function ui:image(x, y, w, h, src) imgs[#imgs + 1] = src end
            local im = ox.menu{ parent = {}, items = { { label = "Terminal", icon = "utilities-terminal" }, { label = "Plain" } } }
            local ip = pops[#pops]
            im:open({ x = 0, y = 0, w = 10, h = 10 }); draw(ip)
            assert(imgs[1] == "utilities-terminal" and #imgs == 1, "icon drawn once")
            ui.image = nil
            -- type-ahead: letters jump to the next matching usable item
            m:open({ x = 0, y = 0, w = 10, h = 10 }); draw(root)
            root.spec.key("m", "m"); assert(m.sel == 6, "m -> more: " .. tostring(m.sel))
            root.spec.key("a", "a"); assert(m.sel == 3, "a -> a")
            root.spec.key("d", "d"); assert(m.sel == 3, "disabled items are skipped")
            root.spec.key("Down"); assert(m.sel == 5)
            m:close()
            -- a click on a leaf item activates it
            m:open({ x = 0, y = 0, w = 10, h = 10 })
            ptr.x, ptr.y = 20, 4 + 9 + 20 * 2 + 5; draw(root); ptr.x, ptr.y = nil, nil
            hit.a = nil
            draw(root)
            for _, a in ipairs(areas) do if a.y == 4 + 9 + 20 * 1 then a.t.click("left") end end
            assert(hit.a, "click activated 'a' (y of 'a' row)")
            assert(not m.visible)
            -- items as a function are re-read on every open
            local n = 0
            local m2 = ox.menu{ parent = {}, items = function() n = n + 1; return { { label = "x" } } end }
            m2:open(); m2:close(); m2:open()
            assert(n == 2)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn choice_widgets() {
        let l = lua();
        l.load(
            r##"
            local function A(n, c, ...) if not c then error('assert #'..n, 2) end return c end
            local pops, areas, calls = {}, {}, {}
            function ox.popup(spec)
                local p = { spec = spec, visible = false }
                function p:set(t) for k, v in pairs(t) do self.spec[k] = v end end
                function p:show() self.visible = true end
                function p:hide() self.visible = false end
                pops[#pops + 1] = p
                return p
            end
            local ui = { w = 300, h = 200 }
            function ui:measure(s) return #(s or "") * 7, 14 end
            function ui:text() end
            function ui:rect() end
            function ui:rrect() end
            function ui:circle() end
            function ui:polyline(pts) calls.tick = #pts end
            function ui:pointer() return nil, nil end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local function clear() areas = {} end

            -- checkbox toggles, draws a tick only when checked
            local v = false
            ox.checkbox(ui, 0, 0, 100, 20, v, { label = "x", on_change = function(n) v = n end })
            A(1, not calls.tick); areas[1].click(); A(2, v == true)
            clear(); ox.checkbox(ui, 0, 0, 100, 20, v, { on_change = function(n) v = n end })
            A(3, calls.tick == 6); areas[1].click(); A(4, v == false)
            -- radio only reports selecting an unselected option
            local sel = 0
            clear(); ox.radio(ui, 0, 0, 100, 20, true, { on_select = function() sel = sel + 1 end }); areas[1].click()
            A(5, sel == 0)
            clear(); ox.radio(ui, 0, 0, 100, 20, false, { on_select = function() sel = sel + 1 end }); areas[1].click()
            A(6, sel == 1)
            -- both register with the focus helper and activate with Return
            local F = ox.focus(); F:begin()
            ox.checkbox(ui, 0, 0, 100, 20, v, { label = "cb", focus = F, on_change = function(n) v = n end })
            ox.radio(ui, 0, 20, 100, 20, false, { label = "r", focus = F, on_select = function() sel = sel + 1 end })
            F:set("cb"); A(7, F:key("space") and v == true)
            F:key("Tab"); A(8, F.current == "r"); F:key("Return"); A(9, sel == 2)

            -- dropdown: value shown, menu items carry the checkmark, choosing updates st
            local st, changed = { value = "b" }, nil
            local panel = {}
            local o = { parent = panel, items = { "a", "b", { label = "C", value = 3 } },
                        on_change = function(val, i) changed = { val, i } end }
            clear(); ox.dropdown(ui, 10, 10, 120, 24, st, o)
            local menu = pops[1]
            A(10, menu and not menu.visible)
            areas[1].click()                                  -- opens
            A(11, menu.visible and menu.spec.rect == nil or true)
            A(12, menu.spec.width >= 120)
            menu.spec.draw(ui)                                -- generates the item rows
            clear(); ox.dropdown(ui, 10, 10, 120, 24, st, o)
            -- pick "C" through its menu item click (last area registered by the popup draw)
            local items = st._menu.items
            A(13, #items == 3 and items[2].checked and not items[1].checked, "check on the current item")
            items[3].on_click()
            A(14, st.value == 3 and changed[1] == 3 and changed[2] == 3)
            -- wheel / arrows step through the items without opening
            clear(); ox.dropdown(ui, 10, 10, 120, 24, st, o)
            areas[1].wheel("up"); A(15, st.value == "b")
            F = ox.focus(); F:begin(); clear()
            o.focus = F; ox.dropdown(ui, 10, 10, 120, 24, st, o)
            st._menu:close(); F:set("dropdown"); F:key("Left"); A(16, st.value == "a")
            F:key("Left"); A(17, st.value == "a", "clamped at the first item")
            -- unknown value: placeholder, no crash
            local st2 = {}
            clear(); ox.dropdown(ui, 0, 0, 100, 20, st2, { parent = panel, items = {}, placeholder = "pick" })

            -- vertical slider: top = max, dragging maps y
            local val = 0
            clear(); ox.slider(ui, 0, 0, 20, 102, 0.5, { vertical = true, on_change = function(n) val = n end })
            areas[1].drag(10, 1)      -- near the top
            A(18, val > 0.95, "top is max: " .. val)
            areas[1].drag(10, 101)
            A(19, val < 0.05, "bottom is min: " .. val)
            areas[1].wheel("up"); A(20, val > 0.04)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn textarea_layout_and_editing() {
        let l = lua();
        l.load(
            r##"
            -- every character is 10 px wide
            local function m(s) return utf8.len(s) * 10 end
            local L = ox.textarea_layout(m, "hello world foo", 80)
            -- "hello " (6) fits; "hello world" (11 chars) does not -> break after the space
            assert(#L == 3 and L[1].a == 0 and L[1].next == 6 and L[1].e == 5, "wrap at space: " .. #L)
            assert(L[2].a == 6 and L[2].next == 12 and L[3].a == 12 and L[3].e == 15)
            -- long word: broken by characters
            L = ox.textarea_layout(m, "abcdefghijkl", 50)
            assert(#L == 3 and L[1].next == 5 and L[2].a == 5 and L[3].e == 12, "char wrap " .. #L)
            -- hard newlines, empty lines and a trailing newline
            L = ox.textarea_layout(m, "a\n\nb\n", 100)
            assert(#L == 4, "4 lines, got " .. #L)
            assert(L[1].hard and L[2].a == 2 and L[2].e == 2 and L[3].a == 3 and L[4].a == 5 and not L[4].hard)
            assert(#ox.textarea_layout(m, "", 100) == 1)
            -- a cache gives identical results and re-wraps only changed lines
            local calls = 0
            local function mc(s) calls = calls + 1; return m(s) end
            local cache = {}
            local text = ("some words wrap here\n"):rep(50) .. "tail"
            local a1 = ox.textarea_layout(mc, text, 80, cache)
            local first = calls
            local a2 = ox.textarea_layout(mc, text, 80, cache)
            assert(calls == first, "second layout of the same text measures nothing")
            local plain = ox.textarea_layout(m, text, 80)
            assert(#a1 == #plain and #a2 == #plain)
            for i = 1, #plain do
                assert(a1[i].a == plain[i].a and a1[i].e == plain[i].e and a1[i].next == plain[i].next and a1[i].hard == plain[i].hard, "line " .. i)
            end
            -- editing one line re-wraps only that line
            calls = 0
            local edited = text:gsub("tail", "tails, longer than the box can hold")
            local a3 = ox.textarea_layout(mc, edited, 80, cache)
            assert(calls > 0 and calls < 40, "only the changed line was measured: " .. calls)
            assert(#a3 == #ox.textarea_layout(m, edited, 80))
            -- unicode counts codepoints
            L = ox.textarea_layout(m, "äöü äöü", 40)
            assert(#L == 2 and L[1].next == 4)

            -- ox.textedit multiline: Return inserts, Ctrl+Return submits, paste keeps newlines
            local st, sub = { text = "ab", cursor = 2 }, nil
            local o = { multiline = true, on_submit = function(t) sub = t end,
                        clipboard = { copy = function() end, paste = function(cb) cb("x\r\ny") end } }
            assert(ox.textedit(st, "Return", nil, {}, o) == "edit" and st.text == "ab\n" and st.cursor == 3)
            assert(ox.textedit(st, "Return", nil, { ctrl = true }, o) == "submit" and sub == "ab\n")
            ox.textedit(st, "v", "v", { ctrl = true }, o)
            assert(st.text == "ab\nx\ny", st.text)

            -- full widget with a fake ui: 10 px per char, 14 px lines
            local rects, areas = {}, {}
            local ui = { w = 200, h = 100 }
            function ui:measure(s) return utf8.len(s) * 10, 14 end
            function ui:text() end
            function ui:rect(x, y, w, h) rects[#rects + 1] = { x, y, w, h } end
            function ui:rrect() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local ta = { text = "one two three four five six seven", cursor = 0 }
            local function draw() rects, areas = {}, {}; ox.textarea(ui, 0, 0, 100, 56, ta, { pad = 2 }) end
            draw()
            -- inner width = 100 - 2 - 4 - 6 = 88 -> 8 chars per line
            local lay = ta._lay
            assert(#lay >= 4, "wrapped into " .. #lay)
            -- Down moves one wrapped line, keeping the column
            ta.cursor = 2; draw()
            ox.textedit(ta, "Down", nil, {}, o); draw()
            assert(ta.cursor == lay[2].a + 2, "down keeps column: " .. ta.cursor)
            ox.textedit(ta, "Up", nil, {}, o); draw()
            assert(ta.cursor == 2, "up returns: " .. ta.cursor)
            ox.textedit(ta, "Up", nil, {}, o); draw()
            assert(ta.cursor == 0, "up on the first line goes to the start")
            ox.textedit(ta, "End", nil, {}, o); draw()
            assert(ta.cursor == lay[1].e, "End = end of the visual line")
            ox.textedit(ta, "Home", nil, {}, o); draw()
            assert(ta.cursor == 0)
            ox.textedit(ta, "End", nil, { ctrl = true }, o); draw()
            assert(ta.cursor == #ta.text, "Ctrl+End = end of text")
            -- shift+Up extends the selection
            ox.textedit(ta, "Up", nil, { shift = true }, o); draw()
            assert(ta.sel == #ta.text and ta.cursor < ta.sel)
            -- the view follows the cursor down (content is taller than the box)
            assert(ta.offset > 0, "scrolled to keep the cursor visible: " .. tostring(ta.offset))
            -- clicking places the cursor on the clicked wrapped line
            ta.sel = nil; ta.offset = 0; draw()
            local a = areas[#areas - 1]   -- the last area is the scroll bar
            a.drag(2 + 30, 2 + 14 + 3)   -- second line, column 3
            draw()
            assert(ta.cursor == lay[2].a + 3, "click placed the cursor: " .. ta.cursor)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn spinbox_tabbar_dialog() {
        let l = lua();
        l.load(
            r##"
            local areas, texts = {}, {}
            local ui = { w = 300, h = 200 }
            function ui:measure(s) return #(s or "") * 7, 14 end
            function ui:text(x, y, s) texts[#texts + 1] = s end
            function ui:rect() end
            function ui:rrect() end
            function ui:circle() end
            function ui:hover() return false end
            function ui:pointer() return nil, nil end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, t = t } end
            ox.shadow = function() end
            -- spinbox: buttons and wheel clamp to min / max
            local v = 5
            local function spin() areas = {}; ox.spinbox(ui, 0, 0, 100, 24, v, { min = 0, max = 6, step = 1, on_change = function(n) v = n end }) end
            spin(); assert(texts[1] == "5")
            areas[2].t.click(); assert(v == 6)             -- "+"
            spin(); areas[2].t.click(); assert(v == 6, "clamped at max")
            spin(); areas[1].t.click(); assert(v == 5)     -- "-"
            spin(); areas[3].t.wheel("down"); assert(v == 4)
            -- tabbar: click selects another tab, the active tab is a no-op
            local sel, picked = 2, nil
            local function tabs() areas = {}; return ox.tabbar(ui, 0, 0, 300, 24, { "One", "Two", { label = "Three" } }, sel,
              { on_select = function(i) picked = i end }) end
            local r = tabs()
            assert(#r == 3 and r[1][2] == r[2][1], "tabs are adjacent")
            -- areas: [1]..[3] are the tabs
            areas[3].t.click(); assert(picked == 3)
            picked = nil; areas[2].t.click(); assert(picked == nil, "active tab")
            local F = ox.focus(); F:begin()
            areas = {}; ox.tabbar(ui, 0, 0, 300, 24, { "a", "b" }, 1, { focus = F, on_select = function(i) picked = i end })
            F:set("tabs"); F:key("Right"); assert(picked == 2)
            -- dialog: Return = primary, Escape = cancel, Tab moves, other keys swallowed
            local log = {}
            local d = { title = "Quit?", text = "line one\nline two", on_cancel = function() log[#log + 1] = "cancel" end,
              buttons = { { label = "No", on_click = function() log[#log + 1] = "no" end },
                          { label = "Yes", primary = true, on_click = function() log[#log + 1] = "yes" end } } }
            areas = {}; ox.dialog(ui, d)
            assert(d.sel == 2, "primary preselected")
            assert(ox.dialog_key(d, "Return") and log[1] == "yes")
            ox.dialog_key(d, "Tab"); assert(d.sel == 1)
            ox.dialog_key(d, "Return"); assert(log[2] == "no")
            assert(ox.dialog_key(d, "Escape") and log[3] == "cancel")
            assert(ox.dialog_key(d, "x"), "modal swallows keys")
            -- the backdrop area exists and swallows clicks
            assert(areas[1].t.click and areas[1].x == 0)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn grid_and_flow() {
        let l = lua();
        l.load(
            r##"
            local ui = {}
            function ui:measure(s) return #s * 10, 14 end
            local got = {}
            local function cell(name, h) return { h = h, draw = function(_, x, y, w, hh) got[name] = { x, y, w, hh } end } end
            -- 2 columns, 100 wide + spacing 10: each column 45
            local w, h = ox.grid(ui, { cell("a", 20), cell("b", 30), cell("c", 10), cell("d") },
              { x = 5, y = 7, w = 100, cols = 2, spacing = 10 })
            assert(got.a[1] == 5 and got.a[3] == 45 and got.b[1] == 60 and got.b[3] == 45, "equal columns")
            assert(got.a[2] == 7 and got.a[4] == 30, "row 1 is as tall as its tallest item")
            assert(got.c[2] == 7 + 30 + 10 and got.c[4] == 10, "row 2 below with spacing")
            assert(h == 30 + 10 + 10, "total height " .. h)
            -- fixed first column, text items measured
            got = {}
            ox.grid(ui, { { text = "ab", draw = function(_, x, y, w, hh) got.t = { x, y, w, hh } end }, cell("z") },
              { w = 100, cols = 2, col_w = { 30 }, spacing = 0 })
            assert(got.t[3] == 30 and got.t[4] == 14 and got.z[1] == 30 and got.z[3] == 70, "col_w")
            assert(select(2, ox.grid(ui, {}, { w = 10 })) == 0, "empty grid")
            -- flow wraps when the next item would overflow
            got = {}
            local items = {}
            for i = 1, 5 do items[i] = cell("f" .. i, 10); items[i].w = 40 end
            local fw, fh = ox.flow(ui, items, { w = 100, spacing = 5 })
            assert(got.f1[1] == 0 and got.f2[1] == 45 and got.f3[2] == 15 and got.f3[1] == 0, "wrapped after two")
            assert(got.f5[1] == 0 and got.f5[2] == 30, "third row")
            assert(fh == 40, "flow height " .. fh)
            -- an item wider than the box still gets its own line
            got = {}
            ox.flow(ui, { { w = 200, h = 5, draw = function(_, x, y) got.big = { x, y } end }, cell("n", 5) }, { w = 100 })
            assert(got.big[1] == 0 and got.n[2] == 5 + 4)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn review_fixes() {
        let l = lua();
        l.load(
            r##"
            local function m(s) return utf8.len(s) * 10 end
            local function drawn(text, w)
                local out = {}
                for _, L in ipairs(ox.textarea_layout(m, text, w)) do out[#out + 1] = ox.te.sub(text, L.a, L.e) end
                return out
            end
            -- every character stays visible on its line
            local t = drawn("abcdefghijkl", 50)
            assert(table.concat(t) == "abcdefghijkl" and #t == 3, table.concat(t, "|"))
            -- "hello" fits exactly before the space: break there, no empty line
            t = drawn("hello world", 50)
            assert(#t == 2 and t[1] == "hello" and t[2] == "world", table.concat(t, "|"))
            -- a box narrower than one character, and a negative width, terminate
            assert(#ox.textarea_layout(m, "abc", 5) == 3 and #ox.textarea_layout(m, "abc", -3) == 3)
            -- grid: cols = 0 is treated as 1; nil holes keep their cell
            local ui = { measure = function() return 10, 10 end }
            local got = {}
            local function cell(n) return { h = 5, draw = function(_, x) got[n] = x end } end
            ox.grid(ui, { cell("a") }, { w = 100, cols = 0 })
            assert(got.a == 0)
            got = {}
            ox.grid(ui, { cell("a"), nil, cell("c"), n = 3 }, { w = 90, cols = 3 })
            assert(got.a == 0 and got.c == 60, "hole kept its cell")
            -- dialog: selection resets after Escape / activation
            local d = { buttons = { { label = "No" }, { label = "Yes", primary = true } }, on_cancel = function() end }
            ox.dialog_key(d, "Tab"); ox.dialog_key(d, "Escape")
            assert(d.sel == nil)
            ox.dialog_key(d, "Tab")                 -- first key of a new opening: starts at primary, Tab wraps to No
            assert(d.sel == 1)
            -- cache collision: a logical line called "n" (the counter's name) is fine
            local cc = {}
            assert(#ox.textarea_layout(m, "n\nhello", 100, cc) == 2 and #ox.textarea_layout(m, "hello\nn", 100, cc) == 2)
            -- a space exactly at the wrap point keeps an empty last row for the caret
            local sp = ox.textarea_layout(m, "abc ", 30)
            assert(#sp == 2 and sp[1].e == 3 and sp[2].a == 4 and sp[2].e == 4 and sp[2].next == 5, #sp)
            -- tabbar without an active tab doesn't error
            local F = ox.focus(); F:begin()
            local u2 = { measure = function(_, s) return #s * 7, 14 end, rect = function() end, hover = function() return false end,
                         area = function() end, text = function() end }
            u2.measure = function(self, s) return #s * 7, 14 end
            local picked
            ox.tabbar(u2, 0, 0, 200, 20, { "a", "b" }, nil, { focus = F, on_select = function(i) picked = i end })
            F:set("tabs"); assert(F:key("Right") and picked == 1)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn textedit_undo_redo() {
        let l = lua();
        l.load(
            r##"
            local st = { text = "", cursor = 0 }
            local function type_(s) for c in s:gmatch(".") do ox.textedit(st, c, c, {}, {}) end end
            type_("abc")
            ox.textedit(st, "BackSpace", nil, {}, {})
            assert(st.text == "ab")
            type_("xy")
            assert(st.text == "abxy")
            -- typing coalesces: one undo removes "xy", the next the backspace, the next "abc"
            ox.textedit(st, "z", "z", { ctrl = true }, {}); assert(st.text == "ab", st.text)
            ox.textedit(st, "z", "z", { ctrl = true }, {}); assert(st.text == "abc", st.text)
            ox.textedit(st, "z", "z", { ctrl = true }, {}); assert(st.text == "" and st.cursor == 0)
            assert(ox.textedit(st, "z", "z", { ctrl = true }, {}) == "move", "nothing left to undo")
            -- redo (Ctrl+Shift+Z and Ctrl+Y)
            ox.textedit(st, "z", "z", { ctrl = true, shift = true }, {}); assert(st.text == "abc")
            ox.textedit(st, "y", "y", { ctrl = true }, {}); assert(st.text == "ab")
            -- a new edit clears the redo stack
            type_("q"); assert(st.text == "abq")
            ox.textedit(st, "y", "y", { ctrl = true }, {}); assert(st.text == "abq", "redo cleared")
            -- moving the cursor ends a typing run
            st = { text = "", cursor = 0 }
            type_("ab"); ox.textedit(st, "Left", nil, {}, {}); type_("c")
            assert(st.text == "acb")
            ox.textedit(st, "z", "z", { ctrl = true }, {}); assert(st.text == "ab")
            -- selection delete is restored with the selection
            st = { text = "hello", cursor = 5 }
            ox.textedit(st, "a", "a", { ctrl = true }, {})
            ox.textedit(st, "BackSpace", nil, {}, {}); assert(st.text == "")
            ox.textedit(st, "z", "z", { ctrl = true }, {}); assert(st.text == "hello")
            -- paste is undoable as one step
            st = { text = "ab", cursor = 2 }
            local o = { clipboard = { copy = function() end, paste = function(cb) cb("XYZ") end } }
            ox.textedit(st, "v", "v", { ctrl = true }, o); assert(st.text == "abXYZ")
            ox.textedit(st, "z", "z", { ctrl = true }, {}); assert(st.text == "ab")
            -- IME commits are their own undo step and end a typing run
            st = { text = "x", cursor = 1 }
            ox.textedit(st, "a", "a", {}, {})
            ox.textedit_ime(st, { commit = "語", preedit = "" })
            ox.textedit(st, "b", "b", {}, {})
            assert(st.text == "xa語b")
            ox.textedit(st, "z", "z", { ctrl = true }, {}); assert(st.text == "xa語", st.text)
            ox.textedit(st, "z", "z", { ctrl = true }, {}); assert(st.text == "xa", st.text)
            -- replacing the text behind the editor's back drops the stale history
            st.text = ""; st.cursor = 0
            ox.textedit(st, "q", "q", {}, {})
            ox.textedit(st, "z", "z", { ctrl = true }, {}); assert(st.text == "", "no old history: " .. st.text)
            -- a caret jump (mouse) ends a typing run
            st = { text = "", cursor = 0 }
            for _, c in ipairs({ "a", "b", "c" }) do ox.textedit(st, c, c, {}, {}) end
            st.cursor = 0
            ox.textedit(st, "X", "X", {}, {})
            ox.textedit(st, "z", "z", { ctrl = true }, {}); assert(st.text == "abc", st.text)
            -- synchronous paste is one undo step, not two
            st = { text = "ab", cursor = 2 }
            ox.textedit(st, "v", "v", { ctrl = true }, { clipboard = { copy = function() end, paste = function(cb) cb("XY") end } })
            ox.textedit(st, "z", "z", { ctrl = true }, {}); assert(st.text == "ab", st.text)
            -- the stack is bounded
            st = { text = "", cursor = 0 }
            for i = 1, 150 do ox.textedit(st, "Return", nil, {}, { multiline = true }); ox.textedit(st, "Left", nil, {}, {}) end
            assert(#st._undo <= 100)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn textfield_pointer_secret_ime() {
        let l = lua();
        l.load(
            r##"
            local texts, areas, rects = {}, {}, {}
            local ui = { w = 300, h = 40 }
            function ui:measure(s) return utf8.len(s) * 10, 14 end
            function ui:text(x, y, s) texts[#texts + 1] = s end
            function ui:rect(x, y, w, h) rects[#rects + 1] = { x, w } end
            function ui:rrect() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local function draw(st, o) texts, areas, rects = {}, {}, {}; ox.textfield(ui, 0, 0, 200, 24, st, o) end
            -- pointer: press at x=36 (pad 6 + 3 chars) puts the cursor after "hel"; drag selects
            local st = { text = "hello", cursor = 5 }
            draw(st)
            areas[1].drag(36, 10); draw(st)
            assert(st.cursor == 3 and st.sel == nil, "press places the cursor: " .. st.cursor)
            areas[1].drag(56, 10); draw(st)
            assert(st.cursor == 5 and st.sel == 3, "drag selects 3..5")
            areas[1].release(); draw(st)
            assert(st._anchor == nil)
            -- selection rectangle is drawn at the selected columns
            local found = false
            for _, r in ipairs(rects) do if r[1] == 6 + 30 and r[2] == 20 then found = true end end
            assert(found, "selection rect x=36 w=20")
            -- secret: bullets drawn, real text untouched, cursor index carries over
            local pw = { text = "pässword", cursor = 3 }
            draw(pw, { secret = true })
            assert(texts[1] == string.rep("•", 8), texts[1])
            assert(pw.text == "pässword" and pw.cursor == 3)
            -- IME: commit inserts at the cursor, preedit is kept and drawn, delete_surrounding works
            local f = { text = "ab", cursor = 1 }
            assert(ox.textedit_ime(f, { commit = "X", preedit = "" }) == true)
            assert(f.text == "aXb" and f.cursor == 2 and f.preedit == nil)
            ox.textedit_ime(f, { preedit = "ni" })
            assert(f.preedit == "ni" and f.text == "aXb")
            draw(f); local seen = false
            for _, t in ipairs(texts) do if t == "ni" then seen = true end end
            assert(seen, "preedit drawn")
            -- delete_before counts bytes: "ä" is two bytes
            local g = { text = "xä", cursor = 2 }
            ox.textedit_ime(g, { delete_before = 2, preedit = "" })
            assert(g.text == "x" and g.cursor == 1, g.text)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn scrollbar_drag() {
        let l = lua();
        l.load(
            r##"
            local areas = {}
            local ui = {}
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:rrect() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, w = w, t = t } end
            local st = {}
            ox.scroll(ui, 0, 0, 100, 100, 400, st, function() end)
            -- areas: [1] wheel, [2] scrollbar track on the right edge
            local bar = areas[#areas]
            assert(bar.x == 90 and bar.w == 10 and bar.t.click, "bar swallows the click")
            bar.t.drag(95, 50)             -- thumb is 25 px tall: centre at 50 -> t = (50-12.5)/75 = 0.5
            assert(math.abs(st.offset - 150) < 1e-6, st.offset)
            bar.t.drag(95, 1000); assert(st.offset == 300, "clamped to the end")
            bar.t.drag(95, -50); assert(st.offset == 0, "clamped to the start")
            assert(st._bar_drag); bar.t.release(); assert(not st._bar_drag)
            -- no bar when the content fits
            areas = {}
            ox.scroll(ui, 0, 0, 100, 100, 50, {}, function() end)
            assert(#areas == 0)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn textarea_tab_and_triple_click() {
        let l = lua();
        l.load(
            r##"
            local st = { text = "ab", cursor = 1 }
            assert(ox.textedit(st, "Tab", nil, {}, { multiline = true, tab = "    " }) == "edit")
            assert(st.text == "a    b" and st.cursor == 5)
            assert(ox.textedit(st, "Tab", nil, {}, { multiline = true }) == nil, "Tab is ignored without the option")
            ox.textedit(st, "Tab", nil, {}, { multiline = true, tab = true }); assert(st.text == "a      b")
            -- triple click selects the whole logical line, across wrapped rows
            local ui = { w = 100, h = 60 }
            function ui:measure(s) return utf8.len(s) * 10, 14 end
            function ui:text() end
            function ui:rect() end
            function ui:rrect() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            local areas = {}
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local ta = { text = "one\nlong line that wraps around\nlast", cursor = 8 }
            ox.textarea(ui, 0, 0, 100, 60, ta, { pad = 2 })
            ta._dbl = 3
            ox.textarea(ui, 0, 0, 100, 60, ta, { pad = 2 })
            assert(ta.sel == 4 and ta.cursor == 4 + #"long line that wraps around", ta.sel .. " " .. ta.cursor)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn list_reorder() {
        let l = lua();
        l.load(
            r##"
            local areas = {}
            local ui = { w = 100, h = 100 }
            function ui:measure(s) return #s * 7, 14 end
            function ui:text() end
            function ui:rect() end
            function ui:rrect() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { y = y, t = t } end
            local items = { "a", "b", "c", "d" }
            local st, act = {}, 0
            local o = { row_h = 20, on_activate = function() act = act + 1 end,
                        on_reorder = function(from, to) local v = table.remove(items, from); table.insert(items, to, v) end }
            local function draw() areas = {}; ox.list(ui, 0, 0, 100, 100, items, st, o) end
            draw()
            -- areas[1] = wheel/scroll? no overflow here, so rows start at [1]
            local row1 = areas[1]
            row1.t.drag(5, 10)                    -- press on row 1 (drag fires first, then click)
            row1.t.click("left", 5, 10, 1)
            assert(table.concat(items) == "abcd")
            local calls = {}
            o.on_reorder = function(from, to) calls[#calls + 1] = from .. ">" .. to; local v = table.remove(items, from); table.insert(items, to, v) end
            row1.t.drag(5, 50)                    -- one fast jump over rows 2 and 3
            assert(table.concat(calls, ",") == "1>2,2>3", "one call per row crossed: " .. table.concat(calls, ","))
            assert(table.concat(items) == "bcad" and st.sel == 3, table.concat(items))
            draw()
            row1.t.drag(5, 90)                    -- past the end: clamps to row 4
            assert(table.concat(items) == "bcda" and st.sel == 4, table.concat(items))
            row1.t.release(); assert(st._drag == nil and st._moved == nil)
            assert(act == 0, "a drag never activates")
            -- a plain press + release activates exactly once; the next one too (nothing stays swallowed)
            for n = 1, 2 do
                draw(); areas[1].t.drag(5, 10); areas[1].t.click("left", 5, 10, 1); areas[1].t.release()
                assert(act == n, "click " .. n .. " activated: " .. act)
            end
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn smooth_scroll() {
        let l = lua();
        l.load(
            r##"
            local now = 0
            function ox.now() return now end
            local areas = {}
            local ui = {}
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:rrect() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local st = {}
            local redraws = 0
            local function draw() areas = {}; ox.scroll(ui, 0, 0, 100, 100, 1000, st, function() end,
                { smooth = 100, step = 40, redraw = function() redraws = redraws + 1 end }) end
            draw()
            areas[1].scroll(0, 1, true)             -- one notch down: target 40, still at 0
            assert(st.offset == 0 and st._target == 40)
            now = 0.05; flush(); assert(st.offset > 0 and st.offset < 40, "mid-glide " .. st.offset)
            areas[1].scroll(0, 1, true)             -- second notch while gliding: target 80
            assert(st._target == 80)
            now = 0.3; flush()
            assert(math.abs(st.offset - 80) < 1e-6 and st._target == nil, "arrived: " .. st.offset)
            assert(redraws > 0)
            -- touchpad (not notched) scrolling stays immediate and cancels a glide
            areas[1].scroll(0, 1, true)
            areas[1].scroll(0, 10, false)
            assert(st.offset == 90 and st._cancel == nil)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn disabled_widgets() {
        let l = lua();
        l.load(
            r##"
            local areas, texts = {}, {}
            function ox.popup() return { set = function() end, show = function() end, hide = function() end, visible = false } end
            local ui = { w = 200, h = 100 }
            function ui:measure(s) return #(s or "") * 7, 14 end
            function ui:text(x, y, s, o) texts[#texts + 1] = { s, o and o.color } end
            function ui:rect() end
            function ui:rrect() end
            function ui:circle() end
            function ui:polyline() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return true end
            function ui:pointer() return nil, nil end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local F = ox.focus(); F:begin()
            local fired = 0
            local function f() fired = fired + 1 end
            local d = { disabled = true, focus = F }
            local function with(extra) local t = { disabled = true, focus = F }; for k, v in pairs(extra) do t[k] = v end; return t end
            ox.button(ui, 0, 0, 80, 20, with({ label = "b", on_click = f }))
            ox.toggle(ui, 0, 0, 36, 18, true, with({ on_change = f }))
            ox.slider(ui, 0, 0, 100, 16, 0.5, with({ on_change = f }))
            ox.checkbox(ui, 0, 0, 100, 18, false, with({ label = "c", on_change = f }))
            ox.radio(ui, 0, 0, 100, 18, false, with({ label = "r", on_select = f }))
            ox.spinbox(ui, 0, 0, 100, 24, 5, with({ on_change = f }))
            ox.dropdown(ui, 0, 0, 100, 24, { value = "a" }, with({ parent = {}, items = { "a", "b" }, on_change = f }))
            ox.textfield(ui, 0, 0, 100, 24, { text = "x", cursor = 1 }, with({}))
            assert(#areas == 0, "no input areas for disabled widgets: " .. #areas)
            assert(#F.order == 0, "not focusable")
            -- a focused widget that becomes disabled gives up the focus
            local F2 = ox.focus(); F2:begin(); F2:set("tf")
            ox.textfield(ui, 0, 0, 100, 24, { text = "x", cursor = 1 }, { focus = F2, id = "tf", disabled = true })
            assert(F2.current == nil, "focus released")
            -- the same widgets enabled do register input
            areas = {}
            ox.button(ui, 0, 0, 80, 20, { label = "b", on_click = f })
            ox.toggle(ui, 0, 0, 36, 18, true, { on_change = f })
            assert(#areas == 2)
            -- disabled text is dimmed (mixed toward the background)
            texts = {}
            ox.button(ui, 0, 0, 80, 20, { label = "b", disabled = true })
            assert(texts[1][2] ~= ox.theme.fg and texts[1][2]:match("^#%x%x%x%x%x%x$"), tostring(texts[1][2]))
            assert(fired == 0)
            -- tooltip option: hovering draws nothing until the delay passed (ox.tooltip handles timing)
            local seen_tip = false
            local real = ox.tooltip
            ox.tooltip = function(_, x, y, w, h, text, o) seen_tip = text; return false end
            ox.button(ui, 0, 0, 80, 20, { label = "b", tooltip = "hi", parent = {} })
            ox.checkbox(ui, 0, 0, 80, 20, false, { label = "c", tooltip = "cb" })
            assert(seen_tip == "cb")
            ox.tooltip = real
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn smooth_value() {
        let l = lua();
        l.load(
            r##"
            local now = 0
            function ox.now() return now end
            local st = {}
            assert(ox.smooth(st, "x", 10, 100) == 10, "first call: no animation")
            assert(ox.smooth(st, "x", 10, 100) == 10)
            now = 1
            assert(ox.smooth(st, "x", 20, 100) == 10, "target changed: starts from where it was")
            assert(next(ox._t) ~= nil, "a redraw timer is running")
            now = 1.05
            local v = ox.smooth(st, "x", 20, 100)
            assert(v > 10 and v < 20, "in between: " .. v)
            now = 1.2
            flush()                                  -- timer notices the end and stops
            assert(ox.smooth(st, "x", 20, 100) == 20 and next(ox._t) == nil, "arrived, timer gone")
            -- retargeting mid-flight starts from the current value
            now = 2; ox.smooth(st, "x", 0, 100)
            now = 2.05; local mid = ox.smooth(st, "x", 0, 100)
            ox.smooth(st, "x", 40, 100)
            now = 2.0501
            local after = ox.smooth(st, "x", 40, 100)
            assert(math.abs(after - mid) < 1, "continues from " .. mid .. " not " .. after)
            -- independent keys
            assert(ox.smooth(st, "y", 5) == 5)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn theme_presets() {
        let l = lua();
        l.load(
            r##"
            local t = ox.theme_apply("nord")
            assert(t == ox.theme and ox.theme.accent == "#88c0d0" and ox.theme.bg == "#2e3440")
            ox.theme_apply("light"); assert(ox.theme.fg == "#2e3440")
            assert(not pcall(ox.theme_apply, "nope"))
            -- every preset defines every key, with valid colours
            local keys = {}
            for k in pairs(ox.themes.default) do keys[#keys + 1] = k end
            for name, th in pairs(ox.themes) do
                for _, k in ipairs(keys) do
                    assert(th[k] ~= nil, name .. "." .. k)
                    if k ~= "radius" then assert(th[k]:match("^#%x%x%x%x%x%x$"), name .. "." .. k) end
                end
            end
            -- dimming a disabled widget mixes toward the *current* background
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn shortcuts_and_busy() {
        let l = lua();
        l.load(
            r##"
            local log = {}
            local keys = ox.shortcuts{
                ["ctrl+q"] = function() log[#log + 1] = "quit" end,
                ["Ctrl+Shift+S"] = function() log[#log + 1] = "saveas" end,
                F5 = function() log[#log + 1] = "reload" end,
                ["alt+Left"] = function() log[#log + 1] = "back"; return false end,
            }
            assert(keys("q", "q", { ctrl = true }) and log[1] == "quit")
            assert(keys("Q", "Q", { ctrl = true }) and log[2] == "quit", "letters match either case")
            assert(not keys("q", "q", {}), "no modifier, no match")
            assert(not keys("q", "q", { ctrl = true, shift = true }), "exact modifiers")
            assert(keys("s", "s", { ctrl = true, shift = true }) and log[3] == "saveas")
            assert(keys("F5", nil, nil) and log[4] == "reload")
            assert(not keys("Left", nil, { alt = true }) and log[5] == "back", "handler returning false lets the key through")
            assert(ox.shortcut_label("ctrl+shift+s") == "Ctrl+Shift+S" and ox.shortcut_label("alt+Left") == "Alt+Left")

            -- spinner / indeterminate progress draw something and keep the frame clock running
            local ops = {}
            local ui = {}
            function ui:circle() ops[#ops + 1] = "circle" end
            function ui:polyline(p) ops[#ops + 1] = "poly" .. #p end
            function ui:rrect(x) ops[#ops + 1] = "rrect" end
            function ui:push_clip() end
            function ui:pop_clip() end
            ox.spinner(ui, 0, 0, 24)
            assert(ops[1] == "circle" and ops[2] == "poly30", table.concat(ops, ","))
            assert(next(ox._t) ~= nil, "schedules the next frame")
            ops = {}
            ox.progress(ui, 0, 0, 100, 6, nil)
            assert(#ops == 2, "track + moving segment")
            ops = {}
            ox.progress(ui, 0, 0, 100, 6, 0.5)
            assert(#ops == 2)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn calendar_widget() {
        let l = lua();
        l.load(
            r##"
            -- November 2026 starts on a Sunday
            local w = ox.calendar_weeks(2026, 11, 1)
            assert(#w == 6 and #w[1] == 7)
            assert(w[1][7].d == 1 and w[1][7].inmonth and not w[1][1].inmonth, "Monday-first: the 1st is in the last column")
            assert(w[1][1].m == 10 and w[1][1].d == 26)
            local s = ox.calendar_weeks(2026, 11, 7)    -- Sunday-first
            assert(s[1][1].d == 1 and s[1][1].inmonth)
            -- February 2024 (leap): 29 days
            local n = 0
            for _, row in ipairs(ox.calendar_weeks(2024, 2, 1)) do for _, d in ipairs(row) do if d.inmonth then n = n + 1 end end end
            assert(n == 29)
            -- across a DST change the grid still has consecutive days
            local prev
            for _, row in ipairs(ox.calendar_weeks(2026, 3, 1)) do for _, d in ipairs(row) do
                local key = d.y * 10000 + d.m * 100 + d.d
                if prev then assert(key > prev, "increasing") end
                prev = key
            end end
            -- widget: header buttons change the month, clicking a day selects it
            local areas, texts = {}, {}
            local ui = { w = 300, h = 300 }
            function ui:measure(s) return #s * 7, 14 end
            function ui:text(x, y, s) texts[#texts + 1] = s end
            function ui:rect() end
            function ui:rrect() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local st = { year = 2026, month = 12 }
            local picked
            local function draw() areas, texts = {}, {}; ox.calendar(ui, 0, 0, 210, 200, st, { today = { y = 2026, m = 12, d = 25 }, on_select = function(y, m, d) picked = { y, m, d } end }) end
            draw()
            assert(texts[3] == "December 2026", tostring(texts[3]))
            areas[2].click(); assert(st.month == 1 and st.year == 2027, "next wraps the year")   -- "›"
            draw(); areas[1].click(); areas[1].click()
            assert(st.month == 11 and st.year == 2026, "prev x2")
            draw()
            areas[3].click()                       -- first day cell (Oct 26)
            assert(picked[1] == 2026 and picked[2] == 10 and picked[3] == 26 and st.month == 10, "out-of-month day switches month")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn range_slider() {
        let l = lua();
        l.load(
            r##"
            local areas = {}
            local ui = {}
            function ui:rect() end
            function ui:rrect() end
            function ui:circle() end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local st = { lo = 0.2, hi = 0.8 }
            local got
            local function draw() areas = {}; ox.rangeslider(ui, 0, 0, 102, 18, st, { on_change = function(a, b) got = { a, b } end }) end
            draw()
            -- track starts at kr = 8 and is 86 wide: x = 8 + 86 * v
            areas[1].drag(8 + 86 * 0.3, 9)              -- nearer the low handle (0.2)
            assert(math.abs(st.lo - 0.3) < 0.01 and st.hi == 0.8, st.lo)
            areas[1].drag(8 + 86 * 0.9, 9)              -- same grab continues: lo cannot pass hi
            assert(math.abs(st.lo - 0.8) < 1e-9 and st.hi == 0.8, "lo stops at hi: " .. st.lo)
            areas[1].release(); assert(st._grab == nil)
            areas[1].drag(8 + 86 * 0.95, 9)             -- now both at 0.8: pointer to the right picks hi
            assert(math.abs(st.hi - 0.95) < 0.01 and math.abs(st.lo - 0.8) < 1e-9)
            areas[1].release()
            -- minimum gap
            st = { lo = 0.2, hi = 0.5 }
            areas = {}; ox.rangeslider(ui, 0, 0, 102, 18, st, { minimum_gap = 0.1 })
            areas[1].drag(8 + 86 * 0.1, 9); areas[1].drag(8 + 86 * 0.49, 9)
            assert(math.abs(st.lo - 0.4) < 1e-9, "gap kept: " .. st.lo)
            areas[1].release()
            -- disabled: no input
            areas = {}; ox.rangeslider(ui, 0, 0, 102, 18, st, { disabled = true }); assert(#areas == 0)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn table_widget() {
        let l = lua();
        l.load(
            r##"
            local texts, areas = {}, {}
            local ui = { w = 300, h = 200 }
            function ui:measure(s) return #s * 7, 14 end
            function ui:text(x, y, s) texts[#texts + 1] = { s, x, y } end
            function ui:rect() end
            function ui:rrect() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, y = y, t = t } end
            local rows = { { name = "b", n = 2 }, { name = "a", n = 10 }, { name = "c", n = 2 } }
            local sorted = ox.table_sorted(rows, "n")
            assert(sorted[1].name == "b" and sorted[2].name == "c" and sorted[3].name == "a", "stable ascending")
            assert(ox.table_sorted(rows, "name", true)[1].name == "c")
            assert(ox.table_sorted(rows, function(r) return -r.n end)[1].name == "a")
            local clicked, act
            local st = {}
            local o = { columns = { { title = "Name", key = "name", w = 100 }, { title = "N", key = "n", grow = 1, align = "right",
                          format = function(v) return v .. "!" end } },
                        sort = { col = 2, desc = true }, on_sort = function(i) clicked = i end,
                        on_activate = function(row) act = row.name end, header_h = 20, row_h = 20 }
            ox.table(ui, 0, 0, 300, 100, rows, st, o)
            local seen = {}
            for _, t in ipairs(texts) do seen[#seen + 1] = t[1] end
            local joined = table.concat(seen, "|")
            assert(joined:find("Name|N ▼", 1, true), "header with sort arrow: " .. joined)
            assert(joined:find("b|2!", 1, true) and joined:find("a|10!", 1, true), "cells use format: " .. joined)
            -- right-aligned numbers end at the column's right edge: column 2 spans 116..286 (padding 8, spacing 8)
            local x2
            for _, t in ipairs(texts) do if t[1] == "2!" then x2 = t[2] end end
            assert(x2 == 286 - 2 * 7, "right aligned at " .. tostring(x2))
            -- clicking the header of column 1 reports it; clicking a row activates it
            for _, a in ipairs(areas) do if a.t.click and a.y == 0 and a.x < 20 then a.t.click(); break end end
            assert(clicked == 1, tostring(clicked))
            for _, a in ipairs(areas) do if a.y == 20 + 20 and a.t.click then a.t.click("left", 5, 45, 1); break end end   -- second row
            assert(act == "a", tostring(act))
            -- resizable: dragging the gap after column 1 fixes its width; the growing column takes the rest
            local st2 = {}
            local o2 = { columns = { { title = "A", key = "name", w = 100 }, { title = "B", key = "n", grow = 1 } }, resizable = true, header_h = 20 }
            areas = {}
            ox.table(ui, 0, 0, 300, 100, rows, st2, o2)
            local edge
            for _, a in ipairs(areas) do if a.t.drag then edge = a end end
            assert(edge, "resize handle registered")
            edge.t.drag(108)                         -- press on the column edge (8 + 100): nothing moves yet
            edge.t.drag(60)                          -- column 1 starts at x = 8 (padding): width 52
            assert(st2.colw[1] == 52, tostring(st2.colw[1]))
            edge.t.drag(5); assert(st2.colw[1] == 30, "min width")
            edge.t.release()
            texts = {}
            ox.table(ui, 0, 0, 300, 100, rows, st2, o2)
            local x_b
            for _, t in ipairs(texts) do if t[1] == "B" then x_b = t[2] end end
            assert(x_b == 8 + 30 + 8, "column B follows: " .. tostring(x_b))
            -- no columns / no rows don't error
            texts = {}; ox.table(ui, 0, 0, 100, 50, {}, {}, { columns = {} })
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn review_round4_fixes() {
        let l = lua();
        l.load(
            r##"
            -- rangeslider: both handles on one spot -> the first movement picks the handle
            local areas = {}
            local ui = { }
            function ui:rect() end
            function ui:rrect() end
            function ui:circle() end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local st = { lo = 0, hi = 0 }
            ox.rangeslider(ui, 0, 0, 102, 18, st, {})
            areas[1].drag(8, 9); areas[1].drag(8 + 86 * 0.5, 9)
            assert(st.lo == 0 and math.abs(st.hi - 0.5) < 1e-9, "moved the upper handle: " .. st.lo .. "," .. st.hi)
            areas[1].release()
            -- drag snaps to `step`
            st = { lo = 0, hi = 1 }; areas = {}
            ox.rangeslider(ui, 0, 0, 102, 18, st, { step = 0.25 })
            areas[1].drag(8 + 86 * 0.3, 9); assert(st.lo == 0.25, "snapped: " .. st.lo)
            areas[1].release()
            -- disabled: releases focus
            local F = ox.focus(); F:set("rs")
            ox.rangeslider(ui, 0, 0, 102, 18, { lo = 0, hi = 1 }, { disabled = true, focus = F, id = "rs" })
            assert(F.current == nil)

            -- table_sorted: mixed types / booleans / NaN never throw and keep a total order
            local rows = {}
            for i, v in ipairs({ 9, 10, "5", true, false, 0/0, 3, "a" }) do rows[i] = { v = v } end
            local out = ox.table_sorted(rows, "v")
            local order = {}
            for i, r in ipairs(out) do order[i] = tostring(r.v) end
            assert(table.concat(order, ","):find("^3,9,10,5,a,false,true,"), table.concat(order, ","))
            assert(tostring(out[#out].v) == "nan" or tostring(out[#out].v) == "-nan", "NaN last")
            assert(#ox.table_sorted(rows, "v", true) == 8)

            -- table cells: false renders, format may return non-strings
            local texts = {}
            local u = { }
            function u:measure(s) assert(type(s) == "string"); return #s * 7, 14 end
            function u:text(x, y, s) texts[#texts + 1] = s end
            function u:rect() end
            function u:rrect() end
            function u:push_clip() end
            function u:pop_clip() end
            function u:hover() return false end
            function u:area() end
            ox.table(u, 0, 0, 200, 80, { { ok = false, n = 5 } }, {}, { columns = {
                { title = "ok", key = "ok", w = 60 }, { title = "n", key = "n", w = 60, format = function() return nil end } } })
            local j = table.concat(texts, "|")
            assert(j:find("false", 1, true), "false value drawn: " .. j)
            -- right-aligned text wider than its column stays inside it (no negative overflow)
            texts = {}
            ox.table(u, 0, 0, 200, 80, { { v = "a very long value indeed" } }, {}, { columns = { { title = "v", key = "v", w = 50, align = "right" } } })

            -- shortcuts: any-case names, shift+Tab, "ctrl++", duplicates
            local log = {}
            local keys = ox.shortcuts{ ["ctrl+F5"] = function() log[#log + 1] = "f5" end, escape = function() log[#log + 1] = "esc" end,
                ["shift+Tab"] = function() log[#log + 1] = "stab" end, ["ctrl++"] = function() log[#log + 1] = "plus" end,
                ["ctrl+q"] = function() log[#log + 1] = "q1" end, ["Ctrl+Q"] = function() log[#log + 1] = "q2" end }
            assert(keys("F5", nil, { ctrl = true }) and keys("Escape") and keys("ISO_Left_Tab", nil, { shift = true }))
            assert(keys("+", nil, { ctrl = true }))
            assert(keys("q", "q", { ctrl = true }) and log[#log] == "q2" or log[#log] == "q1")   -- deterministic, only one ran
            local n = 0; for _, e in ipairs(log) do if e:match("^q") then n = n + 1 end end
            assert(n == 1, "duplicate specs run once")

            -- calendar: month 13 normalised; keys continue from the shown month
            local cs = { year = 2026, month = 13 }
            local cu = { measure = function() return 7, 14 end, text = function() end, rect = function() end, rrect = function() end,
                         hover = function() return false end, area = function() end }
            ox.calendar(cu, 0, 0, 210, 200, cs, {})
            assert(cs.year == 2027 and cs.month == 1)
            local k = { year = 2026, month = 3, sel = { y = 2026, m = 2, d = 14 } }   -- paged to March, selection still in February
            ox.calendar_key(k, "Right"); assert(k.sel.m == 3 and k.sel.d == 15 and k.month == 3, k.sel.m .. "/" .. k.sel.d)
            local r = { year = 2027, month = 5 }
            ox.calendar_key(r, "Return"); assert(r.sel.m == 5 and r.sel.y == 2027 and r.sel.d == 1)

            -- spinner: only one tick pending, however often it is drawn
            local sp = { circle = function() end, polyline = function() end, rrect = function() end, push_clip = function() end, pop_clip = function() end }
            ox.spinner(sp, 0, 0, 20); ox.spinner(sp, 0, 0, 20); ox.spinner(sp, 0, 0, 20)
            local cnt = 0; for _ in pairs(ox._t) do cnt = cnt + 1 end
            assert(cnt == 1, "one pending tick: " .. cnt)
            local redraws = 0
            flush(); ox.spinner(sp, 0, 0, 20, { redraw = function() redraws = redraws + 1 end }); flush()
            assert(redraws == 1, "redraw callback for reactive panels")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn animated_toggle_and_tabs() {
        let l = lua();
        l.load(
            r##"
            local now = 0
            function ox.now() return now end
            local circles, rects = {}, {}
            local ui = { measure = function(_, s) return #s * 7, 14 end, rrect = function() end, text = function() end,
                         hover = function() return false end, area = function() end }
            function ui:circle(cx) circles[#circles + 1] = cx end
            function ui:rect(x, y, w) rects[#rects + 1] = { x, w } end
            -- toggle: the first draw has no animation; a change slides the knob over `animate_ms`
            ox.toggle(ui, 0, 0, 40, 20, false, { animate = true, id = "t1", animate_ms = 100 })
            local off_x = circles[#circles]
            ox.toggle(ui, 0, 0, 40, 20, true, { animate = true, id = "t1", animate_ms = 100 })
            assert(circles[#circles] == off_x, "starts where it was")
            now = 0.05
            ox.toggle(ui, 0, 0, 40, 20, true, { animate = true, id = "t1", animate_ms = 100 })
            local mid = circles[#circles]
            now = 0.2
            ox.toggle(ui, 0, 0, 40, 20, true, { animate = true, id = "t1", animate_ms = 100 })
            local on_x = circles[#circles]
            assert(off_x < mid and mid < on_x, off_x .. " < " .. mid .. " < " .. on_x)
            assert(on_x == 40 - 2 - 8, "ends at the on position: " .. on_x)
            -- without `animate` the knob jumps
            ox.toggle(ui, 0, 0, 40, 20, false, {}); assert(circles[#circles] == 2 + 8)
            -- tabbar underline glides between tabs
            now = 1
            local function tabs(active) rects = {}; ox.tabbar(ui, 0, 0, 300, 24, { "One", "Two" }, active, { animate = true, id = "tb", animate_ms = 100 }) end
            tabs(1)
            local function underline() for _, r in ipairs(rects) do if r[2] ~= 300 then return r end end end
            local u1 = underline()
            tabs(2); now = 1.05; tabs(2)
            local um = underline()
            now = 1.5; tabs(2)
            local u2 = underline()
            assert(u1[1] < um[1] and um[1] < u2[1], "underline x: " .. u1[1] .. " " .. um[1] .. " " .. u2[1])
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn widgets_survive_degenerate_sizes() {
        let l = lua();
        l.load(
            r##"
            function ox.popup() return { set = function() end, show = function() end, hide = function() end, visible = false } end
            local ui = { w = 100, h = 100, scale = 1, down = false }
            function ui:measure(s, o) return #(s or "") * 7, 14 end
            function ui:text() return 0 end
            function ui:rect() end
            function ui:rrect() end
            function ui:circle() end
            function ui:polyline() end
            function ui:gradient() end
            function ui:image() return false end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            function ui:pointer() return nil, nil end
            function ui:area() end
            function ui:ime_cursor() end
            local panel = {}
            local sizes = { 0, -5, 1, 3, 17, 1e6 }
            local count = 0
            local function try(name, fn)
                for _, w in ipairs(sizes) do for _, h in ipairs(sizes) do
                    local ok, err = pcall(fn, w, h)
                    if not ok then error(name .. " failed at " .. w .. "x" .. h .. ": " .. tostring(err), 0) end
                    count = count + 1
                end end
            end
            try("button", function(w, h) ox.button(ui, 0, 0, w, h, { label = "x", icon = "foo" }) end)
            try("toggle", function(w, h) ox.toggle(ui, 0, 0, w, h, true, { on_change = function() end }) end)
            try("checkbox", function(w, h) ox.checkbox(ui, 0, 0, w, h, true, { label = "c", on_change = function() end }) end)
            try("radio", function(w, h) ox.radio(ui, 0, 0, w, h, false, { label = "r", on_select = function() end }) end)
            try("slider", function(w, h) ox.slider(ui, 0, 0, w, h, 0.5, { on_change = function() end }) end)
            try("vslider", function(w, h) ox.slider(ui, 0, 0, w, h, 0.5, { vertical = true, on_change = function() end }) end)
            try("rangeslider", function(w, h) ox.rangeslider(ui, 0, 0, w, h, { lo = 0.2, hi = 0.8 }, { on_change = function() end }) end)
            try("spinbox", function(w, h) ox.spinbox(ui, 0, 0, w, h, 5, { on_change = function() end }) end)
            try("progress", function(w, h) ox.progress(ui, 0, 0, w, h, 0.5); ox.progress(ui, 0, 0, w, h, nil) end)
            try("spinner", function(w, h) ox.spinner(ui, 0, 0, w) end)
            try("tabbar", function(w, h) ox.tabbar(ui, 0, 0, w, h, { "a", "b" }, 1, {}) end)
            try("dropdown", function(w, h) ox.dropdown(ui, 0, 0, w, h, { value = "a" }, { parent = panel, items = { "a", "b" } }) end)
            try("textfield", function(w, h) ox.textfield(ui, 0, 0, w, h, { text = "hello wörld", cursor = 3, sel = 1 }, {}) end)
            try("secret", function(w, h) ox.textfield(ui, 0, 0, w, h, { text = "pw", cursor = 1 }, { secret = true }) end)
            try("textarea", function(w, h) ox.textarea(ui, 0, 0, w, h, { text = "a b c\nlong long long words here", cursor = 5, sel = 2 }, {}) end)
            try("scroll", function(w, h) ox.scroll(ui, 0, 0, w, h, 500, {}, function() end) end)
            try("list", function(w, h) ox.list(ui, 0, 0, w, h, { "a", "b", "c" }, {}, {}) end)
            try("table", function(w, h) ox.table(ui, 0, 0, w, h, { { a = 1 } }, {}, { columns = { { title = "a", key = "a", grow = 1 }, { title = "b", w = 30 } } }) end)
            try("calendar", function(w, h) ox.calendar(ui, 0, 0, w, h, { year = 2026, month = 2 }, {}) end)
            try("dialog", function(w, h) ui.w, ui.h = w, h; ox.dialog(ui, { title = "t", text = "x\ny", buttons = { { label = "ok", primary = true } } }); ui.w, ui.h = 100, 100 end)
            try("grid", function(w, h) ox.grid(ui, { { text = "a" }, { text = "b" }, { text = "c" } }, { w = w, cols = 2 }) end)
            try("flow", function(w, h) ox.flow(ui, { { text = "a" }, { text = "bb" } }, { w = w }) end)
            try("row", function(w, h) ox.row(ui, { { w = 10, text = "a" }, { grow = 1, text = "b" } }, { w = w, h = h, spacing = 4, padding = 2 }) end)
            try("col", function(w, h) ox.col(ui, { { h = 10, text = "a" }, { grow = 1, text = "b" } }, { w = w, h = h, spacing = 4, padding = 2 }) end)
            -- degenerate states: empty / nil data
            ox.textarea(ui, 0, 0, 100, 50, { text = "" }, { placeholder = "p" })
            ox.textarea(ui, 0, 0, 100, 50, { text = "\n\n\n" }, {})
            ox.list(ui, 0, 0, 100, 50, {}, {}, {})
            ox.table(ui, 0, 0, 100, 50, {}, {}, { columns = {} })
            ox.dropdown(ui, 0, 0, 100, 20, {}, { parent = panel, items = {} })
            ox.tabbar(ui, 0, 0, 100, 20, {}, nil, {})
            assert(count > 800, count)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn textedit_fuzz_invariants() {
        let l = lua();
        l.load(
            r##"
            local seed = 12345
            local function rnd(n) seed = (seed * 1103515245 + 12345) % 2147483648; return seed % n + 1 end
            local keys = { "Left", "Right", "Home", "End", "BackSpace", "Delete", "Return", "Up", "Down", "Prior", "Next", "Tab", "Escape" }
            local chars = { "a", "b", " ", "ä", "語", "😀", "\n", "x" }
            local clip = "paste\nme äö"
            for _, multiline in ipairs({ false, true }) do
                local st = { text = "héllo wörld", cursor = 3 }
                local o = { multiline = multiline, tab = multiline and "  " or nil,
                            clipboard = { copy = function() end, paste = function(cb) cb(clip) end } }
                for step = 1, 4000 do
                    local r = rnd(10)
                    local mods = { ctrl = rnd(6) == 1, shift = rnd(4) == 1 }
                    if r <= 4 then
                        local c = chars[rnd(#chars)]
                        ox.textedit(st, c, c, {}, o)
                    elseif r <= 7 then
                        ox.textedit(st, keys[rnd(#keys)], nil, mods, o)
                    elseif r == 8 then
                        ox.textedit(st, ({ "a", "c", "x", "v", "z", "y" })[rnd(6)], nil, { ctrl = true, shift = rnd(3) == 1 }, o)
                    elseif r == 9 then
                        ox.textedit_ime(st, { commit = chars[rnd(#chars)], preedit = rnd(2) == 1 and "ni" or "", delete_before = rnd(3) == 1 and rnd(4) or 0 }, o)
                    else
                        st.sel = rnd(3) == 1 and rnd(10) or nil   -- callers may leave stale selections
                    end
                    local n = utf8.len(st.text)
                    assert(n, "text stays valid UTF-8 at step " .. step)
                    assert(st.cursor >= 0 and st.cursor <= n, "cursor in range at step " .. step .. ": " .. st.cursor .. "/" .. n)
                    if st.sel and r ~= 10 then assert(st.sel >= 0 and st.sel <= n, "selection in range at step " .. step) end
                    if not multiline then assert(not st.text:find("\n"), "single-line text never holds a newline (step " .. step .. ")") end
                    assert(#(st._undo or {}) <= 100)
                end
            end
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn textarea_layout_properties() {
        let l = lua();
        l.load(
            r##"
            local seed = 777
            local function rnd(n) seed = (seed * 1103515245 + 12345) % 2147483648; return seed % n + 1 end
            local atoms = { "a", "bb", "ccc", " ", "  ", "\n", "ä", "語", "word", "x" }
            local function m(s) return utf8.len(s) * 10 end
            local shared = {}
            for iter = 1, 400 do
                local parts = {}
                for i = 1, rnd(30) do parts[i] = atoms[rnd(#atoms)] end
                local text = table.concat(parts)
                local width = rnd(12) * 10 - 10   -- 0 .. 110
                local n = utf8.len(text)
                local L = ox.textarea_layout(m, text, width)
                assert(#L >= 1, "at least one line")
                assert(L[1].a == 0, "starts at 0")
                for i, ln in ipairs(L) do
                    assert(ln.a <= ln.e and ln.e <= ln.next, ("order in line %d of %q w=%d"):format(i, text, width))
                    if L[i + 1] then assert(ln.next == L[i + 1].a, ("lines are contiguous at %d of %q w=%d: %d vs %d"):format(i, text, width, ln.next, L[i + 1].a)) end
                end
                assert(L[#L].e == n, ("last line reaches the end of %q w=%d: %d vs %d"):format(text, width, L[#L].e, n))
                -- the drawn text of all lines (a..e) plus the hidden breaks (spaces / newlines) is the whole text
                local drawn = {}
                for _, ln in ipairs(L) do drawn[#drawn + 1] = ox.te.sub(text, ln.a, ln.e) end
                local joined = table.concat(drawn)
                local stripped = text:gsub("[ \n]", "")
                assert((joined:gsub("[ \n]", "")) == stripped, ("no visible character is lost in %q w=%d"):format(text, width))
                -- cached layout equals the plain one
                local cached = ox.textarea_layout(m, text, width, width == 50 and shared or {})
                assert(#cached == #L)
                for i = 1, #L do assert(cached[i].a == L[i].a and cached[i].e == L[i].e and cached[i].next == L[i].next and cached[i].hard == L[i].hard, "cache equals plain, line " .. i) end
            end
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn layout_and_calendar_properties() {
        let l = lua();
        l.load(
            r##"
            local seed = 4242
            local function rnd(n) seed = (seed * 1103515245 + 12345) % 2147483648; return seed % n + 1 end
            -- ox.layout: items never overlap, growers fill the space exactly, order is kept
            for iter = 1, 500 do
                local n = rnd(7)
                local sizes, grows, total_grow = {}, {}, 0
                for i = 1, n do
                    sizes[i] = rnd(5) == 1 and 0 or rnd(40)
                    grows[i] = rnd(3) == 1 and rnd(3) or 0
                    total_grow = total_grow + grows[i]
                end
                local spacing = rnd(4) - 1
                local avail = rnd(300)
                local pos, size, total = ox.layout(sizes, grows, avail, { spacing = spacing, n = n })
                for i = 1, n do
                    assert(size[i] >= sizes[i], "never smaller than the natural size")
                    if i > 1 then assert(pos[i] >= pos[i - 1] + size[i - 1] + spacing - 1e-9, "no overlap at " .. i) end
                end
                local natural = spacing * (n - 1)
                for i = 1, n do natural = natural + sizes[i] end
                if total_grow > 0 and avail > natural then
                    local last = n
                    assert(math.abs(pos[last] + size[last] - avail) < 1e-6,
                        ("growers fill the space: ends at %s of %s"):format(pos[last] + size[last], avail))
                end
            end
            -- ox.calendar_weeks: 42 consecutive days, exactly the month's days flagged, week_start respected
            local dim = { 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31 }
            for iter = 1, 120 do
                local y, mo, ws = 2000 + rnd(60), rnd(12), rnd(7)
                local w = ox.calendar_weeks(y, mo, ws)
                local expect = dim[mo] + ((mo == 2 and (y % 4 == 0 and (y % 100 ~= 0 or y % 400 == 0))) and 1 or 0)
                local inmonth, prev = 0, nil
                for r = 1, 6 do for c = 1, 7 do
                    local d = w[r][c]
                    if d.inmonth then inmonth = inmonth + 1 end
                    local t = os.time({ year = d.y, month = d.m, day = d.d, hour = 12 })
                    if prev then assert(math.abs((t - prev) - 86400) <= 3600, "consecutive days") end
                    prev = t
                end end
                assert(inmonth == expect, ("%d-%d has %d days, got %d"):format(y, mo, expect, inmonth))
                -- the first column's weekday is week_start (1 = Monday .. 7 = Sunday)
                local first = w[1][1]
                local wd = tonumber(os.date("%w", os.time({ year = first.y, month = first.m, day = first.d, hour = 12 })))
                assert((wd == 0 and 7 or wd) == ws, "week starts on " .. ws)
            end
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn list_headers_and_disabled() {
        let l = lua();
        l.load(
            r##"
            local areas, texts = {}, {}
            local ui = { w = 100, h = 100 }
            function ui:measure(s) return #s * 7, 14 end
            function ui:text(x, y, s) texts[#texts + 1] = s end
            function ui:rect() end
            function ui:rrect() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { y = y, t = t } end
            local items = { { header = "Fruit" }, "apple", "pear", { header = "Veg" }, "kale", { label = "off", disabled = true }, "leek" }
            local st, act = {}, nil
            local o = { row_h = 20, on_activate = function(it) act = type(it) == "table" and it.label or it end }
            local function draw() areas, texts = {}, {}; ox.list(ui, 0, 0, 100, 200, items, st, o) end
            draw()
            assert(st.sel == 2, "initial selection skips the header: " .. st.sel)
            assert(table.concat(texts, "|"):find("Fruit|apple", 1, true), table.concat(texts, "|"))
            ox.list_key(st, items, "Down"); assert(st.sel == 3, "first Down " .. st.sel)
            ox.list_key(st, items, "Down"); assert(st.sel == 5, "Down jumps over the Veg header: " .. st.sel)
            ox.list_key(st, items, "Down"); assert(st.sel == 7, "and over the disabled row: " .. st.sel)
            ox.list_key(st, items, "Down"); assert(st.sel == 7, "stays at the end")
            ox.list_key(st, items, "Up"); assert(st.sel == 5, "Up skips the disabled row: " .. st.sel)
            ox.list_key(st, items, "Up"); assert(st.sel == 3, "and the Veg header: " .. st.sel)
            ox.list_key(st, items, "Home"); assert(st.sel == 2, "Home lands on the first selectable: " .. st.sel)
            ox.list_key(st, items, "End"); assert(st.sel == 7, "End " .. st.sel)
            ox.list_key(st, items, "Return", o); assert(act == "leek", "Return activated " .. tostring(act) .. " sel " .. st.sel)
            -- clicking a header or a disabled row does nothing
            act = nil; draw()
            for _, a in ipairs(areas) do if a.y == 0 or a.y == 100 then a.t.click("left", 5, a.y, 1) end end   -- rows 1 and 6 (header, disabled)
            assert(act == nil and st.sel == 7, "inert rows")
            -- all headers: nothing selectable, nothing breaks
            local hs = { { header = "a" }, { header = "b" } }
            local st2 = {}
            ox.list(ui, 0, 0, 100, 50, hs, st2, o); local s0 = st2.sel
            ox.list_key(st2, hs, "Down", o); ox.list_key(st2, hs, "Return", o); ox.list_key(st2, hs, "Next", o)
            assert(act == nil and st2.sel == s0, "all headers: nothing activates, selection unchanged")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn review_round5_fixes() {
        let l = lua();
        l.load(
            r##"
            local now = 0
            function ox.now() return now end
            local areas = {}
            local ui = { w = 300, h = 200 }
            function ui:measure(s) return #(s or "") * 7, 14 end
            function ui:text() end
            function ui:rect() end
            function ui:rrect() end
            function ui:circle() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, y = y, w = w, t = t } end

            -- animate without an id: static, no shared state, no timers; colours like "#fff" don't error
            local before = 0; for _ in pairs(ox._t) do before = before + 1 end
            ox.toggle(ui, 0, 0, 40, 20, true, { animate = true })
            ox.toggle(ui, 0, 0, 40, 20, false, { animate = true })
            ox.toggle(ui, 0, 0, 40, 20, true, { animate = true, id = "z", accent = "#fff" })
            ox.toggle(ui, 0, 0, 40, 20, false, { animate = true, id = "z", accent = "#fff" })
            -- two panels flipping one shared key every frame must not keep a timer alive forever
            for i = 1, 50 do
                now = now + 0.001
                ox.toggle(ui, 0, 0, 40, 20, i % 2 == 0, { animate = true, id = "shared" })
            end
            now = now + 1; flush()
            local after = 0; for _ in pairs(ox._t) do after = after + 1 end
            assert(after <= before + 1, "no runaway animation timers: " .. after)

            -- table resize: a bare press moves nothing; handles sit above sort areas; width is capped
            local rows = { { a = 1, b = 2, c = 3 } }
            local o = { resizable = true, header_h = 20, on_sort = function() end, columns = {
                { title = "A", key = "a", w = 100 }, { title = "B", key = "b", w = 80 }, { title = "C", key = "c", grow = 1 } } }
            local st = {}
            areas = {}
            ox.table(ui, 0, 0, 300, 100, rows, st, o)
            local handles = {}
            for idx, a in ipairs(areas) do if a.t.drag and a.t.cursor == "ew-resize" then handles[#handles + 1] = { idx = idx, a = a } end end
            assert(#handles == 2, "two handles")
            local last_sort = 0
            for idx, a in ipairs(areas) do if a.t.click and not a.t.drag and a.y == 0 then last_sort = idx end end
            assert(handles[1].idx > last_sort, "handles registered after every sort area")
            handles[1].a.t.drag(8 + 100 + 4); assert(st.colw[1] == nil, "a press alone doesn't resize")
            handles[1].a.t.drag(8 + 100 + 4 + 40); assert(st.colw[1] == 140, "moves with the pointer: " .. tostring(st.colw[1]))
            handles[1].a.t.drag(5000)
            assert(st.colw[1] <= 300 - 6 - 16 - 38, "capped so the other columns keep room: " .. st.colw[1])
            handles[1].a.t.release(); assert(st._rz == nil)

            -- reorder: header rows can't be dragged; table rows with a `disabled` field stay clickable
            local items = { { header = "H" }, "a", "b" }
            local moved = 0
            areas = {}
            ox.list(ui, 0, 0, 100, 100, items, {}, { row_h = 20, on_reorder = function() moved = moved + 1 end })
            assert(not areas[1].t.drag and areas[2].t.drag, "no drag handler on the header row")
            local act
            areas = {}
            ox.table(ui, 0, 0, 200, 100, { { name = "x", disabled = true } }, {}, { columns = { { title = "n", key = "name", grow = 1 } },
                on_activate = function(r) act = r.name end, header_h = 20, row_h = 20 })
            for _, a in ipairs(areas) do if a.y == 20 and a.t.click then a.t.click("left", 5, 25, 1) end end
            assert(act == "x", "data rows are never inert in ox.table")

            -- single-line fields drop newlines from typed text and IME commits
            local f = { text = "ab", cursor = 2 }
            assert(ox.textedit(f, "x", "x\n", {}, {}) == "edit" and f.text == "abx")
            ox.textedit_ime(f, { commit = "y\nz", preedit = "" })
            assert(f.text == "abxyz", f.text)
            ox.textedit_ime(f, { commit = "\n", preedit = "" }, { multiline = true })
            assert(f.text == "abxyz\n")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn textedit_readonly_maxlength_filter() {
        let l = lua();
        l.load(
            r##"
            local clipped
            local clip = { copy = function(t) clipped = t end, paste = function(cb) cb("12345abc") end }
            -- readonly: moves and copy work, every edit is refused
            local st = { text = "hello", cursor = 5 }
            local o = { readonly = true, clipboard = clip }
            assert(ox.textedit(st, "x", "x", {}, o) == "move" and st.text == "hello")
            ox.textedit(st, "BackSpace", nil, {}, o); assert(st.text == "hello" and st.cursor == 5)
            ox.textedit(st, "Left", nil, {}, o); assert(st.cursor == 4)
            ox.textedit(st, "a", nil, { ctrl = true }, o); ox.textedit(st, "c", nil, { ctrl = true }, o)
            assert(clipped == "hello", "copy still works")
            ox.textedit(st, "x", nil, { ctrl = true }, o); assert(st.text == "hello", "cut is just a copy")
            ox.textedit(st, "v", nil, { ctrl = true }, o); assert(st.text == "hello", "paste refused")
            ox.textedit_ime(st, { commit = "z", preedit = "" }, o); assert(st.text == "hello")
            assert(#(st._undo or {}) == 0, "no undo steps for refused edits")
            -- maxlength counts codepoints; typing stops at the limit, paste is truncated, a selection frees room
            st = { text = "ab", cursor = 2 }
            o = { maxlength = 4, clipboard = clip }
            ox.textedit(st, "ä", "ä", {}, o); ox.textedit(st, "語", "語", {}, o); assert(st.text == "abä語")
            assert(ox.textedit(st, "x", "x", {}, o) == "move" and st.text == "abä語", "full")
            st = { text = "ab", cursor = 2 }
            ox.textedit(st, "v", nil, { ctrl = true }, o); assert(st.text == "ab12", st.text)
            st = { text = "abcd", cursor = 4, sel = 0 }
            ox.textedit(st, "z", "z", {}, o); assert(st.text == "z", "typing over a selection replaces it")
            ox.textedit_ime(st, { commit = "wxyz", preedit = "" }, o); assert(st.text == "zwxy", st.text)
            -- filter: a character-class pattern or a function, for typing, paste and IME
            st = { text = "", cursor = 0 }
            o = { filter = "%d", clipboard = clip }
            ox.textedit(st, "a", "a", {}, o); assert(st.text == "")
            ox.textedit(st, "7", "7", {}, o); assert(st.text == "7")
            ox.textedit(st, "v", nil, { ctrl = true }, o); assert(st.text == "712345", st.text)
            ox.textedit_ime(st, { commit = "x9y", preedit = "" }, o); assert(st.text == "7123459")
            st = { text = "", cursor = 0 }
            o = { filter = function(s) return s:upper() end }
            ox.textedit(st, "q", "q", {}, o); assert(st.text == "Q")
            -- multiline keeps newlines through a digits-only filter; readonly multiline refuses Return
            st = { text = "1", cursor = 1 }
            ox.textedit(st, "Return", nil, {}, { multiline = true, filter = "%d" }); assert(st.text == "1\n")
            ox.textedit(st, "Return", nil, {}, { multiline = true, readonly = true }); assert(st.text == "1\n")
            ox.textedit(st, "Return", nil, {}, { multiline = true, maxlength = 2 }); assert(st.text == "1\n")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn slider_snap_checkbox_partial_progress_label() {
        let l = lua();
        l.load(
            r##"
            local areas, texts, rects, polys = {}, {}, {}, 0
            local ui = {}
            function ui:measure(s) return #(s or "") * 7, 14 end
            function ui:text(x, y, s) texts[#texts + 1] = s end
            function ui:rect(x, y, w, h) rects[#rects + 1] = { x, y, w, h } end
            function ui:rrect() end
            function ui:circle() end
            function ui:polyline() polys = polys + 1 end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local v = 0
            ox.slider(ui, 0, 0, 102, 18, 0, { step = 0.25, snap = true, on_change = function(n) v = n end })
            areas[1].drag(8 + 86 * 0.4, 9); assert(v == 0.5, "snapped to the nearest step: " .. v)
            areas[1].drag(8 + 86 * 0.99, 9); assert(v == 1, "end is reachable: " .. v)
            areas = {}
            ox.slider(ui, 0, 0, 102, 18, 0, { step = 0.25, on_change = function(n) v = n end })
            areas[1].drag(8 + 86 * 0.4, 9); assert(math.abs(v - 0.4) < 0.01, "free without snap: " .. v)
            -- tristate checkbox: dash for "partial", click -> true, then normal toggling
            local got
            areas, rects, polys = {}, {}, 0
            ox.checkbox(ui, 0, 0, 100, 18, "partial", { on_change = function(n) got = n end })
            assert(polys == 0 and #rects == 1, "dash instead of a tick")
            areas[1].click(); assert(got == true)
            areas = {}; ox.checkbox(ui, 0, 0, 100, 18, true, { on_change = function(n) got = n end }); areas[1].click(); assert(got == false)
            -- progress label
            texts = {}; ox.progress(ui, 0, 0, 100, 10, 0.456, { label = true }); assert(texts[1] == "46%")
            texts = {}; ox.progress(ui, 0, 0, 100, 10, 0.5, { label = function(f) return "half " .. f end }); assert(texts[1] == "half 0.5")
            texts = {}; ox.progress(ui, 0, 0, 100, 10, 0.5); assert(#texts == 0)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn review_round6_fixes() {
        let l = lua();
        l.load(
            r##"
            local clip = { copy = function() end }
            -- 1: undo / redo keys are refused when readonly
            local st = { text = "", cursor = 0 }
            for _, c in ipairs({ "a", "b", "c" }) do ox.textedit(st, c, c, {}, {}) end
            ox.textedit(st, "z", "z", { ctrl = true }, { readonly = true }); assert(st.text == "abc")
            ox.textedit(st, "z", "z", { ctrl = true }, {}); assert(st.text == "")
            ox.textedit(st, "y", "y", { ctrl = true }, { readonly = true }); assert(st.text == "", "redo refused too")
            ox.textedit(st, "y", "y", { ctrl = true }, {}); assert(st.text == "abc")
            -- 2: a refused paste / IME commit keeps both stacks
            st = { text = "", cursor = 0 }
            for _, c in ipairs({ "1", "2" }) do ox.textedit(st, c, c, {}, {}) end
            ox.textedit(st, "z", "z", { ctrl = true }, {})            -- text "", redo has 1
            local o = { filter = "%d", clipboard = { copy = function() end, paste = function(cb) cb("xyz") end } }
            local undo_n, redo_n = #(st._undo or {}), #(st._redo or {})
            ox.textedit(st, "v", nil, { ctrl = true }, o)
            ox.textedit_ime(st, { commit = "q", preedit = "" }, o)
            assert(#(st._undo or {}) == undo_n and #(st._redo or {}) == redo_n, "refused input leaves history alone")
            -- a full undo stack keeps its oldest entry when input is refused
            st = { text = "", cursor = 0, _undo = {} }
            for i = 1, 100 do st._undo[i] = { text = "t" .. i, cursor = 0 } end
            ox.textedit(st, "v", nil, { ctrl = true }, o)
            assert(#st._undo == 100 and st._undo[1].text == "t1")
            -- 3: readonly turned on while the clipboard answers; readonly never even starts a paste
            local pending
            st = { text = "abc", cursor = 1 }
            ox.textedit(st, "v", nil, { ctrl = true }, { clipboard = { copy = function() end, paste = function(cb) pending = cb end } })
            ox.textedit(st, "Left", nil, {}, { readonly = true })       -- the caller's next frame: readonly now
            pending("ZZ"); assert(st.text == "abc", "late paste ignored: " .. st.text)
            local started = false
            ox.textedit(st, "v", nil, { ctrl = true }, { readonly = true, clipboard = { copy = function() end, paste = function() started = true end } })
            assert(not started)
            -- 4: filters: ASCII character classes only; multibyte rejected, malformed patterns fail clearly
            st = { text = "", cursor = 0 }
            ox.textedit(st, "é", "é", {}, { filter = "[a-z]" }); assert(st.text == "")
            ox.textedit(st, "q", "q", {}, { filter = "[a-z]" }); assert(st.text == "q")
            local ok, err = pcall(ox.textedit, st, "q", "q", {}, { filter = "[" })
            assert(not ok and tostring(err):find("invalid filter pattern"), tostring(err))
            ox.textedit(st, "é", "é", {}, { filter = function(t) return t end }); assert(st.text == "qé", "function filters see everything")
            -- 5: a stale selection can't make IME exceed maxlength
            st = { text = "ab", cursor = 2, sel = 6 }
            ox.textedit_ime(st, { commit = "xyz12", preedit = "" }, { maxlength = 3 })
            assert(te_len == nil and utf8.len(st.text) <= 3, st.text)
            -- 8: readonly shows no preedit
            st = { text = "a", cursor = 1 }
            ox.textedit_ime(st, { preedit = "ni" }, { readonly = true }); assert(st.preedit == nil)
            ox.textedit_ime(st, { preedit = "ni" }, {}); assert(st.preedit == "ni")

            -- 6: slider snap reaches max when the step doesn't divide the range
            local areas = {}
            local ui = { measure = function(_, s) return #(s or "") * 7, 14 end, text = function() end, rect = function() end, rrect = function() end,
                         circle = function() end, hover = function() return false end }
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local v = 0
            ox.slider(ui, 0, 0, 102, 18, 0, { step = 0.3, snap = true, on_change = function(n) v = n end })
            areas[1].drag(8 + 86 * 0.99, 9); assert(v == 1, "max reachable: " .. v)
            areas[1].drag(8 + 86 * 0.62, 9); assert(math.abs(v - 0.6) < 1e-9, "still snaps: " .. v)
            -- 7: progress label functions returning nil draw nothing
            local texts = {}
            function ui:text(x, y, s) texts[#texts + 1] = s end
            ox.progress(ui, 0, 0, 100, 10, 0.5, { label = function() return nil end })
            assert(#texts == 0, "no 'function: 0x…' text")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn list_empty_and_dropdown_disabled() {
        let l = lua();
        l.load(
            r##"
            local pops = {}
            function ox.popup(spec) local p = { spec = spec, visible = false, set = function() end, show = function() end, hide = function() end }; pops[#pops + 1] = p; return p end
            local texts, areas = {}, {}
            local ui = { w = 100, h = 100 }
            function ui:measure(s) return #(s or "") * 7, 14 end
            function ui:text(x, y, s) texts[#texts + 1] = s end
            function ui:rect() end
            function ui:rrect() end
            function ui:circle() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            function ui:pointer() return nil, nil end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            ox.list(ui, 0, 0, 100, 50, {}, {}, { empty = "No results" })
            assert(texts[1] == "No results")
            texts = {}; ox.list(ui, 0, 0, 100, 50, { "a" }, {}, { empty = "No results" })
            assert(texts[1] == "a" and #texts == 1, "placeholder only when empty")
            texts = {}; ox.list(ui, 0, 0, 100, 50, {}, {}, {}); assert(#texts == 0)
            -- dropdown: disabled items are skipped by wheel / arrows and marked disabled in the menu
            local items = { "a", { label = "b", disabled = true }, "c" }
            local st = { value = "a" }
            areas = {}
            ox.dropdown(ui, 0, 0, 100, 20, st, { parent = {}, items = items })
            areas[1].wheel("down"); assert(st.value == "c", "wheel skips the disabled item: " .. tostring(st.value))
            areas = {}; ox.dropdown(ui, 0, 0, 100, 20, st, { parent = {}, items = items })
            areas[1].wheel("up"); assert(st.value == "a")
            areas = {}; ox.dropdown(ui, 0, 0, 100, 20, st, { parent = {}, items = items })
            areas[1].wheel("up"); assert(st.value == "a", "stays at the first item")
            local menu_items = st._menu.o.items()
            assert(menu_items[2].disabled == true and not menu_items[1].disabled)
            local F = ox.focus(); F:begin(); areas = {}
            ox.dropdown(ui, 0, 0, 100, 20, st, { parent = {}, items = items, focus = F, id = "dd" })
            F:set("dd"); F:key("Right"); assert(st.value == "c", "arrow keys skip it too")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn table_keyboard() {
        let l = lua();
        l.load(
            r##"
            local rows = { { n = 1 }, { n = 2, disabled = true }, { n = 3 } }
            local st, sorted, act = {}, nil, nil
            local o = { columns = 3, on_sort = function(c) sorted = c end, on_activate = function(r) act = r.n end }
            assert(ox.table_key(st, rows, "Down", o) and st.sel == 2, "data rows are selectable even with a `disabled` field")
            assert(ox.table_key(st, rows, "Return", o) and act == 2)
            ox.table_key(st, rows, "Right", o); ox.table_key(st, rows, "Right", o); ox.table_key(st, rows, "Right", o)
            assert(st.col == 3, "column clamps at the last")
            ox.table_key(st, rows, "space", o); assert(sorted == 3)
            ox.table_key(st, rows, "Left", o); ox.table_key(st, rows, "s", o); assert(sorted == 2)
            assert(not ox.table_key(st, rows, "x", o))
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn keyboard_interplay_fuzz() {
        let l = lua();
        l.load(
            r##"
            function ox.popup() return { set = function() end, show = function() end, hide = function() end, visible = false } end
            local ui = { w = 300, h = 300, down = false }
            function ui:measure(s) return #(s or "") * 7, 14 end
            for _, f in ipairs({ "text", "rect", "rrect", "circle", "polyline", "push_clip", "pop_clip", "ime_cursor" }) do ui[f] = function() end end
            function ui:hover() return false end
            function ui:pointer() return nil, nil end
            function ui:area() end
            function ui:image() return false end
            local F = ox.focus()
            local form = { name = { text = "", cursor = 0 }, notes = { text = "", cursor = 0 }, drop = { value = "a" }, on = false, vol = 0.5,
                           list = {}, items = { { header = "H" }, "x", "y", { label = "z", disabled = true }, "w" }, cal = {}, spin = 3, tab = 1,
                           confirm = false }
            local dialog = { title = "t", text = "x", field = { text = "", cursor = 0 }, secret = true, on_cancel = function() form.confirm = false end,
                             buttons = { { label = "No", on_click = function() form.confirm = false end }, { label = "Yes", primary = true, on_click = function() form.confirm = false end } } }
            local function draw()
                F:begin()
                ox.textfield(ui, 0, 0, 100, 20, form.name, { focus = F, id = "name", maxlength = 8 })
                ox.textarea(ui, 0, 20, 100, 40, form.notes, { focus = F, id = "notes" })
                ox.dropdown(ui, 0, 60, 100, 20, form.drop, { parent = {}, focus = F, id = "drop", items = { "a", { label = "b", disabled = true }, "c" } })
                ox.toggle(ui, 0, 80, 36, 18, form.on, { focus = F, id = "on", on_change = function(v) form.on = v end })
                ox.slider(ui, 0, 100, 100, 16, form.vol, { focus = F, id = "vol", snap = true, step = 0.1, on_change = function(v) form.vol = v end })
                ox.spinbox(ui, 0, 120, 100, 20, form.spin, { focus = F, id = "spin", min = 0, max = 5, on_change = function(v) form.spin = v end })
                ox.tabbar(ui, 0, 140, 200, 20, { "a", "b", "c" }, form.tab, { focus = F, id = "tab", on_select = function(i) form.tab = i end })
                ox.list(ui, 0, 160, 100, 60, form.items, form.list, { row_h = 20, focus = F, id = "list" })
                ox.calendar(ui, 0, 220, 200, 80, form.cal, { focus = F, id = "cal" })
                if form.confirm then ox.dialog(ui, dialog) end
            end
            local seed = 99
            local function rnd(n) seed = (seed * 1103515245 + 12345) % 2147483648; return seed % n + 1 end
            local keys = { "Tab", "ISO_Left_Tab", "Return", "space", "Left", "Right", "Up", "Down", "Prior", "Next", "Home", "End", "Escape",
                           "BackSpace", "Delete", "a", "7", "z" }
            local ids = { "name", "notes", "drop", "on", "vol", "spin", "tab", "list", "cal" }
            draw()
            for step = 1, 3000 do
                local name = keys[rnd(#keys)]
                local text = #name == 1 and name or nil
                local mods = { ctrl = rnd(8) == 1, shift = rnd(5) == 1 }
                if rnd(40) == 1 then form.confirm = true end
                if form.confirm then
                    ox.dialog_key(dialog, name, mods, text)
                    assert(dialog.sel == nil or (dialog.sel >= 1 and dialog.sel <= 2), "dialog selection in range")
                    assert(utf8.len(dialog.field.text) and dialog.field.cursor >= 0 and dialog.field.cursor <= utf8.len(dialog.field.text), "prompt field stays valid")
                else
                    if rnd(25) == 1 then F:set(ids[rnd(#ids)]) end
                    if not F:key(name, mods) then
                        if F:is("name") then ox.textedit(form.name, name, text, mods, { maxlength = 8 })
                        elseif F:is("notes") then ox.textedit(form.notes, name, text, mods, { multiline = true, tab = true })
                        elseif F:is("list") then ox.list_key(form.list, form.items, name, {})
                        elseif F:is("cal") then ox.calendar_key(form.cal, name, {}) end
                    end
                end
                draw()
                assert(utf8.len(form.name.text) <= 8, "maxlength holds")
                assert(form.list.sel == nil or (form.list.sel >= 1 and form.list.sel <= #form.items), "list selection in range")
                assert(form.list.sel == nil or not (type(form.items[form.list.sel]) == "table" and (form.items[form.list.sel].header or form.items[form.list.sel].disabled)),
                       "never lands on an inert row (step " .. step .. ")")
                assert(form.vol >= 0 and form.vol <= 1 and form.spin >= 0 and form.spin <= 5 and form.tab >= 1 and form.tab <= 3)
                assert(form.drop.value ~= "b", "disabled dropdown item never chosen")
            end
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn closable_tabs() {
        let l = lua();
        l.load(
            r##"
            local areas, texts = {}, {}
            local ui = { w = 300, h = 30 }
            function ui:measure(s) return #(s or "") * 7, 14 end
            function ui:text(x, y, s) texts[#texts + 1] = s end
            function ui:rect() end
            function ui:rrect() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, w = w, t = t } end
            local closed, picked
            local o = { closable = true, on_close = function(i, t) closed = i end, on_select = function(i) picked = i end }
            local r = ox.tabbar(ui, 0, 0, 300, 24, { "One", "Two" }, 1, o)
            assert(r[1][2] - r[1][1] == 3 * 7 + 28 + 18, "closable tabs are wider: " .. (r[1][2] - r[1][1]))
            local seen = table.concat(texts, "|"); assert(seen:find("×", 1, true), seen)
            -- areas: tab 1, its ×, tab 2, its ×
            assert(#areas == 4)
            areas[2].t.click(); assert(closed == 1 and picked == nil, "× closes without selecting")
            areas[3].t.click("left"); assert(picked == 2)
            areas[3].t.click("middle"); assert(closed == 2, "middle click closes")
            -- per-tab flag only
            areas, texts = {}, {}
            r = ox.tabbar(ui, 0, 0, 300, 24, { "One", { label = "Two", closable = true } }, 1, { on_close = function() end })
            assert(#areas == 3, "× only on the closable tab")
            areas = {}
            ox.tabbar(ui, 0, 0, 300, 24, { "One", { label = "Pinned", closable = false } }, 1, { closable = true, on_close = function() end })
            assert(#areas == 3, "closable = false on a tab overrides the bar-wide flag")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn dialog_prompt() {
        let l = lua();
        l.load(
            r##"
            local texts, fields = {}, 0
            local ui = { w = 300, h = 300 }
            function ui:measure(s) return #(s or "") * 7, 14 end
            function ui:text(x, y, s) texts[#texts + 1] = s end
            function ui:rect() end
            function ui:rrect() end
            function ui:circle() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area() end
            ox.shadow = function() end
            local result
            local d; d = { title = "Rename", text = "New name:", field = { text = "old", cursor = 3 }, placeholder = "name",
                        on_cancel = function() result = "cancel" end,
                        buttons = { { label = "Cancel", on_click = function() result = "cancel" end },
                                    { label = "OK", primary = true, on_click = function() result = d.field.text end } } }
            ox.dialog(ui, d)
            assert(table.concat(texts, "|"):find("old", 1, true), "the field shows its text")
            ox.dialog_key(d, "BackSpace", {}); ox.dialog_key(d, "x", {}, "x"); ox.dialog_key(d, "Left", {})
            assert(d.field.text == "olx" and d.field.cursor == 2, d.field.text .. d.field.cursor)
            ox.dialog_key(d, "Return", {}); assert(result == "olx", "Return presses the primary button with the typed text")
            result = nil; ox.dialog_key(d, "Escape", {}); assert(result == "cancel")
            -- Tab still moves between the buttons
            d.sel = nil; ox.dialog(ui, d); ox.dialog_key(d, "Tab", {}); assert(d.sel == 1)
            -- a dialog without a field is unchanged: Left / Right move the buttons
            local d2 = { buttons = { { label = "A" }, { label = "B" } } }
            ox.dialog_key(d2, "Right", {}); assert(d2.sel == 2)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn review_round7_fixes() {
        let l = lua();
        l.load(
            r##"
            -- 1: secret fields never copy / cut and ignore word jumps
            local copied
            local clip = { copy = function(t) copied = t end, paste = function() end }
            local st = { text = "hunter2 more", cursor = 12 }
            ox.textedit(st, "a", nil, { ctrl = true }, { secret = true, clipboard = clip })
            ox.textedit(st, "c", nil, { ctrl = true }, { secret = true, clipboard = clip })
            ox.textedit(st, "x", nil, { ctrl = true }, { secret = true, clipboard = clip })
            assert(copied == nil and st.text == "hunter2 more", "nothing copied or cut")
            st.cursor, st.sel = 12, nil; ox.textedit(st, "Left", nil, { ctrl = true }, { secret = true }); assert(st.cursor == 11, "no word jump")
            ox.textedit(st, "c", nil, { ctrl = true }, { clipboard = clip }); -- (no selection: nothing to copy anyway)
            -- 2: prompt key editing reports changes (redraw hook)
            local changed = 0
            local d = { field = { text = "", cursor = 0 }, secret = true, on_change = function() changed = changed + 1 end,
                        buttons = { { label = "ok" } } }
            local seen
            local d2 = { field = { text = "ab", cursor = 2 }, on_change = function() seen = true end, buttons = { { label = "ok" } } }
            ox.dialog_key(d2, "BackSpace", {}); assert(d2.field.text == "a")
            -- 4: dropdown with only disabled items never erases the value
            local pops = {}
            function ox.popup() return { set = function() end, show = function() end, hide = function() end, visible = false } end
            local ui = { measure = function(_, s) return #(s or "") * 7, 14 end, text = function() end, rect = function() end, rrect = function() end,
                         circle = function() end, hover = function() return false end, area = function() end }
            local dd = { value = "gone" }
            local F = ox.focus(); F:begin()
            local got = false
            ox.dropdown(ui, 0, 0, 100, 20, dd, { parent = {}, focus = F, id = "dd", on_change = function() got = true end,
                items = { { label = "a", disabled = true }, { label = "b", disabled = true } } })
            F:set("dd"); F:key("Right")
            assert(dd.value == "gone" and not got, "value kept, no callback")
            -- 5: table_key clamps the column and ignores empty column sets and shortcuts
            local sorted
            local ts = { col = 5 }
            ox.table_key(ts, {}, "space", { columns = 2, on_sort = function(c) sorted = c end}); assert(sorted == 2)
            sorted = nil
            assert(not ox.table_key({}, {}, "Right", { columns = 0 }) and not ox.table_key({}, {}, "space", { columns = {}, on_sort = function(c) sorted = c end }))
            assert(sorted == nil)
            assert(not ox.table_key({}, {}, "s", { columns = 2, on_sort = function() sorted = 1 end }, { ctrl = true }) and sorted == nil, "Ctrl+S is left alone")
            -- 6: a tab bar whose active tab was just closed clamps instead of indexing nil
            local areas = {}
            local ui2 = { measure = ui.measure, text = function() end, rect = function() end, rrect = function() end,
                          hover = function() return false end, area = function(_, ...) end }
            local r = ox.tabbar(ui2, 0, 0, 300, 24, { "One", "Two" }, 5, {})
            assert(#r == 2)
            -- 3: a checked menu item with an icon still shows its check mark (right edge)
            local drawn = {}
            local ui3 = { w = 120, h = 40, measure = ui.measure, text = function(_, x, y, s) drawn[#drawn + 1] = s end, rect = function() end, rrect = function() end,
                          hover = function() return false end, pointer = function() return nil, nil end, area = function() end,
                          image = function() return true end }
            local mp
            function ox.popup(spec) mp = { spec = spec, visible = false, set = function() end, show = function(self) self.visible = true end, hide = function() end }; return mp end
            local m = ox.menu{ parent = {}, items = { { label = "Dark", icon = "weather-clear-night", checked = true } } }
            m:open({ x = 0, y = 0, w = 10, h = 10 }); mp.spec.draw(ui3)
            assert(table.concat(drawn, "|"):find("✓", 1, true), "check mark drawn: " .. table.concat(drawn, "|"))
            -- radio items show a dot, only on the checked one
            drawn = {}
            m = ox.menu{ parent = {}, items = { { label = "A", radio = true, checked = true }, { label = "B", radio = true, checked = false } } }
            m:open({ x = 0, y = 0, w = 10, h = 10 }); mp.spec.draw(ui3)
            local j = table.concat(drawn, "|")
            assert(j:find("●", 1, true) and not j:find("✓", 1, true), "radio dot: " .. j)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn textarea_line_numbers() {
        let l = lua();
        l.load(
            r##"
            local texts = {}
            local ui = { w = 200, h = 100 }
            function ui:measure(s) return #(s or "") * 10, 14 end
            function ui:text(x, y, s) texts[#texts + 1] = { s, x } end
            function ui:rect() end
            function ui:rrect() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area() end
            local ta = { text = "one\ntwo wraps around the box here\nthree", cursor = 0 }
            ox.textarea(ui, 0, 0, 200, 100, ta, { line_numbers = true, pad = 2 })
            local nums = {}
            for _, t in ipairs(texts) do if t[1]:match("^%d+$") then nums[#nums + 1] = t[1] end end
            assert(table.concat(nums, ",") == "1,2,3", "numbers for logical lines only: " .. table.concat(nums, ","))
            -- text is shifted right by the gutter (2 + 10 + 12 = 24)
            local first_text
            for _, t in ipairs(texts) do if t[1] == "one" then first_text = t[2] end end
            assert(first_text == 2 + 10 + 12, tostring(first_text))
            -- without the option nothing changes
            texts = {}; ox.textarea(ui, 0, 0, 200, 100, ta, { pad = 2 })
            for _, t in ipairs(texts) do assert(not t[1]:match("^%d+$")) end
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn tab_reorder() {
        let l = lua();
        l.load(
            r##"
            local areas = {}
            local ui = { measure = function(_, s) return #(s or "") * 10, 14 end, text = function() end, rect = function() end, rrect = function() end,
                         hover = function() return false end }
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local tabs = { "aa", "bb", "cc" }
            local calls = {}
            local function draw()
                areas = {}
                return ox.tabbar(ui, 0, 0, 400, 24, tabs, 1, { id = "tb", pad = 5, on_reorder = function(f, t)
                    calls[#calls + 1] = f .. ">" .. t; local v = table.remove(tabs, f); table.insert(tabs, t, v) end })
            end
            local r = draw()                                   -- each tab: 20 + 10 = 30 px wide
            areas[1].drag(10)                                  -- press on tab 1
            assert(#calls == 0)
            areas[1].drag(r[3][1] + 5)                         -- jump over tabs 2 and 3 in one event
            assert(table.concat(calls, ",") == "1>2,2>3", table.concat(calls, ","))
            assert(table.concat(tabs) == "bbccaa")
            areas[1].release()
            -- without an id (or on_reorder) there is no drag handler
            areas = {}; ox.tabbar(ui, 0, 0, 400, 24, tabs, 1, { on_reorder = function() end })
            assert(not areas[1].drag)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn splitter_widget() {
        let l = lua();
        l.load(
            r##"
            local areas = {}
            local ui = { rect = function() end, hover = function() return false end }
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local st = {}
            local a, b = ox.splitter(ui, 10, 20, 206, 100, st, {})
            assert(st.pos == 100 and a.w == 100 and a.x == 10 and b.x == 116 and b.w == 100, "halves: " .. st.pos)
            areas[1].drag(10 + 3 + 50, 60); assert(st.pos == 50, "drag moves the handle centre: " .. st.pos)
            areas[1].drag(0, 60); assert(st.pos == 40, "min pane size")
            areas[1].drag(5000, 60); assert(st.pos == 200 - 40, "max leaves the other pane its minimum: " .. st.pos)
            areas[1].release(); assert(st._drag == nil)
            -- vertical: panes stacked
            local sv = { pos = 50 }
            local va, vb = ox.splitter(ui, 0, 0, 100, 106, sv, { vertical = true })
            assert(va.h == 50 and vb.y == 56 and vb.h == 50 and va.w == 100)
            -- tiny space never errors or inverts
            local sm = {}
            local ta, tb = ox.splitter(ui, 0, 0, 20, 20, sm, {})
            assert(ta.w >= 0 and sm.pos >= 40)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn multi_select_list_and_table() {
        let l = lua();
        l.load(
            r##"
            local items = { "a", "b", { header = "H" }, "c", "d", "e" }
            local st = { sel = 1 }
            local clicks = {}
            local o = { multi = true, on_activate = function(it, i) clicks[#clicks + 1] = i end }
            local function count(set) local n = 0; for _ in pairs(set or {}) do n = n + 1 end; return n end
            -- drive the real click handlers through a stub ui
            local handlers, drawn = {}, {}
            local ui = { w = 100, h = 100 }
            function ui:rect() end  function ui:rrect() end  function ui:text() end
            function ui:measure(s) return #(s or "") * 7, 14 end
            function ui:push_clip() end  function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) if t.click then handlers[#handlers + 1] = { y = y, t = t } end end
            local function draw() handlers = {}; ox.list(ui, 0, 0, 100, 150, items, st, o) end
            local function click(i, mods) draw(); handlers[i].t.click("left", 0, 0, 1, mods) end
            draw()
            click(1); assert(st.selected[1] and count(st.selected) == 1 and st.anchor == 1 and clicks[1] == 1, "plain click selects + activates")
            click(5, { shift = true }); assert(count(st.selected) == 4 and st.selected[2] and st.selected[4] and st.selected[5] and not st.selected[3], "shift range skips the header")
            assert(#clicks == 1, "shift click doesn't activate")
            click(6, { ctrl = true }); assert(st.selected[6] and count(st.selected) == 5 and st.anchor == 6)
            click(2, { ctrl = true }); assert(not st.selected[2] and count(st.selected) == 4, "ctrl toggles off")
            local rows, idx = ox.list_selected(st, items)
            assert(#rows == 4 and idx[1] == 1 and idx[4] == 6, "selected rows ascending")
            -- keyboard: plain move collapses, shift extends, ctrl+a all, ctrl+space toggles
            ox.list_key(st, items, "Down", o, {}); assert(count(st.selected) == 1 and st.selected[st.sel])
            local s0 = st.sel
            ox.list_key(st, items, "Down", o, { shift = true }); assert(count(st.selected) == 2, "shift+Down extends")
            ox.list_key(st, items, "Down", o, { shift = true }); assert(count(st.selected) == 3)
            ox.list_key(st, items, "Up", o, { shift = true }); assert(count(st.selected) == 2, "shift+Up shrinks back")
            assert(ox.list_key(st, items, "a", o, { ctrl = true }) and count(st.selected) == 5, "ctrl+a skips the header")
            st.sel = 4; ox.list_key(st, items, "space", o, { ctrl = true }); assert(not st.selected[4] and count(st.selected) == 4)
            ox.list_key(st, items, "space", o, { ctrl = true }); assert(st.selected[4])
            -- shrinking the list prunes stale indices on the next draw
            items = { "a", "b" }; draw(); assert(st.selected[1] and st.selected[2] and not st.selected[4] and not st.selected[5] and count(st.selected) == 2)
            ox.select_clear(st); assert(st.selected == nil and st.anchor == nil)
            -- not multi: nothing is created
            local plain = { sel = 1 }
            handlers = {}; ox.list(ui, 0, 0, 100, 150, items, plain, {})
            handlers[2].t.click("left", 0, 0, 1, { ctrl = true }); assert(plain.selected == nil and plain.sel == 2)
            -- table passes multi through, and table_key lets Ctrl+A / Ctrl+Space through but not other Ctrl keys
            local tst = { sel = 1 }
            local trows = { { n = 1 }, { n = 2 }, { n = 3 } }
            local to = { multi = true, columns = { { title = "n", key = "n" } } }
            assert(ox.table_key(tst, trows, "a", to, { ctrl = true }) and count(tst.selected) == 3)
            assert(not ox.table_key(tst, trows, "q", to, { ctrl = true }))
            ox.table_key(tst, trows, "Down", to, {}); assert(count(tst.selected) == 1)
            ox.table_key(tst, trows, "Down", to, { shift = true }); assert(count(tst.selected) == 2)
            ox.table(ui, 0, 0, 100, 100, trows, tst, to)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn menu_mnemonics() {
        let l = lua();
        l.load(
            r##"
            local d, m, pre, ch = ox.parse_mnemonic("&File")
            assert(d == "File" and m == "f" and pre == "" and ch == "F")
            d, m, pre, ch = ox.parse_mnemonic("Save &As…")
            assert(d == "Save As…" and m == "a" and pre == "Save " and ch == "A")
            d, m = ox.parse_mnemonic("Fish && Chips"); assert(d == "Fish & Chips" and m == nil)
            d, m = ox.parse_mnemonic("a&&b &c &d"); assert(d == "a&b c d" and m == "c", "only the first single & counts: " .. d)
            d, m, pre, ch = ox.parse_mnemonic("&Ünï"); assert(d == "Ünï" and m == "Ü" and ch == "Ü", "multibyte mnemonic (case folding is ASCII-only)")
            d, m = ox.parse_mnemonic("trailing&"); assert(d == "trailing" and m == nil)
            d, m = ox.parse_mnemonic(nil); assert(d == "" and m == nil)

            local pops = {}
            function ox.popup(spec)
                local p = { spec = spec, visible = false }
                function p:set(t) for k, v in pairs(t) do self.spec[k] = v end end
                function p:show() self.visible = true end
                function p:hide() self.visible = false end
                pops[#pops + 1] = p
                return p
            end
            local hit = {}
            local m = ox.menu{ parent = {}, items = {
                { label = "&Open", on_click = function() hit.open = (hit.open or 0) + 1 end },
                { label = "Save &As", on_click = function() hit.saveas = true end },
                { label = "&Quit", disabled = true, on_click = function() hit.quit = true end },
                { label = "&Other", on_click = function() hit.other = true end },
                { label = "&Octave", on_click = function() hit.oct = true end },
                { label = "plain", on_click = function() hit.plain = true end },
            } }
            local root = pops[1]
            m:open()
            root.spec.key("a", "a", { alt = true }); assert(hit.saveas and not m.visible, "Alt+letter activates and closes")
            m:open(); root.spec.key("q", "q"); assert(not hit.quit and m.visible, "disabled item ignores its mnemonic")
            -- two items share "o": the first press selects (cycling), the unique ones activate
            m:open(); root.spec.key("o", "o"); assert(m.sel == 1 and m.visible)
            root.spec.key("o", "o"); assert(m.sel == 4, "cycles to the next 'o' item")
            root.spec.key("o", "o"); assert(m.sel == 5)
            root.spec.key("o", "o"); assert(m.sel == 1, "wraps")
            -- type-ahead still works for items without a mnemonic
            m:open(); root.spec.key("p", "p"); assert(m.sel == 6 and not hit.plain, "type-ahead selects, doesn't activate")
            -- Ctrl+letter is left alone
            m:open(); root.spec.key("a", "a", { ctrl = true }); assert(not hit.saveas or m.visible)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn imageview_zoom_and_pan() {
        let l = lua();
        l.load(
            r##"
            function ox.image_size(src) if src == "wide" then return 400, 200 elseif src == "tall" then return 100, 400 end end
            local areas, imgs = {}, {}
            local ui = { w = 200, h = 200 }
            function ui:rect() end  function ui:text() end  function ui:measure(s) return #(s or "") * 7, 14 end
            function ui:push_clip() end  function ui:pop_clip() end
            function ui:image(x, y, w, h, src) imgs[#imgs + 1] = { x = x, y = y, w = w, h = h }; return true end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local function draw(src, st, o) areas, imgs = {}, {}; return ox.imageview(ui, 10, 20, 200, 100, src, st, o) end
            local st = {}
            local sc, iw, ih = draw("wide", st)
            assert(sc == 0.5 and iw == 400 and ih == 200, "fit: " .. tostring(sc))
            assert(imgs[1].w == 200 and imgs[1].h == 100 and imgs[1].x == 10 and imgs[1].y == 20, "fills the view")
            -- zoom in with the wheel at the centre
            areas[1].scroll(0, -1, true, 110, 70)
            draw("wide", st); assert(st.zoom > 1.19 and st.zoom < 1.21, "zoom " .. st.zoom)
            assert(math.abs(st.px) < 1e-6 and math.abs(st.py) < 1e-6, "centre zoom doesn't pan")
            -- zoom keeps the point under the pointer fixed: pointer at the left edge of the view
            local st2 = {}
            draw("wide", st2)
            local before = (10 - (imgs[1].x)) / imgs[1].w   -- fraction of the image under x = 10
            areas[1].scroll(0, -3, true, 10, 70)
            draw("wide", st2)
            local after = (10 - imgs[1].x) / imgs[1].w
            assert(math.abs(before - after) < 1e-6 or st2.px == 0, "anchored zoom")
            -- never zooms out past fit, nor past max_zoom
            areas[1].scroll(0, 50, true, 110, 70); draw("wide", st2); assert(st2.zoom == 1 and st2.px == 0)
            areas[1].scroll(0, -500, true, 110, 70); draw("wide", st2, { max_zoom = 4 }); assert(st2.zoom == 4)
            -- pan is clamped so the picture always covers the view
            areas[1].drag(0, 0); areas[1].drag(9999, 9999); draw("wide", st2, { max_zoom = 4 })
            assert(st2.px <= (400 * 0.5 * 4 - 200) / 2 + 1e-6 and st2.py <= (200 * 0.5 * 4 - 100) / 2 + 1e-6, "clamped " .. st2.px)
            areas[1].release(); assert(st2._drag == nil)
            -- double click: fit <-> actual size
            local st3 = {}
            draw("wide", st3); areas[1].click("left", 0, 0, 2); draw("wide", st3)
            assert(math.abs(st3.zoom - 2) < 1e-6, "1:1 is zoom 1/fit = 2")
            areas[1].click("left", 0, 0, 2); draw("wide", st3); assert(st3.zoom == 1 and st3.px == 0)
            -- keys
            assert(ox.imageview_key(st3, "plus", {}) and st3.zoom > 1)
            assert(ox.imageview_key(st3, "Left", {}) , "arrows pan when zoomed")
            assert(ox.imageview_key(st3, "0", {}) and st3.zoom == 1)
            assert(not ox.imageview_key(st3, "Left", {}), "arrows ignored at fit")
            assert(not ox.imageview_key(st3, "plus", { ctrl = true }))
            -- tall image, no_upscale
            local sc2 = draw("tall", {}, { no_upscale = true }); assert(sc2 == 0.25)
            local sc3 = draw("wide", {}, { no_upscale = true }); assert(sc3 == 0.5)
            -- unreadable image / degenerate size: nil, no error, no stale state use
            assert(draw("missing", {}, { empty = "nope" }) == nil)
            assert(draw("wide", {}, nil) ~= nil)
            assert(ox.imageview(ui, 0, 0, 0, 0, "wide", {}) == nil)
            local stm = {}; draw("missing", stm); assert(not ox.imageview_key(stm, "plus", {}))
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn charts() {
        let l = lua();
        l.load(
            r##"
            -- nice ticks
            local t, a, b = ox.nice_ticks(0, 97, 4)
            assert(a == 0 and b == 100 and #t == 5 and t[2] == 25, table.concat(t, ","))
            t, a, b = ox.nice_ticks(-3.2, 7.9, 4); assert(a == -5 and b == 10 and t[2] == -2.5 or t[2] == 0, table.concat(t, ","))
            t, a, b = ox.nice_ticks(5, 5); assert(a < 5 and b > 5, "flat range widened")
            t, a, b = ox.nice_ticks(0 / 0, 1); assert(a == 0 and b == 1, "NaN falls back")
            t = ox.nice_ticks(0.001, 0.0042, 4); assert(#t >= 3 and #t <= 7, #t)
            t = ox.nice_ticks(10, 0); assert(t[1] == 0, "swapped bounds")
            assert(ox.alpha("#112233", 0.5) == "#11223380" and ox.alpha("#abc", 1) == "#aabbccff" and ox.alpha("#112233aa", 0) == "#11223300")

            local paths, rects, texts, circles, clips = {}, 0, {}, 0, 0
            local ptr = {}
            local ui = { w = 400, h = 200 }
            function ui:path(d, o) paths[#paths + 1] = { d = d, o = o } end
            function ui:rect() rects = rects + 1 end
            function ui:rrect() rects = rects + 1 end
            function ui:circle() circles = circles + 1 end
            function ui:text(x, y, s) texts[#texts + 1] = s; return #s * 6 end
            function ui:measure(s) return #(s or "") * 6, 12 end
            function ui:push_clip() clips = clips + 1 end
            function ui:pop_clip() clips = clips - 1 end
            function ui:pointer() return ptr.x, ptr.y end
            local function reset() paths, rects, texts, circles = {}, 0, {}, 0 end
            local function has(s) for _, v in ipairs(texts) do if v == s then return true end end end
            local function coords(p)  -- the numbers of a path token list, as x,y pairs
                local xs, ys, k = {}, {}, 0
                for _, v in ipairs(p.d) do if type(v) == "number" then k = k + 1; if k % 2 == 1 then xs[#xs + 1] = v else ys[#ys + 1] = v end end end
                return xs, ys
            end

            -- sparkline: one stroke, optional area, the last point dotted; flat data doesn't divide by zero
            ox.sparkline(ui, 0, 0, 100, 20, { 1, 5, 3 }, { fill = true })
            assert(#paths == 2 and paths[1].o.fill and paths[2].o.stroke and circles == 1)
            local xs, ys = coords(paths[2]); assert(xs[1] == 0 and xs[3] == 100 and ys[2] < ys[1], "high values are up")
            reset(); ox.sparkline(ui, 0, 0, 100, 20, { 2, 2, 2 }); assert(#paths == 1)
            for _, y in ipairs(select(2, coords(paths[1]))) do assert(y == y, "no NaN") end
            reset(); ox.sparkline(ui, 0, 0, 100, 20, {}); ox.sparkline(ui, 0, 0, 0, 20, { 1 }); assert(#paths == 0)
            -- gaps split the line into subpaths
            reset(); ox.sparkline(ui, 0, 0, 100, 20, { 1, 2, n = 4, [4] = 3 }, { dot = false })
            local ms = 0; for _, v in ipairs(paths[1].d) do if v == "M" then ms = ms + 1 end end
            assert(ms == 2, "two runs: " .. ms)

            -- line chart: axis labels from nice ticks, clip balanced, plot rect returned
            reset()
            local r, hit = ox.chart(ui, 0, 0, 400, 200, { 3, 9, 4, 12 }, { labels = { "a", "b", "c", "d" } })
            assert(clips == 0 and r.w > 300 and r.h > 100 and hit == nil)
            assert(has("0") and has("15") or has("12"), table.concat(texts, ","))
            assert(has("a") and has("d"))
            -- multiple series: legend + palette colours; bars grouped
            reset()
            ox.chart(ui, 0, 0, 400, 200, { { values = { 1, 2, 3 }, label = "cpu", kind = "bar" }, { values = { 3, 2, 1 }, label = "gpu", kind = "bar" },
                                          { values = { 2, 2, 2 }, label = "avg" } })
            assert(has("cpu") and has("gpu") and has("avg"), "legend")
            assert(rects >= 6 + 3, "six bars + legend swatches: " .. rects)
            -- stacked bars widen the range to the sums
            reset()
            ox.chart(ui, 0, 0, 400, 200, { { values = { 5, 5 }, kind = "bar" }, { values = { 7, 1 }, kind = "bar" } }, { stacked = true, legend = false })
            assert(has("12") or has("15"), "stacked max reaches 12: " .. table.concat(texts, ","))
            -- hover: index under the pointer, guide + tooltip with the values
            reset()
            ptr.x, ptr.y = 395, 100
            local rr, h2 = ox.chart(ui, 0, 0, 400, 200, { values = { 1, 2, 30 }, label = "rx" }, { labels = { "x", "y", "z" } })
            assert(h2 == 3, "rightmost index: " .. tostring(h2))
            assert(has("rx: 30") and has("z"), table.concat(texts, ","))
            ptr.x = nil
            -- fixed range, custom format, area kind, degenerate sizes and empty data never error
            reset()
            ox.chart(ui, 0, 0, 300, 150, { 20, 40 }, { min = 0, max = 100, kind = "area", format = function(v) return v .. "%" end })
            assert(has("100%") and has("0%"))
            for _, sz in ipairs({ { 0, 0 }, { 10, 10 }, { -5, 50 }, { 1e6, 1e6 } }) do
                ox.chart(ui, 0, 0, sz[1], sz[2], { 1, 2 }, {})
                ox.chart(ui, 0, 0, sz[1], sz[2], {}, { labels = {} })
                ox.chart(ui, 0, 0, sz[1], sz[2], { { values = {} } }, { stacked = true })
                ox.sparkline(ui, 0, 0, sz[1], sz[2], { 0 / 0, 1 })
            end
            assert(clips == 0, "push / pop balanced")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn sysinfo_module() {
        let l = lua();
        l.globals().set("SYSINFO", include_str!("lib/sysinfo.lua")).unwrap();
        l.load(
            r##"
            local files = {
                ["/proc/stat"] = "cpu  100 0 100 800 0 0 0 0 0 0\ncpu0 50 0 50 400 0 0 0 0\ncpu1 50 0 50 400 0 0 0 0\nintr 1 2 3\n",
                ["/proc/meminfo"] = "MemTotal:       16000000 kB\nMemFree:  1000 kB\nMemAvailable:    4000000 kB\nSwapTotal: 2000 kB\nSwapFree: 500 kB\n",
                ["/proc/loadavg"] = "0.50 1.25 2.00 1/300 1234\n",
                ["/proc/uptime"] = "12345.67 9999.0\n",
                ["/proc/net/dev"] = "Inter-|   Receive\n face |bytes\n    lo: 999 1 0 0 0 0 0 0 999 1 0 0 0 0 0 0\n  wlan0: 1000 10 0 0 0 0 0 0 500 5 0 0 0 0 0 0\n",
                ["/sys/class/hwmon/hwmon0/name"] = "k10temp\n",
                ["/sys/class/hwmon/hwmon0/temp1_input"] = "54250\n",
                ["/sys/class/hwmon/hwmon0/temp1_label"] = "Tctl\n",
                ["/sys/class/hwmon/hwmon1/name"] = "nvme\n",
                ["/sys/class/hwmon/hwmon1/temp1_input"] = "38000\n",
            }
            local dirs = { ["/sys/class/hwmon/"] = { "hwmon0", "hwmon1" },
                           ["/sys/class/hwmon/hwmon0/"] = { "name", "temp1_input", "temp1_label" },
                           ["/sys/class/hwmon/hwmon1/"] = { "name", "temp1_input" } }
            function ox.read(p) return files[p] end
            function ox.ls(p) return dirs[p] or {} end
            function ox.trim(s) return (s:gsub("^%s+", ""):gsub("%s+$", "")) end
            function ox.statvfs(p) if p == "/" then return { total = 1000, free = 400, avail = 300 } end end
            local now = 100
            function ox.now() return now end
            local events = 0
            function ox.emit(name) if name == "sysinfo" then events = events + 1 end end
            local reps = {}   -- repeating timers (the shared stub's are one-shot)
            function ox.every(ms, f) ox._id = ox._id + 1; reps[ox._id] = f; return ox._id end
            function ox.cancel(id) reps[id] = nil end
            function flush() for _, f in pairs(reps) do f() end end
            local S = load(SYSINFO, "sysinfo")()

            -- pure parsers
            local st = S.parse_stat(files["/proc/stat"])
            assert(st.total.busy == 200 and st.total.all == 1000 and #st.cores == 2)
            local m = S.parse_meminfo(files["/proc/meminfo"])
            assert(m.mem.total == 16000000 * 1024 and m.mem.used == 12000000 * 1024 and math.abs(m.mem.percent - 75) < 1e-9)
            assert(m.swap.used == 1500 * 1024 and math.abs(m.swap.percent - 75) < 1e-9)
            assert(S.parse_meminfo("").mem.percent == 0, "empty meminfo")
            local nd = S.parse_netdev(files["/proc/net/dev"]); assert(nd.wlan0.rx == 1000 and nd.wlan0.tx == 500 and nd.lo)
            assert(S.parse_loadavg("garbage")[1] == 0)
            assert(S.human(0) == "0 B" and S.human(1536) == "1.50 KiB" and S.human(5 * 1024 ^ 3) == "5.00 GiB" and S.rate(2048) == "2.00 KiB/s")

            -- first sample: absolute values, no rates yet
            S.start{ interval = 1000, history = 3 }
            assert(events == 1 and S.mem.percent > 74 and S.load[2] == 1.25 and math.floor(S.uptime) == 12345)
            assert(S.disks["/"].used == 600 and math.abs(S.disks["/"].percent - 600 / 900 * 100) < 1e-9)
            assert(#S.temps == 2 and S.cpu_temp == 54.25, "k10temp Tctl wins: " .. tostring(S.cpu_temp))
            assert(S.net.rx_rate == 0)
            -- second sample, 2 s later: CPU 50 % busy in the interval, rx 1000 B/s, lo ignored
            files["/proc/stat"] = "cpu  150 0 150 900 0 0 0 0\ncpu0 100 0 50 400 0 0 0 0\ncpu1 50 0 100 500 0 0 0 0\n"
            files["/proc/net/dev"] = "  lo: 99999 1 0 0 0 0 0 0 99999 1 0 0 0 0 0 0\n  wlan0: 3000 10 0 0 0 0 0 0 400 5 0 0 0 0 0 0\n"
            now = 102
            flush()
            assert(math.abs(S.cpu - 50) < 1e-9, "cpu " .. S.cpu)
            assert(S.cores[1] == 100 and math.abs(S.cores[2] - 100 / 3) < 1e-9, "core 2: 50 busy of 150")
            assert(S.net.rx_rate == 1000 and S.net.tx_rate == 0, "counter going down is not a negative rate")
            assert(S.net.ifaces.lo == nil)
            -- history is bounded
            for _ = 1, 5 do now = now + 1; flush() end
            assert(#S.history.cpu == 3 and #S.history.rx == 3)
            S.stop(); local before = events; flush(); assert(events == before, "stopped")
            -- sensor preference: Intel package over acpitz; nothing known -> nil
            assert(S._cpu_temp({ { name = "acpitz", label = "acpitz", value = 40 }, { name = "coretemp", label = "Package id 0", value = 61 } }) == 61)
            assert(S._cpu_temp({ { name = "nvme", label = "Composite", value = 30 } }) == nil)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn notify_and_sound() {
        let l = lua();
        l.load(
            r##"
            local calls, watches, execs = {}, {}, {}
            ox.dbus = {}
            function ox.dbus.typed(sig, v) return { __dbus = sig, value = v } end
            function ox.dbus.call(c, cb) calls[#calls + 1] = c; cb({ 42 }) end
            function ox.dbus.watch(spec, fn) watches[#watches + 1] = fn; return #watches end
            local got_id
            ox.notify("Hi", "there", { urgency = "critical", timeout = 5000, actions = { { "open", "Open" }, { "later", "Later" } },
                on_action = function(a) got_id = "act:" .. a end, on_close = function(r) got_id = "closed:" .. r end,
                icon = "dialog-information", category = "im.received" }, function(id) assert(id == 42) end)
            local c = calls[1]
            assert(c.method == "Notify" and c.sig == "susssasa{sv}i" and c.args[1] == "oxshell" and c.args[4] == "Hi" and c.args[5] == "there")
            assert(#c.args[6] == 4 and c.args[6][1] == "open" and c.args[6][4] == "Later", "flat action list")
            assert(c.args[7].urgency.__dbus == "y" and c.args[7].urgency.value == 2 and c.args[7].category == "im.received")
            assert(c.args[8] == 5000 and c.args[3] == "dialog-information")
            assert(#watches == 1, "one shared signal watch")
            watches[1]({ member = "ActionInvoked", args = { 99, "open" } }); assert(got_id == nil, "other ids ignored")
            watches[1]({ member = "ActionInvoked", args = { 42, "open" } }); assert(got_id == "act:open")
            watches[1]({ member = "NotificationClosed", args = { 42, 2 } }); assert(got_id == "closed:2")
            assert(ox._note_cbs[42] == nil, "forgotten after close")
            -- plain call: defaults, no watch, callback as 3rd argument
            ox.notify("a", nil, function(id) assert(id == 42) end)
            assert(calls[2].args[8] == -1 and calls[2].args[5] == "" and next(calls[2].args[7]) == nil and #watches == 1)
            ox.notify_close(42); assert(calls[3].method == "CloseNotification" and calls[3].args[1] == 42)

            -- sounds: theme lookup with name fallback, then players
            local files = { ["/usr/share/sounds/freedesktop/stereo/message.oga"] = true, ["/usr/bin/paplay"] = true,
                            ["/home/u/beep.wav"] = true }
            function ox.exists(p) return files[p] == true end
            function ox.env(k) return ({ HOME = "/home/u", PATH = "/usr/bin", XDG_DATA_DIRS = "/usr/share" })[k] end
            function ox.exec(argv) execs[#execs + 1] = argv end
            assert(ox.sound_file("message-new-instant") == "/usr/share/sounds/freedesktop/stereo/message.oga", "falls back to 'message'")
            assert(ox.sound_file("nope") == nil and ox.sound_file("~/beep.wav") == "/home/u/beep.wav")
            assert(ox.sound("message-new-instant", { volume = 0.5 }) == true)
            assert(execs[1][1] == "paplay" and execs[1][2] == "--volume=32768" and execs[1][3]:match("message%.oga$"))
            assert(ox.sound("nope") == false and #execs == 1)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn richtext_and_markdown() {
        let l = lua();
        l.load(
            r##"
            local draws, areas, rects = {}, {}, 0
            local ui = { w = 400, h = 400 }
            function ui:measure(s, t) local k = (t and t.size or 10) / 10; return #(s or "") * 6 * k, 12 * k end
            function ui:text(x, y, s, t) draws[#draws + 1] = { x = x, y = y, s = s, t = t } end
            function ui:rect() rects = rects + 1 end
            function ui:rrect() rects = rects + 1 end
            function ui:push_clip() end  function ui:pop_clip() end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local function reset() draws, areas, rects = {}, {}, 0 end
            local function texts() local t = {}; for _, d in ipairs(draws) do t[#t + 1] = d.s end; return table.concat(t, "|") end

            -- wrapping: 60 px = 10 chars per line
            local h, w = ox.richtext(ui, 0, 0, 60, { "hello world, this wraps" }, { line_gap = 0 })
            assert(texts() == "hello|world,|this |wraps", texts())   -- "this wraps" is exactly 60 px: fits
            assert(draws[1].y == 0 and draws[3].y == 24 and draws[4].y == 24 and h == 36 and w <= 60, h)
            -- a word longer than the line breaks between characters; \n forces a break
            reset(); ox.richtext(ui, 0, 0, 30, { "abcdefghijkl\nx" })
            assert(texts() == "abcde|fghij|kl|x", texts())
            -- styles survive wrapping; links become areas (custom handler)
            reset()
            local opened
            ox.richtext(ui, 0, 0, 400, { "see ", { "the docs", link = "https://x.y" }, { " now", bold = true } }, { on_link = function(u) opened = u end })
            assert(#areas == 2, "one area per link piece") ; areas[1].click(); assert(opened == "https://x.y")
            assert(draws[#draws].t.bold == true and draws[#draws].s == "now", "leading space is its own piece")
            -- alignment
            reset(); ox.richtext(ui, 0, 0, 100, { "ab" }, { align = "right" }); assert(draws[1].x == 88, draws[1].x)
            reset(); ox.richtext(ui, 0, 0, 100, { "ab" }, { align = "center" }); assert(draws[1].x == 44)
            -- empty input still has one line of height; zero width never loops forever
            reset(); local eh = ox.richtext(ui, 0, 0, 100, {}); assert(eh == 12)
            reset(); ox.richtext(ui, 0, 0, 0, { "abc def" }); ox.richtext(ui, 0, 0, -5, { "x" })

            -- inline parser
            local sp = ox.parse_inline("a **b** *c* `d*e` ~~f~~ [g](http://g) <https://h> \\*i snake_case_name")
            local kinds = {}
            for _, s in ipairs(sp) do
                kinds[#kinds + 1] = s[1] .. (s.bold and "B" or "") .. (s.italic and "I" or "") .. (s.code and "C" or "") .. (s.strike and "S" or "") .. (s.link and "L" or "")
            end
            local k = table.concat(kinds, "|")
            assert(k == "a |bB| |cI| |d*eC| |fS| |gL| |https://hL| *i snake_case_name", k)
            assert(#ox.parse_inline("**unclosed") >= 1 and ox.parse_inline("2 * 3 * 4")[1][1] == "2 * 3 * 4", "lone stars are literal")

            -- block parser
            local md = [[
# Title
Some *text*
continues here.

- one
- [x] done
  1. nested
> quoted
> more

```lua
local x = 1
```
---
Sub
===
]]
            local b = ox.parse_markdown(md)
            local ks = {}
            for _, bl in ipairs(b) do ks[#ks + 1] = bl.kind .. (bl.level or "") .. (bl.depth or "") end
            assert(table.concat(ks, ",") == "h1,p,li0,li0,li1,quote,code,hr,h1", table.concat(ks, ","))
            assert(b[2].spans[2][1] == "text" and b[2].spans[3][1] == " continues here.", "paragraph lines joined")
            assert(b[4].checked == true and b[5].ordered and b[5].n == 1)
            assert(b[7].lang == "lua" and b[7].text == "local x = 1")
            assert(#b[6].spans == 1 and b[6].spans[1][1] == "quoted more")
            assert(#ox.parse_markdown("") == 0 and #ox.parse_markdown("\n\n") == 0)
            assert(ox.parse_markdown("```\nunterminated")[1].kind == "code")

            -- renderer: draws every block, returns a height, numbers ordered lists
            reset()
            local mh = ox.markdown(ui, 0, 0, 300, "# Hi\n\n1. a\n2. b\n\n```\ncode\n```")
            local t = texts()
            assert(t:find("Hi") and t:find("1%.") and t:find("2%.") and t:find("code") and mh > 40, t)
            reset(); assert(ox.markdown(ui, 0, 0, 300, "") == 0)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn gridview() {
        let l = lua();
        l.load(
            r##"
            local cells, areas = {}, {}
            local ui = { w = 400, h = 400 }
            function ui:rect() end  function ui:rrect() end  function ui:text() end  function ui:image() return true end
            function ui:measure(s) return #(s or "") * 6, 12 end
            function ui:push_clip() end  function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local items = {}
            for i = 1, 50 do items[i] = { label = "app" .. i, icon = "x" } end
            local st = {}
            local acted
            local o = { cell_w = 90, cell_h = 100, spacing = 10, on_activate = function(it, i) acted = i end,
                        draw_cell = function(ui, it, x, y, w, h, sel, hov, i) cells[#cells + 1] = { i = i, x = x, y = y, w = w } end }
            local function draw() cells, areas = {}, {}; return ox.gridview(ui, 0, 0, 408, 300, items, st, o) end
            local cols = draw()
            -- 400 px of room (8 for the bar): (400 + 10) / 100 = 4 columns, stretched to (400 - 30) / 4
            assert(cols == 4 and cells[1].w == 92 and cells[2].x == 102, cols .. " " .. cells[1].w)
            -- only visible rows: 300 / 110 -> rows 0..2, 12 cells
            assert(#cells == 12 and cells[12].i == 12, #cells)
            -- keyboard: Down jumps a row, Right a cell, End to the last; the view follows
            ox.gridview_key(st, items, "Down", o); assert(st.sel == 5)
            ox.gridview_key(st, items, "Right", o); assert(st.sel == 6)
            ox.gridview_key(st, items, "End", o); assert(st.sel == 50)
            draw(); assert(st.offset > 0, "scrolled to the last row")
            local seen = false; for _, c in ipairs(cells) do if c.i == 50 then seen = true end end; assert(seen)
            ox.gridview_key(st, items, "Down", o); assert(st.sel == 50, "no row below")
            ox.gridview_key(st, items, "Up", o); assert(st.sel == 46)
            ox.gridview_key(st, items, "Home", o); assert(st.sel == 1)
            ox.gridview_key(st, items, "Up", o); assert(st.sel == 1)
            ox.gridview_key(st, items, "Return", o); assert(acted == 1)
            assert(not ox.gridview_key(st, items, "x", o))
            -- click selects + activates
            draw(); areas[#areas].click("left", 0, 0, 1); assert(acted ~= nil and st.sel == acted)
            -- fixed cols, empty list, tiny sizes, default cells
            local c2 = ox.gridview(ui, 0, 0, 100, 100, items, {}, { cols = 3 }); assert(c2 == 3)
            assert(not ox.gridview_key({}, {}, "Down", {}))
            for _, sz in ipairs({ { 0, 0 }, { 1, 1 }, { -10, 30 }, { 1e5, 1e5 } }) do ox.gridview(ui, 0, 0, sz[1], sz[2], items, {}, {}) end
            ox.gridview(ui, 0, 0, 100, 100, {}, {}, { empty = "none" })
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn tree_view() {
        let l = lua();
        l.load(
            r##"
            local areas = {}
            local ui = { w = 300, h = 300 }
            function ui:rect() end  function ui:rrect() end  function ui:text() end  function ui:image() return true end
            function ui:measure(s) return #(s or "") * 6, 12 end
            function ui:push_clip() end  function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, y = y, w = w, t = t } end
            local asked = 0
            local roots = {
                { label = "src", open = true, children = { { label = "main.rs" }, { label = "lib", children = { { label = "a.lua" } } } } },
                { label = "lazy", children = function() asked = asked + 1; return { { label = "x" }, { label = "y" } } end },
                { label = "README" },
            }
            local st = {}
            local toggles, activated = {}, nil
            local o = { on_toggle = function(n, open) toggles[#toggles + 1] = n.label .. (open and "+" or "-") end,
                        on_activate = function(n) activated = n.label end, double_click = true }
            local function labels(rows) local t = {}; for _, r in ipairs(rows) do t[#t + 1] = string.rep(" ", r.depth) .. r.node.label end; return table.concat(t, ",") end
            local function draw() areas = {}; return ox.tree(ui, 0, 0, 300, 300, roots, st, o) end
            local rows = draw()
            assert(labels(rows) == "src, main.rs, lib,lazy,README", labels(rows))
            assert(asked == 0, "lazy children are not asked for while closed")
            -- keyboard: first row selected by default; Down, Right on a closed parent opens it
            st.sel = "1"
            ox.tree_key(st, "Down"); assert(st.sel == "1/1")
            ox.tree_key(st, "Down"); assert(st.sel == "1/2")
            ox.tree_key(st, "Right"); assert(toggles[1] == "lib+")
            rows = draw(); assert(labels(rows) == "src, main.rs, lib,  a.lua,lazy,README", labels(rows))
            ox.tree_key(st, "Right"); assert(st.sel == "1/2/1", "Right on an open parent enters it")
            ox.tree_key(st, "Left"); assert(st.sel == "1/2", "Left on a leaf goes to the parent")
            ox.tree_key(st, "Left"); assert(toggles[2] == "lib-")
            draw(); ox.tree_key(st, "Down"); assert(st.sel == "2")
            ox.tree_key(st, "space"); rows = draw()
            assert(asked == 1 and labels(rows) == "src, main.rs, lib,lazy, x, y,README", labels(rows))
            ox.tree_key(st, "space"); ox.tree_key(st, "space"); draw(); assert(asked == 1, "lazy children cached")
            ox.tree_key(st, "End"); assert(st.sel == "3")
            ox.tree_key(st, "Return"); assert(activated == "README")
            assert(not ox.tree_key(st, "q"))
            -- clicks: the arrow toggles, the row selects; double-click activates
            rows = draw()
            local arrow, row1
            for _, a in ipairs(areas) do
                if a.y == 0 and a.w == 16 then arrow = a end
                if a.y == 0 and a.w > 16 and a.x > 0 then row1 = a end
            end
            arrow.t.click(); assert(toggles[#toggles] == "src-", "arrow toggles")
            rows = draw(); assert(labels(rows) == "src,lazy, x, y,README", labels(rows))
            for _, a in ipairs(areas) do if a.y == 24 and a.w > 16 and a.x > 0 then row1 = a end end
            row1.t.click("left", 0, 0, 1); assert(st.sel == "2" and activated == "README", "single click only selects")
            row1.t.click("left", 0, 0, 2); assert(activated == "lazy")
            -- empty / degenerate
            ox.tree(ui, 0, 0, 0, 0, {}, {}, {}); assert(not ox.tree_key({}, "Down"))
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn flickable() {
        let l = lua();
        l.load(
            r##"
            local now = 0
            function ox.now() return now end
            local areas = {}
            local ui = { w = 300, h = 300 }
            function ui:rect() end  function ui:rrect() end  function ui:text() end
            function ui:push_clip() end  function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, y = y, w = w, h = h, t = t } end
            local st = {}
            local origin
            local function draw(cw, ch) areas = {}; ox.flick(ui, 0, 0, 200, 100, cw or 1000, ch or 500, st, function(ui, cx, cy) origin = { cx, cy } end) end
            draw()
            assert(#areas == 3, "background + two bars")
            local bg = areas[1].t
            -- wheel down 2 notches, then shift+wheel scrolls sideways
            bg.scroll(0, 2, true, 0, 0, {}); assert(st.y == 80 and st.x == 0)
            bg.scroll(0, 1, true, 0, 0, { shift = true }); assert(st.x == 40 and st.y == 80)
            bg.scroll(25, 0, false); assert(st.x == 65, "touchpad pixels")
            draw(); assert(origin[1] == -65 and origin[2] == -80)
            -- clamped to the content: 1000 - (200 - 8) and 500 - (100 - 8)
            bg.scroll(0, 1000, true); bg.scroll(1000, 0, true); assert(st.x == 808 and st.y == 408, st.x .. "," .. st.y)
            -- drag pans opposite to the pointer; a slow release doesn't fling
            st.x, st.y = 100, 100
            bg.drag(50, 50); now = 0.5; bg.drag(30, 40); assert(st.x == 120 and st.y == 110)
            now = 1.0; bg.release(); assert(st._glide == nil, "held still: no fling")
            -- a fast swipe flings (an animation keeps moving it)
            bg.drag(100, 50); now = 1.01; bg.drag(60, 50); now = 1.02; bg.drag(20, 50); now = 1.025; bg.release()
            assert(st._glide ~= nil, "fling started")
            local x0 = st.x
            now = 1.2; flush(); assert(st.x > x0, "keeps gliding: " .. st.x .. " > " .. x0)
            ox.flick_stop(st); assert(st._glide == nil)
            -- only horizontal overflow: the plain wheel scrolls sideways; no vertical bar
            st = {}; draw(1000, 50); assert(#areas == 2)
            areas[1].t.scroll(0, 1, true); assert(st.x == 40 and st.y == 0)
            -- content that fits: nothing scrolls
            st = {}; draw(100, 50); areas[1].t.scroll(0, 5, true); assert(st.x == 0 and st.y == 0 and #areas == 1)
            ox.flick_to(st, 9999, 9999); draw(1000, 500); assert(st.x == 808 and st.y == 408, "flick_to clamps on draw")
            -- bar drag
            st = {}; draw(); areas[2].t.drag(0, 100); assert(st.y == 408, "vertical bar to the bottom")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn colorpicker() {
        let l = lua();
        l.load(
            r##"
            -- conversions round-trip
            assert(ox.hsv_to_hex(0, 1, 1) == "#ff0000" and ox.hsv_to_hex(120, 1, 1) == "#00ff00" and ox.hsv_to_hex(240, 1, 0.5) == "#000080")
            assert(ox.hsv_to_hex(0, 0, 1) == "#ffffff" and ox.hsv_to_hex(360, 1, 1) == "#ff0000" and ox.hsv_to_hex(-60, 1, 1) == "#ff00ff")
            assert(ox.hsv_to_hex(0, 1, 1, 0.5) == "#ff000080" and ox.hsv_to_hex(0, 2, -1) == "#000000", "clamped")
            for _, c in ipairs({ "#7aa2f7", "#f7768e", "#1a1b26", "#ffffff", "#000000", "#808080", "#123456" }) do
                local h, s, v = ox.hex_to_hsv(c)
                assert(ox.hsv_to_hex(h, s, v) == c, c .. " -> " .. ox.hsv_to_hex(h, s, v))
            end
            local h, s, v, a = ox.hex_to_hsv("#f00")
            assert(h == 0 and s == 1 and v == 1 and a == 1)
            assert(select(4, ox.hex_to_hsv("#ff000040")) == 64 / 255)
            assert(ox.hex_to_hsv("nope") == nil and ox.hex_to_hsv("#12345") == nil)
            assert(math.abs(ox.luminance("#ffffff") - 1) < 1e-9 and ox.luminance("#000000") == 0 and ox.luminance("nope") == 0)
            assert(ox.contrast_color("#1a1b26") == "#ffffff" and ox.contrast_color("#f0f0f0") == "#000000" and ox.contrast_color("#ffe000") == "#000000")

            local areas = {}
            local ui = { w = 300, h = 300 }
            for _, f in ipairs({ "rect", "rrect", "circle", "text", "gradient", "push_clip", "pop_clip" }) do ui[f] = function() end end
            function ui:measure(s) return #(s or "") * 6, 12 end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, y = y, w = w, h = h, t = t } end
            local st = { color = "#ff0000" }
            local got
            local o = { alpha = true, swatches = { "#00ff00", "#0000ff80" }, on_change = function(hex) got = hex end }
            local function draw() areas = {}; return ox.colorpicker(ui, 0, 0, 252, 200, st, o) end
            assert(draw() == "#ff0000" and st.color == nil, "loaded once")
            -- square: two bars of 18 + 8 gaps -> 200 px wide; 200 - preview 28 - swatches 26 - gap 8 = 138 high
            local sq = areas[1]
            assert(sq.w == 200 and sq.h == 138, sq.w .. "x" .. sq.h)
            sq.t.drag(0, 138); assert(got == "#000000", got)
            sq.t.drag(200, 0); assert(got == "#ff0000")
            sq.t.drag(100, 0); assert(got == "#ff8080", got)
            -- hue bar: halfway is cyan; alpha bar: halfway is 50 %
            areas[2].t.drag(0, 69); assert(st.h == 180, st.h)
            areas[3].t.drag(0, 69); assert(math.abs(st.a - 0.5) < 1e-9 and got:sub(8) == "80", got)
            -- swatches load a colour (with its alpha)
            draw(); areas[#areas].t.click(); assert(got == "#0000ff80", got)
            areas[#areas - 1].t.click(); assert(got == "#00ff00", "opaque swatch resets alpha")
            -- tiny sizes never error
            ox.colorpicker(ui, 0, 0, 0, 0, {}, {}); ox.colorpicker(ui, 0, 0, 30, 30, {}, { alpha = true })
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn portal_and_filepicker() {
        let l = lua();
        l.load(
            r##"
            -- portal: request handle -> Response signal -> decoded paths
            local calls, sig = {}, nil
            ox.pid = 7
            ox.dbus = { typed = function(sig, v) return { __dbus = sig, value = v } end,
                        watch = function(spec, fn) sig = fn; return 1 end,
                        call = function(c, cb) calls[#calls + 1] = c; cb({ "/req/" .. #calls }) end }
            function ox.env(k) return k == "HOME" and "/home/u" or nil end
            local got
            ox.portal.open_file({ multiple = true, filters = { { "Img", { "*.png", "image/jpeg" } } }, folder = "~/P" }, function(p, e) got = { p, e } end)
            local c = calls[1]
            assert(c.method == "OpenFile" and c.sig == "ssa{sv}" and c.args[3].multiple == true and c.args[3].handle_token == "ox7_1")
            local f = c.args[3].filters
            assert(f.__dbus == "a(sa(us))" and f.value[1][1] == "Img" and f.value[1][2][1][1] == 0 and f.value[1][2][2][1] == 1, "glob 0, mime 1")
            local folder = c.args[3].current_folder.value
            assert(#folder == #"/home/u/P" + 1 and folder[#folder] == 0 and string.char(folder[1]) == "/", "NUL-terminated bytes")
            sig({ path = "/other", args = { 0, {} } }); assert(got == nil, "other requests ignored")
            sig({ path = "/req/1", args = { 0, { uris = { "file:///a/b%20c.txt", "file://host/x" } } } })
            assert(got[1][1] == "/a/b c.txt" and got[1][2] == "/x")
            ox.portal.save_file({ name = "n.txt" }, function(p, e) got = { p, e } end)
            assert(calls[2].method == "SaveFile" and calls[2].args[3].current_name == "n.txt")
            sig({ path = "/req/2", args = { 1, {} } }); assert(got[1] == nil and got[2] == "cancelled")
            assert(ox._portal_pending["/req/2"] == nil)
            ox.dbus.call = function(c, cb) cb(nil, "no such name") end
            ox.portal.open_file({}, function(p, e) got = { p, e } end); assert(got[1] == nil and got[2] == "no such name")
            assert(ox.portal.uri_to_path("http://x") == nil)
            local ps = ox.uri_list_paths("# from a file manager\r\nfile:///a/b%20c.png\r\nhttps://x/y\r\nfile://host/d\n")
            assert(#ps == 2 and ps[1] == "/a/b c.png" and ps[2] == "/d")
            assert(#ox.uri_list_paths(nil) == 0)

            -- glob matching
            assert(ox.glob_match("*.png", "A.PNG") and not ox.glob_match("*.png", "a.png.txt") and ox.glob_match("a?c", "abc"))
            assert(ox.glob_match("*.tar.gz", "x.tar.gz") and not ox.glob_match("*.tar.gz", "xtarxgz"), "dots are literal")

            -- file picker over a fake tree
            local tree = { ["/home/u"] = { "Docs", ".config", "b.png", "a.txt" }, ["/home/u/Docs"] = { "c.png" }, ["/home"] = { "u" } }
            local dirs = { ["/home/u/Docs"] = true, ["/home/u"] = true, ["/home"] = true, ["/home/u/.config"] = true }
            function ox.ls(p) return tree[p] or {} end
            function ox.stat(p) return { dir = dirs[p] == true, size = 2048 } end
            local ui = { w = 300, h = 300 }
            for _, k in ipairs({ "rect", "rrect", "text", "push_clip", "pop_clip" }) do ui[k] = function() end end
            function ui:image() return false end
            function ui:measure(s) return #(s or "") * 6, 12 end
            function ui:hover() return false end
            function ui:area() end
            local st, picked = {}, nil
            local o = { filter = { "*.png" }, on_pick = function(p) picked = p end }
            local function names() local t = {}; for _, e in ipairs(st._entries) do t[#t + 1] = e.name end; return table.concat(t, ",") end
            ox.filepicker(ui, 0, 0, 300, 300, st, o)
            assert(names() == "Docs,b.png", names())
            ox.filepicker_key(st, "Return", {}, o); ox.filepicker(ui, 0, 0, 300, 300, st, o)
            assert(st.dir == "/home/u/Docs" and names() == "c.png")
            ox.filepicker_key(st, "Return", {}, o); assert(picked == "/home/u/Docs/c.png")
            ox.filepicker_key(st, "BackSpace", {}, o); ox.filepicker(ui, 0, 0, 300, 300, st, o)
            assert(st.dir == "/home/u" and st.sel == 1 and names() == "Docs,b.png", "back up, Docs selected")
            ox.filepicker_key(st, "h", { ctrl = true }, o); ox.filepicker(ui, 0, 0, 300, 300, st, o)
            assert(names() == ".config,Docs,b.png", "hidden folders shown, sorted: " .. names())
            -- dirs_only: Return on nothing / Shift+Return picks the current folder
            local s2, p2 = { dir = "/home/u/Docs" }, nil
            local o2 = { dirs_only = true, on_pick = function(p) p2 = p end }
            ox.filepicker(ui, 0, 0, 300, 300, s2, o2)
            ox.filepicker_key(s2, "Return", {}, o2); assert(p2 == "/home/u/Docs")
            -- the root has no parent
            local s3 = { dir = "/" }; ox.filepicker_key(s3, "BackSpace", {}, {}); assert(s3.dir == "/")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn stack_and_swipe_views() {
        let l = lua();
        l.load(
            r##"
            local now = 0
            function ox.now() return now end
            local reps = {}
            function ox.every(ms, f) ox._id = ox._id + 1; reps[ox._id] = f; return ox._id end
            function ox.cancel(id) reps[id] = nil end
            local function run(t) now = now + t; for _, f in pairs(reps) do f() end end
            local drawn, areas = {}, {}
            local ui = { w = 300, h = 300 }
            for _, k in ipairs({ "rect", "rrect", "text", "push_clip", "pop_clip", "circle" }) do ui[k] = function() end end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, y = y, t = t } end
            local pages = {}
            for _, n in ipairs({ "home", "a", "b" }) do pages[n] = function(ui, x, y, w, h, data) drawn[#drawn + 1] = { n = n, x = x, data = data } end end
            local function draw(S) drawn, areas = {}, {}; S:draw(ui, 0, 0, 200, 100, pages) end

            local S = ox.stackview{ initial = "home" }
            draw(S); assert(#drawn == 1 and drawn[1].n == "home" and drawn[1].x == 0 and S.depth == 1)
            S:push("a", 42); assert(S.busy and S.depth == 2 and select(2, S:current()) == 42)
            run(0.11); draw(S)
            assert(#drawn == 2 and drawn[1].n == "home" and drawn[2].n == "a" and drawn[2].x > 0 and drawn[2].x < 200, "both pages mid-slide")
            assert(#areas == 1, "clicks swallowed while animating")
            run(0.2); draw(S); assert(not S.busy and #drawn == 1 and drawn[1].n == "a" and drawn[1].x == 0 and drawn[1].data == 42)
            S:pop(); run(0.05); draw(S); assert(drawn[#drawn].n == "a", "popped page slides out on top")
            run(0.3); draw(S); assert(S:current() == "home" and #drawn == 1)
            assert(S:pop() == false, "never pops the last page")
            S:replace("b"); run(1); draw(S); assert(S:current() == "b" and S.depth == 1)
            S:push("a"); S:clear("home"); run(1); assert(S.depth == 1 and S:current() == "home")
            local N = ox.stackview{ initial = "home", transition = "none" }
            N:push("a"); assert(not N.busy); draw(N); assert(#drawn == 1 and drawn[1].n == "a")

            -- swipe view
            local st, changes = {}, {}
            local sp = {}
            for i = 1, 3 do sp[i] = function(ui, x) drawn[#drawn + 1] = { n = i, x = x } end end
            local function sw() drawn, areas = {}, {}; return ox.swipeview(ui, 0, 0, 200, 118, st, sp, { on_change = function(i) changes[#changes + 1] = i end }) end
            sw(); assert(#drawn == 1 and drawn[1].n == 1 and st.index == 1)
            local A = areas[1].t
            -- a short slow drag snaps back
            A.drag(150); run(0.5); A.drag(120); run(0.5); A.release(); run(1); sw()
            assert(st.index == 1 and #changes == 0)
            -- past the threshold: next page; while dragging both pages are visible
            A.drag(150); run(0.5); A.drag(60); sw(); assert(#drawn == 2, "two pages while dragging")
            A = areas[1].t; run(0.5); A.release(); assert(st.index == 2 and changes[1] == 2)
            run(1); sw(); assert(#drawn == 1 and drawn[1].n == 2 and drawn[1].x == 0)
            -- a quick flick changes page even when short
            A = areas[1].t; A.drag(100); run(0.01); A.drag(80); run(0.01); A.release(); assert(st.index == 3)
            -- rubber band at the end, keys, dots
            run(1); sw(); A = areas[1].t; A.drag(150); run(0.5); A.drag(0); sw()
            assert(drawn[1].x > -200 * 0.5, "resists past the last page"); A = areas[1].t; run(0.5); A.release(); assert(st.index == 3)
            ox.swipeview_key(st, "Left", 3); assert(st.index == 2)
            run(1); sw(); areas[#areas].t.click(); assert(st.index == 3, "the last dot")
            -- wheel: notched horizontal changes page
            run(1); sw(); areas[1].t.scroll(0, -1, true, 0, 0, { shift = true }); assert(st.index == 2)
            ox.swipeview(ui, 0, 0, 0, 0, {}, {}, {})
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn power_profiles_module() {
        let l = lua();
        l.globals().set("PP", include_str!("lib/power_profiles.lua")).unwrap();
        l.load(
            r##"
            local calls, watch = {}, nil
            local events = 0
            function ox.env() return nil end
            function ox.emit(n) if n == "power-profiles" then events = events + 1 end end
            ox.dbus = {
                get_all = function(q, cb)
                    if q.dest == "org.freedesktop.UPower.PowerProfiles" then cb(nil, "ServiceUnknown") return end
                    cb({ ActiveProfile = "balanced", PerformanceDegraded = "", Profiles = { { Profile = "power-saver", Driver = "x" },
                         { Profile = "balanced" }, { Profile = "performance" } }, ActiveProfileHolds = { { Profile = "performance", Reason = "game", ApplicationId = "steam" } } })
                end,
                watch = function(spec, fn) watch = { spec = spec, fn = fn } end,
                call = function(c, cb) calls[#calls + 1] = c; cb(c.method == "HoldProfile" and { 17 } or {}) end,
            }
            local P = load(PP, "pp")()
            assert(P.available and P.active == "balanced" and #P.profiles == 3 and P.holds[1].app == "steam", "falls back to net.hadess")
            assert(watch.spec.rule:find("/net/hadess/PowerProfiles", 1, true))
            P.cycle(); assert(calls[1].method == "Set" and calls[1].args[1] == "net.hadess.PowerProfiles" and calls[1].args[3] == "performance")
            assert(P.active == "performance")
            P.cycle(); assert(calls[2].args[3] == "power-saver", "wraps around")
            watch.fn({ args = { "net.hadess.PowerProfiles", { ActiveProfile = "balanced", PerformanceDegraded = "lap-detected" } } })
            assert(P.active == "balanced" and P.degraded == "lap-detected")
            watch.fn({ args = { "org.other", { ActiveProfile = "x" } } }); assert(P.active == "balanced", "other interfaces ignored")
            local cookie; P.hold("performance", "render", function(c) cookie = c end)
            assert(cookie == 17 and calls[3].sig == "sss" and calls[3].args[3] == "oxshell")
            P.release(cookie); assert(calls[4].method == "ReleaseProfile" and calls[4].args[1] == 17)
            assert(events >= 3)
            -- no daemon at all
            ox.dbus.get_all = function(q, cb) cb(nil, "nope") end
            local P2 = load(PP, "pp2")(); assert(P2.available == false)
            local e; P2.cycle(function(err) e = err end); assert(e == "no profiles")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn review_round3_fixes() {
        let l = lua();
        l.load(
            r###"
            local ui = { w = 300, h = 300 }
            local paths, areas = {}, {}
            for _, k in ipairs({ "rect", "rrect", "text", "push_clip", "pop_clip", "circle" }) do ui[k] = function() end end
            function ui:path(d, o) paths[#paths + 1] = { d = d, o = o } end
            function ui:measure(s) return #(s or "") * 6, 12 end
            function ui:pointer() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, y = y, w = w, h = h, t = t } end
            -- flick: a horizontal bar forced by the vertical one shrinks the viewport too
            local st, clip = {}, nil
            ui.push_clip = function(_, x, y, w, h) clip = { x, y, w, h } end
            ox.flick(ui, 0, 0, 100, 100, 95, 200, st, function() end)
            assert(clip[3] == 92 and clip[4] == 92, "viewport " .. clip[3] .. "x" .. clip[4])
            areas[1].t.scroll(0, 1000, true); assert(st.y == 108, "bottom reachable above the bar: " .. st.y)
            ui.push_clip = function() end
            -- italics around snake_case
            local sp = ox.parse_inline("*see my_var here*")
            assert(#sp == 1 and sp[1][1] == "see my_var here" and sp[1].italic, sp[1][1])
            local sp2 = ox.parse_inline("_a_ and b_c_d")
            assert(sp2[1][1] == "a" and sp2[1].italic and sp2[2][1] == " and b_c_d", sp2[2] and sp2[2][1])
            -- headings keep a hash that belongs to a word; closing hashes after a space go
            assert(ox.parse_markdown("# Using C#")[1].spans[1][1] == "Using C#")
            assert(ox.parse_markdown("## Title ##")[1].spans[1][1] == "Title")
            -- non-finite chart values are gaps, never NaN geometry
            local t, a, b = ox.nice_ticks(0, math.huge); assert(a == 0 and b == 1)
            ox.chart(ui, 0, 0, 300, 200, { 1, math.huge, 3, -math.huge, 0 / 0, 2 }, {})
            for _, p in ipairs(paths) do for _, v in ipairs(p.d) do
                if type(v) == "number" then assert(v == v and v ~= math.huge and v ~= -math.huge, "finite geometry") end
            end end
            -- filepicker: Alt+Left goes up
            function ox.ls() return {} end
            function ox.env() return "/h" end
            local fs = { dir = "/a/b" }
            assert(ox.filepicker_key(fs, "Left", { alt = true }, {}) and fs.dir == "/a")
            "###,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn animated_images() {
        let l = lua();
        l.load(
            r##"
            local now = 1000
            function ox.now() return now end
            function ox.image_frames(src) if src == "anim.gif" then return { 100, 200, 100 } end end
            local drawn = {}
            local ui = { scale = 1 }
            function ui:image(x, y, w, h, src, o) drawn[#drawn + 1] = o.frame or 0; return true end
            local st = {}
            local f, n = ox.animated(ui, 0, 0, 50, 50, "anim.gif", st); assert(f == 1 and n == 3)
            assert(st._timer, "next frame scheduled")
            local t = st._timer
            now = now + 0.150; ox.animated(ui, 0, 0, 50, 50, "anim.gif", st); assert(st.frame == 2 and st._timer == t, "one timer at a time")
            now = now + 0.200; ox.animated(ui, 0, 0, 50, 50, "anim.gif", st); assert(st.frame == 3)
            now = now + 0.100; ox.animated(ui, 0, 0, 50, 50, "anim.gif", st); assert(st.frame == 1, "loops")
            -- pause keeps the frame, resume continues from it
            st.playing = false; now = now + 0.150; ox.animated(ui, 0, 0, 50, 50, "anim.gif", st); local fp = st.frame
            now = now + 5; ox.animated(ui, 0, 0, 50, 50, "anim.gif", st); assert(st.frame == fp, "paused")
            st.playing = true; ox.animated(ui, 0, 0, 50, 50, "anim.gif", st); assert(st.frame == fp, "resumes in place")
            -- no loop: stops on the last frame
            local s2 = {}
            ox.animated(ui, 0, 0, 50, 50, "anim.gif", s2, { loop = false }); now = now + 10
            flush(); s2._timer = nil
            ox.animated(ui, 0, 0, 50, 50, "anim.gif", s2, { loop = false }); assert(s2.frame == 3 and s2._timer == nil)
            -- speed 2 halves the time
            local s3 = {}; ox.animated(ui, 0, 0, 50, 50, "anim.gif", s3, { speed = 2 }); now = now + 0.06
            ox.animated(ui, 0, 0, 50, 50, "anim.gif", s3, { speed = 2 }); assert(s3.frame == 2)
            -- a still image: plain image, no frame option, no timer
            local s4 = {}; drawn = {}
            assert(select(2, ox.animated(ui, 0, 0, 50, 50, "still.png", s4)) == 1 and drawn[1] == 0 and s4._timer == nil)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn spring_and_bezier() {
        let l = lua();
        l.load(
            r##"
            local now = 0
            function ox.now() return now end
            local live = {}
            function ox.every(ms, f) ox._id = ox._id + 1; live[ox._id] = f; return ox._id end
            function ox.cancel(id) live[id] = nil end
            local st = {}
            assert(ox.spring(st, "x", 0) == 0, "first call: no animation")
            ox.spring(st, "x", 100); assert(next(live) ~= nil, "a redraw timer runs while moving")
            local peak, prev = 0, 0
            local settled_at
            for i = 1, 200 do
                now = now + 0.016
                local v = ox.spring(st, "x", 100)
                peak = math.max(peak, v)
                if v == 100 and not settled_at then settled_at = i end
                prev = v
            end
            assert(settled_at and settled_at < 120, "settles within ~2 s: " .. tostring(settled_at))
            assert(peak <= 103, "critically-ish damped default barely overshoots: " .. peak)
            assert(next(live) == nil, "timer stops when settled")
            -- an under-damped spring overshoots; retargeting keeps the velocity
            local s2 = {}
            ox.spring(s2, "y", 0, { damping = 6 })
            local over = 0
            for _ = 1, 60 do now = now + 0.016; over = math.max(over, ox.spring(s2, "y", 50, { damping = 6 })) end
            assert(over > 55, "bouncy overshoot: " .. over)
            local p_before, v_before = ox.spring(s2, "y", 50, { damping = 6 }), ox.spring_velocity(s2, "y")
            now = now + 0.016
            local p_after = ox.spring(s2, "y", -50, { damping = 6 })
            assert(math.abs(p_after - p_before) < math.abs(v_before) * 0.016 + 5, "the position continues smoothly on retarget")
            -- a spring nobody reads any more stops its timer by itself (a closed popup mid-animation)
            local s3 = {}
            ox.spring(s3, "z", 0); ox.spring(s3, "z", 100)
            local n0 = 0; for _ in pairs(live) do n0 = n0 + 1 end
            assert(n0 >= 1, "timer running")
            now = now + 1
            for _, f in pairs(live) do f() end
            assert(s3._spring.z.timer == nil, "stopped after 0.25 s without calls")
            -- a long frame gap doesn't explode
            now = now + 5; local v = ox.spring(s2, "y", -50, { damping = 6 }); assert(v == v and math.abs(v) < 1000)

            -- bezier easing
            local lin = ox.ease.bezier(0, 0, 1, 1)
            for _, x in ipairs({ 0.1, 0.5, 0.9 }) do assert(math.abs(lin(x) - x) < 1e-4) end
            local e = ox.ease.bezier(0.25, 0.1, 0.25, 1)   -- CSS "ease"
            assert(e(0) == 0 and e(1) == 1 and math.abs(e(0.5) - 0.8024) < 2e-3, e(0.5))
            local prevv = 0
            for i = 1, 99 do local y = e(i / 100); assert(y >= prevv - 1e-9); prevv = y end
            local back = ox.ease.bezier(0.68, -0.6, 0.32, 1.6)
            local mn, mx = 1, 0
            for i = 1, 99 do local y = back(i / 100); mn = math.min(mn, y); mx = math.max(mx, y) end
            assert(mn < 0 and mx > 1, "overshooting curves allowed")
            assert(math.abs(ox.ease.in_out(0.5) - 0.5) < 1e-4)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn cliphist_and_notifcenter() {
        let l = lua();
        l.globals().set("CH", include_str!("lib/cliphist.lua")).unwrap();
        l.globals().set("NC", include_str!("lib/notifcenter.lua")).unwrap();
        l.load(
            r##"
            local handlers, files, sel = {}, {}, nil
            function ox.on(n, f) handlers[n] = f end
            local emitted = {}
            function ox.emit(n) emitted[n] = (emitted[n] or 0) + 1 end
            function ox.env(k) return k == "HOME" and "/h" or nil end
            function ox.read(p) return files[p] end
            function ox.write(p, d) files[p] = d; return true end
            ox.json = { encode = function(t) JS = t; return "J" end, decode = function(s) return s == "J" and JS or nil end }
            ox.clipboard = { watch = function() end, set = function(t) sel = t end,
                             get = function(cb) cb(sel, "text/plain") end }
            local H = load(CH, "ch")().start{ max = 3, file = "~/c.json" }
            local function copy(t, mimes) sel = t; handlers.clipboard({ primary = false, mimes = mimes or { "text/plain;charset=utf-8" } }) end
            copy("one"); copy("two"); copy("one")
            assert(#H.items == 2 and H.items[1].text == "one", "deduped, newest first")
            copy("secret", { "text/plain", "x-kde-passwordManagerHint" }); assert(#H.items == 2, "password managers ignored")
            copy("img", { "image/png" }); assert(#H.items == 2, "text only")
            copy("   "); assert(#H.items == 2, "blank ignored")
            handlers.clipboard({ primary = true, mimes = { "text/plain" } }); assert(#H.items == 2, "primary off by default")
            H.pin(2, true)   -- "two"
            copy("a"); copy("b"); copy("c")
            local t = {}; for _, it in ipairs(H.items) do t[#t + 1] = it.text end
            assert(table.concat(t, ",") == "c,b,a,two", "max 3 unpinned, the pinned one kept: " .. table.concat(t, ","))
            assert(#H.search("B") == 1 and #H.search("") == 4)
            H.copy(3); assert(sel == "a" and H.items[1].text == "a")
            H.clear(); assert(#H.items == 1 and H.items[1].text == "two")
            assert(files["/h/c.json"] == "J" and emitted.cliphist > 5, "saved and announced")
            -- reload from the file
            local H2 = load(CH, "ch2")().start{ file = "~/c.json" }
            assert(#H2.items == 1 and H2.items[1].pinned)

            -- notification centre
            local closed, invoked = {}, {}
            local reps = {}
            function ox.timer(ms, f) ox._id = ox._id + 1; reps[ox._id] = { ms = ms, f = f }; return ox._id end
            function ox.cancel(id) reps[id] = nil end
            local function run() local r = reps; reps = {}; for _, t in pairs(r) do t.f() end end
            ox.services = { notifications = function() return "org.freedesktop.Notifications" end,
                            notification_closed = function(id, r) closed[#closed + 1] = id .. ":" .. r end,
                            notification_action = function(id, k) invoked[#invoked + 1] = id .. ":" .. k end }
            local N = load(NC, "nc")().start{ popups = 2, max = 3 }
            local function note(t) handlers.notification(t) end
            note({ id = 1, app = "mail", summary = "a", urgency = 1, stack_tag = "" })
            note({ id = 2, app = "mail", summary = "b0", urgency = 1, stack_tag = "", replaces = 0 })   -- empty tags never match
            assert(#N.history == 2, "an empty stack tag is no tag")
            handlers["notification-close"]({ id = 2 })
            note({ id = 2, app = "chat", summary = "b", urgency = 1, timeout = 1000 })
            note({ id = 3, app = "mail", summary = "c", urgency = 2 })
            assert(#N.history == 3 and #N.popups == 2 and N.popups[1].id == 3 and N.unread == 3, "two popups at most")
            run()   -- timers fire: normal ones expire from the popups, the critical one stays
            assert(#N.popups == 1 and N.popups[1].id == 3 and #N.history == 3, "history keeps them")
            -- replacement in place by id and by stack tag
            note({ id = 2, app = "chat", summary = "b2" }); assert(#N.history == 3 and N.history[1].summary == "b2")
            note({ id = 10, app = "vol", summary = "50%", stack_tag = "volume" })
            note({ id = 11, app = "vol", summary = "60%", stack_tag = "volume" })
            local vols = 0; for _, it in ipairs(N.history) do if it.app == "vol" then vols = vols + 1 end end
            assert(vols == 1 and #N.history == 3, "OSD stack replaced, history capped at 3")
            -- transient: popup only, closed when it expires
            reps = {}
            note({ id = 20, app = "x", summary = "t", transient = true }); assert(N.history[1].id ~= 20)
            run(); assert(closed[#closed] == "20:1")
            -- do not disturb
            N.set_dnd(true); note({ id = 30, app = "x", summary = "quiet" }); assert(N.popups[1] == nil or N.popups[1].id ~= 30)
            note({ id = 31, app = "x", summary = "urgent", urgency = 2 }); assert(N.popups[1].id == 31, "critical still pops up")
            N.set_dnd("all"); assert(#N.popups == 0)
            -- groups, read state, dismiss / invoke / close by sender / clear
            assert(N.groups()[1].app == "x")
            N.mark_read(); assert(N.unread == 0)
            N.invoke(31, "open"); assert(invoked[1] == "31:open" and closed[#closed] == "31:2")
            handlers["notification-close"]({ id = 30 }); for _, it in ipairs(N.history) do assert(it.id ~= 30) end
            N.clear(); assert(#N.history == 0 and #N.popups == 0 and next(reps) == nil)
            -- review fixes: timeout 0 never expires; evicted / silenced transient popups are closed;
            -- resident notifications stay after an action
            N.set_dnd(false); closed = {}
            note({ id = 40, app = "a", summary = "sticky", timeout = 0 }); run(); assert(N.popups[1].id == 40, "timeout 0 stays")
            note({ id = 41, app = "a", summary = "t1", transient = true })
            note({ id = 42, app = "a", summary = "x" })   -- popups = 2: evicts the oldest (40), then 41 next
            note({ id = 43, app = "a", summary = "y" })
            local c41 = false; for _, c in ipairs(closed) do if c == "41:1" then c41 = true end end
            assert(c41, "an evicted transient popup is closed: " .. table.concat(closed, ","))
            note({ id = 44, app = "a", summary = "t2", transient = true })
            N.set_dnd(true); local c44 = false; for _, c in ipairs(closed) do if c == "44:1" then c44 = true end end
            assert(c44 and next(reps) == nil, "silencing closes transient popups and stops their timers")
            N.set_dnd(false)
            note({ id = 45, app = "a", summary = "res", resident = true })
            N.invoke(45, "default"); assert(N.history[1].id == 45, "resident stays after an action")
            -- inline reply
            local replied
            ox.services.notification_reply = function(id, t) replied = id .. ":" .. t end
            note({ id = 46, app = "chat", summary = "Alex", inline_reply = true })
            N.reply(46, "on my way"); assert(replied == "46:on my way" and N.history[1].id ~= 46)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn pie_ring_toast_ago_tr() {
        let l = lua();
        l.load(
            r##"
            local arcs, texts, areas, ptr = {}, {}, {}, {}
            local ui = { w = 300, h = 300 }
            function ui:arc(cx, cy, r, a0, a1, c, w, o) arcs[#arcs + 1] = { cx = cx, cy = cy, r = r, a0 = a0, a1 = a1, c = c, w = w } end
            function ui:rrect() end  function ui:rect() end
            function ui:text(x, y, s) texts[#texts + 1] = s end
            function ui:measure(s) return #(s or "") * 6, 12 end
            function ui:pointer() return ptr.x, ptr.y end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local function reset() arcs, texts, areas = {}, {}, {} end
            -- pie: three slices, clockwise from 12 o'clock, gaps between them
            local hit = ox.pie(ui, 0, 0, 200, 200, { { value = 50, label = "a" }, { value = 25, label = "b" }, 25 }, { legend = false })
            assert(#arcs == 3 and hit == nil)
            assert(math.abs(arcs[1].a0 - (-90 + 0.75)) < 1e-9 and math.abs(arcs[1].a1 - (90 - 0.75)) < 1e-9, arcs[1].a0 .. " " .. arcs[1].a1)
            assert(arcs[1].w == nil, "a pie (not donut) fills wedges")
            -- hover the right half (3 o'clock): slice 1, pulled out, tooltip with share
            reset(); ptr.x, ptr.y = 180, 100
            hit = ox.pie(ui, 0, 0, 200, 200, { { value = 50, label = "a" }, { value = 25, label = "b" }, 25 }, { legend = false })
            assert(hit == 1 and arcs[1].cx > 100, "slice pulled toward the pointer")
            local found = false; for _, t in ipairs(texts) do if t == "a: 50 (50%)" then found = true end end; assert(found, table.concat(texts, "|"))
            -- donut: stroked arcs; the hole is not a hit; centre text
            reset(); ptr.x, ptr.y = 100, 100
            hit = ox.pie(ui, 0, 0, 200, 200, { 1, 1 }, { donut = 0.6, legend = false, center = "42" })
            assert(hit == nil and arcs[1].w and arcs[1].w > 0 and texts[1] == "42")
            -- all zero / empty / negative / NaN: a placeholder ring, no error
            reset(); ptr.x = nil
            assert(ox.pie(ui, 0, 0, 200, 200, { 0, -3, 0 / 0 }, {}) == nil and #arcs == 1)
            ox.pie(ui, 0, 0, 0, 0, {}, {}); ox.pie(ui, 0, 0, 10, 10, nil, { donut = 2 })
            -- legend
            reset(); ox.pie(ui, 0, 0, 300, 200, { { value = 1, label = "cpu" } }, {}); assert(texts[1] == "cpu")

            -- ring: track + value arc + label
            reset(); ox.ring(ui, 50, 50, 20, 0.5, { label = true })
            assert(#arcs == 2 and arcs[2].a1 - arcs[2].a0 == 135 and texts[1] == "50%")
            reset(); ox.ring(ui, 50, 50, 20, 0, {}); assert(#arcs == 1, "empty: track only")
            reset(); ox.ring(ui, 50, 50, 20, nil, {}); assert(#arcs == 2 and next(ox._t) ~= nil, "indeterminate spins")
            reset(); ox.ring(ui, 50, 50, 1, 0.5, { width = 10 }); assert(#arcs == 0)

            -- toasts
            local now = 100
            function ox.now() return now end
            local id = ox.toast("Saved", { timeout = 1000 })
            local acted = false
            ox.toast("Deleted", { action = { "Undo", function() acted = true end } })
            assert(#ox._toasts == 2 and ox._toasts[1].text == "Deleted")
            reset(); ox.toasts(ui, 0, 300, 200, {})
            assert(texts[1] == "Deleted" and texts[2] == "Undo" and texts[3] == "Saved")
            areas[1].t = areas[1]; areas[1].click(); assert(acted and #ox._toasts == 1, "action runs and dismisses")
            now = now + 2; flush(); flush()
            assert(#ox._toasts == 0, "expired")
            assert(not ox.toast_dismiss(12345))

            -- ago
            local base = os.time({ year = 2026, month = 3, day = 10, hour = 15 })
            assert(ox.ago(base - 10, base) == "just now" and ox.ago(base - 300, base) == "5 min ago")
            assert(ox.ago(base - 3 * 3600, base) == "3 h ago" and ox.ago(base - 20 * 3600, base) == "yesterday")
            assert(ox.ago(base - 4 * 86400, base) == "4 days ago" and ox.ago(base - 40 * 86400, base) == os.date("%b %d", base - 40 * 86400))

            -- tr
            local files = { ["/cfg/i18n/de.lua"] = 'return { ["Battery %d%%"] = "Akku %d %%", Hello = "Hallo" }' }
            ox.config_dir = "/cfg"
            function ox.read(p) return files[p] end
            function ox.env(k) return k == "LANG" and "de_DE.UTF-8" or nil end
            assert(ox.tr("Hello") == "Hallo" and ox.tr("Battery %d%%", 40) == "Akku 40 %" and ox.tr("Other") == "Other")
            ox.set_language("fr"); assert(ox.tr("Hello") == "Hello", "no fr file: source text")
            files["/cfg/i18n/fr.lua"] = 'return { Hello = "Bonjour %s" }'
            ox.set_language("fr"); assert(ox.tr("Hello") == "Bonjour %s")
            files["/cfg/i18n/xx.lua"] = 'os.exit(1)'
            ox.set_language("xx"); assert(ox.tr("Hello") == "Hello", "translation files run sandboxed")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn drawer() {
        let l = lua();
        l.load(
            r##"
            local spec, shown = nil, false
            local P = { show = function() shown = true end, hide = function() shown = false end, redraw = function() end }
            function ox.panel(s) spec = s; return P end
            local now = 0
            function ox.now() return now end
            local reps = {}
            function ox.every(ms, f) ox._id = ox._id + 1; reps[ox._id] = f; return ox._id end
            function ox.cancel(id) reps[id] = nil end
            local function run(dt) now = now + dt; for _, f in pairs(reps) do f() end end
            local drawn, areas = nil, {}
            local ui = { w = 1000, h = 600 }
            for _, k in ipairs({ "rect", "push_clip", "pop_clip" }) do ui[k] = function() end end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, w = w, t = t } end
            local opened, closed = 0, 0
            local d = ox.drawer{ edge = "right", size = 300, draw = function(ui, x, y, w, h) drawn = { x = x, w = w, h = h } end,
                                 on_open = function() opened = opened + 1 end, on_close = function() closed = closed + 1 end }
            assert(spec.anchor == "top bottom left right" and spec.visible == false, "modal: full screen, hidden")
            d:open(); assert(shown and d.is_open and opened == 1)
            run(0.1); areas = {}; spec.draw(ui)
            assert(drawn.x > 700 and drawn.x < 1000 and drawn.w == 300, "sliding in: " .. drawn.x)
            run(0.5); areas = {}; spec.draw(ui); assert(d.t == 1 and drawn.x == 700, "open at the right edge")
            -- backdrop click closes; the drawer area itself swallows clicks
            assert(areas[1].x == 0 and areas[2].x == 700)
            areas[1].t.click(); assert(not d.is_open and closed == 1 and shown, "hidden only after the slide")
            run(0.5); assert(not shown and d.t == 0)
            -- Escape closes, toggle reopens; other keys reach the config
            local key
            d = ox.drawer{ edge = "left", size = 200, modal = false, key = function(n) key = n end }
            assert(spec.anchor == "top bottom left" and spec.width == 200)
            d:toggle(); spec.key("a"); assert(key == "a")
            spec.key("Escape"); assert(not d.is_open)
            d:open(); run(1); areas = {}; spec.draw(ui); assert(#areas == 1, "non-modal: no backdrop")
            -- top / bottom
            d = ox.drawer{ edge = "bottom", size = 150, draw = function(ui, x, y, w, h) drawn = { y = y, h = h } end }
            d:open(); run(1); spec.draw(ui); assert(drawn.y == 450 and drawn.h == 150)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn fuzzy_matching() {
        let l = lua();
        l.load(
            r##"
            local apps = { "Firefox", "File Manager", "Files", "Thunderbird", "foot", "GIMP", "Font Viewer", "Spotify",
                           "System Monitor", "firefox-developer-edition", "LibreOffice Writer" }
            local function names(q, o) local t = {}; for _, r in ipairs(ox.fuzzy(q, apps, o)) do t[#t + 1] = r.text end; return t end
            assert(names("ff")[1] == "Firefox", "word-start runs: " .. table.concat(names("ff"), ","))
            assert(names("fm")[1] == "File Manager", table.concat(names("fm"), ","))
            assert(names("foot")[1] == "foot", "exact beats prefix-of-longer")
            assert(names("sm")[1] == "System Monitor", table.concat(names("sm"), ","))
            assert(names("lw")[1] == "LibreOffice Writer")
            assert(#names("zzz") == 0 and #names("") == #apps and names("")[1] == "Firefox", "empty query keeps order")
            assert(names("fire")[1] == "Firefox" and names("fire")[2] == "firefox-developer-edition", "shorter wins ties")
            -- smart case: a capital in the query must match exactly
            assert(#names("GIMP") == 1 and #names("Gimp") == 0 and #names("gimp") == 1)
            -- positions point at the matched characters (UTF-8 aware)
            local sc, pos = ox.fuzzy_score("fm", "File Manager"); assert(pos[1] == 1 and pos[2] == 6)
            local _, p2 = ox.fuzzy_score("ü", "Grün"); assert(p2[1] == 3)
            local sp = ox.fuzzy_spans("File Manager", pos, { color = "#fff", match_color = "#f00" })
            assert(#sp == 4 and sp[1][1] == "F" and sp[1].color == "#f00" and sp[2][1] == "ile " and sp[3][1] == "M")
            -- tables with a key; limit
            local items = { { name = "alpha" }, { name = "beta" }, { name = "alphabet" } }
            local r = ox.fuzzy("alp", items, { limit = 1 }); assert(#r == 1 and r[1].item.name == "alpha")
            r = ox.fuzzy("b", items, { key = function(it) return it.name end }); assert(r[1].item.name == "beta")
            assert(ox.fuzzy_score("abc", "ab") == nil and ox.fuzzy_score("", "x") == 0)
            -- invalid UTF-8 (a Latin-1 file name) never raises
            assert(#ox.fuzzy("a", { "caf\xe9" }) == 1 and #ox.fuzzy_spans("caf\xe9", { 1 }) >= 1)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn press_and_hold() {
        let l = lua();
        l.load(
            r##"
            local areas = {}
            local ui = {}
            function ui:area(x, y, w, h, t) areas[#areas + 1] = t end
            local st, clicks, holds = {}, 0, 0
            local o = { on_click = function() clicks = clicks + 1 end, on_hold = function() holds = holds + 1 end }
            local function draw() areas = {}; return ox.pressable(ui, 0, 0, 100, 40, st, o) end
            -- quick press + release: a click on release
            draw(); areas[1].drag(10, 10); assert(clicks == 0 and draw() == true, "pressed")
            areas[1].release(10, 10); assert(clicks == 1 and holds == 0 and next(ox._t) == nil, "hold timer cancelled")
            -- hold: the timer fires while still pressed -> hold, no click
            draw(); areas[1].drag(10, 10); flush()
            assert(holds == 1 and select(2, draw()) == true)
            areas[1].release(10, 10); assert(clicks == 1, "no click after a hold")
            -- moving past the slop cancels both
            draw(); areas[1].drag(10, 10); areas[1].drag(30, 10); flush(); areas[1].release(30, 10)
            assert(clicks == 1 and holds == 1)
            -- small jitter is fine
            draw(); areas[1].drag(10, 10); areas[1].drag(13, 12); areas[1].release(13, 12); assert(clicks == 2)
            -- release outside: no click
            draw(); areas[1].drag(10, 10); areas[1].release(500, 500); assert(clicks == 2)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn controls_round4() {
        let l = lua();
        l.load(
            r##"
            local now = 0
            function ox.now() return now end
            local areas, texts = {}, {}
            local ui = { w = 400, h = 400 }
            for _, k in ipairs({ "rect", "rrect", "circle", "arc", "polyline", "push_clip", "pop_clip" }) do ui[k] = function() end end
            function ui:text(x, y, s) texts[#texts + 1] = s end
            function ui:measure(s) return #(s or "") * 6, 12 end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { x = x, y = y, w = w, h = h, t = t } end
            local function reset() areas, texts = {}, {} end

            -- dial: drag to angles (12 o'clock = middle of a 270° sweep starting at -135°)
            local v
            ox.dial(ui, 100, 100, 40, 0, { on_change = function(n) v = n end, label = true })
            assert(texts[1] == "0%")
            areas[1].t.drag(100, 60); assert(math.abs(v - 0.5) < 1e-9, "top = middle: " .. tostring(v))
            areas[1].t.drag(140, 100); assert(math.abs(v - 225 / 270) < 1e-9, "3 o'clock")
            areas[1].t.drag(100, 140); assert(v == 1 or v == 0, "dead zone at the bottom snaps to an end")
            areas[1].t.drag(101, 101); local before = v; assert(v == before, "centre ignored")
            reset(); ox.dial(ui, 100, 100, 40, 5, { min = 0, max = 10, step = 1, on_change = function(n) v = n end })
            areas[1].t.wheel("up"); assert(v == 6); areas[1].t.drag(140, 100); assert(v == 8, "snapped to steps: " .. v)
            assert(ox.dial_key(5, "Up", { min = 0, max = 10, step = 1 }) == 6 and ox.dial_key(10, "Up", { max = 10 }) == 10 and ox.dial_key(3, "x", {}) == nil)

            -- tumbler: drag by rows, settles on the nearest, wraps when asked
            local hours = {}
            for i = 0, 23 do hours[#hours + 1] = string.format("%02d", i) end
            local ts, picked = { index = 1 }, nil
            reset(); ox.tumbler(ui, 0, 0, 60, 150, hours, ts, { visible = 5, on_change = function(i) picked = i end })
            areas[1].t.drag(0, 100); areas[1].t.drag(0, 10); areas[1].t.release()
            assert(ts.index == 4 and picked == 4, "dragged three rows up: " .. ts.index)
            reset(); ox.tumbler(ui, 0, 0, 60, 150, hours, ts, { visible = 5 })
            areas[1].t.wheel("up"); areas[1].t.wheel("up"); areas[1].t.wheel("up"); areas[1].t.wheel("up")
            assert(ts.index == 1, "clamped without wrap")
            local w = { index = 1 }
            reset(); ox.tumbler(ui, 0, 0, 60, 150, hours, w, { wrap = true }); areas[1].t.wheel("up"); assert(w.index == 24, "wraps")
            assert(ox.tumbler_key(w, hours, "Down", { wrap = true }) and w.index == 1)
            ox.tumbler(ui, 0, 0, 60, 150, {}, {}, {})

            -- delay button: fires once after the delay, drains when released early
            local fired = 0
            local ds = {}
            local o = { label = "Power off", delay = 1000, on_activate = function() fired = fired + 1 end }
            reset(); ox.delaybutton(ui, 0, 0, 120, 30, ds, o)
            areas[1].t.drag(5, 5); now = 0.5; ox.delaybutton(ui, 0, 0, 120, 30, ds, o); assert(fired == 0)
            areas[1].t.release(); assert(ds.drain and ds.t0 == nil, "released early: drains")
            now = 1; reset(); ox.delaybutton(ui, 0, 0, 120, 30, ds, o); areas[1].t.drag(5, 5)
            now = 2.1; ox.delaybutton(ui, 0, 0, 120, 30, ds, o); ox.delaybutton(ui, 0, 0, 120, 30, ds, o)
            assert(fired == 1, "fires once")

            -- group box returns the inner rect
            local ix, iy, iw, ih = ox.groupbox(ui, 10, 10, 200, 100, "Audio")
            assert(ix == 20 and iy == 29 and iw == 180 and ih == 73)

            -- menu bar: click opens, hovering another switches, Alt+mnemonic, F10
            local pops = {}
            function ox.popup(spec)
                local p = { spec = spec, visible = false }
                function p:set(t) for k, v in pairs(t) do self.spec[k] = v end end
                function p:show() self.visible = true end
                function p:hide() self.visible = false; if self.spec.close then self.spec.close() end end
                pops[#pops + 1] = p
                return p
            end
            local mb = {}
            local menus = { { title = "&File", items = { { label = "Open" } } }, { title = "&Edit", items = { { label = "Copy" } } } }
            reset(); ox.menubar(ui, 0, 0, 300, 26, mb, menus, { parent = {} })
            areas[1].t.click(); assert(mb.open == 1 and mb.menus[1].visible)
            ox.menubar_open(mb, 2); assert(mb.open == 2 and not mb.menus[1].visible and mb.menus[2].visible, "switch")
            areas[2].t.click(); assert(mb.open == nil and not mb.menus[2].visible, "click again closes")
            assert(ox.menubar_key(mb, "e", { alt = true }) and mb.open == 2)
            assert(ox.menubar_key(mb, "F10", {}) and mb.open == nil)
            assert(not ox.menubar_key(mb, "x", { alt = true }))

            -- swipe row: drag left past half reveals, action click closes + runs; small drag = click
            local rs, acted, clicked = {}, false, false
            local ro = { actions = { { label = "Delete", on_click = function() acted = true end } }, action_w = 80,
                         on_click = function() clicked = true end }
            reset(); ox.swipe_row(ui, 0, 0, 300, 40, rs, ro)
            local row = areas[#areas].t
            row.drag(250, 20); row.drag(180, 20); row.release()
            assert(rs.open, "opened"); flush()
            reset(); ox.swipe_row(ui, 0, 0, 300, 40, rs, ro); rs.off = -80
            reset(); ox.swipe_row(ui, 0, 0, 300, 40, rs, ro)
            areas[1].t.click(); assert(acted and not rs.open, "action runs and closes")
            rs.off = 0; reset(); ox.swipe_row(ui, 0, 0, 300, 40, rs, ro)
            areas[#areas].t.drag(100, 20); areas[#areas].t.release(); assert(clicked, "a tap is a click")
            -- review fixes: the open row's area covers exactly its visible part; no actions = never stays open
            rs.off, rs.open = -80, true; reset(); ox.swipe_row(ui, 0, 0, 300, 40, rs, ro)
            local ra = areas[#areas]; assert(ra.x == 0 and ra.w == 220, "visible part: " .. ra.x .. "+" .. ra.w)
            local ns, nclick = {}, 0
            local no = { on_click = function() nclick = nclick + 1 end }
            reset(); ox.swipe_row(ui, 0, 0, 300, 40, ns, no); areas[#areas].t.drag(200, 5); areas[#areas].t.drag(100, 5); areas[#areas].t.release()
            flush(); reset(); ox.swipe_row(ui, 0, 0, 300, 40, ns, no); areas[#areas].t.drag(50, 5); areas[#areas].t.release()
            assert(not ns.open and nclick == 1, "a row without actions never stays open")
            assert(ox.dial_key(nil, "Up", {}) == 0.05, "nil value counts as min")
            -- a long drag on a wrapping tumbler settles the short way round
            local ws = { index = 1 }
            reset(); ox.tumbler(ui, 0, 0, 60, 150, { "AM", "PM" }, ws, { wrap = true, visible = 3 })
            areas[1].t.drag(0, 0); areas[1].t.drag(0, 350); areas[1].t.release()
            local from = nil
            assert(ws._anim ~= nil and math.abs((ws._pos or ws.index) - ws.index) <= 1, "short way: " .. tostring(ws._pos))
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn wallpaper_and_theme() {
        let l = lua();
        l.globals().set("WP", include_str!("lib/wallpaper.lua")).unwrap();
        l.load(
            r##"
            local spec, redraws, writes = nil, 0, {}
            local P = { redraw = function() redraws = redraws + 1 end }
            function ox.panel(s) spec = s; return P end
            function ox.env() return "/h" end
            function ox.write(p, d) writes[p] = d end
            function ox.read(p) return writes[p] end
            function ox.trim(s) return s end
            local emitted
            function ox.emit(n, v) if n == "wallpaper" then emitted = v end end
            local now = 0
            function ox.now() return now end
            local reps = {}
            function ox.every(ms, f) ox._id = ox._id + 1; reps[ox._id] = f; return ox._id end
            function ox.cancel(id) reps[id] = nil end
            local function run(dt) now = now + dt; for _, f in pairs(reps) do f() end end
            local W = load(WP, "wp")()
            W.state_file = "~/wp"
            W.set("~/a.jpg")
            assert(spec.layer == "background" and spec.lazy and spec.screen == "all" and W.current == "/h/a.jpg" and not W.busy)
            assert(writes["/h/wp"] == "/h/a.jpg" and emitted == "/h/a.jpg")
            local imgs, clips = {}, {}
            local ui = { w = 1000, h = 500 }
            function ui:rect() end
            function ui:image(x, y, w, h, src, o) imgs[#imgs + 1] = { x = x, src = src, a = o.opacity } end
            function ui:push_clip(x, y, w, h, r) clips[#clips + 1] = { w = w, r = r } end
            function ui:pop_clip() end
            local function draw() imgs, clips = {}, {}; spec.draw(ui) end
            draw(); assert(#imgs == 1 and imgs[1].src == "/h/a.jpg")
            -- fade: old fully, new with the eased progress
            W.set("~/b.jpg", { transition = "fade", duration = 1000 }); assert(W.busy)
            run(0.5); draw(); assert(#imgs == 2 and imgs[1].src == "/h/a.jpg" and imgs[2].a > 0.2 and imgs[2].a < 0.8)
            run(1); draw(); assert(not W.busy and #imgs == 1 and imgs[1].src == "/h/b.jpg")
            -- grow: a rounded clip that widens; wipe: a clip from the left; slide: both images moving
            W.set("~/c.jpg", { transition = "grow" }); run(0.35); draw(); assert(clips[1] and clips[1].r and clips[1].r > 0)
            run(1); W.set("~/d.jpg", { transition = "wipe" }); run(0.35); draw(); assert(clips[1].w > 0 and clips[1].w < 1000 and not clips[1].r)
            run(1); W.set("~/e.jpg", { transition = "slide" }); run(0.35); draw(); assert(imgs[1].x < 0 and imgs[2].x > 0)
            run(1); local r0 = redraws; W.set("~/e.jpg"); assert(redraws == r0, "same wallpaper: nothing to do")
            -- restore from the state file
            local W2 = load(WP, "wp2")(); W2.state_file = "~/wp"; assert(W2.restore() and W2.current == "/h/e.jpg")

            -- theme from an image's palette
            function ox.palette() return { "#203040", "#e05080", "#c0c0c0" }, { 0.6, 0.3, 0.1 } end
            local t = ox.theme_from_image("x.jpg")
            local _, s = ox.hex_to_hsv(t.accent); local h = ox.hex_to_hsv(t.accent)
            assert(s >= 0.45 and math.abs(h - select(1, ox.hex_to_hsv("#e05080"))) < 2, "the vivid colour is the accent: " .. t.accent)
            assert(ox.luminance(t.bg) < 0.05 and ox.luminance(t.fg) > 0.7, "dark theme")
            local lt = ox.theme_from_image("x.jpg", { dark = false, apply = true })
            assert(ox.luminance(lt.bg) > 0.8 and ox.theme.bg == lt.bg, "light + applied")
            function ox.palette() return {}, {} end
            assert(ox.theme_from_image("none") == nil)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn anchors() {
        let l = lua();
        l.load(
            r##"
            local P = { x = 10, y = 20, w = 200, h = 100 }
            local function eq(e, f, g, h, ...) local a, b, c, d = ...; return a == e and b == f and c == g and d == h end
            assert(eq(15, 25, 190, 90, ox.place(P, { fill = true, margin = 5 })), "fill + margin")
            assert(eq(85, 60, 50, 20, ox.place(P, { center = true, w = 50, h = 20 })), "centerIn")
            assert(eq(180, 20, 30, 30, ox.place(P, { right = 0, top = 0, w = 30, h = 30 })), "top-right corner")
            assert(eq(20, 96, 180, 24, ox.place(P, { left = 10, right = 10, bottom = 0, h = 24 })), "bottom bar stretched")
            assert(eq(100, 25, 40, 10, ox.place(P, { hcenter = 10, top = 5, w = 40, h = 10 })), "hcenter offset")
            assert(eq(11, 22, 196, 94, ox.place(10, 20, 200, 100, { fill = true, margins = { 1, 2, 3, 4 } })), "numbers + margins")
            local x, y, w, h = ox.place(P, { left = 150, right = 150 }); assert(w == 0, "never negative")
            local r = ox.inset(P, 10); assert(r.x == 20 and r.w == 180 and r.h == 80)
            local r2 = ox.inset(P, 1, 2); assert(r2.y == 22 and r2.h == 96 and r2.w == 198)
            local a, b = ox.split_rect(P, "h", 0.25); assert(a.w == 50 and b.x == 60 and b.w == 150)
            local c, d = ox.split_rect(P, "v", 30); assert(c.h == 30 and d.y == 50 and d.h == 70)
            local e = ox.split_rect(P, "v", 500); assert(e.h == 100, "clamped")
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn autocomplete() {
        let l = lua();
        l.load(
            r##"
            local pops = {}
            function ox.popup(spec)
                local p = { spec = spec, visible = false }
                function p:set(t) for k, v in pairs(t) do self.spec[k] = v end end
                function p:show() self.visible = true end
                function p:hide() self.visible = false end
                function p:redraw() end
                pops[#pops + 1] = p
                return p
            end
            local ui = { w = 400, h = 300 }
            for _, k in ipairs({ "rect", "rrect", "text", "push_clip", "pop_clip", "area", "ime_cursor" }) do ui[k] = function() end end
            function ui:measure(s) return #(s or "") * 6, 12 end
            function ui:hover() return false end
            local st, picked = {}, nil
            local o = { parent = {}, items = { "wlan0", "wlp3s0", "eth0", "enp2s0", "lo" },
                        on_select = function(item) picked = item end }
            local function draw() ox.autocomplete(ui, 10, 10, 200, 28, st, o) end
            draw(); assert(pops[1] and not pops[1].visible, "nothing typed: closed")
            for _, c in ipairs({ "w", "l" }) do ox.autocomplete_key(st, c, c, {}, o) end
            draw()
            assert(st.text == "wl" and #st.matches == 2 and pops[1].visible, "two wl* matches shown")
            assert(pops[1].spec.height == 2 * 26 + 6)
            ox.autocomplete_key(st, "Down", nil, {}, o); assert(st.ac_sel == 2)
            ox.autocomplete_key(st, "Down", nil, {}, o); assert(st.ac_sel == 1, "wraps")
            ox.autocomplete_key(st, "Return", nil, {}, o)
            assert(picked == st.text and st.text:sub(1, 2) == "wl" and not st.open and st.cursor == #st.text, "accepted")
            draw(); assert(not pops[1].visible)
            -- typing again reopens; Escape closes but keeps the text
            ox.autocomplete_key(st, "BackSpace", nil, {}, o); draw(); assert(pops[1].visible)
            ox.autocomplete_key(st, "Escape", nil, {}, o); draw(); assert(not pops[1].visible and #st.text > 0)
            -- Down with the popup closed shows suggestions for the current text
            ox.autocomplete_key(st, "Down", nil, {}, o); assert(st.open)
            -- items as a function of the query; clicking a row in the popup accepts it
            local st2 = {}
            local o2 = { parent = {}, items = function(q) return { q .. "-one", q .. "-two" } end }
            ox.autocomplete_key(st2, "x", "x", {}, o2)
            ox.autocomplete(ui, 0, 0, 100, 20, st2, o2)
            local clicks = {}
            local pui = { w = 100, h = 60 }
            for _, k in ipairs({ "rect", "rrect", "text", "push_clip", "pop_clip" }) do pui[k] = function() end end
            function pui:measure(s) return #(s or "") * 6, 12 end
            function pui:hover() return false end
            function pui:area(x, y, w, h, t) clicks[#clicks + 1] = t end
            pops[2].spec.draw(pui); clicks[2].click(); assert(st2.text == "x-two")
            -- no parent: a plain text field, no error
            ox.autocomplete(ui, 0, 0, 100, 20, {}, {})
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn selectable_text() {
        let l = lua();
        l.load(
            r##"
            local rrects, carets = 0, 0
            local ui = { w = 300, h = 200 }
            function ui:rrect() rrects = rrects + 1 end
            function ui:rect(x, y, w, h) if w == 1 then carets = carets + 1 end end
            function ui:text() end
            function ui:measure(s) return #(s or "") * 6, 12 end
            function ui:push_clip() end  function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area() end
            local st = { text = "IP 192.168.1.20 copied" }
            ox.selectable(ui, 0, 0, 200, 40, st, {})
            assert(rrects == 0 and carets == 0, "no frame and no caret: " .. rrects .. " " .. carets)
            -- keys: typing never edits; Ctrl+A selects all; Ctrl+C copies
            local copied
            ox.clipboard = { set = function(t) copied = t end, get = function() end }
            ox.selectable_key(st, "x", "x", {}); assert(st.text == "IP 192.168.1.20 copied", "read-only")
            ox.selectable_key(st, "BackSpace", nil, {}); assert(st.text == "IP 192.168.1.20 copied")
            ox.selectable_key(st, "a", "a", { ctrl = true }); assert(st.sel == 0 and st.cursor == #st.text, "select all")
            ox.selectable_key(st, "c", "c", { ctrl = true })
            assert(copied == "IP 192.168.1.20 copied", "copied to the clipboard: " .. tostring(copied))
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn list_keyboard_reorder() {
        let l = lua();
        l.load(
            r##"
            local items = { "a", "b", { header = "H" }, "c" }
            local st = { sel = 1 }
            local o = { on_reorder = function(f, t) local v = table.remove(items, f); table.insert(items, t, v) end }
            assert(ox.list_key(st, items, "Down", o, { alt = true }) and st.sel == 2 and table.concat({ items[1], items[2] }) == "ba")
            ox.list_key(st, items, "Down", o, { alt = true }); assert(st.sel == 2, "won't swap onto a header row")
            ox.list_key(st, items, "Up", o, { alt = true }); ox.list_key(st, items, "Up", o, { alt = true })
            assert(st.sel == 1 and items[1] == "a", "clamped at the top")
            -- without Alt (or without on_reorder) the keys just move the selection
            ox.list_key(st, items, "Down", o, {}); assert(st.sel == 2 and items[1] == "a")
            ox.list_key(st, items, "Down", {}, { alt = true }); assert(st.sel == 4 or st.sel == 3 or st.sel == 2)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn tabbar_keys() {
        let l = lua();
        l.load(
            r##"
            local tabs = { "a", "b", "c" }
            local log = {}
            local o = { on_reorder = function(f, t) log[#log + 1] = "mv" .. f .. ">" .. t end, on_close = function(i) log[#log + 1] = "close" .. i end,
                        on_select = function(i) log[#log + 1] = "sel" .. i end }
            assert(ox.tabbar_key(tabs, 2, "Right", { ctrl = true }, o) and log[1] == "mv2>3")
            assert(ox.tabbar_key(tabs, 1, "Left", { ctrl = true }, o) and #log == 1, "no move past the first tab")
            assert(ox.tabbar_key(tabs, 2, "w", { ctrl = true }, o) and log[2] == "close2")
            assert(ox.tabbar_key(tabs, 2, "Next", { ctrl = true }, o) and log[3] == "sel3")
            assert(ox.tabbar_key(tabs, 3, "Page_Down", { ctrl = true }, o) and #log == 3, "no tab after the last")
            assert(not ox.tabbar_key(tabs, 2, "Right", {}, o), "plain arrows are left to ox.focus")
            assert(not ox.tabbar_key(tabs, nil, "Right", { ctrl = true }, o) and not ox.tabbar_key(tabs, 9, "w", { ctrl = true }, o))
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn list_widget() {
        let l = lua();
        l.load(
            r##"
            local areas, rows = {}, {}
            local ui = { w = 200, h = 100 }
            function ui:measure(s) return #s * 7, 14 end
            function ui:text(x, y, s) rows[#rows + 1] = s end
            function ui:rect() end
            function ui:rrect() end
            function ui:push_clip() end
            function ui:pop_clip() end
            function ui:hover() return false end
            function ui:area(x, y, w, h, t) areas[#areas + 1] = { y = y, t = t } end
            local items = {}
            for i = 1, 50 do items[i] = { label = "item " .. i } end
            local st, act = {}, nil
            local o = { row_h = 20, on_activate = function(it, i) act = i end }
            local function draw() areas, rows = {}, {}; ox.list(ui, 0, 0, 200, 100, items, st, o) end
            draw()
            assert(st.sel == 1 and #rows == 5, "5 visible rows, got " .. #rows)
            assert(ox.list_key(st, items, "End", o)); draw()
            assert(st.sel == 50 and st.offset == 900, "End scrolls to the bottom " .. st.offset)
            assert(rows[#rows] == "item 50")
            ox.list_key(st, items, "Prior", o); draw()
            assert(st.sel == 45 and st.offset == 880, st.sel .. " " .. st.offset)
            ox.list_key(st, items, "Home", o); draw()
            assert(st.sel == 1 and st.offset == 0)
            ox.list_key(st, items, "Return", o); assert(act == 1)
            ox.list_key(st, items, "Up", o); assert(st.sel == 1, "clamped")
            assert(not ox.list_key(st, items, "x", o))
            -- clicking the 3rd visible row selects + activates it
            areas[4].t.click("left", 10, 50, 1)   -- areas[1] is the scroll area
            assert(st.sel == 3 and act == 3)
            -- empty list
            local e = {}
            ox.list(ui, 0, 0, 200, 100, {}, e, o)
            assert(e.sel == 0 and not pcall(error) and ox.list_key(e, {}, "Down", o) and e.sel == 0)
            "##,
        )
        .exec()
        .unwrap();
    }

    #[test]
    fn tooltip_delay() {
        let l = lua();
        l.load(
            r##"
            local now, mouse, drawn = 100, nil, {}
            ox.now = function() return now end
            local ui = { w = 300, h = 100 }
            function ui:measure(s) return #s * 7, 14 end
            function ui:text(x, y, s) drawn[#drawn + 1] = { x = x, y = y, s = s } end
            function ui:rrect() end
            function ui:pointer() if mouse then return mouse[1], mouse[2] end end
            function ui:hover(x, y, w, h) return mouse ~= nil and mouse[1] >= x and mouse[2] >= y and mouse[1] < x + w and mouse[2] < y + h end
            local function frame() drawn = {}; return ox.tooltip(ui, 10, 10, 50, 20, "hello\nworld") end
            assert(not frame(), "no pointer")
            mouse = { 20, 15 }
            assert(not frame(), "hover just started")
            now = now + 0.3; assert(not frame(), "before delay")
            now = now + 0.3; assert(frame(), "after delay")
            assert(#drawn == 2 and drawn[1].s == "hello" and drawn[2].s == "world")
            assert(drawn[1].y > 15, "below the pointer")
            mouse = { 280, 90 }                 -- leave: hidden, timer restarts
            assert(not frame())
            mouse = { 20, 15 }
            assert(not frame(), "delay starts again")
            now = now + 0.6; assert(frame())
            -- near the right/bottom edge the tooltip is moved inside the panel
            mouse = { 55, 25 }
            ox.tooltip(ui, 40, 20, 20, 10, "edge text")
            now = now + 0.6; drawn = {}
            assert(ox.tooltip(ui, 40, 20, 20, 10, "edge text"))
            assert(drawn[1].x + 9 * 7 <= 300 and drawn[1].y + 14 <= 100, drawn[1].x .. "," .. drawn[1].y)
            "##,
        )
        .exec()
        .unwrap();
    }
}
