//! The document: one node graph. Every value is s-expression *data* tagged
//! with its origin (DR-13, DR-14).
//!
//! SPIKE DECISION (exposed): property values are untyped `Sexp` checked by
//! accessors, not typed ports declared by the registry. Cheap to write, and
//! it makes the save trivially data-only — but it means a node kind's schema
//! lives in the op that creates it and the accessors that read it, i.e. in
//! two places. DR-11 principle 1 ("one declaration yields port, widget, docs,
//! form") needs a schema type here before P2.

use crate::sexpr::{Sexp, fmt_num};
use std::collections::BTreeMap;

pub type NodeId = u64;

/// Where a stated value came from. A *defaulted* value has no origin because
/// it is not stored at all: it is recomputed from its rule (see `defaults`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    User,
    Agent,
    Script,
    /// A tool wrote it as a side effect of a gesture (e.g. bar length at draw time).
    Tool(String),
    /// An inference rule decided it (e.g. hinge from a click on an overlap).
    Infer(String),
    Optimizer,
    /// Made by a call to a library function/macro of this name.
    Macro(String),
}

impl Origin {
    pub fn to_sexp(&self) -> Sexp {
        match self {
            Origin::User => Sexp::sym("user"),
            Origin::Agent => Sexp::sym("agent"),
            Origin::Script => Sexp::sym("script"),
            Origin::Optimizer => Sexp::sym("optimizer"),
            Origin::Macro(m) => Sexp::sym(&format!("macro:{m}")),
            Origin::Tool(t) => Sexp::sym(&format!("tool:{t}")),
            Origin::Infer(r) => Sexp::sym(&format!("infer:{r}")),
        }
    }
    pub fn from_sym(s: &str) -> Origin {
        match s {
            "user" => Origin::User,
            "agent" => Origin::Agent,
            "script" => Origin::Script,
            "optimizer" => Origin::Optimizer,
            _ => {
                if let Some(m) = s.strip_prefix("macro:") {
                    Origin::Macro(m.into())
                } else if let Some(t) = s.strip_prefix("tool:") {
                    Origin::Tool(t.into())
                } else if let Some(r) = s.strip_prefix("infer:") {
                    Origin::Infer(r.into())
                } else {
                    Origin::User
                }
            }
        }
    }
    /// Retraction priority (DR-14): lower is retracted first.
    pub fn priority(&self) -> u8 {
        match self {
            Origin::Tool(_) => 1,
            Origin::Infer(_) => 2,
            Origin::Optimizer => 3,
            Origin::Agent => 4,
            Origin::Script | Origin::Macro(_) => 5,
            Origin::User => 6,
        }
    }
    pub fn glyph(&self) -> &'static str {
        match self {
            Origin::User => "you",
            Origin::Agent => "agent",
            Origin::Script | Origin::Macro(_) => "script",
            Origin::Tool(_) => "tool",
            Origin::Infer(_) => "inferred",
            Origin::Optimizer => "optimizer",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prop {
    pub v: Sexp,
    pub by: Origin,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub kind: String,
    pub props: BTreeMap<String, Prop>,
}

impl Node {
    pub fn get(&self, k: &str) -> Option<&Sexp> {
        self.props.get(k).map(|p| &p.v)
    }
    pub fn num(&self, k: &str) -> Option<f64> {
        self.get(k).and_then(as_number)
    }
    pub fn name(&self) -> String {
        match self.get("name") {
            Some(Sexp::Str(s)) => s.clone(),
            Some(Sexp::Sym(s)) => s.clone(),
            _ => format!("{}#{}", self.kind, self.id),
        }
    }
    pub fn refr(&self, k: &str) -> Option<NodeId> {
        self.get(k).and_then(as_ref)
    }
    pub fn v2(&self, k: &str) -> Option<[f64; 2]> {
        let l = self.get(k)?.as_list()?;
        if l.len() == 3 && l[0].as_sym() == Some("v") {
            Some([as_number(&l[1])?, as_number(&l[2])?])
        } else {
            None
        }
    }
    pub fn v3(&self, k: &str) -> Option<[f64; 3]> {
        let l = self.get(k)?.as_list()?;
        if l.len() == 4 && l[0].as_sym() == Some("v") {
            Some([as_number(&l[1])?, as_number(&l[2])?, as_number(&l[3])?])
        } else if l.len() == 3 && l[0].as_sym() == Some("v") {
            Some([as_number(&l[1])?, as_number(&l[2])?, 0.0])
        } else {
            None
        }
    }
    pub fn flag(&self, k: &str) -> bool {
        matches!(self.get(k), Some(Sexp::Sym(s)) if s == "true" || s == "#t")
    }
}

/// Numbers may be bare (SI) or `(qty n unit)`; `(range lo hi nominal)` plays its nominal.
pub fn as_number(s: &Sexp) -> Option<f64> {
    match s {
        Sexp::Num(n) => Some(*n),
        Sexp::List(l) => match l.first()?.as_sym()? {
            "qty" => {
                let n = l.get(1)?.as_num()?;
                let unit = l.get(2).and_then(Sexp::as_sym).unwrap_or("");
                Some(n * unit_scale(unit))
            }
            "range" => as_number(l.get(3).or(l.get(1))?),
            "deg" => Some(l.get(1)?.as_num()?.to_radians()),
            _ => None,
        },
        _ => None,
    }
}

/// SPIKE DECISION (exposed): the document is SI (metres) here, not the
/// kernel's mm as DR-7 proposes — the harvested kernel is not in the spike.
pub fn unit_scale(u: &str) -> f64 {
    match u {
        "mm" => 1e-3,
        "cm" => 1e-2,
        "deg" => std::f64::consts::PI / 180.0,
        "g/cm3" => 1000.0,
        "rpm" => std::f64::consts::TAU / 60.0,
        _ => 1.0,
    }
}

pub fn as_ref(s: &Sexp) -> Option<NodeId> {
    let l = s.as_list()?;
    if l.len() == 2 && l[0].as_sym() == Some("ref") {
        l[1].as_num().map(|n| n as NodeId)
    } else {
        None
    }
}

pub fn refv(id: NodeId) -> Sexp {
    Sexp::List(vec![Sexp::sym("ref"), Sexp::Num(id as f64)])
}
pub fn v2(x: f64, y: f64) -> Sexp {
    Sexp::List(vec![Sexp::sym("v"), Sexp::Num(x), Sexp::Num(y)])
}
pub fn v3(x: f64, y: f64, z: f64) -> Sexp {
    Sexp::List(vec![Sexp::sym("v"), Sexp::Num(x), Sexp::Num(y), Sexp::Num(z)])
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub nodes: BTreeMap<NodeId, Node>,
    /// Never reused (DR-9).
    pub next_id: NodeId,
    /// Ordered Lisp definitions (`define`, `define-syntax`) kept as source
    /// s-expressions. Not nodes: reading never evaluates them.
    pub library: Vec<Sexp>,
}

#[derive(Debug, thiserror::Error)]
pub enum DocError {
    #[error("no node {0}")]
    Missing(String),
    #[error("bad save: {0}")]
    Format(String),
    #[error("{0}")]
    Op(String),
}

impl Document {
    pub fn new() -> Self {
        let mut d = Document { nodes: BTreeMap::new(), next_id: 1, library: vec![] };
        // Every scene starts with the default XY plane and one layer on it.
        let p = d.add("plane", vec![
            ("name", Sexp::Str("xy".into())),
            ("origin", v3(0.0, 0.0, 0.0)),
            ("normal", v3(0.0, 0.0, 1.0)),
            ("xaxis", v3(1.0, 0.0, 0.0)),
        ], Origin::Tool("new-scene".into()));
        d.add("layer", vec![
            ("name", Sexp::Str("front".into())),
            ("plane", refv(p)),
            ("near", Sexp::Num(0.0)),
            ("far", Sexp::Num(0.02)),
        ], Origin::Tool("new-scene".into()));
        d
    }

    pub fn add(&mut self, kind: &str, props: Vec<(&str, Sexp)>, by: Origin) -> NodeId {
        let id = self.next_id;
        self.next_id += 1;
        let props = props.into_iter().map(|(k, v)| (k.to_owned(), Prop { v, by: by.clone() })).collect();
        self.nodes.insert(id, Node { id, kind: kind.into(), props });
        id
    }

    pub fn set(&mut self, id: NodeId, key: &str, v: Sexp, by: Origin) -> Result<(), DocError> {
        let n = self.nodes.get_mut(&id).ok_or_else(|| DocError::Missing(id.to_string()))?;
        n.props.insert(key.into(), Prop { v, by });
        Ok(())
    }

    /// Retract: the value falls back to its next source (a default rule).
    pub fn unset(&mut self, id: NodeId, key: &str) -> Result<Option<Prop>, DocError> {
        let n = self.nodes.get_mut(&id).ok_or_else(|| DocError::Missing(id.to_string()))?;
        Ok(n.props.remove(key))
    }

    /// Removes the node and every node that references it (joints, bars).
    pub fn remove(&mut self, id: NodeId) -> Vec<NodeId> {
        let mut gone = vec![id];
        self.nodes.remove(&id);
        loop {
            let dangling: Vec<NodeId> = self
                .nodes
                .values()
                .filter(|n| n.props.values().any(|p| as_ref(&p.v).is_some_and(|r| !self.nodes.contains_key(&r))))
                .map(|n| n.id)
                .collect();
            if dangling.is_empty() {
                return gone;
            }
            for d in dangling {
                self.nodes.remove(&d);
                gone.push(d);
            }
        }
    }

    pub fn of_kind<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.nodes.values().filter(move |n| n.kind == kind)
    }

    pub fn find(&self, name: &str) -> Option<NodeId> {
        self.nodes.values().find(|n| n.name() == name).map(|n| n.id)
    }

    /// Canonical text (DR-13): nodes in id order, props in key order.
    pub fn print(&self) -> String {
        let mut s = format!("(gradiance 1 (next {})\n", self.next_id);
        for n in self.nodes.values() {
            s.push_str("  ");
            s.push_str(&node_sexp(n).to_string());
            s.push('\n');
        }
        if !self.library.is_empty() {
            s.push_str("  (library\n");
            for f in &self.library {
                s.push_str(&format!("    {f}\n"));
            }
            s.push_str("  )\n");
        }
        s.push_str(")\n");
        s
    }

    /// Add a library form, replacing a same-named entry in place.
    pub fn library_put(&mut self, form: Sexp) {
        let form = canon_bools(form);
        match library_name(&form).and_then(|n| self.library.iter().position(|f| library_name(f).as_deref() == Some(&n))) {
            Some(i) => self.library[i] = form,
            None => self.library.push(form),
        }
    }

    pub fn read(src: &str) -> Result<Document, DocError> {
        let top = crate::sexpr::read(src).map_err(|e| DocError::Format(e.to_string()))?;
        let items = top.as_list().ok_or_else(|| DocError::Format("not a list".into()))?;
        if top.head() != Some("gradiance") {
            return Err(DocError::Format("expected (gradiance 1 ...)".into()));
        }
        let mut doc = Document { nodes: BTreeMap::new(), next_id: 1, library: vec![] };
        for it in &items[2..] {
            match it.head() {
                Some("next") => doc.next_id = it.as_list().and_then(|l| l.get(1)).and_then(Sexp::as_num).unwrap_or(1.0) as u64,
                Some("library") => doc.library = it.as_list().map(|l| l[1..].to_vec()).unwrap_or_default(),
                Some("node") => {
                    let n = node_from_sexp(it)?;
                    doc.next_id = doc.next_id.max(n.id + 1);
                    doc.nodes.insert(n.id, n);
                }
                _ => return Err(DocError::Format(format!("unknown form {it}"))),
            }
        }
        Ok(doc)
    }

    /// Content hash of the canonical print (scene hash in receipts).
    pub fn hash(&self) -> String {
        blake3::hash(self.print().as_bytes()).to_hex()[..16].to_owned()
    }
}

pub fn node_sexp(n: &Node) -> Sexp {
    let mut items = vec![Sexp::sym("node"), Sexp::Num(n.id as f64), Sexp::sym(&n.kind)];
    for (k, p) in &n.props {
        let mut prop = vec![Sexp::sym(k), p.v.clone()];
        if p.by != Origin::User {
            prop.push(Sexp::sym("#:by"));
            prop.push(p.by.to_sexp());
        }
        items.push(Sexp::List(prop));
    }
    Sexp::List(items)
}

fn node_from_sexp(s: &Sexp) -> Result<Node, DocError> {
    let l = s.as_list().ok_or_else(|| DocError::Format("node".into()))?;
    let bad = || DocError::Format(format!("bad node {s}"));
    let id = l.get(1).and_then(Sexp::as_num).ok_or_else(bad)? as NodeId;
    let kind = l.get(2).and_then(Sexp::as_sym).ok_or_else(bad)?.to_owned();
    let mut props = BTreeMap::new();
    for p in &l[3..] {
        let pl = p.as_list().ok_or_else(bad)?;
        let key = pl.first().and_then(Sexp::as_sym).ok_or_else(bad)?;
        let v = pl.get(1).ok_or_else(bad)?.clone();
        let by = match (pl.get(2).and_then(Sexp::as_sym), pl.get(3).and_then(Sexp::as_sym)) {
            (Some("#:by"), Some(o)) => Origin::from_sym(o),
            _ => Origin::User,
        };
        props.insert(key.to_owned(), Prop { v, by });
    }
    Ok(Node { id, kind, props })
}

pub fn fmt_v(x: f64) -> String {
    fmt_num((x * 1e6).round() / 1e6)
}

/// The name a library form defines, if it is a library-worthy definition:
/// a function `define`, a `define-syntax`, or a `define` of a number/string.
pub fn library_name(f: &Sexp) -> Option<String> {
    let l = f.as_list()?;
    match f.head()? {
        "define-syntax" => l.get(1)?.as_sym().map(str::to_owned),
        "define" => match l.get(1)? {
            Sexp::List(h) => h.first()?.as_sym().map(str::to_owned),
            Sexp::Sym(n) if matches!(l.get(2), Some(Sexp::Num(_) | Sexp::Str(_))) => Some(n.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// Steel prints quoted `#t`/`#f` as `true`/`false`; store that one spelling.
fn canon_bools(s: Sexp) -> Sexp {
    match s {
        Sexp::Sym(x) if x == "#t" => Sexp::sym("true"),
        Sexp::Sym(x) if x == "#f" => Sexp::sym("false"),
        Sexp::List(l) => Sexp::List(l.into_iter().map(canon_bools).collect()),
        o => o,
    }
}
