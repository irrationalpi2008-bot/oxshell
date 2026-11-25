//! Generic D-Bus access from Lua:
//!   ox.dbus.call{bus, dest, path, iface, method, sig, args}, fn(result, err)
//!   ox.dbus.get{bus, dest, path, iface, prop}, fn(value, err)
//!   ox.dbus.get_all{bus, dest, path, iface}, fn(table, err)
//!   ox.dbus.watch{bus, rule}, fn(msg)    -- msg = {sender, path, iface, member, args}
//! Calls run off the main thread; results come back through the event loop.

use crate::lua::{self, Msg};
use mlua::{Function, Lua, LuaSerdeExt, Table, Value as LuaValue};
use serde_json::{Value as J, json};
use smithay_client_toolkit::reexports::calloop::channel::Sender;
use std::sync::OnceLock;
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::{Array, Dict, ObjectPath, Signature, StructureBuilder, Value};

static SYSTEM: OnceLock<Option<Connection>> = OnceLock::new();

fn conn(bus: &str) -> Option<&'static Connection> {
    match bus {
        "system" => SYSTEM
            .get_or_init(|| match zbus::blocking::connection::Builder::system()
                .and_then(|b| b.method_timeout(std::time::Duration::from_secs(5)).build())
            {
                Ok(c) => Some(c),
                Err(e) => {
                    eprintln!("oxshell: no system bus: {e}");
                    None
                }
            })
            .as_ref(),
        _ => super::bus(),
    }
}

/// D-Bus value -> JSON (variants unwrapped, dicts -> objects, structs -> arrays).
pub fn to_json(v: &Value) -> J {
    match v {
        Value::U8(x) => json!(x),
        Value::Bool(x) => json!(x),
        Value::I16(x) => json!(x),
        Value::U16(x) => json!(x),
        Value::I32(x) => json!(x),
        Value::U32(x) => json!(x),
        Value::I64(x) => json!(x),
        Value::U64(x) => json!(x),
        Value::F64(x) => json!(x),
        Value::Str(s) => json!(s.as_str()),
        Value::Signature(s) => json!(s.to_string()),
        Value::ObjectPath(p) => json!(p.as_str()),
        Value::Value(b) => to_json(b),
        Value::Array(a) => J::Array(a.inner().iter().map(to_json).collect()),
        Value::Dict(d) => {
            let mut m = serde_json::Map::new();
            for (k, v) in d.iter() {
                let key = match to_json(k) {
                    J::String(s) => s,
                    other => other.to_string(),
                };
                m.insert(key, to_json(v));
            }
            J::Object(m)
        }
        Value::Structure(s) => J::Array(s.fields().iter().map(to_json).collect()),
        _ => J::Null,
    }
}

/// Split a signature string into its complete top-level types.
fn split_sig(sig: &str) -> Vec<String> {
    let b = sig.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    fn one(b: &[u8], mut i: usize) -> usize {
        match b.get(i) {
            Some(b'a') => one(b, i + 1),
            Some(b'(') | Some(b'{') => {
                let (open, close) = if b[i] == b'(' { (b'(', b')') } else { (b'{', b'}') };
                let mut depth = 0;
                while i < b.len() {
                    if b[i] == open {
                        depth += 1;
                    } else if b[i] == close {
                        depth -= 1;
                        if depth == 0 {
                            return i + 1;
                        }
                    }
                    i += 1;
                }
                i
            }
            Some(_) => i + 1,
            None => i,
        }
    }
    while i < b.len() {
        let j = one(b, i);
        out.push(sig[i..j].to_string());
        i = j;
    }
    out
}

fn infer(j: &J) -> Value<'static> {
    match j {
        J::Bool(b) => Value::Bool(*b),
        J::Number(n) if n.is_i64() => {
            let x = n.as_i64().unwrap();
            if let Ok(i) = i32::try_from(x) { Value::I32(i) } else { Value::I64(x) }
        }
        J::Number(n) => Value::F64(n.as_f64().unwrap_or(0.0)),
        J::String(s) => Value::from(s.clone()),
        J::Array(a) => {
            if a.iter().all(|x| x.is_string()) {
                Value::from(a.iter().map(|x| x.as_str().unwrap().to_string()).collect::<Vec<_>>())
            } else {
                let mut b = StructureBuilder::new();
                for x in a {
                    b = b.append_field(Value::Value(Box::new(infer(x))));
                }
                b.build().map(Value::Structure).unwrap_or(Value::Bool(false))
            }
        }
        // ox.dbus.typed(sig, value): {__dbus = "y", value = 2} picks the variant's type
        J::Object(o) if o.len() == 2 && o.get("__dbus").is_some_and(|s| s.is_string()) && o.contains_key("value") => {
            let sig = o["__dbus"].as_str().unwrap_or("s");
            to_value(sig, &o["value"]).unwrap_or(Value::Bool(false))
        }
        J::Object(_) => to_value("a{sv}", j).unwrap_or(Value::Bool(false)),
        J::Null => Value::from(""),
    }
}

