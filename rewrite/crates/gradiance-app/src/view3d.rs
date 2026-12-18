//! Pure 3D helpers for the construction-plane view: vector math, body solids
//! (planar prisms and sphere-shell slabs as convex faces), the world-anchored
//! procedural scale grid (exact clipping of world planes against each convex
//! face), wire spheres and a screen-space convex hull for picking.

use egui::Pos2;
use gradiance_doc::analysis::{Frame, V3};

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn unit(a: V3) -> V3 {
    let n = dot(a, a).sqrt();
    if n > 1e-12 { mul(a, 1.0 / n) } else { [0.0, 0.0, 1.0] }
}
pub fn dist(a: V3, b: V3) -> f64 {
    dot(sub(a, b), sub(a, b)).sqrt()
}
pub fn quat_rot(q: [f64; 4], v: V3) -> V3 {
    let u = [q[0], q[1], q[2]];
    let t = mul(cross(u, v), 2.0);
    add(add(v, mul(t, q[3])), cross(u, t))
}
pub fn fmt3(v: V3) -> String {
    format!("(v {:.5} {:.5} {:.5})", v[0], v[1], v[2])
}

/// Minor / major world spacing so minor lines stay ~12-40 px apart.
pub fn grid_steps(scale: f32) -> (f64, f64) {
    let mut minor = 0.001;
    'o: for e in -4..4 {
        for m in [1.0, 2.0, 5.0] {
            let s = m * 10f64.powi(e);
            if s * scale as f64 >= 12.0 {
                minor = s;
                break 'o;
            }
        }
    }
    let mut major = 1e-4;
    while major < 2.5 * minor - 1e-12 {
        major *= 10.0;
    }
    (minor, major)
}

pub fn profile(kind: &str, n: &dyn Fn(usize) -> f64) -> Vec<[f64; 2]> {
    match kind {
        "circle" => (0..20).map(|k| { let a = k as f64 * std::f64::consts::TAU / 20.0; [n(1) * a.cos(), n(1) * a.sin()] }).collect(),
        "capsule" => {
            let (l, r) = (n(1) / 2.0, n(2));
            let mut v: Vec<[f64; 2]> = (0..=8).map(|k| { let a = -std::f64::consts::FRAC_PI_2 + k as f64 * std::f64::consts::PI / 8.0; [l + r * a.cos(), r * a.sin()] }).collect();
            v.extend((0..=8).map(|k| { let a = std::f64::consts::FRAC_PI_2 + k as f64 * std::f64::consts::PI / 8.0; [-l + r * a.cos(), r * a.sin()] }));
            v
        }
        _ => vec![[-n(1) / 2.0, -n(2) / 2.0], [n(1) / 2.0, -n(2) / 2.0], [n(1) / 2.0, n(2) / 2.0], [-n(1) / 2.0, n(2) / 2.0]],
    }
}

pub struct Solid {
    pub faces: Vec<Vec<V3>>,
    pub verts: Vec<V3>,
    /// Frame at the body centre: x/y in-plane (east/north on a sphere), n outward/toward the viewer side.
    pub basis: Frame,
}

