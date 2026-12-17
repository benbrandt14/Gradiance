//! Target-curve synthesis (DR-16): generated atlases + retrieval by Fourier
//! descriptors + Nelder–Mead refinement. No trained models.
//!
//! SPIKE DECISION (exposed): families here are closed-form Rust functions,
//! not Lisp prelude functions (I-5 option A). A Lisp-defined family would run
//! through Steel per sample, which the two-tier rule forbids at atlas scale;
//! so a family needs a *compiled* form either way. Whether users can add
//! families from Lisp is therefore a question about lowering Lisp to the
//! kernel, not about where the prelude lives.

use std::f64::consts::TAU;

pub type P2 = [f64; 2];
pub const N: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Family {
    FourBar,
    SliderCrank,
    GearedFiveBar,
}

impl Family {
    pub const ALL: [Family; 3] = [Family::FourBar, Family::SliderCrank, Family::GearedFiveBar];
    pub fn name(self) -> &'static str {
        match self {
            Family::FourBar => "four-bar",
            Family::SliderCrank => "slider-crank",
            Family::GearedFiveBar => "geared-five-bar",
        }
    }
    /// Parameter names and sampling bounds (ground length normalised to 1).
    pub fn space(self) -> &'static [(&'static str, f64, f64)] {
        match self {
            Family::FourBar => &[("crank", 0.1, 0.6), ("coupler", 0.4, 2.0), ("rocker", 0.4, 2.0), ("px", -1.0, 2.0), ("py", -1.5, 1.5)],
            Family::SliderCrank => &[("crank", 0.1, 0.6), ("rod", 0.6, 2.0), ("offset", -0.5, 0.5), ("px", -1.0, 2.0), ("py", -1.5, 1.5)],
            Family::GearedFiveBar => &[("crank1", 0.1, 0.6), ("crank2", 0.1, 0.6), ("link1", 0.5, 2.0), ("link2", 0.5, 2.0), ("phase", 0.0, TAU)],
        }
    }
}

fn circle_x(a: P2, ra: f64, b: P2, rb: f64) -> Option<P2> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let dd = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if dd < 1e-12 || dd > ra + rb || dd < (ra - rb).abs() {
        return None;
    }
    let x = (ra * ra - rb * rb + dd * dd) / (2.0 * dd);
    let h = (ra * ra - x * x).max(0.0).sqrt();
    let (ux, uy) = (d[0] / dd, d[1] / dd);
    // Branch +1 (open): left of a→b.
    Some([a[0] + x * ux - h * uy, a[1] + x * uy + h * ux])
}

/// The mechanism's joint positions at angle `th`: (pivots, moving joints, tracer).
pub fn pose(f: Family, p: &[f64], th: f64) -> Option<(Vec<P2>, Vec<P2>, P2)> {
    let a = [p[0] * th.cos(), p[0] * th.sin()];
    match f {
        Family::FourBar => {
            let g2 = [1.0, 0.0];
            let b = circle_x(a, p[1], g2, p[2])?;
            let u = [(b[0] - a[0]) / p[1], (b[1] - a[1]) / p[1]];
            let t = [a[0] + p[1] * (p[3] * u[0] - p[4] * u[1]), a[1] + p[1] * (p[3] * u[1] + p[4] * u[0])];
            Some((vec![[0.0, 0.0], g2], vec![a, b], t))
        }
        Family::SliderCrank => {
            let dy = p[2] - a[1];
            let s = p[1] * p[1] - dy * dy;
            if s < 0.0 {
                return None;
            }
            let b = [a[0] + s.sqrt(), p[2]];
            let u = [(b[0] - a[0]) / p[1], (b[1] - a[1]) / p[1]];
            let t = [a[0] + p[1] * (p[3] * u[0] - p[4] * u[1]), a[1] + p[1] * (p[3] * u[1] + p[4] * u[0])];
            Some((vec![[0.0, 0.0]], vec![a, b], t))
        }
        Family::GearedFiveBar => {
            let g2 = [1.0, 0.0];
            let th2 = -th + p[4];
            let a2 = [g2[0] + p[1] * th2.cos(), p[1] * th2.sin()];
            let t = circle_x(a, p[2], a2, p[3])?;
            Some((vec![[0.0, 0.0], g2], vec![a, a2], t))
        }
    }
}

pub fn curve(f: Family, p: &[f64]) -> Option<Vec<P2>> {
    (0..N).map(|k| pose(f, p, TAU * k as f64 / N as f64).map(|x| x.2)).collect()
}

/// Centre, scale to unit RMS radius.
pub fn normalise(c: &[P2]) -> (Vec<P2>, P2, f64) {
    let n = c.len() as f64;
    let m = [c.iter().map(|p| p[0]).sum::<f64>() / n, c.iter().map(|p| p[1]).sum::<f64>() / n];
    let r = (c.iter().map(|p| (p[0] - m[0]).powi(2) + (p[1] - m[1]).powi(2)).sum::<f64>() / n).sqrt().max(1e-12);
    (c.iter().map(|p| [(p[0] - m[0]) / r, (p[1] - m[1]) / r]).collect(), m, r)
}