/// JSON + signature -> D-Bus value.
fn to_value(sig: &str, j: &J) -> Result<Value<'static>, String> {
    let bad = || format!("cannot encode {j} as '{sig}'");
    let int = || j.as_i64().or_else(|| j.as_f64().map(|f| f as i64)).ok_or_else(bad);
    Ok(match sig {
        "s" => Value::from(j.as_str().map(String::from).unwrap_or_else(|| j.to_string())),
        "o" => Value::ObjectPath(ObjectPath::try_from(j.as_str().ok_or_else(bad)?.to_string()).map_err(|e| e.to_string())?),
        "g" => Value::Signature(Signature::try_from(j.as_str().ok_or_else(bad)?).map_err(|e| e.to_string())?),
        "b" => Value::Bool(j.as_bool().unwrap_or(false)),
        "y" => Value::U8(int()? as u8),
        "n" => Value::I16(int()? as i16),
        "q" => Value::U16(int()? as u16),
        "i" => Value::I32(int()? as i32),
        "u" => Value::U32(int()? as u32),
        "x" => Value::I64(int()?),
        "t" => Value::U64(int()? as u64),
        "d" => Value::F64(j.as_f64().ok_or_else(bad)?),
        "v" => Value::Value(Box::new(infer(j))),
        s if s.starts_with("a{") => {
            if s.len() < 4 || !s.ends_with('}') {
                return Err(bad());
            }
            let inner = &s[2..s.len() - 1];
            let parts = split_sig(inner);
            let (ks, vs) = (parts.first().ok_or_else(bad)?, parts.get(1).ok_or_else(bad)?);
            let mut d = Dict::new(
                &Signature::try_from(ks.as_str()).map_err(|e| e.to_string())?,
                &Signature::try_from(vs.as_str()).map_err(|e| e.to_string())?,
            );
            // an empty Lua table may arrive as [] instead of {}
            if !j.as_array().is_some_and(|a| a.is_empty()) {
                for (k, v) in j.as_object().ok_or_else(bad)? {
                    d.append(to_value(ks, &J::String(k.clone()))?, to_value(vs, v)?).map_err(|e| e.to_string())?;
                }
            }
            Value::Dict(d)
        }
        s if s.starts_with('a') => {
            let es = &s[1..];
            if es.is_empty() {
                return Err(bad());
            }
            let mut a = Array::new(&Signature::try_from(es).map_err(|e| e.to_string())?);
            // an empty Lua table arrives as {} (a JSON object): that is an empty array too
            let empty = vec![];
            let items = match j {
                J::Object(o) if o.is_empty() => &empty,
                _ => j.as_array().ok_or_else(bad)?,
            };
            for x in items {
                a.append(to_value(es, x)?).map_err(|e| e.to_string())?;
            }
            Value::Array(a)
        }
        s if s.starts_with('(') => {
            if s.len() < 3 || !s.ends_with(')') {
                return Err(bad());
            }
            let parts = split_sig(&s[1..s.len() - 1]);
            let arr = j.as_array().ok_or_else(bad)?;
            let mut b = StructureBuilder::new();
            for (p, x) in parts.iter().zip(arr) {
                b = b.append_field(to_value(p, x)?);
            }
            Value::Structure(b.build().map_err(|e| e.to_string())?)
        }
        _ => return Err(bad()),
    })
}

fn body_json(m: &zbus::Message) -> J {
    match m.body().deserialize::<zbus::zvariant::Structure>() {
        Ok(s) => J::Array(s.fields().iter().map(to_json).collect()),
        Err(_) => J::Array(vec![]),
    }
}

fn s(t: &Table, k: &str) -> mlua::Result<Option<String>> {
    t.get::<Option<String>>(k)
}

