//! Edit-rate analysis over the document: plane frames, plane families,
//! nogoods and their default retractions (DR-4, DR-5, DR-14).

use crate::defaults::{Source, resolve};
use crate::model::{Document, NodeId, Origin, as_number};
use crate::sexpr::Sexp;

pub type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: V3) -> V3 {
    let n = dot(a, a).sqrt();
    if n > 0.0 { [a[0] / n, a[1] / n, a[2] / n] } else { [0.0, 0.0, 1.0] }
}

/// A plane frame: origin, in-plane axes x/y, normal n (out of the screen).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub o: V3,
    pub x: V3,
    pub y: V3,
    pub n: V3,
}

impl Frame {
    /// Plane-local (u, v, depth) → world. Depth goes *into* the screen (−n).
    pub fn world(&self, u: f64, v: f64, depth: f64) -> V3 {
        let mut p = self.o;
        for k in 0..3 {
            p[k] += u * self.x[k] + v * self.y[k] - depth * self.n[k];
        }
        p
    }
    pub fn local(&self, p: V3) -> (f64, f64, f64) {
        let d = sub(p, self.o);
        (dot(d, self.x), dot(d, self.y), -dot(d, self.n))
    }
    /// Is the normal along a world axis? (DR-4's `LockedAxes` fast path.)
    pub fn axis_aligned(&self) -> Option<usize> {
        (0..3).find(|&k| self.n[k].abs() > 1.0 - 1e-12)
    }
}

pub fn plane_frame(doc: &Document, plane: NodeId) -> Frame {
    let n = doc.nodes.get(&plane);
    let o = n.and_then(|n| n.v3("origin")).unwrap_or([0.0; 3]);
    let nn = unit(n.and_then(|n| n.v3("normal")).unwrap_or([0.0, 0.0, 1.0]));
    let mut x = n.and_then(|n| n.v3("xaxis")).unwrap_or([1.0, 0.0, 0.0]);
    let d = dot(x, nn);
    x = unit([x[0] - d * nn[0], x[1] - d * nn[1], x[2] - d * nn[2]]);
    Frame { o, x, y: cross(nn, x), n: nn }
}

/// Parallel planes form one family (DR-5). The family key is the first plane
/// (by id) whose normal is parallel; an offset plane is "more depth".
pub fn family_of(doc: &Document, plane: NodeId) -> NodeId {
    let f = plane_frame(doc, plane);
    doc.of_kind("plane").map(|p| p.id).find(|&p| dot(plane_frame(doc, p).n, f.n).abs() > 1.0 - 1e-9).unwrap_or(plane)
}

/// Depth band of a body along its family's normal: (near, far), measured from
/// the *family* plane's origin, so offset planes add their offset.
pub fn body_band(doc: &Document, body: NodeId) -> Option<(NodeId, f64, f64)> {
    let b = doc.nodes.get(&body)?;
    let layer = doc.nodes.get(&b.refr("layer")?)?;
    let plane = layer.refr("plane")?;
    let fam = family_of(doc, plane);
    let ff = plane_frame(doc, fam);
    let pf = plane_frame(doc, plane);
    let offset = -dot(sub(pf.o, ff.o), ff.n) * dot(pf.n, ff.n).signum();
    let near = b.num("near").or_else(|| layer.num("near")).unwrap_or(0.0);
    let far = b.num("far").or_else(|| layer.num("far")).unwrap_or(0.02);
    Some((fam, near + offset, far + offset))
}

pub fn body_plane(doc: &Document, body: NodeId) -> Option<NodeId> {
    doc.nodes.get(&doc.nodes.get(&body)?.refr("layer")?)?.refr("plane")
}

