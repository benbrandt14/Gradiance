//! Traces, recognizers and readouts over a solved system.

use crate::solve::{Con, System, V3, dot, norm, sub};

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Trace {
    /// Sampled driver angles (rad) and the traced point at each.
    pub theta: Vec<f64>,
    pub pts: Vec<V3>,
    /// Driver angles where the solve failed: the mechanism locks (dead point).
    pub dead: Vec<f64>,
    /// Samples where a point jumped more than 8x the median step: a possible
    /// silent branch flip (DR-16: "sweeps never flip branches silently").
    pub jumps: Vec<usize>,
    /// Branch flips (S-12): sample indices where an elbow's orientation sign
    /// changed while the Jacobian went (near-)singular in between — the
    /// bifurcation a Grashof change point is. Never silent: a non-empty list
    /// means the curve crosses onto the other assembly branch.
    pub branch_flips: Vec<usize>,
    /// Smallest σ_min seen at refined events divided by the start σ_min.
    pub min_sigma_ratio: f64,
    /// Whether the driver completed a full turn.
    pub full_cycle: bool,
    /// Every point at every sample (for transmission readouts, ghosts).
    pub frames: Vec<Vec<V3>>,
}

/// Index of the first crank constraint.
pub fn crank_of(sys: &System) -> Option<usize> {
    sys.cons.iter().position(|(c, _)| matches!(c, Con::Crank { .. }))
}

pub fn set_theta(sys: &mut System, ci: usize, th: f64) {
    if let (Con::Crank { theta, .. }, _) = &mut sys.cons[ci] {
        *theta = th;
    }
}

pub fn theta_of(sys: &System, ci: usize) -> f64 {
    match &sys.cons[ci].0 {
        Con::Crank { theta, .. } => *theta,
        _ => 0.0,
    }
}

/// Current crank angle from the configuration (so a drag can hand over to play).
pub fn measured_theta(sys: &System, ci: usize) -> f64 {
    match sys.cons[ci].0 {
        Con::Crank { c, t, n, u, .. } => {
            let d = sub(sys.pts[t], sys.pts[c]);
            let w = crate::solve::cross(n, u);
            dot(d, w).atan2(dot(d, u))
        }
        _ => 0.0,
    }
}

const SUBSTEPS: usize = 8;

/// Elbow triples (a, m, c): two bars meeting at `m`, ends not both fixed and
/// not joined by a third bar (a rigid triangle cannot flip).
fn elbows(sys: &System) -> Vec<(usize, usize, usize)> {
    let mut edges = Vec::new();
    for (c, _) in &sys.cons {
        if let Con::Dist { a, b, .. } = c {
            edges.push((*a, *b));
        }
    }
    let has = |x: usize, y: usize| edges.iter().any(|&(p, q)| (p == x && q == y) || (p == y && q == x));
    let mut out = Vec::new();
    for m in 0..sys.pts.len() {
        let nb: Vec<usize> = edges.iter().filter_map(|&(p, q)| if p == m { Some(q) } else if q == m { Some(p) } else { None }).collect();
        for i in 0..nb.len() {
            for k in i + 1..nb.len() {
                let (a, c) = (nb[i], nb[k]);
                if a != c && !(sys.fixed[a] && sys.fixed[c]) && !has(a, c) {
                    out.push((a, m, c));
                }
            }
        }
    }
    out
}

fn elbow_cross(p: &[V3], &(a, m, c): &(usize, usize, usize)) -> V3 {
    crate::solve::cross(sub(p[m], p[a]), sub(p[c], p[m]))
}