pub enum Place<'a> {
    Plane(&'a Frame),
    Sphere(&'a Frame, f64),
}

/// The profile extruded over [near, far] at its true depth, as convex faces.
pub fn build(place: &Place, u: f64, v: f64, ang: f64, near: f64, far: f64, prof: &[[f64; 2]]) -> Solid {
    let (ca, sa) = (ang.cos(), ang.sin());
    let p2: Vec<[f64; 2]> = prof.iter().map(|p| [p[0] * ca - p[1] * sa, p[0] * sa + p[1] * ca]).collect();
    let mid = (near + far) / 2.0;
    let (np, fp, basis): (Vec<V3>, Vec<V3>, Frame) = match place {
        Place::Plane(f) => (
            p2.iter().map(|p| f.world(u + p[0], v + p[1], near)).collect(),
            p2.iter().map(|p| f.world(u + p[0], v + p[1], far)).collect(),
            Frame { o: f.world(u, v, mid), x: f.x, y: f.y, n: f.n },
        ),
        Place::Sphere(f, r) => {
            let (clo, slo, cla, sla) = (u.cos(), u.sin(), v.cos(), v.sin());
            let dir = [cla * clo, cla * slo, sla];
            let east = [-slo, clo, 0.0];
            let north = [-sla * clo, -sla * slo, cla];
            let rot = |l: V3| add(add(mul(f.x, l[0]), mul(f.y, l[1])), mul(f.n, l[2]));
            let pt = |d: f64, p: [f64; 2]| add(f.o, rot(add(add(mul(dir, r + d), mul(east, p[0])), mul(north, p[1]))));
            (
                p2.iter().map(|p| pt(near, *p)).collect(),
                p2.iter().map(|p| pt(far, *p)).collect(),
                Frame { o: pt(mid, [0.0, 0.0]), x: rot(east), y: rot(north), n: rot(dir) },
            )
        }
    };
    let n = np.len();
    let mut faces = vec![np.clone(), fp.clone()];
    for i in 0..n {
        let j = (i + 1) % n;
        faces.push(vec![np[i], np[j], fp[j], fp[i]]);
    }
    let mut verts = np;
    verts.extend(fp);
    Solid { faces, verts, basis }
}

/// Outward unit normal of a convex face of a solid centred at `c`.
pub fn face_normal(face: &[V3], c: V3) -> V3 {
    let n = unit(cross(sub(face[1], face[0]), sub(face[2], face[0])));
    let cen = mul(face.iter().fold([0.0; 3], |a, p| add(a, *p)), 1.0 / face.len() as f64);
    if dot(n, sub(cen, c)) < 0.0 { mul(n, -1.0) } else { n }
}

pub fn centroid(face: &[V3]) -> V3 {
    mul(face.iter().fold([0.0; 3], |a, p| add(a, *p)), 1.0 / face.len().max(1) as f64)
}

/// World-anchored grid lines on one convex planar face: for each world axis a
/// and each k, the plane x_a = k*s is intersected with the face polygon, so
/// segments end exactly on the face edges and continue across adjacent faces.
pub fn face_grid(poly: &[V3], s: f64, major: f64, out: &mut Vec<(V3, V3, bool)>) {
    let n = poly.len();
    for a in 0..3 {
        let lo = poly.iter().map(|p| p[a]).fold(f64::MAX, f64::min);
        let hi = poly.iter().map(|p| p[a]).fold(f64::MIN, f64::max);
        if hi - lo < 1e-9 {
            continue;
        }
        let (k0, k1) = ((lo / s).ceil() as i64, (hi / s).floor() as i64);
        if k1 - k0 > 300 {
            continue;
        }
        for k in k0..=k1 {
            let c = k as f64 * s;
            if c - lo < 1e-9 || hi - c < 1e-9 {
                continue;
            }
            let mut pts: Vec<V3> = vec![];
            for i in 0..n {
                let (p, q) = (poly[i], poly[(i + 1) % n]);
                let (dp, dq) = (p[a] - c, q[a] - c);
                if (dp < 0.0 && dq > 0.0) || (dp > 0.0 && dq < 0.0) {
                    let t = dp / (dp - dq);
                    pts.push(add(p, mul(sub(q, p), t)));
                } else if dp == 0.0 {
                    pts.push(p);
                }
            }
            let mut best: Option<(f64, V3, V3)> = None;
            for i in 0..pts.len() {
                for j in i + 1..pts.len() {
                    let d = dist(pts[i], pts[j]);
                    if best.is_none_or(|b| d > b.0) {
                        best = Some((d, pts[i], pts[j]));
                    }
                }
            }
            if let Some((d, p, q)) = best
                && d > 1e-9
            {
                let is_major = ((c / major).round() * major - c).abs() < major * 1e-6;
                out.push((p, q, is_major));
            }
        }
    }
}

/// Lat/long wire sphere as polylines of world points.
pub fn sphere_wire(f: &Frame, r: f64) -> Vec<Vec<V3>> {
    let w = |lon: f64, lat: f64| add(f.o, add(add(mul(f.x, r * lat.cos() * lon.cos()), mul(f.y, r * lat.cos() * lon.sin())), mul(f.n, r * lat.sin())));
    let mut out = vec![];
    for d in [-60.0f64, -30.0, 0.0, 30.0, 60.0] {
        out.push((0..=48).map(|k| w(k as f64 * std::f64::consts::TAU / 48.0, d.to_radians())).collect());
    }
    for m in 0..12 {
        out.push((0..=24).map(|k| w(m as f64 * std::f64::consts::TAU / 12.0, (-90.0 + k as f64 * 7.5f64).to_radians())).collect());
    }
    out
}

pub fn hull(mut p: Vec<Pos2>) -> Vec<Pos2> {
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cr = |o: Pos2, a: Pos2, b: Pos2| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let mut h: Vec<Pos2> = vec![];
    for pass in 0..2 {
        let start = h.len();
        let it: Vec<Pos2> = if pass == 0 { p.clone() } else { p.iter().rev().copied().collect() };
        for q in it {
            while h.len() >= start + 2 && cr(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
    }
    h
}

pub fn in_convex(poly: &[Pos2], s: Pos2) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut sign = 0.0f32;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let c = (b.x - a.x) * (s.y - a.y) - (b.y - a.y) * (s.x - a.x);
        if c.abs() < 1e-6 {
            continue;
        }
        if sign == 0.0 {
            sign = c.signum();
        } else if sign != c.signum() {
            return false;
        }
    }
    true
}
