//! One operation registry (DR-9): every surface (tool, Lisp, MCP, CLI) calls
//! `Run::call(op, args)`. Edit ops mutate the run's staged document; the run
//! commits as one undo step. Each edit call is journaled as the Lisp form
//! that reproduces it, which is what makes the "four ways, equal result"
//! criterion testable: replay the journal through any surface.
//!
//! SPIKE DECISION (exposed): a run *sees its own writes* (staged document).
//! The old app's rule 3 ("one snapshot per run", reads see pre-run state)
//! cannot hold when a script builds a graph — `(bar (point 0 0) (point 1 0))`
//! needs the ids it just made.

use crate::defaults;
use crate::model::{Document, NodeId, Origin, as_ref, refv, v2};
use crate::sexpr::Sexp;
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, thiserror::Error)]
pub enum OpError {
    #[error("unknown op `{0}`")]
    Unknown(String),
    #[error("{op}: {msg}")]
    Bad { op: String, msg: String },
}

fn bad(op: &str, msg: impl Into<String>) -> OpError {
    OpError::Bad { op: op.into(), msg: msg.into() }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum OpKind {
    Edit,
    Query,
}

/// Positional args then `#:key value` pairs.
#[derive(Clone, Debug, Default)]
pub struct Args {
    pub pos: Vec<Sexp>,
    pub kw: BTreeMap<String, Sexp>,
}

impl Args {
    pub fn parse(items: &[Sexp]) -> Args {
        let mut a = Args::default();
        let mut i = 0;
        while i < items.len() {
            if let Some(k) = items[i].as_sym().and_then(|s| s.strip_prefix("#:")) {
                if let Some(v) = items.get(i + 1) {
                    a.kw.insert(k.to_owned(), v.clone());
                }
                i += 2;
            } else {
                a.pos.push(items[i].clone());
                i += 1;
            }
        }
        a
    }
    pub fn to_items(&self) -> Vec<Sexp> {
        let mut v = self.pos.clone();
        for (k, x) in &self.kw {
            v.push(Sexp::sym(&format!("#:{k}")));
            v.push(x.clone());
        }
        v
    }
    pub fn num(&self, i: usize) -> Option<f64> {
        self.pos.get(i).and_then(crate::model::as_number)
    }
    pub fn kw_num(&self, k: &str) -> Option<f64> {
        self.kw.get(k).and_then(crate::model::as_number)
    }
}

pub struct OpCtx<'a> {
    pub op: &'a str,
    pub doc: &'a mut Document,
    pub args: Args,
    pub origin: Origin,
}

impl OpCtx<'_> {
    /// A node reference: id number, `(ref n)`, or a name.
    pub fn node(&self, s: &Sexp) -> Result<NodeId, OpError> {
        let id = match s {
            Sexp::Num(n) => Some(*n as NodeId),
            Sexp::Sym(n) | Sexp::Str(n) => self.doc.find(n),
            other => as_ref(other),
        };
        id.filter(|i| self.doc.nodes.contains_key(i)).ok_or_else(|| bad(self.op, format!("no node {s}")))
    }
    pub fn pos_node(&self, i: usize) -> Result<NodeId, OpError> {
        let s = self.args.pos.get(i).ok_or_else(|| bad(self.op, format!("missing argument {i}")))?;
        self.node(s)
    }
    pub fn kw_node(&self, k: &str) -> Result<Option<NodeId>, OpError> {
        self.args.kw.get(k).map(|s| self.node(s)).transpose()
    }
    pub fn err(&self, m: impl Into<String>) -> OpError {
        bad(self.op, m)
    }
}

pub type Handler = Arc<dyn Fn(&mut OpCtx) -> Result<Json, OpError> + Send + Sync>;

#[derive(Clone)]
pub struct OpSpec {
    pub name: &'static str,
    pub kind: OpKind,
    pub summary: &'static str,
    /// Lisp-ish signature, e.g. `(bar a b #:length m)`.
    pub sig: &'static str,
    pub handler: Handler,
}

#[derive(Clone, Default)]
pub struct Registry {
    pub ops: BTreeMap<&'static str, OpSpec>,
}

