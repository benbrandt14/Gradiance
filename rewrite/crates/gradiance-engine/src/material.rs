//! S-12 item 4: *material* assumptions. `assumptions()` lists every default
//! and inference a document leans on (67 on the made-into-bodies four-bar);
//! most cannot change a given answer. This perturbs each one (numbers +-10 %,
//! enums to their alternative) and keeps those that move the query's headline
//! result beyond a tolerance. The check is `2 * assumptions` re-evaluations
//! of the query, so it is cheap for K and ~100 ms for short rollouts.

use gradiance_doc::defaults::{Assumption, assumptions, resolve, resolve_kind};
use gradiance_doc::model::{Document, NodeId, Origin};
use gradiance_doc::sexpr::Sexp;
use gradiance_kinematics::mech::{self, recognize_four_bar};
use gradiance_sim::{PlanarMode, Sim};
use serde_json::{Value as Json, json};

/// What a query answers, reduced to something comparable.
#[derive(Clone, Debug)]
pub enum Head {
    /// K: traced point path, Grashof class, mobility.
    K { pts: Vec<[f64; 3]>, class: String, dof: i64 },
    /// L: final position of every body after a short rollout.
    L { state: Vec<[f64; 3]> },
    /// The query failed to evaluate.
    Failed,
}

pub const TOL_M: f64 = 1e-3;

pub fn headline_k(doc: &Document) -> Head {
    let lo = crate::skeleton::lower(doc);
    let point = doc.find("P").or_else(|| doc.of_kind("point").last().map(|n| n.id));
    let Some(&i) = point.and_then(|p| lo.index.get(&p)) else {
        return Head::K { pts: vec![], class: String::new(), dof: lo.sys.mobility().dof };
    };
    let t = mech::trace(&lo.sys, i, 90);
    let class = recognize_four_bar(&lo.sys).map(|f| format!("{:?}", f.class)).unwrap_or_default();
    Head::K { pts: t.pts, class, dof: lo.sys.mobility().dof }
}

pub fn headline_l(doc: &Document, secs: f64) -> Head {
    let mut sim = Sim::compile(doc, PlanarMode::Auto);
    let steps = (secs / sim.world.integration_parameters.dt as f64).round() as u64;
    for _ in 0..steps {
        sim.step();
    }
    let state: Vec<[f64; 3]> = sim.bodies.keys().map(|id| sim.point(*id, [0.0; 3]).unwrap_or([f64::NAN; 3])).collect();
    if state.iter().any(|p| p.iter().any(|x| !x.is_finite())) {
        return Head::Failed;
    }
    Head::L { state }
}

