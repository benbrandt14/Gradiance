//! S-3 spike: profile (lines+arcs+holes) -> convex pieces -> rapier compound prism.
use rapier3d::prelude::*;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Vtx { pub p: [f64; 2], pub bulge: f64 } // bulge of arc to NEXT vertex (0 = line), tan(theta/4)
#[derive(Clone, Debug, Default)]
pub struct Profile { pub outer: Vec<Vtx>, pub holes: Vec<Vec<Vtx>> }

/// Flattened loop: points + the profile-edge id each flattened edge (i -> i+1) came from.
pub struct Flat { pub pts: Vec<[f64; 2]>, pub edge: Vec<u32> }

pub fn flatten_loop(l: &[Vtx], tol: f64, edge_base: u32, out: &mut Flat) {
    let n = l.len();
    for i in 0..n {
        let a = l[i].p; let b = l[(i + 1) % n].p; let bu = l[i].bulge;
        let eid = edge_base + i as u32;
        out.pts.push(a); out.edge.push(eid);
        if bu.abs() < 1e-12 { continue; }
        let theta = 4.0 * bu.atan(); // signed sweep
        let c = ((b[0]-a[0]).powi(2) + (b[1]-a[1]).powi(2)).sqrt();
        let r = c / (2.0 * (theta / 2.0).sin().abs());
        let step = 2.0 * (1.0 - (tol / r).min(1.0)).acos();
        let k = ((theta.abs() / step).ceil() as usize).max(1);
        // center
        let mid = [(a[0]+b[0])/2.0, (a[1]+b[1])/2.0];
        let d = [(b[0]-a[0])/c, (b[1]-a[1])/c];
        let nrm = [-d[1], d[0]]; // left normal
        let h = r * (theta / 2.0).cos(); // signed distance of center from chord (toward left for ccw sweep)
        let ctr = [mid[0] + nrm[0]*h*theta.signum(), mid[1] + nrm[1]*h*theta.signum()];
        let a0 = (a[1]-ctr[1]).atan2(a[0]-ctr[0]);
        for j in 1..k {
            let ang = a0 + theta * j as f64 / k as f64;
            out.pts.push([ctr[0] + r*ang.cos(), ctr[1] + r*ang.sin()]); out.edge.push(eid);
        }
    }
}

pub fn area2(p: &[[f64; 2]]) -> f64 { let n = p.len(); (0..n).map(|i| { let a = p[i]; let b = p[(i+1)%n]; a[0]*b[1]-a[1]*b[0] }).sum() }

pub struct Tri { pub flat: Flat, pub tris: Vec<[usize; 3]> }

/// Flatten (outer ccw, holes cw enforced) and earcut.
pub fn triangulate(pr: &Profile, tol: f64) -> Tri {
    let mut flat = Flat { pts: vec![], edge: vec![] };
    let mut hole_idx = vec![];
    let mut base = 0u32;
    let mut o = pr.outer.clone();
    flatten_loop(&o, tol, base, &mut flat);
    if area2(&flat.pts) < 0.0 { // reverse (rare)
        o.reverse(); for v in o.iter_mut() { v.bulge = -v.bulge; } flat = Flat { pts: vec![], edge: vec![] }; flatten_loop(&o, tol, 0, &mut flat);
    }
    base += pr.outer.len() as u32;
    for h in &pr.holes {
        hole_idx.push(flat.pts.len());
        flatten_loop(h, tol, base, &mut flat);
        base += h.len() as u32;
    }
    let coords: Vec<f64> = flat.pts.iter().flat_map(|p| *p).collect();
    let idx = earcutr::earcut(&coords, &hole_idx, 2).unwrap_or_default();
    let mut tris = vec![];
    for t in idx.chunks(3) {
        let (a, b, c) = (flat.pts[t[0]], flat.pts[t[1]], flat.pts[t[2]]);
        let ar = (b[0]-a[0])*(c[1]-a[1]) - (b[1]-a[1])*(c[0]-a[0]);
        if ar.abs() < 1e-14 { continue; }
        if ar > 0.0 { tris.push([t[0], t[1], t[2]]) } else { tris.push([t[0], t[2], t[1]]) }
    }
    Tri { flat, tris }
}

