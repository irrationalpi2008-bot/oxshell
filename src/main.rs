mod app;
mod clipboard;
mod extras;
mod frame;
mod greetd;
mod image;
mod ipc;
mod lua;
mod pam;
mod screencopy;
mod services;
mod text;

use app::App;
use smithay_client_toolkit::reexports::{
    calloop::{
        channel,
        timer::{TimeoutAction, Timer},
        EventLoop,
    },
    calloop_wayland_source::WaylandSource,
    client::{globals::registry_queue_init, Connection},
};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

const USAGE: &str = "oxshell — a tiny Wayland shell toolkit (Rust core, Lua configs)

usage:
  oxshell [-c NAME | -p PATH] [run]            start a shell (default config: ~/.config/oxshell/default)
  oxshell [-c NAME | -p PATH] msg TARGET FN [ARGS...]
                                               call an ipc function (`ox.ipc` in Lua)
  oxshell [-c NAME | -p PATH] msg shell reload|quit|ping|eval <lua>

options:
  -c NAME   config under $XDG_CONFIG_HOME/oxshell/NAME/shell.lua
  -p PATH   config directory or .lua file
";

struct Config {
    dir: PathBuf,
    entry: PathBuf,
    id: String,
}

fn resolve(name: Option<String>, path: Option<String>) -> Config {
    if let Some(p) = path {
        let p = std::fs::canonicalize(lua::expand(&p)).unwrap_or_else(|_| PathBuf::from(&p));
        let (dir, entry) = if p.is_dir() { (p.clone(), p.join("shell.lua")) } else { (p.parent().unwrap().to_path_buf(), p.clone()) };
        let id = dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or("default".into());
        return Config { dir, entry, id };
    }
    let name = name.unwrap_or_else(|| "default".into());
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    let dir = base.join("oxshell").join(&name);
    Config { entry: dir.join("shell.lua"), dir, id: name }
}

fn lua_mtime(dir: &PathBuf) -> SystemTime {
    fn walk(d: &std::path::Path, depth: u32, best: &mut SystemTime) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && depth > 0 {
                walk(&p, depth - 1, best);
            } else if p.extension().is_some_and(|x| x == "lua") {
                if let Ok(m) = e.metadata().and_then(|m| m.modified()) {
                    if m > *best {
                        *best = m;
                    }
                }
            }
        }
    }
    let mut t = SystemTime::UNIX_EPOCH;
    walk(dir, 2, &mut t);
    t
}

fn main() {
    // Big temporary buffers (image decodes, full-screen frames) must go straight
    // back to the kernel. glibc's *dynamic* mmap threshold would otherwise move
    // them onto the heap after the first large free and pin ~30 MB for good.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 * 1024);
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut name = None;
    let mut path = None;
    while let Some(a) = args.first().cloned() {
        match a.as_str() {
            "-c" if args.len() > 1 => {
                name = Some(args[1].clone());
                args.drain(..2);
            }
            "-p" if args.len() > 1 => {
                path = Some(args[1].clone());
                args.drain(..2);
            }
            "-h" | "--help" | "help" => {
                print!("{USAGE}");
                return;
            }
            _ => break,
        }
    }
    let cfg = resolve(name, path);
    let sock = ipc::socket_path(&cfg.id);
    match args.first().map(|s| s.as_str()) {
        None | Some("run") => {
            if ipc::alive(&sock) {
                eprintln!("oxshell: '{}' is already running ({})", cfg.id, sock.display());
                std::process::exit(1);
            }
            if let Err(e) = run(cfg, sock) {
                eprintln!("oxshell: {e}");
                std::process::exit(1);
            }
        }
        Some("msg") => match ipc::send(&sock, &args[1..]) {
            Ok(r) => {
                if !r.is_empty() {
                    println!("{r}");
                }
                if r.starts_with("error:") {
                    std::process::exit(1);
                }
            }
            Err(e) => {
                eprintln!("oxshell: cannot reach '{}': {e}", cfg.id);
                std::process::exit(2);
            }
        },
        Some(other) => {
            eprintln!("oxshell: unknown command '{other}'\n\n{USAGE}");
            std::process::exit(2);
        }
    }
}