impl Registry {
    pub fn add(&mut self, name: &'static str, kind: OpKind, sig: &'static str, summary: &'static str, f: impl Fn(&mut OpCtx) -> Result<Json, OpError> + Send + Sync + 'static) {
        self.ops.insert(name, OpSpec { name, kind, summary, sig, handler: Arc::new(f) });
    }
    pub fn catalog(&self) -> Json {
        Json::Array(self.ops.values().map(|o| json!({"name": o.name, "kind": o.kind, "sig": o.sig, "summary": o.summary})).collect())
    }
}

/// One run: a staged copy of the document plus the journal of edit forms.
pub struct Run<'a> {
    pub staged: Document,
    pub origin: Origin,
    pub reg: &'a Registry,
    pub journal: Vec<Sexp>,
}

impl Run<'_> {
    pub fn call(&mut self, op: &str, items: &[Sexp]) -> Result<Json, OpError> {
        let spec = self.reg.ops.get(op).ok_or_else(|| OpError::Unknown(op.into()))?;
        let args = Args::parse(items);
        let mut ctx = OpCtx { op: spec.name, doc: &mut self.staged, args, origin: self.origin.clone() };
        let out = (spec.handler)(&mut ctx)?;
        if spec.kind == OpKind::Edit {
            let mut form = vec![Sexp::sym(op)];
            form.extend(items.iter().cloned());
            self.journal.push(Sexp::List(form));
        }
        Ok(out)
    }
}

/// Undo by snapshot (SolidCraft's model): each commit keeps the old `Arc`.
pub struct Session {
    pub doc: Arc<Document>,
    pub undo: Vec<Arc<Document>>,
    pub redo: Vec<Arc<Document>>,
    pub reg: Arc<Registry>,
    /// Every committed run as Lisp text, oldest first.
    pub journal: Vec<String>,
}

impl Session {
    pub fn new(reg: Arc<Registry>) -> Self {
        Session { doc: Arc::new(Document::new()), undo: vec![], redo: vec![], reg, journal: vec![] }
    }

    /// Run `f` against a staged copy; commit all of it as one undo step, or none.
    pub fn run<T>(&mut self, origin: Origin, f: impl FnOnce(&mut Run) -> Result<T, OpError>) -> Result<T, OpError> {
        let reg = self.reg.clone();
        let mut run = Run { staged: (*self.doc).clone(), origin, reg: &reg, journal: vec![] };
        let out = f(&mut run)?;
        if run.staged != *self.doc {
            self.undo.push(self.doc.clone());
            self.redo.clear();
            self.doc = Arc::new(run.staged);
            self.journal.push(run.journal.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(" "));
        }
        Ok(out)
    }

    pub fn call(&mut self, origin: Origin, op: &str, items: &[Sexp]) -> Result<Json, OpError> {
        self.run(origin, |r| r.call(op, items))
    }

    /// Evaluate without committing (dry run / previews / queries).
    pub fn peek(&self, origin: Origin, op: &str, items: &[Sexp]) -> Result<Json, OpError> {
        let mut run = Run { staged: (*self.doc).clone(), origin, reg: &self.reg, journal: vec![] };
        run.call(op, items)
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.doc, prev));
            true
        } else {
            false
        }
    }
    pub fn redo(&mut self) -> bool {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.doc, next));
            true
        } else {
            false
        }
    }
    /// Commit a document a run produced elsewhere (the Lisp VM's staged copy).
    pub fn commit(&mut self, doc: Document, journal: Vec<Sexp>) {
        if doc != *self.doc {
            self.undo.push(self.doc.clone());
            self.redo.clear();
            self.doc = Arc::new(doc);
            self.journal.push(journal.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(" "));
        }
    }

    /// Replace the document wholesale (open file); one undo step.
    pub fn replace(&mut self, doc: Document) {
        self.undo.push(std::mem::replace(&mut self.doc, Arc::new(doc)));
    }
}