fn cross(p: &[[f64; 2]], a: usize, b: usize, c: usize) -> f64 {
    (p[b][0]-p[a][0])*(p[c][1]-p[a][1]) - (p[b][1]-p[a][1])*(p[c][0]-p[a][0])
}

/// Hertel–Mehlhorn: greedily drop diagonals while the union stays convex.
pub fn hertel_mehlhorn(pts: &[[f64; 2]], tris: &[[usize; 3]]) -> Vec<Vec<usize>> {
    let mut polys: Vec<Option<Vec<usize>>> = tris.iter().map(|t| Some(t.to_vec())).collect();
    let mut owner: HashMap<(usize, usize), usize> = HashMap::with_capacity(tris.len() * 3);
    for (i, t) in tris.iter().enumerate() { for k in 0..3 { owner.insert((t[k], t[(k+1)%3]), i); } }
    for ti in 0..tris.len() {
        for k in 0..3 {
            let Some(pi) = polys[ti].as_ref() else { break };
            let _ = pi;
            // find diagonals of the (possibly merged) polygon ti: iterate its current edges
            let _ = k;
        }
    }
    let n = tris.len();
    for seed in 0..n {
        let mut changed = true;
        while changed {
            changed = false;
            let Some(pa) = polys[seed].clone() else { break };
            let m = pa.len();
            for e in 0..m {
                let (u, v) = (pa[e], pa[(e+1)%m]);
                let Some(&q) = owner.get(&(v, u)) else { continue };
                if q == seed { continue; }
                let Some(pb) = polys[q].as_ref() else { continue };
                // splice: pa edge e (u->v) and pb edge (v->u)
                let mb = pb.len();
                let f = (0..mb).find(|&f| pb[f] == v && pb[(f+1)%mb] == u).unwrap();
                let mut merged = Vec::with_capacity(m + mb - 2);
                for j in 0..m { merged.push(pa[(e + 1 + j) % m]); } // v ... u (ends at u after m items)
                // merged currently = pa rotated starting at v, ending at u; append pb interior (from after u around to before v)
                for j in 2..mb { merged.push(pb[(f + j) % mb]); }
                // dup check + convex check
                let mut s = merged.clone(); s.sort_unstable(); s.dedup();
                if s.len() != merged.len() { continue; }
                let k = merged.len();
                if (0..k).any(|i| cross(pts, merged[i], merged[(i+1)%k], merged[(i+2)%k]) < -1e-12) { continue; }
                for &x in pb.iter() { let _ = x; }
                let pbc = pb.clone();
                for j in 0..pbc.len() { owner.insert((pbc[j], pbc[(j+1)%pbc.len()]), seed); }
                for j in 0..k { owner.insert((merged[j], merged[(j+1)%k]), seed); }
                owner.remove(&(u, v)); owner.remove(&(v, u));
                polys[q] = None; polys[seed] = Some(merged);
                changed = true; break;
            }
        }
    }
    polys.into_iter().flatten().collect()
}

pub struct Built { pub shape: SharedShape, pub pieces: Vec<Vec<usize>>, pub flat: Flat, pub n_tri: usize }

pub fn prism_hull(pts: &[[f64; 2]], poly: &[usize], near: f32, far: f32) -> Option<SharedShape> {
    let mut v = Vec::with_capacity(poly.len() * 2);
    for &i in poly { for z in [-far, -near] { v.push(Vector::new(pts[i][0] as f32, pts[i][1] as f32, z)); } }
    SharedShape::convex_hull(&v)
}