/// Resample a polyline (open or closed) to `N` points by arc length.
pub fn resample(c: &[P2], closed: bool) -> Vec<P2> {
    let mut pts = c.to_vec();
    if closed && let Some(f) = c.first() {
        pts.push(*f);
    }
    let seg: Vec<f64> = pts.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt()).collect();
    let total: f64 = seg.iter().sum();
    if total <= 0.0 || pts.len() < 2 {
        return vec![c.first().copied().unwrap_or([0.0, 0.0]); N];
    }
    let mut out = Vec::with_capacity(N);
    let (mut i, mut acc) = (0, 0.0);
    for k in 0..N {
        let s = total * k as f64 / if closed { N as f64 } else { (N - 1) as f64 };
        while i < seg.len() - 1 && acc + seg[i] < s {
            acc += seg[i];
            i += 1;
        }
        let t = if seg[i] > 0.0 { ((s - acc) / seg[i]).clamp(0.0, 1.0) } else { 0.0 };
        out.push([pts[i][0] + t * (pts[i + 1][0] - pts[i][0]), pts[i][1] + t * (pts[i + 1][1] - pts[i][1])]);
    }
    out
}

/// Rotation/start/scale-invariant descriptor: |c_k| / |c_±1| for k in −6..=6.
pub fn descriptor(c: &[P2]) -> Vec<f64> {
    let (c, _, _) = normalise(&resample(c, true));
    let n = c.len() as f64;
    let mut mags = Vec::new();
    for k in -6i32..=6 {
        if k == 0 {
            continue;
        }
        let (mut re, mut im) = (0.0, 0.0);
        for (j, p) in c.iter().enumerate() {
            let a = -TAU * k as f64 * j as f64 / n;
            re += p[0] * a.cos() - p[1] * a.sin();
            im += p[0] * a.sin() + p[1] * a.cos();
        }
        mags.push((re * re + im * im).sqrt() / n);
    }
    mags
}