fn run(cfg: Config, sock: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let exe = std::env::current_exe()?;
    let conn = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
    let qh = queue.handle();
    let mut event_loop: EventLoop<'static, App> = EventLoop::try_new()?;
    let lua = mlua::Lua::new();
    let mut app = App::new(&globals, &qh, event_loop.handle(), lua.clone())?;
    queue.roundtrip(&mut app)?;
    queue.roundtrip(&mut app)?;
    WaylandSource::new(conn.clone(), queue).insert(event_loop.handle())?;

    let (tx, rx) = channel::channel::<lua::Msg>();
    event_loop.handle().insert_source(rx, |ev, _, app: &mut App| {
        if let channel::Event::Msg(m) = ev {
            app.on_msg(m);
        }
    })?;

    lua::install(&lua, lua::Host::new(event_loop.handle(), tx.clone(), cfg.dir.clone(), app.text.clone(), app.images.clone()))?;
    services::install(&lua, tx.clone())?;
    app.refresh_outputs();
    // window / workspace lists that arrived during the startup roundtrips
    app.toplevels_changed();
    app.workspaces_changed();
    ipc::serve(&sock, tx.clone())?;

    // hot reload when any .lua file in the config changes
    let mut stamp = lua_mtime(&cfg.dir);
    let dir = cfg.dir.clone();
    event_loop.handle().insert_source(Timer::from_duration(Duration::from_millis(700)), move |_, _, app: &mut App| {
        let now = lua_mtime(&dir);
        if now != stamp {
            stamp = now;
            eprintln!("oxshell: config changed, reloading");
            app.reload = true;
        }
        TimeoutAction::ToDuration(Duration::from_millis(700))
    })?;

    // OXSHELL_STATS=1: print commit / damage counters every 10 s
    if std::env::var("OXSHELL_STATS").is_ok_and(|v| !v.is_empty() && v != "0") {
        let mut last = app.stats;
        event_loop.handle().insert_source(Timer::from_duration(Duration::from_secs(10)), move |_, _, app: &mut App| {
            let s = app.stats;
            eprintln!(
                "oxshell: stats frames={} bytes_damaged={} draws={} (last 10s; total frames={})",
                s.frames - last.frames,
                s.bytes_damaged - last.bytes_damaged,
                s.draws - last.draws,
                s.frames
            );
            last = s;
            TimeoutAction::ToDuration(Duration::from_secs(10))
        })?;
    }

    // children inherited from the image we replaced on hot reload: reap them
    // (escalating to SIGKILL) so they don't linger as zombies
    if let Ok(list) = std::env::var("OXSHELL_REAP") {
        unsafe { std::env::remove_var("OXSHELL_REAP") };
        let mut pending: Vec<i32> = list.split(',').filter_map(|p| p.parse().ok()).filter(|p| *p > 0).collect();
        let mut tries = 0;
        if !pending.is_empty() {
            event_loop.handle().insert_source(Timer::from_duration(Duration::from_millis(200)), move |_, _, _| {
                tries += 1;
                pending.retain(|&pid| unsafe {
                    let r = libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG);
                    r == 0 // still running
                });
                if tries == 50 {
                    for &pid in &pending {
                        unsafe { libc::kill(-pid, libc::SIGKILL) };
                    }
                }
                if pending.is_empty() || tries > 60 {
                    TimeoutAction::Drop
                } else {
                    TimeoutAction::ToDuration(Duration::from_millis(200))
                }
            })?;
        }
    }

    match std::fs::read(&cfg.entry) {
        Ok(src) => {
            if let Err(e) = lua.load(&src[..]).set_name(format!("@{}", cfg.entry.display())).exec() {
                eprintln!("oxshell: {e}");
            }
        }
        Err(e) => eprintln!("oxshell: cannot read {}: {e}", cfg.entry.display()),
    }
    app.flush();

    loop {
        event_loop.dispatch(None, &mut app)?;
        app.flush();
        // a protocol error or a vanished compositor leaves the event loop
        // idling on a dead socket: exit instead (a supervisor can restart us)
        if let Some(e) = conn.protocol_error() {
            return Err(format!("wayland protocol error: {e}").into());
        }
        if let Err(e) = conn.flush() {
            if !matches!(e, smithay_client_toolkit::reexports::client::backend::WaylandError::Io(ref io) if io.kind() == std::io::ErrorKind::WouldBlock) {
                return Err(format!("wayland connection lost: {e}").into());
            }
        }
        if app.exit && !app.is_locked() {
            break;
        }
        // never exec while the session is locked: the lock would be dropped
        // without an unlock and the compositor would stay locked forever
        if app.reload && !app.is_locked() {
            let pids = lua.app_data_ref::<lua::Host>().map(|h| h.child_pids()).unwrap_or_default();
            for pid in &pids {
                lua::kill_group(*pid);
            }
            // the new image inherits these children; tell it to reap them
            let list: Vec<String> = pids.iter().map(|p| p.to_string()).collect();
            unsafe { std::env::set_var("OXSHELL_REAP", list.join(",")) };
            let _ = std::fs::remove_file(&sock);
            use std::os::unix::process::CommandExt;
            let err = std::process::Command::new(&exe).args(std::env::args().skip(1)).exec();
            eprintln!("oxshell: reload failed: {err}");
            app.reload = false;
            ipc::serve(&sock, tx.clone())?;
        }
    }
    let _ = std::fs::remove_file(&sock);
    for pid in lua.app_data_ref::<lua::Host>().map(|h| h.child_pids()).unwrap_or_default() {
        lua::kill_group(pid);
    }
    Ok(())
}
