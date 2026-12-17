//! Throwaway S-7/S-9 studies helpers.
use gradiance_kinematics::synth::Rng;
use rapier3d::glamx::Quat;
use rapier3d::prelude::*;
pub type P2 = [f64; 2];

pub fn dyad(a: P2, ra: f64, b: P2, rb: f64, sign: f64) -> Option<P2> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let dd = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if dd < 1e-12 || dd > ra + rb || dd < (ra - rb).abs() { return None; }
    let x = (ra * ra - rb * rb + dd * dd) / (2.0 * dd);
    let h = (ra * ra - x * x).max(0.0).sqrt() * sign;
    let (ux, uy) = (d[0] / dd, d[1] / dd);
    Some([a[0] + x * ux - h * uy, a[1] + x * uy + h * ux])
}

/// Four-bar params: [crank, coupler, rocker, px, py]; ground = 1 along x.
pub fn fourbar_pose(p: &[f64], th: f64) -> Option<(P2, P2, P2)> {
    let a = [p[0] * th.cos(), p[0] * th.sin()];
    let b = dyad(a, p[1], [1.0, 0.0], p[2], 1.0)?;
    let u = [(b[0] - a[0]) / p[1], (b[1] - a[1]) / p[1]];
    let t = [a[0] + p[1] * (p[3] * u[0] - p[4] * u[1]), a[1] + p[1] * (p[3] * u[1] + p[4] * u[0])];
    Some((a, b, t))
}
pub fn fourbar_curve(p: &[f64], n: usize) -> Option<Vec<P2>> {
    (0..n).map(|k| fourbar_pose(p, std::f64::consts::TAU * k as f64 / n as f64).map(|x| x.2)).collect()
}
/// Random Grashof-ish four-bar that assembles at every sampled angle.
pub fn random_fourbar(rng: &mut Rng) -> Vec<f64> {
    loop {
        let p = vec![0.15 + 0.2 * rng.f(), 0.8 + 0.8 * rng.f(), 0.8 + 0.8 * rng.f(), -0.5 + 1.5 * rng.f(), -0.8 + 1.6 * rng.f()];
        if fourbar_curve(&p, 64).is_some() { return p; }
    }
}

fn fnv(h: &mut u64, x: u64) { *h ^= x; *h = h.wrapping_mul(0x100000001b3); }
pub fn hash_pts(pts: &[P2]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for p in pts { fnv(&mut h, p[0].to_bits()); fnv(&mut h, p[1].to_bits()); }
    h
}

/// Rapier rollout: 2 s @ 120 Hz, crank motor 2*pi rad/s, gravity on. Returns coupler-point trace.
pub fn rapier_rollout(p: &[f64], steps: usize) -> Vec<P2> {
    let (a, b, _) = fourbar_pose(p, 0.0).unwrap();
    let g2 = [1.0, 0.0];
    let v3 = |q: P2| Vector::new(q[0] as f32, q[1] as f32, 0.0);
    let mut w = PhysicsWorld::new();
    w.gravity = Vector::new(0.0, if std::env::var("NOG").is_ok() { 0.0 } else { -9.81 }, 0.0);
    w.integration_parameters.dt = 1.0 / 120.0;
    let ground = w.insert_body(RigidBodyBuilder::fixed());
    let mut mk = |s: P2, e: P2| {
        let (dx, dy) = (e[0] - s[0], e[1] - s[1]);
        let l = (dx * dx + dy * dy).sqrt();
        let mid = [(s[0] + e[0]) / 2.0, (s[1] + e[1]) / 2.0];
        let rb = RigidBodyBuilder::dynamic().pose(Pose::from_parts(v3(mid), Quat::from_rotation_z(dy.atan2(dx) as f32)));
        let h = w.insert_body(rb);
        w.insert_collider(ColliderBuilder::cuboid(l as f32 / 2.0, 0.02, 0.02).density(1000.0).collision_groups(InteractionGroups::none()), Some(h));
        (h, l as f32)
    };
    let (hc, lc) = mk([0.0, 0.0], a);
    let (hp, lp) = mk(a, b);
    let (hr, lr) = mk(b, g2);
    let ax = |x: f32| Vector::new(x, 0.0, 0.0);
    let pin = |h1: RigidBodyHandle, a1: Vector, h2: RigidBodyHandle, a2: Vector, motor: bool, w: &mut PhysicsWorld| {
        let mut r = RevoluteJointBuilder::new(Vector::Z).local_anchor1(a1).local_anchor2(a2);
        if motor { r = r.motor_model(MotorModel::ForceBased).motor_velocity(std::f32::consts::TAU, std::env::var("MF").ok().and_then(|s| s.parse().ok()).unwrap_or(1e4)).motor_max_force(1e6); }
        w.insert_impulse_joint(h1, h2, r.build());
    };
    pin(ground, Vector::ZERO, hc, ax(-lc / 2.0), true, &mut w);
    pin(hc, ax(lc / 2.0), hp, ax(-lp / 2.0), false, &mut w);
    pin(hp, ax(lp / 2.0), hr, ax(-lr / 2.0), false, &mut w);
    pin(hr, ax(lr / 2.0), ground, v3(g2), false, &mut w);
    let (cpx, cpy) = (p[3] as f32, p[4] as f32);
    let mut out = Vec::with_capacity(steps);
    for _ in 0..steps {
        w.step_with_events(&(), &());
        // coupler body frame: x along a->b, origin at midpoint
        let pos = w.bodies[hp].position() * Vector::new(-lp / 2.0 + lp * cpx, lp * cpy, 0.0);
        out.push([pos.x as f64, pos.y as f64]);
    }
    out
}