// one call = one set of D-Bus coordinates; the three call sites each pass them all
#[allow(clippy::too_many_arguments)]
fn call_async(tx: Sender<Msg>, id: u64, bus: String, dest: String, path: String, iface: Option<String>, method: String, args: Vec<Value<'static>>, unwrap_one: bool) {
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        let Some(c) = conn(&bus) else {
            let _ = tx.send(Msg::Callback(id, json!([null, "no bus"])));
            return;
        };
        let r = if args.is_empty() {
            c.call_method(Some(dest.as_str()), path.as_str(), iface.as_deref(), method.as_str(), &())
        } else {
            let mut b = StructureBuilder::new();
            for a in args {
                b = b.append_field(a);
            }
            match b.build() {
                Ok(st) => c.call_method(Some(dest.as_str()), path.as_str(), iface.as_deref(), method.as_str(), &st),
                Err(e) => Err(zbus::Error::Failure(e.to_string())),
            }
        };
        let out = match r {
            Ok(m) => {
                let mut v = body_json(&m);
                if unwrap_one {
                    v = v.as_array().and_then(|a| a.first().cloned()).unwrap_or(J::Null);
                }
                json!([v, null])
            }
            Err(e) => json!([null, e.to_string()]),
        };
        let _ = tx.send(Msg::Callback(id, out));
    });
}

pub fn install(lua: &Lua, ox: &Table, tx: Sender<Msg>) -> mlua::Result<()> {
    let d = lua.create_table()?;

    let t = tx.clone();
    d.set(
        "call",
        lua.create_function(move |lua, (o, f): (Table, Option<Function>)| {
            let sig = s(&o, "sig")?.unwrap_or_default();
            let args_j: J = match o.get::<LuaValue>("args")? {
                LuaValue::Nil => J::Array(vec![]),
                v => lua.from_value(v)?,
            };
            let args_j = match args_j {
                J::Array(a) => a,
                J::Object(m) if m.is_empty() => vec![],
                other => vec![other],
            };
            let mut args = vec![];
            for (ts, j) in split_sig(&sig).iter().zip(args_j.iter()) {
                args.push(to_value(ts, j).map_err(mlua::Error::runtime)?);
            }
            let bus = s(&o, "bus")?.unwrap_or_else(|| "session".into());
            let dest = s(&o, "dest")?.ok_or_else(|| mlua::Error::runtime("dest required"))?;
            let path = s(&o, "path")?.unwrap_or_else(|| "/".into());
            let iface = s(&o, "iface")?;
            let method = s(&o, "method")?.ok_or_else(|| mlua::Error::runtime("method required"))?;
            let id = lua::register_callback(lua, f, false)?;
            call_async(t.clone(), id, bus, dest, path, iface, method, args, false);
            Ok(id)
        })?,
    )?;

    let t = tx.clone();
    d.set(
        "get",
        lua.create_function(move |lua, (o, f): (Table, Option<Function>)| {
            let iface = s(&o, "iface")?.unwrap_or_default();
            let prop = s(&o, "prop")?.ok_or_else(|| mlua::Error::runtime("prop required"))?;
            let bus = s(&o, "bus")?.unwrap_or_else(|| "session".into());
            let dest = s(&o, "dest")?.ok_or_else(|| mlua::Error::runtime("dest required"))?;
            let path = s(&o, "path")?.unwrap_or_else(|| "/".into());
            let id = lua::register_callback(lua, f, false)?;
            call_async(
                t.clone(),
                id,
                bus,
                dest,
                path,
                Some("org.freedesktop.DBus.Properties".into()),
                "Get".into(),
                vec![Value::from(iface), Value::from(prop)],
                true,
            );
            Ok(id)
        })?,
    )?;

    let t = tx.clone();
    d.set(
        "get_all",
        lua.create_function(move |lua, (o, f): (Table, Option<Function>)| {
            let bus = s(&o, "bus")?.unwrap_or_else(|| "session".into());
            let dest = s(&o, "dest")?.ok_or_else(|| mlua::Error::runtime("dest required"))?;
            let path = s(&o, "path")?.unwrap_or_else(|| "/".into());
            let iface = s(&o, "iface")?.unwrap_or_default();
            let id = lua::register_callback(lua, f, false)?;
            call_async(
                t.clone(),
                id,
                bus,
                dest,
                path,
                Some("org.freedesktop.DBus.Properties".into()),
                "GetAll".into(),
                vec![Value::from(iface)],
                true,
            );
            Ok(id)
        })?,
    )?;

    let t = tx.clone();
    d.set(
        "watch",
        lua.create_function(move |lua, (o, f): (Table, Function)| {
            let bus = s(&o, "bus")?.unwrap_or_else(|| "session".into());
            let rule = s(&o, "rule")?.ok_or_else(|| mlua::Error::runtime("rule required"))?;
            let rule = zbus::MatchRule::try_from(rule.as_str()).map_err(|e| mlua::Error::runtime(e.to_string()))?.to_owned();
            let id = lua::register_callback(lua, Some(f), true)?;
            let tx = t.clone();
            let _ = std::thread::Builder::new().name("dbus-watch".into()).stack_size(256 * 1024).spawn(move || {
                // AddMatch is a blocking bus call: do it here, not on the UI thread
                let Some(c) = conn(&bus) else { return };
                let it = match MessageIterator::for_match_rule(rule, c, Some(256)) {
                    Ok(it) => it,
                    Err(e) => {
                        eprintln!("oxshell: dbus.watch: {e}");
                        return;
                    }
                };
                for m in it {
                    let Ok(m) = m else { continue };
                    let h = m.header();
                    let msg = json!({
                        "sender": h.sender().map(|x| x.to_string()),
                        "path": h.path().map(|x| x.to_string()),
                        "iface": h.interface().map(|x| x.to_string()),
                        "member": h.member().map(|x| x.to_string()),
                        "args": body_json(&m),
                    });
                    // unwatched: dropping the iterator removes the match rule
                    if UNWATCHED.lock().map(|u| u.contains(&id)).unwrap_or(false) {
                        break;
                    }
                    if tx.send(Msg::Callback(id, json!([msg]))).is_err() {
                        break;
                    }
                }
                if let Ok(mut u) = UNWATCHED.lock() {
                    u.remove(&id);
                }
            });
            Ok(id)
        })?,
    )?;

    // ox.dbus.unwatch(id): stop a watch (no more callbacks; the match rule
    // goes away with the next message the watcher thread sees)
    d.set(
        "unwatch",
        lua.create_function(|lua, id: u64| {
            if let Ok(mut u) = UNWATCHED.lock() {
                u.insert(id);
            }
            lua::forget_callback(lua, id);
            Ok(())
        })?,
    )?;

    // ox.dbus.typed("y", 2): a value whose D-Bus type is given, for `v` / `a{sv}` slots where inference
    // would pick the wrong one (notification urgency is a byte)
    d.set(
        "typed",
        lua.create_function(|lua, (sig, v): (String, mlua::Value)| {
            let t = lua.create_table()?;
            t.set("__dbus", sig)?;
            t.set("value", v)?;
            Ok(t)
        })?,
    )?;

    ox.set("dbus", d)?;
    Ok(())
}