fn props_from_kw(a: &Args, keys: &[&'static str]) -> Vec<(&'static str, Sexp)> {
    keys.iter().filter_map(|k| a.kw.get(*k).map(|v| (*k, v.clone()))).collect()
}

fn add_with(ctx: &mut OpCtx, kind: &str, mut props: Vec<(&str, Sexp)>, inferred: Vec<(&str, Sexp, &str)>) -> NodeId {
    if let Some(name) = ctx.args.kw.get("name").cloned() {
        props.push(("name", name));
    }
    let id = ctx.doc.add(kind, props, ctx.origin.clone());
    for (k, v, rule) in inferred {
        let _ = ctx.doc.set(id, k, v, Origin::Infer(rule.into()));
    }
    id
}

fn point_xy(doc: &Document, id: NodeId) -> Option<[f64; 2]> {
    doc.nodes.get(&id)?.v2("at")
}

/// The core edit vocabulary. Query ops live in `gradiance-engine`.
pub fn core_registry() -> Registry {
    let mut r = Registry::default();
    r.add("plane", OpKind::Edit, "(plane #:name s #:origin (v x y z) #:normal (v x y z) #:xaxis (v x y z) #:parent plane-or-body #:motion fixed|dynamic #:mass kg #:inertia (v ix iy iz) #:joint fixed|hinge #:axis (v x y z) #:pivot (v x y z) #:spin rad/s)", "A frame: a plane bodies are held on. It is a body of the one world (S-11): fixed (default) or dynamic; `#:parent` hangs it on another frame or on a body (fixed joint, or a hinge about `#:axis` through `#:pivot`).", |c| {
        let mut p = props_from_kw(&c.args, &["origin", "normal", "xaxis", "attach", "motion", "mass", "inertia", "joint", "axis", "pivot", "spin"]);
        if let Some(par) = c.kw_node("parent")? {
            p.push(("parent", refv(par)));
        }
        Ok(json!(add_with(c, "plane", p, vec![])))
    });
    r.add("sphere-frame", OpKind::Edit, "(sphere-frame name #:center (v x y z) #:radius m #:normal (v) #:xaxis (v) #:parent plane-or-body #:motion fixed|dynamic #:mass kg #:inertia (v) #:joint fixed|hinge #:axis (v) #:pivot (v) #:spin rad/s)", "A spherical frame: bodies placed on it are held by a spherical joint to its centre. Its layers are radial shells (band = outward radial offset from the surface). Also adds a default shell layer `<name>.shell` [0, 0.02].", |c| {
        let name = c.args.pos.first().cloned().or_else(|| c.args.kw.get("name").cloned()).ok_or_else(|| c.err("needs a name"))?;
        let radius = c.args.kw_num("radius").ok_or_else(|| c.err("needs #:radius"))?;
        let mut p = props_from_kw(&c.args, &["normal", "xaxis", "motion", "mass", "inertia", "joint", "axis", "pivot", "spin"]);
        p.push(("origin", c.args.kw.get("center").cloned().unwrap_or_else(|| crate::model::v3(0.0, 0.0, 0.0))));
        p.push(("shape", Sexp::sym("sphere")));
        p.push(("radius", Sexp::Num(radius)));
        let nm = match &name { Sexp::Sym(s) | Sexp::Str(s) => s.clone(), o => o.to_string() };
        p.push(("name", name));
        if let Some(par) = c.kw_node("parent")? {
            p.push(("parent", refv(par)));
        }
        let id = c.doc.add("plane", p, c.origin.clone());
        c.doc.add("layer", vec![("name", Sexp::Str(format!("{nm}.shell"))), ("plane", refv(id)), ("near", Sexp::Num(0.0)), ("far", Sexp::Num(0.02))], c.origin.clone());
        Ok(json!(id))
    });
    r.add("spring", OpKind::Edit, "(spring a b #:at-a (v x y z) #:at-b (v x y z) #:rest m #:k N/m #:damping Ns/m)", "A linear spring between two bodies (or `ground`), anchored at world points (default: body centres), lowered as an explicit force each step (rapier's SpringJoint is dissipative, S-10). Rest length defaults to the authored anchor distance.", |c| {
        let end = |c: &OpCtx, i: usize| -> Result<Sexp, OpError> {
            match c.args.pos.get(i) {
                Some(Sexp::Sym(s)) if s == "ground" => Ok(Sexp::sym("ground")),
                Some(_) => Ok(refv(c.pos_node(i)?)),
                None => Err(c.err("needs two ends")),
            }
        };
        let (a, b) = (end(c, 0)?, end(c, 1)?);
        let mut p = vec![("a", a), ("b", b)];
        p.extend(props_from_kw(&c.args, &["at-a", "at-b", "rest", "k", "damping"]));
        Ok(json!(add_with(c, "spring", p, vec![])))
    });
    r.add("layer", OpKind::Edit, "(layer #:name s #:plane p #:near m #:far m)", "A named depth slab on a plane family. Depth is collision layer.", |c| {
        let plane = c.kw_node("plane")?.ok_or_else(|| c.err("needs #:plane"))?;
        let mut p = props_from_kw(&c.args, &["near", "far"]);
        p.push(("plane", refv(plane)));
        Ok(json!(add_with(c, "layer", p, vec![])))
    });
    r.add("point", OpKind::Edit, "(point x y #:ground #t #:plane p)", "A skeleton point (a pin). Ground points are fixed.", |c| {
        let (x, y) = (c.args.num(0).ok_or_else(|| c.err("x"))?, c.args.num(1).ok_or_else(|| c.err("y"))?);
        let mut p = vec![("at", v2(x, y))];
        p.extend(props_from_kw(&c.args, &["ground"]));
        let plane = match c.kw_node("plane")? {
            Some(pl) => pl,
            None => c.doc.of_kind("plane").next().map(|n| n.id).ok_or_else(|| c.err("no plane"))?,
        };
        p.push(("plane", refv(plane)));
        Ok(json!(add_with(c, "point", p, vec![])))
    });
    r.add("bar", OpKind::Edit, "(bar a b #:length m)", "A rigid bar between two points. Length defaults to their distance (an inferred premise).", |c| {
        let (a, b) = (c.pos_node(0)?, c.pos_node(1)?);
        let mut inferred = vec![];
        let mut p = vec![("a", refv(a)), ("b", refv(b))];
        match c.args.kw.get("length") {
            Some(l) => p.push(("length", l.clone())),
            None => {
                let (pa, pb) = (point_xy(c.doc, a).ok_or_else(|| c.err("a is not a point"))?, point_xy(c.doc, b).ok_or_else(|| c.err("b is not a point"))?);
                let len = ((pa[0] - pb[0]).powi(2) + (pa[1] - pb[1]).powi(2)).sqrt();
                inferred.push(("length", Sexp::Num((len * 1e9).round() / 1e9), "length-from-drawing"));
            }
        }
        Ok(json!(add_with(c, "bar", p, inferred)))
    });
    r.add("slide", OpKind::Edit, "(slide p #:through (v x y) #:dir (v dx dy))", "Constrain a point to a ground line (a slider).", |c| {
        let pt = c.pos_node(0)?;
        let at = point_xy(c.doc, pt).ok_or_else(|| c.err("not a point"))?;
        let mut p = vec![("point", refv(pt))];
        p.push(("through", c.args.kw.get("through").cloned().unwrap_or_else(|| v2(at[0], at[1]))));
        p.push(("dir", c.args.kw.get("dir").cloned().unwrap_or_else(|| v2(1.0, 0.0))));
        Ok(json!(add_with(c, "slide", p, vec![])))
    });
    r.add("driver", OpKind::Edit, "(driver bar #:speed rad/s)", "Make a bar with one ground end a crank (the mechanism's input coordinate).", |c| {
        let bar = c.pos_node(0)?;
        let mut p = vec![("bar", refv(bar))];
        p.extend(props_from_kw(&c.args, &["speed"]));
        Ok(json!(add_with(c, "driver", p, vec![])))
    });
    r.add("body", OpKind::Edit, "(body #:layer l | #:plane p #:shape (box w h)|(circle r)|(capsule len r) #:at (v u v) #:world (v x y z) #:angle a #:vel (v u v) #:density d #:motion static|dynamic #:freedom planar|free)", "A body: its profile extruded over its layer's band at its true depth. `#:plane` takes the plane's first layer. On a sphere frame `#:at` is (lon lat) in radians, or `#:world` a point projected onto the sphere.", |c| {
        let found = c.kw_node("plane")?.and_then(|pl| c.doc.of_kind("layer").find(|l| l.refr("plane") == Some(pl)).map(|l| l.id));
        let layer = match (c.kw_node("layer")?, c.kw_node("plane")?) {
            (Some(l), _) => l,
            (None, Some(pl)) => match found {
                Some(l) => l,
                None => c.doc.add("layer", vec![("plane", refv(pl)), ("near", Sexp::Num(0.0)), ("far", Sexp::Num(0.02))], Origin::Infer("default-layer".into())),
            },
            (None, None) => c.doc.of_kind("layer").next().map(|n| n.id).ok_or_else(|| c.err("no layer"))?,
        };
        let mut p = vec![("layer", refv(layer))];
        p.extend(props_from_kw(&c.args, &["shape", "at", "angle", "density", "friction", "restitution", "motion", "freedom", "near", "far", "world", "vel"]));
        if !c.args.kw.contains_key("shape") {
            return Err(c.err("needs #:shape"));
        }
        Ok(json!(add_with(c, "body", p, vec![])))
    });
    r.add("joint", OpKind::Edit, "(joint a b #:kind hinge|weld|spherical|slider #:at (v x y z) #:motor rad/s #:axis (v x y z))", "Relate two bodies (`ground` for the world).", |c| {
        let a = match c.args.pos.first() {
            Some(Sexp::Sym(s)) if s == "ground" => Sexp::sym("ground"),
            Some(_) => refv(c.pos_node(0)?),
            None => return Err(c.err("needs a")),
        };
        let b = c.pos_node(1)?;
        let mut p = vec![("a", a), ("b", refv(b))];
        p.extend(props_from_kw(&c.args, &["kind", "at", "motor", "axis", "limits"]));
        Ok(json!(add_with(c, "joint", p, vec![])))
    });
    r.add("defaults", OpKind::Edit, "(defaults #:body.density 700 ...)", "The scene's one printed defaults node: overrides built-in default rules.", |c| {
        let existing = c.doc.of_kind("defaults").next().map(|n| n.id);
        let id = match existing {
            Some(id) => id,
            None => c.doc.add("defaults", vec![], c.origin.clone()),
        };
        for (k, v) in c.args.kw.clone() {
            c.doc.set(id, &k, v, c.origin.clone()).map_err(|e| c.err(e.to_string()))?;
        }
        Ok(json!(id))
    });
    r.add("param", OpKind::Edit, "(param name value-or-(range lo hi nominal))", "A named parameter; a range plays its nominal value.", |c| {
        let v = c.args.pos.get(1).cloned().ok_or_else(|| c.err("value"))?;
        let name = c.args.pos.first().cloned().ok_or_else(|| c.err("name"))?;
        Ok(json!(c.doc.add("param", vec![("name", name), ("value", v)], c.origin.clone())))
    });
    r.add("set", OpKind::Edit, "(set node key value)", "State a property (origin = the caller).", |c| {
        let id = c.pos_node(0)?;
        let key = c.args.pos.get(1).and_then(Sexp::as_sym).ok_or_else(|| c.err("key"))?.to_owned();
        let v = c.args.pos.get(2).cloned().ok_or_else(|| c.err("value"))?;
        c.doc.set(id, &key, v, c.origin.clone()).map_err(|e| c.err(e.to_string()))?;
        Ok(json!(id))
    });
    r.add("retract", OpKind::Edit, "(retract node key)", "Drop a stated value; it falls back to its next source (a default rule).", |c| {
        let id = c.pos_node(0)?;
        let key = c.args.pos.get(1).and_then(Sexp::as_sym).ok_or_else(|| c.err("key"))?.to_owned();
        let old = c.doc.unset(id, &key).map_err(|e| c.err(e.to_string()))?;
        let now = defaults::resolve(c.doc, id, &key);
        Ok(json!({"was": old.map(|p| p.v.to_string()), "now": now.map(|(v, s)| format!("{v} by {}", s.label()))}))
    });
    r.add("delete", OpKind::Edit, "(delete node)", "Remove a node and everything that references it.", |c| {
        let id = c.pos_node(0)?;
        Ok(json!(c.doc.remove(id)))
    });
    r.add("move-point", OpKind::Edit, "(move-point p x y)", "Move a skeleton point's authored (t = 0) position. Bar lengths are kept: this is a pose edit.", |c| {
        let id = c.pos_node(0)?;
        let (x, y) = (c.args.num(1).ok_or_else(|| c.err("x"))?, c.args.num(2).ok_or_else(|| c.err("y"))?);
        c.doc.set(id, "at", v2(x, y), c.origin.clone()).map_err(|e| c.err(e.to_string()))?;
        Ok(json!(id))
    });
    r
}
