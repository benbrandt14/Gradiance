//! `gx`: the CLI and MCP surface. Same registry, same session type as the UI.
//!
//!   gx ops                                  catalog (generated from the registry)
//!   gx fixture four-bar|two-plane|pendulum|nested|cross|globe  print a fixture scene (canonical text)
//!   gx check  <scene.gx>                    the `check` envelope
//!   gx query  <scene.gx> <op> [lisp args]   any query op, e.g. `trace P #:samples 60`
//!   gx eval   <scene.gx> <lisp>             run Lisp, print the new canonical scene
//!   gx mcp                                  MCP server on stdio: tools ops, scene, open, query, call, batch, run-script (no Lisp from agents)

use gradiance_doc::sexpr::{Sexp, read_all};
use gradiance_doc::{Document, Origin, Session};
use gradiance_engine::{fixtures, registry};
use gradiance_lisp::Lisp;
use serde_json::{Value as Json, json};
use std::io::{BufRead, Write};

fn load(path: &str) -> Result<Session, String> {
    let mut s = Session::new(registry());
    let text = match path {
        "four-bar" | "two-plane" | "pendulum" | "nested" | "cross" | "globe" => fixture(path)?,
        _ => std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?,
    };
    let doc = Document::read(&text).map_err(|e| e.to_string())?;
    s.doc = std::sync::Arc::new(doc);
    Ok(s)
}

fn fixture(name: &str) -> Result<String, String> {
    let mut s = Session::new(registry());
    let src = match name {
        "four-bar" => fixtures::FOUR_BAR,
        "two-plane" => fixtures::TWO_PLANE,
        "pendulum" => fixtures::PENDULUM,
        "nested" => fixtures::NESTED,
        "cross" => fixtures::CROSS,
        "globe" => fixtures::GLOBE,
        _ => return Err(format!("no fixture {name}")),
    };
    fixtures::run_forms(&mut s, Origin::User, src).map_err(|e| e.to_string())?;
    Ok(s.doc.print())
}