/// Sweep the driver one turn from its current angle, following the branch.
/// On a dead point, sweep back the other way (a rocker input oscillates).
pub fn trace(sys: &System, point: usize, samples: usize) -> Trace {
    let mut out = Trace::default();
    // Every crank turns together (a skeleton and the bodies made from it each
    // carry one): each keeps its own start angle and advances by the same delta.
    let cranks: Vec<usize> = sys.cons.iter().enumerate().filter(|(_, (c, _))| matches!(c, Con::Crank { .. })).map(|(i, _)| i).collect();
    if cranks.is_empty() {
        return out;
    }
    let mut s = sys.clone();
    let th0: Vec<f64> = cranks.iter().map(|&ci| measured_theta(&s, ci)).collect();
    for (k, &ci) in cranks.iter().enumerate() {
        set_theta(&mut s, ci, th0[k]);
    }
    s.solve(30, 1e-10);
    let elb = elbows(&s);
    let refs: Vec<V3> = elb.iter().map(|e| elbow_cross(&s.pts, e)).collect();
    let mut last_sign: Vec<i8> = vec![0; elb.len()];
    let mut sign_of = |pts: &[V3], last: &mut Vec<i8>| -> Vec<usize> {
        let mut changed = Vec::new();
        for (i, e) in elb.iter().enumerate() {
            let cr = elbow_cross(pts, e);
            let d = dot(cr, refs[i]);
            let sc = (norm(cr) * norm(refs[i])).max(1e-300);
            let sg = if d.abs() / sc < 1e-6 { 0 } else if d > 0.0 { 1 } else { -1 };
            if sg != 0 {
                if last[i] != 0 && last[i] != sg {
                    changed.push(i);
                }
                last[i] = sg;
            }
        }
        changed
    };
    sign_of(&s.pts, &mut last_sign);
    let (sig0, null0) = if elb.is_empty() || s.pts.len() > 20 { (1.0, 0) } else { let (_, n0) = s.sigma_min(0); let n0 = n0.min(8); (s.sigma_min(n0).0.max(1e-12), n0) };
    out.min_sigma_ratio = 1.0;
    let step = std::f64::consts::TAU / samples as f64;
    let mut dir = 1.0;
    let mut delta = 0.0;
    let mut turned = 0.0;
    let mut reversals = 0;
    while turned < std::f64::consts::TAU - 1e-9 && out.pts.len() < samples * 3 {
        let mut trial = s.clone();
        let next = delta + dir * step;
        for (k, &ci) in cranks.iter().enumerate() {
            set_theta(&mut trial, ci, th0[k] + next);
        }
        let r = trial.solve(30, 1e-9);
        if r.converged {
            let mut probe = last_sign.clone();
            let changed = sign_of(&trial.pts, &mut probe);
            // Refine only where an orientation sign changed: re-sweep the
            // interval in 8 sub-steps from the previous sample and watch σ_min.
            // A legit elbow pass through straight keeps σ healthy (not a flip);
            // a bifurcation (change point) sends σ to ~0 (flip).
            let sing_dip;
            if !changed.is_empty() {
                let mut sub_s = s.clone();
                let mut min_sig = f64::INFINITY;
                let mut all_ok = true;
                for q in 1..=SUBSTEPS {
                    let th = delta + dir * step * q as f64 / SUBSTEPS as f64;
                    for (k, &ci) in cranks.iter().enumerate() {
                        set_theta(&mut sub_s, ci, th0[k] + th);
                    }
                    if !sub_s.solve(30, 1e-10).converged {
                        all_ok = false;
                        break;
                    }
                    if sub_s.pts.len() <= 40 {
                        min_sig = min_sig.min(sub_s.sigma_min(null0).0);
                    }
                }
                let ratio = if min_sig.is_finite() { min_sig / sig0 } else { 0.0 };
                out.min_sigma_ratio = out.min_sigma_ratio.min(ratio);
                sing_dip = !all_ok || ratio < 0.3 || sub_s.pts.len() > 40;
                if sing_dip {
                    out.branch_flips.push(out.pts.len());
                }
            }
            last_sign = probe;
            s = trial;
            delta = next;
            turned += step;
            out.theta.push(th0[0] + delta);
            out.pts.push(s.pts[point]);
            out.frames.push(s.pts.clone());
        } else {
            out.dead.push(th0[0] + next);
            reversals += 1;
            if reversals > 2 {
                break;
            }
            dir = -dir;
        }
    }
    out.full_cycle = reversals == 0;
    let steps: Vec<f64> = out.pts.windows(2).map(|w| norm(sub(w[1], w[0]))).collect();
    if !steps.is_empty() {
        let mut sorted = steps.clone();
        sorted.sort_by(f64::total_cmp);
        let med = sorted[sorted.len() / 2].max(1e-9);
        out.jumps = steps.iter().enumerate().filter(|(_, d)| **d > 8.0 * med).map(|(i, _)| i + 1).collect();
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub enum Grashof {
    CrankRocker,
    DoubleCrank,
    DoubleRocker,
    ChangePoint,
    TripleRocker,
}

/// Classify a four-bar with ground `d`, input crank `a`, coupler `b`, output `c`.
pub fn grashof(d: f64, a: f64, b: f64, c: f64) -> (Grashof, f64) {
    let mut l = [d, a, b, c];
    l.sort_by(f64::total_cmp);
    let (s, lg, p, q) = (l[0], l[3], l[1], l[2]);
    let margin = (p + q) - (s + lg);
    let eps = 1e-9 * lg;
    let class = if margin.abs() < eps {
        Grashof::ChangePoint
    } else if margin < 0.0 {
        Grashof::TripleRocker
    } else if (s - a).abs() < eps {
        Grashof::CrankRocker
    } else if (s - d).abs() < eps {
        Grashof::DoubleCrank
    } else {
        Grashof::DoubleRocker
    };
    (class, margin)
}

/// A recognized four-bar: point indices (ground1, A, B, ground2) and lengths.
#[derive(Clone, Debug, serde::Serialize)]
pub struct FourBar {
    pub g1: usize,
    pub a: usize,
    pub b: usize,
    pub g2: usize,
    pub lens: [f64; 4], // ground, crank, coupler, rocker
    pub class: Grashof,
    pub margin: f64,
}

/// Graph-pattern recognizer (SD4F ch. 4, spike-grade): a crank g1–A, a bar
/// A–B, a bar B–g2 with g2 fixed. Coupler points (extra bars on A and B) are
/// allowed; anything else attached to A or B is not a four-bar.
pub fn recognize_four_bar(sys: &System) -> Option<FourBar> {
    let ci = crank_of(sys)?;
    let Con::Crank { c: g1, t: a, .. } = sys.cons[ci].0 else { return None };
    let bars: Vec<(usize, usize, f64)> = sys.cons.iter().filter_map(|(c, _)| if let Con::Dist { a, b, len } = *c { Some((a, b, len)) } else { None }).collect();
    let other = |x: usize, y: usize| -> Option<f64> { bars.iter().find(|(p, q, _)| (*p == x && *q == y) || (*p == y && *q == x)).map(|b| b.2) };
    let crank = other(g1, a)?;
    for &(p, q, l_ab) in &bars {
        let b = if p == a { q } else if q == a { p } else { continue };
        if sys.fixed[b] || b == g1 {
            continue;
        }
        for &(r, s, l_bg) in &bars {
            let g2 = if r == b { s } else if s == b { r } else { continue };
            if !sys.fixed[g2] || g2 == g1 {
                continue;
            }
            let ground = norm(sub(sys.pts[g2], sys.pts[g1]));
            let (class, margin) = grashof(ground, crank, l_ab, l_bg);
            return Some(FourBar { g1, a, b, g2, lens: [ground, crank, l_ab, l_bg], class, margin });
        }
    }
    None
}

/// Transmission angle (deg) between coupler and rocker over a trace's frames.
pub fn transmission_range(fb: &FourBar, frames: &[Vec<V3>]) -> Option<(f64, f64)> {
    let mut lo = f64::MAX;
    let mut hi = f64::MIN;
    for f in frames {
        let ba = sub(f[fb.a], f[fb.b]);
        let bg = sub(f[fb.g2], f[fb.b]);
        let c = (dot(ba, bg) / (norm(ba) * norm(bg))).clamp(-1.0, 1.0);
        let mu = c.acos().to_degrees();
        let mu = if mu > 90.0 { 180.0 - mu } else { mu };
        lo = lo.min(mu);
        hi = hi.max(mu);
    }
    (lo <= hi).then_some((lo, hi))
}
