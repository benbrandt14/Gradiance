//! Document → kinematic system (the K rung's compile step).
//!
//! Skeleton points (`point`, `bar`, `slide`, `driver`) lower 1:1. Bodies and
//! joints lower too, so the K rung can answer for body mechanisms (the
//! two-plane crank-slider): each body becomes a point at its centre plus one
//! point per joint anchor, rigidly tied (a "body cluster").
//!
//! SPIKE DECISION (exposed): bodies and skeletons are two document vocabularies
//! with two lowerings to K. A body's rigidity is approximated by distance rows
//! between its anchor points, which is exact only for ≤ 3 non-collinear
//! anchors in a plane; collinear anchors (a rod with two pins) leave the
//! spin about the rod free — mobility reports it as an extra DOF.

use gradiance_doc::analysis::{self, Frame};
use gradiance_doc::defaults::resolve;
use gradiance_doc::model::{Document, NodeId};
use gradiance_kinematics::solve::{Con, System, Tag, V3, norm, sub};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub struct Lowered {
    pub sys: System,
    /// doc point/body node → system point index
    pub index: BTreeMap<NodeId, usize>,
    /// system point → owning node
    pub owner: Vec<NodeId>,
    /// joint node → anchor point index
    pub anchors: BTreeMap<NodeId, usize>,
}