fn dist(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// How far `b` is from `a` (infinity for a class/mobility/shape change).
pub fn deviation(a: &Head, b: &Head) -> f64 {
    match (a, b) {
        (Head::K { pts: pa, class: ca, dof: da }, Head::K { pts: pb, class: cb, dof: db }) => {
            if ca != cb || da != db || pa.len() != pb.len() {
                return f64::INFINITY;
            }
            pa.iter().zip(pb).map(|(x, y)| dist(x, y)).fold(0.0, f64::max)
        }
        (Head::L { state: sa }, Head::L { state: sb }) => {
            if sa.len() != sb.len() {
                return f64::INFINITY;
            }
            sa.iter().zip(sb).map(|(x, y)| dist(x, y)).fold(0.0, f64::max)
        }
        _ => f64::INFINITY,
    }
}

fn current(doc: &Document, a: &Assumption) -> Option<Sexp> {
    if a.node == 0 {
        resolve_kind(doc, "world", &a.key).map(|x| x.0)
    } else {
        resolve(doc, a.node, &a.key).map(|x| x.0)
    }
}

fn scale_sexp(s: &Sexp, f: f64) -> Option<Sexp> {
    match s {
        Sexp::Num(x) => Some(Sexp::Num(x * f)),
        Sexp::List(l) if l.first().and_then(Sexp::as_sym) == Some("ref") => None, // a reference is structure, not a number
        Sexp::List(l) => {
            let mut any = false;
            let v: Vec<Sexp> = l.iter().map(|e| match scale_sexp(e, f) { Some(n) if matches!(e, Sexp::Num(_)) => { any = true; n } _ => e.clone() }).collect();
            any.then_some(Sexp::List(v))
        }
        _ => None,
    }
}

/// The alternative of an enum-valued default, if it has one.
fn alternative(key: &str, s: &Sexp) -> Option<Sexp> {
    let alt = match (key, s.as_sym()?) {
        ("motion", "dynamic") => "static",
        ("motion", "static") => "dynamic",
        ("freedom", "planar") => "free",
        ("freedom", "free") => "planar",
        ("kind", "hinge") => "weld",
        _ => return None,
    };
    Some(Sexp::sym(alt))
}

fn apply(doc: &mut Document, a: &Assumption, v: Sexp) {
    if a.node == 0 {
        let dotted = format!("world.{}", a.key);
        let target = doc.of_kind("defaults").find(|d| d.get(&dotted).is_some()).map(|d| d.id);
        match target {
            Some(id) => {
                let _ = doc.set(id, &dotted, v, Origin::User);
            }
            None => {
                doc.add("defaults", vec![(&dotted, v)], Origin::User);
            }
        }
    } else {
        let _ = doc.set(a.node, &a.key, v, Origin::User);
    }
}

#[derive(Clone, Debug)]
pub struct Material {
    pub node: NodeId,
    pub name: String,
    pub key: String,
    pub value: String,
    pub source: String,
    /// Largest headline deviation over the perturbations (metres; null = infinite: class/mobility/shape change).
    pub deviation_m: Option<f64>,
    /// "material" | "immaterial" | "unchecked" (no numeric/enum alternative).
    pub verdict: &'static str,
}

#[derive(Clone, Debug)]
pub struct MaterialReport {
    pub all: usize,
    pub material: usize,
    pub immaterial: usize,
    pub unchecked: usize,
    pub evals: usize,
    pub ms: f64,
    pub items: Vec<Material>,
}

impl Material {
    pub fn to_json(&self) -> Json {
        json!({"node": self.node, "name": self.name, "key": self.key, "value": self.value, "source": self.source, "deviation_m": self.deviation_m, "verdict": self.verdict})
    }
}

/// Classify every assumption of `doc` against `head` (the query's headline).
pub fn material_assumptions(doc: &Document, head: &dyn Fn(&Document) -> Head) -> MaterialReport {
    let t0 = std::time::Instant::now();
    let base = head(doc);
    let list = assumptions(doc);
    let mut evals = 1;
    let mut items = vec![];
    for a in &list {
        let mut variants: Vec<Sexp> = vec![];
        if let Some(cur) = current(doc, a) {
            for f in [0.9, 1.1] {
                variants.extend(scale_sexp(&cur, f));
            }
            variants.extend(alternative(&a.key, &cur));
        }
        let (mut dev, mut verdict) = (0.0f64, "immaterial");
        if variants.is_empty() {
            verdict = "unchecked";
        }
        for v in variants {
            let mut d = doc.clone();
            apply(&mut d, a, v);
            let h = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| head(&d))).unwrap_or(Head::Failed);
            evals += 1;
            dev = dev.max(deviation(&base, &h));
        }
        if verdict != "unchecked" && dev > TOL_M {
            verdict = "material";
        }
        items.push(Material { node: a.node, name: a.name.clone(), key: a.key.clone(), value: a.value.clone(), source: a.source.clone(), deviation_m: dev.is_finite().then_some(dev), verdict });
    }
    let count = |v: &str| items.iter().filter(|m| m.verdict == v).count();
    MaterialReport { all: items.len(), material: count("material"), immaterial: count("immaterial"), unchecked: count("unchecked"), evals, ms: t0.elapsed().as_secs_f64() * 1e3, items }
}

/// The envelope plus `assumed_material`: only the assumptions that matter to
/// this answer (the full list stays under `assumed`).
pub fn envelope_material(doc: &Document, evaluator: &str, result: Json, extra: Json, head: &dyn Fn(&Document) -> Head) -> Json {
    let rep = material_assumptions(doc, head);
    let mut e = crate::envelope(doc, evaluator, result, extra);
    if let Some(o) = e.as_object_mut() {
        o.insert("assumed_material".into(), json!(rep.items.iter().filter(|m| m.verdict != "immaterial").map(Material::to_json).collect::<Vec<_>>()));
        o.insert("material_summary".into(), json!({"all": rep.all, "material": rep.material, "immaterial": rep.immaterial, "unchecked": rep.unchecked, "evals": rep.evals, "ms": rep.ms}));
    }
    e
}