// ---------- CMA-ES (small) ----------
pub fn normal(rng: &mut Rng) -> f64 {
    let (u, v) = (rng.f().max(1e-300), rng.f());
    (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
}
fn jacobi(a: &mut Vec<Vec<f64>>, n: usize) -> (Vec<f64>, Vec<Vec<f64>>) {
    let mut v = vec![vec![0.0; n]; n];
    for i in 0..n { v[i][i] = 1.0; }
    for _ in 0..60 {
        let mut off = 0.0;
        for i in 0..n { for j in 0..i { off += a[i][j] * a[i][j]; } }
        if off < 1e-22 { break; }
        for p in 0..n { for q in 0..p {
            if a[p][q].abs() < 1e-300 { continue; }
            let th = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
            let t = th.signum() / (th.abs() + (th * th + 1.0).sqrt());
            let t = if th == 0.0 { 1.0 } else { t };
            let c = 1.0 / (t * t + 1.0).sqrt(); let s = t * c;
            for k in 0..n { let (akp, akq) = (a[k][p], a[k][q]); a[k][p] = c * akp - s * akq; a[k][q] = s * akp + c * akq; }
            for k in 0..n { let (apk, aqk) = (a[p][k], a[q][k]); a[p][k] = c * apk - s * aqk; a[q][k] = s * apk + c * aqk; }
            for k in 0..n { let (vkp, vkq) = (v[k][p], v[k][q]); v[k][p] = c * vkp - s * vkq; v[k][q] = s * vkp + c * vkq; }
        } }
    }
    ((0..n).map(|i| a[i][i]).collect(), v)
}
pub struct CmaResult { pub x: Vec<f64>, pub f: f64, pub evals: usize, pub trace: Vec<(usize, f64)> }
/// IPOP-CMA-ES. Stops at `budget` evals, `target` cost, or `deadline`.
pub fn cmaes(f: &dyn Fn(&[f64]) -> f64, x0: &[f64], sigma0: f64, budget: usize, target: f64, deadline: std::time::Instant, seed: u64) -> CmaResult {
    let n = x0.len();
    let mut rng = Rng::new(seed);
    let mut best = CmaResult { x: x0.to_vec(), f: f64::MAX, evals: 0, trace: vec![] };
    let mut evals = 0usize;
    let mut lam = 4 + (3.0 * (n as f64).ln()) as usize;
    let mut mean0 = x0.to_vec();
    'outer: loop {
        let mu = lam / 2;
        let mut w: Vec<f64> = (0..mu).map(|i| ((lam as f64 + 1.0) / 2.0).ln() - ((i + 1) as f64).ln()).collect();
        let sw: f64 = w.iter().sum(); w.iter_mut().for_each(|x| *x /= sw);
        let mueff = 1.0 / w.iter().map(|x| x * x).sum::<f64>();
        let nf = n as f64;
        let cc = (4.0 + mueff / nf) / (nf + 4.0 + 2.0 * mueff / nf);
        let cs = (mueff + 2.0) / (nf + mueff + 5.0);
        let c1 = 2.0 / ((nf + 1.3).powi(2) + mueff);
        let cmu = (1.0f64 - c1).min(2.0 * (mueff - 2.0 + 1.0 / mueff) / ((nf + 2.0).powi(2) + mueff));
        let damps = 1.0 + 2.0 * (((mueff - 1.0) / (nf + 1.0)).sqrt() - 1.0).max(0.0) + cs;
        let chi = nf.sqrt() * (1.0 - 1.0 / (4.0 * nf) + 1.0 / (21.0 * nf * nf));
        let mut mean = mean0.clone();
        let mut sigma = sigma0;
        let mut c = vec![vec![0.0; n]; n]; for i in 0..n { c[i][i] = 1.0; }
        let (mut pc, mut ps) = (vec![0.0; n], vec![0.0; n]);
        let (mut bm, mut dd) = (c.clone(), vec![1.0; n]);
        let mut gn = 0;
        loop {
            if evals + lam > budget || std::time::Instant::now() > deadline { break 'outer; }
            // sample
            let mut pop: Vec<(f64, Vec<f64>, Vec<f64>)> = (0..lam).map(|_| {
                let z: Vec<f64> = (0..n).map(|_| normal(&mut rng)).collect();
                let y: Vec<f64> = (0..n).map(|i| (0..n).map(|j| bm[i][j] * dd[j] * z[j]).sum()).collect();
                let x: Vec<f64> = (0..n).map(|i| mean[i] + sigma * y[i]).collect();
                (f(&x), x, y)
            }).collect();
            evals += lam;
            pop.sort_by(|a, b| a.0.total_cmp(&b.0));
            if pop[0].0 < best.f { best.f = pop[0].0; best.x = pop[0].1.clone(); best.trace.push((evals, best.f)); }
            best.evals = evals;
            if best.f <= target { break 'outer; }
            let mut yw = vec![0.0; n];
            for i in 0..mu { for k in 0..n { yw[k] += w[i] * pop[i].2[k]; } }
            for k in 0..n { mean[k] += sigma * yw[k]; }
            // C^-1/2 yw = B D^-1 B^T yw
            let bt: Vec<f64> = (0..n).map(|j| (0..n).map(|i| bm[i][j] * yw[i]).sum::<f64>() / dd[j]).collect();
            let inv: Vec<f64> = (0..n).map(|i| (0..n).map(|j| bm[i][j] * bt[j]).sum()).collect();
            for k in 0..n { ps[k] = (1.0 - cs) * ps[k] + (cs * (2.0 - cs) * mueff).sqrt() * inv[k]; }
            let psn = ps.iter().map(|x| x * x).sum::<f64>().sqrt();
            let hs = if psn / (1.0 - (1.0 - cs).powi(2 * (gn + 1))).sqrt() / chi < 1.4 + 2.0 / (nf + 1.0) { 1.0 } else { 0.0 };
            for k in 0..n { pc[k] = (1.0 - cc) * pc[k] + hs * (cc * (2.0 - cc) * mueff).sqrt() * yw[k]; }
            for i in 0..n { for j in 0..n {
                let mut rm = 0.0; for k in 0..mu { rm += w[k] * pop[k].2[i] * pop[k].2[j]; }
                c[i][j] = (1.0 - c1 - cmu) * c[i][j] + c1 * (pc[i] * pc[j] + (1.0 - hs) * cc * (2.0 - cc) * c[i][j]) + cmu * rm;
            } }
            sigma *= ((cs / damps) * (psn / chi - 1.0)).exp().min(2.0);
            gn += 1;
            if gn % 1 == 0 {
                let mut cc2 = c.clone();
                for i in 0..n { for j in 0..i { let m = (cc2[i][j] + cc2[j][i]) / 2.0; cc2[i][j] = m; cc2[j][i] = m; } }
                let (ev, vecs) = jacobi(&mut cc2, n);
                dd = ev.iter().map(|x| x.max(1e-30).sqrt()).collect();
                bm = vecs;
            }
            let dmax = dd.iter().cloned().fold(0.0, f64::max);
            if sigma * dmax < 1e-13 || pop[lam.min(pop.len()) - 1].0 - pop[0].0 < 1e-16 && gn > 10 { break; }
        }
        lam *= 2;
        mean0 = x0.iter().map(|x| x + sigma0 * normal(&mut rng)).collect();
    }
    best
}

pub fn chamfer(a: &[P2], b: &[P2]) -> f64 {
    let one = |x: &[P2], y: &[P2]| -> f64 {
        x.iter().map(|p| y.iter().map(|q| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).fold(f64::MAX, f64::min)).sum::<f64>() / x.len() as f64
    };
    (one(a, b) + one(b, a)).sqrt()
}
pub fn angle_rms(a: &[P2], b: &[P2]) -> f64 {
    (a.iter().zip(b).map(|(p, q)| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sum::<f64>() / a.len() as f64).sqrt()
}

// ---------- Jansen ----------
pub const JANSEN: [f64; 13] = [38.0, 41.5, 39.3, 40.1, 55.8, 39.4, 36.7, 65.7, 49.0, 50.0, 61.9, 7.8, 15.0];
/// Foot position at crank angle th. v = [a,b,c,d,e,f,g,h,i,j,k,l,m]; `topo` chooses the bar assignment, `sg` the 5 branch signs.
pub fn jansen_foot(v: &[f64], th: f64, sg: [f64; 5]) -> Option<P2> {
    let (a, b, c, d, e, f, g, h, i, j, k, l, m) = (v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7], v[8], v[9], v[10], v[11], v[12]);
    let _ = (e, f);
    let g1 = [0.0, 0.0];
    let o = [a, l];
    let bb = [o[0] + m * th.cos(), o[1] + m * th.sin()];
    let cc = dyad(g1, b, bb, j, sg[0])?;      // b: G1-C, j: B-C
    let dd = dyad(g1, c, bb, k, sg[1])?;      // c: G1-D, k: B-D
    let ee = dyad(cc, d, dd, e, sg[2])?;      // d: C-E, e: D-E
    let ff = dyad(dd, f, ee, g, sg[3])?;      // f: D-F, g: E-F
    dyad(ee, h, ff, i, sg[4])                 // h: E-foot, i: F-foot
}
pub fn jansen_curve(v: &[f64], n: usize, sg: [f64; 5]) -> Option<Vec<P2>> {
    (0..n).map(|k| jansen_foot(v, std::f64::consts::TAU * k as f64 / n as f64, sg)).collect()
}
