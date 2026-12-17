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