/// Best similarity alignment of `c` onto `t` (both resampled closed curves):
/// returns (rms error in normalised units, scale, rotation, translation, shift, reversed).
pub fn align(c: &[P2], t: &[P2]) -> Align {
    let (cn, cm, cr) = normalise(c);
    let (tn, tm, tr) = normalise(t);
    let mut best = Align { err: f64::MAX, scale: 1.0, rot: 0.0, trans: [0.0, 0.0] };
    for rev in [false, true] {
        for s in 0..N {
            let (mut sxx, mut sxy) = (0.0, 0.0);
            for k in 0..N {
                let j = if rev { (s + N - k) % N } else { (s + k) % N };
                let (a, b) = (cn[j], tn[k]);
                sxx += a[0] * b[0] + a[1] * b[1];
                sxy += a[0] * b[1] - a[1] * b[0];
            }
            let rot = sxy.atan2(sxx);
            let (co, si) = (rot.cos(), rot.sin());
            let mut e = 0.0;
            for k in 0..N {
                let j = if rev { (s + N - k) % N } else { (s + k) % N };
                let a = cn[j];
                let r = [co * a[0] - si * a[1] - tn[k][0], si * a[0] + co * a[1] - tn[k][1]];
                e += r[0] * r[0] + r[1] * r[1];
            }
            let e = (e / N as f64).sqrt();
            if e < best.err {
                let scale = tr / cr;
                // x_t = tm + scale * R (x_c - cm)
                let rc = [co * cm[0] - si * cm[1], si * cm[0] + co * cm[1]];
                best = Align { err: e, scale, rot, trans: [tm[0] - scale * rc[0], tm[1] - scale * rc[1]] };
            }
        }
    }
    best
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct Align {
    pub err: f64,
    pub scale: f64,
    pub rot: f64,
    pub trans: P2,
}

impl Align {
    pub fn apply(&self, p: P2) -> P2 {
        let (c, s) = (self.rot.cos(), self.rot.sin());
        [self.trans[0] + self.scale * (c * p[0] - s * p[1]), self.trans[1] + self.scale * (s * p[0] + c * p[1])]
    }
}

/// Deterministic LCG (seeded; studies must be reproducible).
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407))
    }
    pub fn f(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

pub struct Atlas {
    pub entries: Vec<(Family, Vec<f64>, Vec<f64>)>, // family, params, descriptor
    pub build_ms: f64,
}

pub fn build_atlas(per_family: usize, seed: u64) -> Atlas {
    let t0 = std::time::Instant::now();
    let mut rng = Rng::new(seed);
    let mut entries = Vec::new();
    for f in Family::ALL {
        let mut tries = 0;
        let mut kept = 0;
        while kept < per_family && tries < per_family * 20 {
            tries += 1;
            let p: Vec<f64> = f.space().iter().map(|(_, lo, hi)| lo + (hi - lo) * rng.f()).collect();
            if let Some(c) = curve(f, &p) {
                entries.push((f, p, descriptor(&c)));
                kept += 1;
            }
        }
    }
    Atlas { entries, build_ms: t0.elapsed().as_secs_f64() * 1e3 }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Candidate {
    pub family: Family,
    pub params: Vec<f64>,
    pub err: f64,
    pub align: Align,
    /// The candidate's curve, placed on the target.
    pub curve: Vec<P2>,
    /// Ground pivots placed on the target (for committing as a skeleton).
    pub pivots: Vec<P2>,
}

fn cost(f: Family, p: &[f64], target: &[P2]) -> f64 {
    let in_bounds = f.space().iter().zip(p).all(|((_, lo, hi), v)| *v >= lo * 0.5 && *v <= hi * 1.5 + 0.5);
    if !in_bounds {
        return 1e3;
    }
    match curve(f, p) {
        Some(c) => align(&resample(&c, true), target).err,
        None => 1e3,
    }
}

fn nelder_mead(f: Family, x0: &[f64], target: &[P2], iters: usize) -> (Vec<f64>, f64) {
    let n = x0.len();
    let mut simplex: Vec<(Vec<f64>, f64)> = (0..=n)
        .map(|i| {
            let mut x = x0.to_vec();
            if i > 0 {
                let (_, lo, hi) = f.space()[i - 1];
                x[i - 1] += 0.05 * (hi - lo);
            }
            let c = cost(f, &x, target);
            (x, c)
        })
        .collect();
    for _ in 0..iters {
        simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
        let cen: Vec<f64> = (0..n).map(|k| simplex[..n].iter().map(|s| s.0[k]).sum::<f64>() / n as f64).collect();
        let worst = simplex[n].clone();
        let pt = |t: f64| -> Vec<f64> { (0..n).map(|k| cen[k] + t * (worst.0[k] - cen[k])).collect() };
        let r = pt(-1.0);
        let fr = cost(f, &r, target);
        if fr < simplex[0].1 {
            let e = pt(-2.0);
            let fe = cost(f, &e, target);
            simplex[n] = if fe < fr { (e, fe) } else { (r, fr) };
        } else if fr < simplex[n - 1].1 {
            simplex[n] = (r, fr);
        } else {
            let c = pt(0.5);
            let fc = cost(f, &c, target);
            if fc < worst.1 {
                simplex[n] = (c, fc);
            } else {
                let best = simplex[0].0.clone();
                for s in simplex.iter_mut().skip(1) {
                    s.0 = (0..n).map(|k| best[k] + 0.5 * (s.0[k] - best[k])).collect();
                    s.1 = cost(f, &s.0, target);
                }
            }
        }
    }
    simplex.sort_by(|a, b| a.1.total_cmp(&b.1));
    simplex.swap_remove(0)
}

/// Retrieve the `k` nearest atlas entries per family, refine, return the best
/// `top` across families (best of each family first, for diversity).
pub fn synthesize(atlas: &Atlas, target_pts: &[P2], top: usize, refine_iters: usize) -> Vec<Candidate> {
    let target = resample(target_pts, true);
    let td = descriptor(&target);
    let mut cands = Vec::new();
    for f in Family::ALL {
        let mut near: Vec<(f64, &Vec<f64>)> = atlas
            .entries
            .iter()
            .filter(|e| e.0 == f)
            .map(|e| (e.2.iter().zip(&td).map(|(a, b)| (a - b).powi(2)).sum::<f64>(), &e.1))
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, p) in near.iter().take(top.div_ceil(2).max(3)) {
            let (x, _) = nelder_mead(f, p, &target, refine_iters);
            if let Some(c) = curve(f, &x) {
                let al = align(&resample(&c, true), &target);
                let pivots = pose(f, &x, 0.0).map(|q| q.0).unwrap_or_default();
                cands.push(Candidate { family: f, err: al.err, curve: c.iter().map(|q| al.apply(*q)).collect(), pivots: pivots.iter().map(|q| al.apply(*q)).collect(), params: x, align: al });
            }
        }
    }
    cands.sort_by(|a, b| a.err.total_cmp(&b.err));
    let mut out: Vec<Candidate> = Vec::new();
    for f in Family::ALL {
        if let Some(c) = cands.iter().find(|c| c.family == f) {
            out.push(c.clone());
        }
    }
    out.sort_by(|a, b| a.err.total_cmp(&b.err));
    for c in cands {
        if out.len() >= top {
            break;
        }
        if !out.iter().any(|o| o.family == c.family && o.params == c.params) {
            out.push(c);
        }
    }
    out.truncate(top);
    out
}