/// A set of premises that cannot all hold, with the retraction the tool
/// applies by default (lowest priority first; never a user statement silently).
#[derive(Clone, Debug, serde::Serialize)]
pub struct Nogood {
    pub why: String,
    pub premises: Vec<String>,
    pub retraction: String,
    /// (body, key, value) the compiler applies as an inferred value.
    #[serde(skip)]
    pub apply: Vec<(NodeId, &'static str, Sexp)>,
}

/// Freedom of a body as the compiler will use it: stated or default, then
/// nogood retractions applied.
pub fn nogoods(doc: &Document) -> Vec<Nogood> {
    let mut out = Vec::new();
    for j in doc.of_kind("joint") {
        let (Some(a), Some(b)) = (j.refr("a"), j.refr("b")) else { continue };
        let (Some(pa), Some(pb)) = (body_plane(doc, a), body_plane(doc, b)) else { continue };
        if family_of(doc, pa) == family_of(doc, pb) {
            continue;
        }
        // S-11: a spherical joint (and a spring, which is not a joint node)
        // across non-parallel frames is consistent in 3D; hinge/slider/weld are not.
        if resolve(doc, j.id, "kind").and_then(|(v, _)| v.as_sym().map(str::to_owned)).as_deref() == Some("spherical") {
            continue;
        }
        let fa = resolve(doc, a, "freedom");
        let fb = resolve(doc, b, "freedom");
        let planar = |f: &Option<(Sexp, Source)>| f.as_ref().is_some_and(|(v, _)| v.as_sym() == Some("planar"));
        if !(planar(&fa) && planar(&fb)) {
            continue;
        }
        let src = |f: &Option<(Sexp, Source)>| f.as_ref().map_or(String::new(), |(_, s)| s.label());
        let name = |id: NodeId| doc.nodes.get(&id).map_or(id.to_string(), |n| n.name());
        // Retract the lower-priority planar premise; tie → the dependent body b.
        let prio = |f: &Option<(Sexp, Source)>| match f.as_ref().map(|x| &x.1) {
            Some(Source::Stated(o)) => o.priority(),
            _ => 0,
        };
        // Tie-break (SPIKE HEURISTIC, exposed): release the body that has no
        // joint to ground — the *link* between planes — not the one a rail or
        // pivot already holds.
        let grounded = |id: NodeId| doc.of_kind("joint").any(|k| k.refr("b") == Some(id) && k.get("a").and_then(Sexp::as_sym) == Some("ground"));
        let victim = match prio(&fa).cmp(&prio(&fb)) {
            std::cmp::Ordering::Less => a,
            std::cmp::Ordering::Greater => b,
            std::cmp::Ordering::Equal if grounded(b) && !grounded(a) => a,
            _ => b,
        };
        let mut apply = vec![(victim, "freedom", Sexp::sym("free"))];
        let kind = resolve(doc, j.id, "kind").map(|(v, _)| v.to_string()).unwrap_or_default();
        let mut retraction = format!("release {} from its plane", name(victim));
        if kind == "hinge" && !j.props.contains_key("kind") {
            apply.push((j.id, "kind", Sexp::sym("spherical")));
            retraction.push_str(&format!("; {} becomes spherical (a hinge axis is ambiguous across planes)", j.name()));
        }
        if prio(&fa).max(prio(&fb)) >= Origin::User.priority() && prio(&fa) == prio(&fb) {
            retraction.push_str(" [both stated by you: not applied silently]");
            apply.clear();
        }
        out.push(Nogood {
            why: format!("{} joins bodies on non-parallel planes", j.name()),
            premises: vec![
                format!("{} is planar on {} ({})", name(a), name(pa), src(&fa)),
                format!("{} is planar on {} ({})", name(b), name(pb), src(&fb)),
                format!("{} relates them", j.name()),
            ],
            retraction,
            apply,
        });
    }
    out
}

/// The document as the compiler sees it: nogood retractions applied as
/// `infer:` values. The authored document is never changed by this.
pub fn effective(doc: &Document) -> (Document, Vec<Nogood>) {
    let goods = nogoods(doc);
    let mut d = doc.clone();
    for g in &goods {
        for (id, k, v) in &g.apply {
            let _ = d.set(*id, k, v.clone(), Origin::Infer("nogood-retraction".into()));
        }
    }
    (d, goods)
}

pub fn num_or(doc: &Document, id: NodeId, key: &str, dflt: f64) -> f64 {
    resolve(doc, id, key).and_then(|(v, _)| as_number(&v)).unwrap_or(dflt)
}
