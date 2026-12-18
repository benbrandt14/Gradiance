//! Premises (DR-14): every value a consumer reads is either stated (with an
//! origin) or defaulted by a named rule. Defaulted values are *absent* from
//! the document, so retracting a stated value falls back to the rule.

use crate::model::{Document, NodeId, Origin};
use crate::sexpr::Sexp;

/// A built-in default rule: (node kind, key, rule name, value, why).
pub struct Rule {
    pub kind: &'static str,
    pub key: &'static str,
    pub rule: &'static str,
    pub value: fn() -> Sexp,
    pub why: &'static str,
}

pub const RULES: &[Rule] = &[
    Rule { kind: "body", key: "density", rule: "default:density", value: || Sexp::Num(1000.0), why: "water-like 1000 kg/m3 times true volume" },
    Rule { kind: "body", key: "friction", rule: "default:friction", value: || Sexp::Num(0.5), why: "Algodoo-ish 0.5" },
    Rule { kind: "body", key: "restitution", rule: "default:restitution", value: || Sexp::Num(0.0), why: "mechanisms are inelastic unless stated" },
    Rule { kind: "body", key: "motion", rule: "default:motion", value: || Sexp::sym("dynamic"), why: "drawn bodies move" },
    Rule { kind: "body", key: "freedom", rule: "default:planar", value: || Sexp::sym("planar"), why: "a body keeps its plane's 3 DOF until released" },
    Rule { kind: "joint", key: "kind", rule: "default:joint-kind", value: || Sexp::sym("hinge"), why: "click on an overlap pins" },
    Rule { kind: "joint", key: "axis", rule: "default:joint-axis", value: || Sexp::sym("plane-normal"), why: "a hinge turns about its plane's normal" },
    Rule { kind: "driver", key: "speed", rule: "default:driver-speed", value: || Sexp::Num(std::f64::consts::TAU), why: "1 rev/s" },
    Rule { kind: "world", key: "gravity", rule: "default:gravity", value: || crate::model::v3(0.0, -9.81, 0.0), why: "one world vector; tilted planes feel the in-plane part" },
    Rule { kind: "world", key: "step", rule: "default:step", value: || Sexp::Num(1.0 / 120.0), why: "120 Hz fixed step (DR-3)" },
];

/// Where a read value came from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Stated(Origin),
    /// A `defaults` node in the scene overrode the built-in rule.
    SceneDefault(NodeId),
    Rule(&'static str),
}

impl Source {
    pub fn label(&self) -> String {
        match self {
            Source::Stated(o) => o.to_sexp().to_string(),
            Source::SceneDefault(id) => format!("defaults#{id}"),
            Source::Rule(r) => (*r).to_owned(),
        }
    }
}

/// Resolve a property: stated → scene `defaults` node → built-in rule.
pub fn resolve(doc: &Document, id: NodeId, key: &str) -> Option<(Sexp, Source)> {
    let node = doc.nodes.get(&id)?;
    if let Some(p) = node.props.get(key) {
        return Some((p.v.clone(), Source::Stated(p.by.clone())));
    }
    resolve_kind(doc, &node.kind, key)
}

pub fn resolve_kind(doc: &Document, kind: &str, key: &str) -> Option<(Sexp, Source)> {
    let dotted = format!("{kind}.{key}");
    for d in doc.of_kind("defaults") {
        if let Some(v) = d.get(&dotted) {
            return Some((v.clone(), Source::SceneDefault(d.id)));
        }
    }
    RULES.iter().find(|r| r.kind == kind && r.key == key).map(|r| ((r.value)(), Source::Rule(r.rule)))
}

pub fn resolve_num(doc: &Document, id: NodeId, key: &str) -> Option<f64> {
    resolve(doc, id, key).and_then(|(v, _)| crate::model::as_number(&v))
}

/// One applied assumption, for receipts and the inspector.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Assumption {
    pub node: NodeId,
    pub name: String,
    pub key: String,
    pub value: String,
    pub source: String,
    pub why: String,
}

/// Every default and inference the document currently leans on.
pub fn assumptions(doc: &Document) -> Vec<Assumption> {
    let mut out = Vec::new();
    for n in doc.nodes.values() {
        for r in RULES.iter().filter(|r| r.kind == n.kind) {
            if !n.props.contains_key(r.key)
                && let Some((v, src)) = resolve(doc, n.id, r.key)
            {
                out.push(Assumption { node: n.id, name: n.name(), key: r.key.into(), value: v.to_string(), source: src.label(), why: r.why.into() });
            }
        }
        for (k, p) in &n.props {
            // Structural keys (names, wiring, frames) are not premises.
            let structural = matches!(k.as_str(), "name" | "plane" | "a" | "b" | "bar" | "point" | "origin" | "normal" | "xaxis" | "from" | "parent");
            if let (false, Origin::Infer(rule) | Origin::Tool(rule)) = (structural, &p.by) {
                out.push(Assumption { node: n.id, name: n.name(), key: k.clone(), value: p.v.to_string(), source: p.by.to_sexp().to_string(), why: format!("set by {rule}") });
            }
        }
    }
    for r in RULES.iter().filter(|r| r.kind == "world") {
        if let Some((v, src)) = resolve_kind(doc, "world", r.key) {
            out.push(Assumption { node: 0, name: "world".into(), key: r.key.into(), value: v.to_string(), source: src.label(), why: r.why.into() });
        }
    }
    out
}