pub fn build(pr: &Profile, tol: f64, near: f32, far: f32) -> Built {
    let t = triangulate(pr, tol);
    let pieces = hertel_mehlhorn(&t.flat.pts, &t.tris);
    let parts: Vec<(Pose, SharedShape)> = pieces.iter().filter_map(|p| prism_hull(&t.flat.pts, p, near, far)).map(|s| (Pose::IDENTITY, s)).collect();
    let shape = SharedShape::compound(parts);
    Built { shape, pieces, flat: t.flat, n_tri: t.tris.len() }
}

/// Exact area, centroid, polar inertia about the origin-> returned about centroid (per unit density), holes subtract.
pub fn exact_props(flat_loops: &[Vec<[f64; 2]>]) -> (f64, [f64; 2], f64) {
    // loops: first outer (ccw), rest holes. Signed contributions.
    let (mut a, mut cx, mut cy, mut ixx, mut iyy) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (li, l) in flat_loops.iter().enumerate() {
        let sgn = if li == 0 { 1.0 } else { -1.0 };
        let sa = area2(l).signum();
        let n = l.len();
        for i in 0..n {
            let (p, q) = (l[i], l[(i+1)%n]);
            let w = (p[0]*q[1] - q[0]*p[1]) * sa; // oriented so loop contributes positive
            a += sgn * w / 2.0;
            cx += sgn * w * (p[0]+q[0]) / 6.0;
            cy += sgn * w * (p[1]+q[1]) / 6.0;
            ixx += sgn * w * (p[1]*p[1] + p[1]*q[1] + q[1]*q[1]) / 12.0;
            iyy += sgn * w * (p[0]*p[0] + p[0]*q[0] + q[0]*q[0]) / 12.0;
        }
    }
    let (gx, gy) = (cx / a, cy / a);
    let ipolar = ixx + iyy - a * (gx*gx + gy*gy);
    (a, [gx, gy], ipolar)
}

pub fn loops_of(pr: &Profile, tol: f64) -> Vec<Vec<[f64; 2]>> {
    let mut v = vec![];
    for (i, l) in std::iter::once(&pr.outer).chain(pr.holes.iter()).enumerate() {
        let mut f = Flat { pts: vec![], edge: vec![] };
        flatten_loop(l, tol, 0, &mut f);
        let _ = i; v.push(f.pts);
    }
    v
}

/// Gear-ish test outline: `teeth` teeth (4 ctrl verts each, arc tip + arc root), a round hole (2 arcs) and a rect slot.
pub fn gear(teeth: usize) -> Profile {
    let (ro, ri) = (1.0f64, 0.8f64);
    let mut outer = vec![];
    let da = std::f64::consts::TAU / teeth as f64;
    for t in 0..teeth {
        let a0 = t as f64 * da;
        let pt = |r: f64, f: f64| [r * (a0 + f * da).cos(), r * (a0 + f * da).sin()];
        outer.push(Vtx { p: pt(ri, 0.0), bulge: 0.02 });   // root arc
        outer.push(Vtx { p: pt(ri, 0.3), bulge: 0.0 });    // flank up
        outer.push(Vtx { p: pt(ro, 0.4), bulge: 0.02 });   // tip arc
        outer.push(Vtx { p: pt(ro, 0.6), bulge: 0.0 });    // flank down
        let _ = ro;
    }
    // hole 1: circle r=.25 centered (-.35,0) as two semicircles (cw)
    let c = [-0.35, 0.0]; let r = 0.25;
    let h1 = vec![Vtx { p: [c[0] + r, c[1]], bulge: -1.0 }, Vtx { p: [c[0] - r, c[1]], bulge: -1.0 }];
    // hole 2: rect slot (cw)
    let h2 = vec![
        Vtx { p: [0.2, 0.15], bulge: 0.0 }, Vtx { p: [0.2, -0.15], bulge: 0.0 },
        Vtx { p: [0.55, -0.15], bulge: 0.0 }, Vtx { p: [0.55, 0.15], bulge: 0.0 }];
    Profile { outer, holes: vec![h1, h2] }
}
