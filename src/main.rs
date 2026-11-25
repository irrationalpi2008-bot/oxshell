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
  oxshell [-c NAME | -p PATH] msg shell reload|quit|ping|stats|eval <lua>
  oxshell [-c NAME | -p PATH] check            syntax-check every .lua file of the config
  oxshell list                                 running instances (one per config name)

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

/// Syntax errors in the config's .lua files (compiled, never run).
fn check_config(dir: &std::path::Path, entry: &std::path::Path) -> Vec<String> {
    fn walk(d: &std::path::Path, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        let mut es: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        es.sort();
        for p in es {
            if p.is_dir() && depth > 0 {
                walk(&p, depth - 1, out);
            } else if p.extension().is_some_and(|x| x == "lua") {
                out.push(p);
            }
        }
    }
    let mut files = vec![];
    walk(dir, 2, &mut files);
    if entry.extension().is_some_and(|x| x == "lua") && !files.contains(&entry.to_path_buf()) {
        files.push(entry.to_path_buf());
    }
    let lua = mlua::Lua::new();
    let mut errs = vec![];
    if !entry.exists() {
        errs.push(format!("{}: missing", entry.display()));
    }
    for f in files {
        match std::fs::read(&f) {
            Ok(src) => {
                if let Err(e) = lua.load(&src[..]).set_name(format!("@{}", f.display())).into_function() {
                    errs.push(e.to_string().lines().next().unwrap_or_default().trim_start_matches("syntax error: ").to_string());
                }
            }
            Err(e) => errs.push(format!("{}: {e}", f.display())),
        }
    }
    errs
}

/// Show `msg` in a small error panel (dismissed by clicking it).
fn show_error(lua: &mlua::Lua, msg: &str) {
    let r = lua
        .load(
            r##"
            local msg = ...
            if _G.__ox_error_panel then _G.__ox_error_panel:hide() end
            _G.__ox_error_panel = ox.panel{
              namespace = "oxshell-error", anchor = "top right", width = 520, height = 46 + 16 * (select(2, msg:gsub("\n", "")) + 1 + #msg // 64),
              margin = { top = 8, right = 8 }, layer = "overlay",
              draw = function(ui)
                ui:rrect(0, 0, ui.w, ui.h, 8, "#3b0d12ee")
                ui:rrect(0, 0, ui.w, ui.h, 8, "#ff6b6b", 1)
                ui:text(12, 8, "oxshell: config error (click to dismiss)", { color = "#ff9b9b", bold = true, size = 12, font = "monospace" })
                ui:text(12, 30, msg, { color = "#ffd6d6", size = 11, font = "monospace", wrap = ui.w - 24 })
                ui:area(0, 0, ui.w, ui.h, { click = function() _G.__ox_error_panel:hide() end })
              end,
            }
            "##,
        )
        .set_name("=error-panel")
        .call::<()>(msg.to_string());
    if let Err(e) = r {
        eprintln!("oxshell: cannot show error panel: {e}");
    }
}

/// process start, for the first-frame time in `msg shell stats`
pub static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn main() {
    START.get_or_init(std::time::Instant::now);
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
        Some("list") => {
            // one socket per running config; stale sockets (dead shells) are skipped
            let dir = ipc::socket_path("x").parent().map(|d| d.to_path_buf()).unwrap_or_default();
            let mut names: Vec<String> = std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| {
                    let p = e.path();
                    let name = p.file_name()?.to_str()?.strip_suffix(".sock")?.to_string();
                    ipc::alive(&p).then_some(name)
                })
                .collect();
            names.sort();
            for n in names {
                println!("{n}");
            }
        }
        Some("check") => {
            let errs = check_config(&cfg.dir, &cfg.entry);
            for e in &errs {
                eprintln!("{e}");
            }
            if errs.is_empty() {
                println!("ok: {}", cfg.dir.display());
            } else {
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
    let entry = cfg.entry.clone();
    event_loop.handle().insert_source(Timer::from_duration(Duration::from_millis(700)), move |_, _, app: &mut App| {
        let now = lua_mtime(&dir);
        if now != stamp {
            stamp = now;
            // a broken edit must not take the running shell down with it
            let errs = check_config(&dir, &entry);
            if errs.is_empty() {
                eprintln!("oxshell: config changed, reloading");
                app.reload = true;
            } else {
                let msg = errs.join("\n");
                eprintln!("oxshell: not reloading, config has errors:\n{msg}");
                show_error(&app.lua, &msg);
            }
        }
        TimeoutAction::ToDuration(Duration::from_millis(700))
    })?;

    // OXSHELL_STATS=1: print commit / damage counters every 10 s
    if std::env::var("OXSHELL_STATS").is_ok_and(|v| !v.is_empty() && v != "0") {
        let mut last = app.stats;
        event_loop.handle().insert_source(Timer::from_duration(Duration::from_secs(10)), move |_, _, app: &mut App| {
            let s = app.stats;
            eprintln!(
                "oxshell: stats frames={} bytes_damaged={} draws={} draw_avg_us={} draw_max_us={} (last 10s; total frames={})",
                s.frames - last.frames,
                s.bytes_damaged - last.bytes_damaged,
                s.draws - last.draws,
                if s.frames > last.frames { (s.draw_us - last.draw_us) / (s.frames - last.frames) } else { 0 },
                s.draw_max_us,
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
                // keep running (hot reload picks up the fix) and say so on screen
                let first: String = e.to_string().lines().take(6).collect::<Vec<_>>().join("\n");
                show_error(&lua, &first);
            }
        }
        Err(e) => {
            eprintln!("oxshell: cannot read {}: {e}", cfg.entry.display());
            show_error(&lua, &format!("cannot read {}: {e}", cfg.entry.display()));
        }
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

#[cfg(test)]
mod tests {
    #[test]
    fn check_config_reports_syntax_errors_only() {
        let dir = std::env::temp_dir().join(format!("oxcheck-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lib/deep")).unwrap();
        let entry = dir.join("shell.lua");
        std::fs::write(&entry, "local x = require('a')\nprint(nil .. 'runtime errors are fine here')\n").unwrap();
        std::fs::write(dir.join("a.lua"), "return {}\n").unwrap();
        std::fs::write(dir.join("notes.txt"), "not lua (").unwrap();
        assert!(super::check_config(&dir, &entry).is_empty());
        std::fs::write(dir.join("lib/bad.lua"), "local t = {\n").unwrap();
        std::fs::write(dir.join("lib/deep/worse.lua"), "if then end\n").unwrap();
        let errs = super::check_config(&dir, &entry);
        assert_eq!(errs.len(), 2, "{errs:?}");
        assert!(errs[0].contains("bad.lua") && errs[1].contains("worse.lua"), "{errs:?}");
        std::fs::remove_file(&entry).unwrap();
        assert!(super::check_config(&dir, &entry).iter().any(|e| e.contains("missing")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