static UNWATCHED: std::sync::Mutex<std::collections::BTreeSet<u64>> = std::sync::Mutex::new(std::collections::BTreeSet::new());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_signatures() {
        assert_eq!(split_sig("sua{sv}as(ii)"), vec!["s", "u", "a{sv}", "as", "(ii)"]);
        assert_eq!(split_sig("aa{sv}v"), vec!["aa{sv}", "v"]);
        assert!(split_sig("").is_empty());
    }

    #[test]
    fn rejects_malformed_signatures() {
        for sig in ["a{", "(", "a", "a{s", "(s"] {
            assert!(to_value(sig, &json!([])).is_err(), "{sig}");
        }
    }

    #[test]
    fn roundtrips_values() {
        let v = to_value("a{sv}", &json!({"a": 1, "b": "x", "c": true})).unwrap();
        assert_eq!(to_json(&v), json!({"a": 1, "b": "x", "c": true}));
        let v = to_value("as", &json!(["x", "y"])).unwrap();
        assert_eq!(to_json(&v), json!(["x", "y"]));
        let v = to_value("(su)", &json!(["k", 7])).unwrap();
        assert_eq!(to_json(&v), json!(["k", 7]));
        assert!(to_value("u", &json!("nope")).is_err());
    }

    #[test]
    fn empty_tables_are_empty_arrays() {
        // a Lua {} reaches us as a JSON object: notifications without actions, portal filters without patterns
        assert!(matches!(to_value("as", &json!({})), Ok(Value::Array(ref a)) if a.is_empty()));
        assert!(to_value("a(sa(us))", &json!([["All", {}]])).is_ok());
        assert!(to_value("as", &json!({"k": 1})).is_err(), "a non-empty object is still not an array");
    }

    #[test]
    fn typed_variants() {
        // notification hints: urgency must be a byte, not the inferred i32
        let v = to_value("a{sv}", &json!({"urgency": {"__dbus": "y", "value": 2}, "x": 5})).unwrap();
        let Value::Dict(d) = v else { panic!("dict") };
        let u: Value = d.get::<&str, Value>(&"urgency").unwrap().unwrap();
        assert!(matches!(u, Value::U8(2)) || matches!(u, Value::Value(ref b) if matches!(**b, Value::U8(2))), "{u:?}");
        let x: Value = d.get::<&str, Value>(&"x").unwrap().unwrap();
        assert!(matches!(x, Value::I32(5)) || matches!(x, Value::Value(ref b) if matches!(**b, Value::I32(5))), "{x:?}");
        // an object that merely has a __dbus key among others stays a dict
        let o = infer(&json!({"__dbus": "y", "value": 1, "extra": 0}));
        assert!(matches!(o, Value::Dict(_)));
    }
}