fn cli_query(s: &Session, op: &str, args: &str) -> Json {
    match read_all(args) {
        Ok(items) => s.peek(Origin::Agent, op, &items).unwrap_or_else(|e| json!({"error": e.to_string()})),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn json_to_sexp(v: &Json) -> Sexp {
    match v {
        Json::Null => Sexp::sym("false"),
        Json::Bool(b) => Sexp::sym(if *b { "true" } else { "false" }),
        Json::Number(n) => Sexp::Num(n.as_f64().unwrap_or(f64::NAN)),
        Json::String(s) => Sexp::Str(s.clone()),
        Json::Array(a) => Sexp::List(a.iter().map(json_to_sexp).collect()),
        Json::Object(o) => Sexp::List(o.iter().map(|(k, v)| Sexp::List(vec![Sexp::sym(k), json_to_sexp(v)])).collect()),
    }
}

/// `{op, args: [json], kwargs: {k: json}}` -> registry op name + argument items. No Lisp involved.
fn parse_call(c: &Json) -> Result<(String, Vec<Sexp>), String> {
    let op = c["op"].as_str().ok_or("call: `op` is required")?.to_owned();
    let mut items: Vec<Sexp> = c["args"].as_array().map(|a| a.iter().map(json_to_sexp).collect()).unwrap_or_default();
    if let Some(kw) = c["kwargs"].as_object() {
        for (k, v) in kw {
            items.push(Sexp::sym(&format!("#:{k}")));
            items.push(json_to_sexp(v));
        }
    }
    Ok((op, items))
}

fn query(s: &Session, c: &Json) -> Json {
    match parse_call(c) {
        Ok((op, items)) => s.peek(Origin::Agent, &op, &items).unwrap_or_else(|e| json!({"error": e.to_string()})),
        Err(e) => json!({"error": e}),
    }
}

fn tool_list() -> Json {
    let call = json!({"type": "object", "properties": {"op": {"type": "string"}, "args": {"type": "array", "description": "positional args (JSON); node refs are names or ids"}, "kwargs": {"type": "object", "description": "keyword args, e.g. {\"samples\": 60}"}}, "required": ["op"]});
    json!([
        {"name": "ops", "description": "The operation catalog: every edit and query op with its signature.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "scene", "description": "The current scene as canonical s-expression text (data-only; also valid Steel).", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "open", "description": "Replace the scene with canonical text, or a fixture name (four-bar, two-plane, pendulum, nested, cross, globe).", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}},
        {"name": "query", "description": "Run a question-shaped query op ({op, args, kwargs}): check, trace, grashof, range-of-motion, rollout, verify-trace, synthesize. Returns the envelope: evaluator, result, assumed, nogoods, warnings, provenance.", "inputSchema": call},
        {"name": "call", "description": "Invoke one registry op directly ({op, args, kwargs, dry_run?}) as one undo step. dry_run applies to a copy and reports the resulting check. No Lisp is involved.", "inputSchema": {"type": "object", "properties": {"op": {"type": "string"}, "args": {"type": "array"}, "kwargs": {"type": "object"}, "dry_run": {"type": "boolean"}}, "required": ["op"]}},
        {"name": "batch", "description": "A list of calls ({op, args, kwargs}) committed as ONE undo step, or not at all.", "inputSchema": {"type": "object", "properties": {"calls": {"type": "array", "items": call}, "dry_run": {"type": "boolean"}}, "required": ["calls"]}},
        {"name": "run-script", "description": "Run a user-authored library function (Lisp, saved in the document) by name with JSON args, as one undo step.", "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}, "args": {"type": "array"}, "dry_run": {"type": "boolean"}}, "required": ["name"]}}
    ])
}

fn apply_calls(s: &mut Session, calls: &[Json], dry: bool) -> Result<Json, String> {
    let parsed: Vec<(String, Vec<Sexp>)> = calls.iter().map(parse_call).collect::<Result<_, _>>()?;
    let mut target;
    let sess: &mut Session = if dry {
        target = Session::new(s.reg.clone());
        target.doc = s.doc.clone();
        &mut target
    } else {
        s
    };
    let before = sess.undo.len();
    let results = sess.run(Origin::Agent, |r| parsed.iter().map(|(op, items)| r.call(op, items)).collect::<Result<Vec<_>, _>>()).map_err(|e| e.to_string())?;
    let steps = sess.undo.len() - before;
    if dry {
        Ok(json!({"results": results, "would_commit": steps, "check": query(sess, &json!({"op": "check"}))["result"]}))
    } else {
        Ok(json!({"results": results, "undo_steps": steps, "scene_hash": sess.doc.hash(), "journal": sess.journal.last()}))
    }
}

fn call_tool(s: &mut Session, lisp: &mut Lisp, name: &str, a: &Json) -> Result<Json, String> {
    let dry = a["dry_run"].as_bool().unwrap_or(false);
    match name {
        "ops" => Ok(s.reg.catalog()),
        "scene" => Ok(json!(s.doc.print())),
        "open" => {
            let t = a["text"].as_str().unwrap_or_default();
            let text = if t.starts_with('(') { t.to_owned() } else { fixture(t)? };
            let d = Document::read(&text).map_err(|e| e.to_string())?;
            lisp.load_library(&d)?;
            s.replace(d);
            Ok(json!({"scene_hash": s.doc.hash(), "nodes": s.doc.nodes.len(), "library": s.doc.library.len()}))
        }
        "query" => Ok(query(s, a)),
        "call" => apply_calls(s, std::slice::from_ref(a), dry),
        "batch" => apply_calls(s, a["calls"].as_array().ok_or("batch: `calls` array required")?, dry),
        "run-script" => {
            let n = a["name"].as_str().ok_or("run-script: `name` required")?;
            if !s.doc.library.iter().any(|f| gradiance_doc::model::library_name(f).as_deref() == Some(n)) {
                return Err(format!("no library function {n}"));
            }
            let mut items = vec![Sexp::sym(n)];
            items.extend(a["args"].as_array().map(|x| x.iter().map(json_to_sexp).collect::<Vec<_>>()).unwrap_or_default());
            let src = Sexp::List(items).to_string();
            if dry {
                let mut copy = Session::new(s.reg.clone());
                copy.doc = s.doc.clone();
                let v = lisp.eval(&mut copy, Origin::Agent, &src)?;
                Ok(json!({"value": v, "would_commit": copy.undo.len(), "check": query(&copy, &json!({"op": "check"}))["result"]}))
            } else {
                let v = lisp.eval(s, Origin::Agent, &src)?;
                Ok(json!({"value": v, "scene_hash": s.doc.hash(), "journal": s.journal.last()}))
            }
        }
        _ => Err(format!("unknown tool {name}")),
    }
}

fn mcp() {
    let mut s = Session::new(registry());
    let mut lisp = Lisp::new(registry());
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(req) = serde_json::from_str::<Json>(&line) else { continue };
        let id = req.get("id").cloned();
        let method = req["method"].as_str().unwrap_or_default();
        let result = match method {
            "initialize" => Ok(json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "gradiance-spike", "version": "0.0.1"}})),
            "tools/list" => Ok(json!({"tools": tool_list()})),
            "tools/call" => {
                let p = &req["params"];
                match call_tool(&mut s, &mut lisp, p["name"].as_str().unwrap_or_default(), &p["arguments"]) {
                    Ok(v) => Ok(json!({"content": [{"type": "text", "text": serde_json::to_string(&v).unwrap_or_default()}], "structuredContent": if v.is_object() { v.clone() } else { json!({"value": v}) }})),
                    Err(e) => Ok(json!({"content": [{"type": "text", "text": e}], "isError": true})),
                }
            }
            "notifications/initialized" => continue,
            _ => Err(json!({"code": -32601, "message": format!("no method {method}")})),
        };
        let Some(id) = id else { continue };
        let msg = match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
        };
        let _ = writeln!(out, "{msg}");
        let _ = out.flush();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let a = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    let r: Result<String, String> = match a(1) {
        "ops" => Ok(serde_json::to_string_pretty(&registry().catalog()).unwrap_or_default()),
        "fixture" => fixture(a(2)),
        "check" => load(a(2)).map(|s| serde_json::to_string_pretty(&cli_query(&s, "check", "")).unwrap_or_default()),
        "query" => load(a(2)).map(|s| serde_json::to_string_pretty(&cli_query(&s, a(3), &args[4.min(args.len())..].join(" "))).unwrap_or_default()),
        "eval" => load(a(2)).and_then(|mut s| {
            let mut l = Lisp::new(registry());
            let v = l.eval(&mut s, Origin::User, &args[3.min(args.len())..].join(" "))?;
            Ok(format!("; => {v}\n{}", s.doc.print()))
        }),
        "mcp" => {
            mcp();
            Ok(String::new())
        }
        _ => Err("usage: gx ops | fixture NAME | check SCENE | query SCENE OP [ARGS] | eval SCENE LISP | mcp".into()),
    };
    match r {
        Ok(t) => println!("{t}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}
