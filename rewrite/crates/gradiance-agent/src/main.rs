//! `gx`: the CLI and MCP surface. Same registry, same session type as the UI.
//!
//!   gx ops                                  catalog (generated from the registry)
//!   gx fixture four-bar|two-plane|pendulum  print a fixture scene (canonical text)
//!   gx check  <scene.gx>                    the `check` envelope
//!   gx query  <scene.gx> <op> [lisp args]   any query op, e.g. `trace P #:samples 60`
//!   gx eval   <scene.gx> <lisp>             run Lisp, print the new canonical scene
//!   gx mcp                                  MCP server on stdio (JSON-RPC, one line per message)

use gradiance_doc::sexpr::read_all;
use gradiance_doc::{Document, Origin, Session};
use gradiance_engine::{fixtures, registry};
use gradiance_lisp::Lisp;
use serde_json::{Value as Json, json};
use std::io::{BufRead, Write};

fn load(path: &str) -> Result<Session, String> {
    let mut s = Session::new(registry());
    let text = match path {
        "four-bar" | "two-plane" | "pendulum" => fixture(path)?,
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
        _ => return Err(format!("no fixture {name}")),
    };
    fixtures::run_forms(&mut s, Origin::User, src).map_err(|e| e.to_string())?;
    Ok(s.doc.print())
}

fn query(s: &Session, op: &str, args: &str) -> Json {
    match read_all(args) {
        Ok(items) => s.peek(Origin::Agent, op, &items).unwrap_or_else(|e| json!({"error": e.to_string()})),
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn tool_list() -> Json {
    json!([
        {"name": "ops", "description": "The operation catalog: every edit and query op with its Lisp signature.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "scene", "description": "The current scene as canonical s-expression text (data-only; also valid Steel).", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "open", "description": "Replace the scene with canonical text, or a fixture name (four-bar, two-plane, pendulum).", "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}},
        {"name": "query", "description": "Run a question-shaped query op (check, trace, grashof, range-of-motion, rollout, verify-trace, synthesize). Returns the DR-19 envelope: evaluator, result, assumed, nogoods, warnings, provenance.", "inputSchema": {"type": "object", "properties": {"op": {"type": "string"}, "args": {"type": "string", "description": "Lisp argument text, e.g. `P #:samples 60`"}}, "required": ["op"]}},
        {"name": "execute", "description": "Run a Lisp script as one undo step (every verb is a registry op). dry_run evaluates on a copy and reports the resulting check.", "inputSchema": {"type": "object", "properties": {"lisp": {"type": "string"}, "dry_run": {"type": "boolean"}}, "required": ["lisp"]}}
    ])
}

fn call_tool(s: &mut Session, lisp: &mut Lisp, name: &str, a: &Json) -> Result<Json, String> {
    match name {
        "ops" => Ok(s.reg.catalog()),
        "scene" => Ok(json!(s.doc.print())),
        "open" => {
            let t = a["text"].as_str().unwrap_or_default();
            let text = if t.starts_with('(') { t.to_owned() } else { fixture(t)? };
            let d = Document::read(&text).map_err(|e| e.to_string())?;
            s.replace(d);
            Ok(json!({"scene_hash": s.doc.hash(), "nodes": s.doc.nodes.len()}))
        }
        "query" => Ok(query(s, a["op"].as_str().unwrap_or("check"), a["args"].as_str().unwrap_or(""))),
        "execute" => {
            let src = a["lisp"].as_str().unwrap_or_default();
            if a["dry_run"].as_bool().unwrap_or(false) {
                let mut copy = Session::new(s.reg.clone());
                copy.doc = s.doc.clone();
                let v = lisp.eval(&mut copy, Origin::Agent, src)?;
                Ok(json!({"value": v, "would_commit": copy.undo.len(), "check": query(&copy, "check", "")["result"]}))
            } else {
                let v = lisp.eval(s, Origin::Agent, src)?;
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
        "check" => load(a(2)).map(|s| serde_json::to_string_pretty(&query(&s, "check", "")).unwrap_or_default()),
        "query" => load(a(2)).map(|s| serde_json::to_string_pretty(&query(&s, a(3), &args[4.min(args.len())..].join(" "))).unwrap_or_default()),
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