pub fn lower(doc: &Document) -> Lowered {
    let (eff, _) = analysis::effective(doc);
    let doc = &eff;
    let mut lo = Lowered::default();
    let tag = |node: NodeId, what: &'static str| Tag { node, what };

    // Skeleton points.
    for p in doc.of_kind("point") {
        let plane = p.refr("plane").unwrap_or(1);
        let f = analysis::plane_frame(doc, plane);
        let at = p.v2("at").unwrap_or([0.0, 0.0]);
        let i = lo.sys.pts.len();
        lo.sys.pts.push(f.world(at[0], at[1], 0.0));
        lo.sys.fixed.push(p.flag("ground"));
        lo.index.insert(p.id, i);
        lo.owner.push(p.id);
        if !p.flag("ground") {
            lo.sys.cons.push((Con::OnPlane { p: i, o: f.o, n: f.n }, tag(p.id, "planar")));
        }
    }
    for b in doc.of_kind("bar") {
        let (Some(&a), Some(&c)) = (b.refr("a").and_then(|x| lo.index.get(&x)), b.refr("b").and_then(|x| lo.index.get(&x))) else { continue };
        let len = b.num("length").unwrap_or_else(|| norm(sub(lo.sys.pts[a], lo.sys.pts[c])));
        lo.sys.cons.push((Con::Dist { a, b: c, len }, tag(b.id, "bar")));
    }
    for s in doc.of_kind("slide") {
        let Some(&p) = s.refr("point").and_then(|x| lo.index.get(&x)) else { continue };
        let plane = doc.nodes.get(&s.refr("point").unwrap_or(0)).and_then(|n| n.refr("plane")).unwrap_or(1);
        let f = analysis::plane_frame(doc, plane);
        let th = s.v2("through").unwrap_or([0.0, 0.0]);
        let d = s.v2("dir").unwrap_or([1.0, 0.0]);
        let o = f.world(th[0], th[1], 0.0);
        let dir = sub(f.world(th[0] + d[0], th[1] + d[1], 0.0), o);
        lo.sys.cons.push((Con::OnLine { p, o, d: dir }, tag(s.id, "slide")));
    }
    for d in doc.of_kind("driver") {
        let Some(bar) = d.refr("bar").and_then(|b| doc.nodes.get(&b)) else { continue };
        let (Some(&a), Some(&c)) = (bar.refr("a").and_then(|x| lo.index.get(&x)), bar.refr("b").and_then(|x| lo.index.get(&x))) else { continue };
        let (centre, tip) = if lo.sys.fixed[a] { (a, c) } else { (c, a) };
        let plane = doc.nodes.get(&lo.owner[tip]).and_then(|n| n.refr("plane")).unwrap_or(1);
        let f = analysis::plane_frame(doc, plane);
        let dv = sub(lo.sys.pts[tip], lo.sys.pts[centre]);
        let theta = gradiance_kinematics::solve::dot(dv, f.y).atan2(gradiance_kinematics::solve::dot(dv, f.x));
        lo.sys.cons.push((Con::Crank { c: centre, t: tip, n: f.n, u: f.x, theta }, tag(d.id, "driver")));
    }

    // Bodies: a centre point per body, an anchor point per joint end.
    let mut body_pts: BTreeMap<NodeId, Vec<usize>> = BTreeMap::new();
    let mut frames: BTreeMap<NodeId, (Frame, bool, bool)> = BTreeMap::new();
    for b in doc.of_kind("body") {
        let Some(plane) = analysis::body_plane(doc, b.id) else { continue };
        let f = analysis::plane_frame(doc, plane);
        let at = b.v2("at").unwrap_or([0.0, 0.0]);
        let planar = resolve(doc, b.id, "freedom").and_then(|(v, _)| v.as_sym().map(str::to_owned)).as_deref() != Some("free");
        let fixed = resolve(doc, b.id, "motion").and_then(|(v, _)| v.as_sym().map(str::to_owned)).as_deref() == Some("static");
        let i = lo.sys.pts.len();
        lo.sys.pts.push(f.world(at[0], at[1], 0.0));
        lo.sys.fixed.push(fixed);
        lo.index.insert(b.id, i);
        lo.owner.push(b.id);
        body_pts.insert(b.id, vec![i]);
        frames.insert(b.id, (f, planar, fixed));
    }
    let ground_pt = |lo: &mut Lowered, p: V3, owner: NodeId| {
        let i = lo.sys.pts.len();
        lo.sys.pts.push(p);
        lo.sys.fixed.push(true);
        lo.owner.push(owner);
        i
    };
    let mut sliders: Vec<(NodeId, V3, NodeId)> = vec![];
    for j in doc.of_kind("joint") {
        let Some(b) = j.refr("b").filter(|b| body_pts.contains_key(b)) else { continue };
        let (fb, _, _) = frames[&b];
        let at: V3 = match j.get("at").and_then(|s| s.as_list()).map(<[_]>::len) {
            Some(4) => j.v3("at").unwrap_or([0.0; 3]),
            Some(3) => {
                let a = j.v2("at").unwrap_or([0.0, 0.0]);
                fb.world(a[0], a[1], 0.0)
            }
            _ => lo.sys.pts[body_pts[&b][0]],
        };
        let kind = resolve(doc, j.id, "kind").and_then(|(v, _)| v.as_sym().map(str::to_owned)).unwrap_or_default();
        let a = j.refr("a").filter(|a| body_pts.contains_key(a));
        // One shared anchor point for both bodies (a pin), or a ground point.
        let ai = match a {
            None => ground_pt(&mut lo, at, j.id),
            Some(_) => {
                let i = lo.sys.pts.len();
                lo.sys.pts.push(at);
                lo.sys.fixed.push(false);
                lo.owner.push(j.id);
                i
            }
        };
        lo.anchors.insert(j.id, ai);
        if kind == "slider" {
            // Every point of b translates along the axis (applied after clusters fill).
            sliders.push((b, j.v3("axis").unwrap_or(fb.x), j.id));
            continue;
        }
        for body in [a, Some(b)].into_iter().flatten() {
            body_pts.get_mut(&body).map(|v| v.push(ai));
        }
        if kind == "weld" {
            lo.sys.cons.push((Con::Pull { p: ai, to: at }, tag(j.id, "weld"))); // spike: weld unsupported in K
        }
    }
    for (b, axis, jid) in &sliders {
        for &p in &body_pts[b] {
            lo.sys.cons.push((Con::OnLine { p, o: lo.sys.pts[p], d: *axis }, tag(*jid, "slider")));
        }
    }
    // Rigidity rows inside each body cluster; planar rows for planar bodies.
    for (b, pts) in &body_pts {
        let (f, planar, fixed) = frames[b];
        if fixed {
            for &p in pts {
                lo.sys.fixed[p] = true;
            }
            continue;
        }
        for (k, &p) in pts.iter().enumerate() {
            if planar && !lo.sys.fixed[p] {
                lo.sys.cons.push((Con::OnPlane { p, o: f.o, n: f.n }, tag(*b, "planar")));
            }
            for &q in &pts[..k] {
                let len = norm(sub(lo.sys.pts[p], lo.sys.pts[q]));
                lo.sys.cons.push((Con::Dist { a: p, b: q, len }, tag(*b, "rigid")));
            }
        }
    }
    // Hinge motors drive like a crank about the hinge.
    for j in doc.of_kind("joint") {
        if j.num("motor").is_none() || j.refr("a").is_some() {
            continue;
        }
        let (Some(b), Some(&ai)) = (j.refr("b"), lo.anchors.get(&j.id)) else { continue };
        let Some(&c) = lo.index.get(&b) else { continue };
        let (f, _, _) = frames[&b];
        let dv = sub(lo.sys.pts[c], lo.sys.pts[ai]);
        let theta = gradiance_kinematics::solve::dot(dv, f.y).atan2(gradiance_kinematics::solve::dot(dv, f.x));
        lo.sys.cons.push((Con::Crank { c: ai, t: c, n: f.n, u: f.x, theta }, tag(j.id, "motor")));
    }
    lo
}
