use crate::fb::*;
use crate::q3::exact_period;

// ---- R: planar maximal-coordinate reference integrator (Lagrange multipliers, RK4, projection) ----
#[derive(Clone)]
pub struct Body { pub m: f64, pub j: f64 }
/// pin: (body i or None=ground, local si, body j, local sj) ; ground point = si in world
pub struct Pin { pub i: Option<usize>, pub si: [f64; 2], pub j: usize, pub sj: [f64; 2] }
pub struct Sys { pub bodies: Vec<Body>, pub pins: Vec<Pin>, pub g: f64, pub driver: Option<(usize, f64, f64)>, pub servo: Option<(usize, f64, f64)> }
// state: q = [x,y,th]*n ; v similarly
fn rot(t: f64, s: [f64; 2]) -> [f64; 2] { let (sn, c) = t.sin_cos(); [c * s[0] - sn * s[1], sn * s[0] + c * s[1]] }
fn jrot(t: f64, s: [f64; 2]) -> [f64; 2] { let r = rot(t, s); [-r[1], r[0]] }
fn solve_lin(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n).max_by(|&x, &y| a[x][c].abs().total_cmp(&a[y][c].abs())).unwrap();
        a.swap(c, p); b.swap(c, p);
        for r in c + 1..n {
            let f = a[r][c] / a[c][c];
            for k in c..n { let t = a[c][k]; a[r][k] -= f * t; }
            b[r] -= f * b[c];
        }
    }
    let mut x = vec![0.0; n];
    for c in (0..n).rev() {
        let mut s = b[c];
        for k in c + 1..n { s -= a[c][k] * x[k]; }
        x[c] = s / a[c][c];
    }
    x
}
impl Sys {
    fn rows(&self, q: &[f64]) -> (Vec<Vec<f64>>, Vec<f64>) { // Jacobian rows & position residuals
        let n = self.bodies.len() * 3;
        let mut jac = vec![]; let mut phi = vec![];
        for p in &self.pins {
            let pj = rot(q[3 * p.j + 2], p.sj);
            let (pi, jt) = match p.i { Some(i) => (rot(q[3 * i + 2], p.si), Some(jrot(q[3 * i + 2], p.si))), None => (p.si, None) };
            let wi = match p.i { Some(i) => [q[3 * i] + pi[0], q[3 * i + 1] + pi[1]], None => pi };
            let wj = [q[3 * p.j] + pj[0], q[3 * p.j + 1] + pj[1]];
            phi.push(wi[0] - wj[0]); phi.push(wi[1] - wj[1]);
            let mut r0 = vec![0.0; n]; let mut r1 = vec![0.0; n];
            if let (Some(i), Some(jt)) = (p.i, jt) { r0[3 * i] = 1.0; r1[3 * i + 1] = 1.0; r0[3 * i + 2] = jt[0]; r1[3 * i + 2] = jt[1]; }
            let jj = jrot(q[3 * p.j + 2], p.sj);
            r0[3 * p.j] -= 1.0; r1[3 * p.j + 1] -= 1.0; r0[3 * p.j + 2] -= jj[0]; r1[3 * p.j + 2] -= jj[1];
            jac.push(r0); jac.push(r1);
        }
        (jac, phi)
    }
    fn gamma(&self, q: &[f64], v: &[f64]) -> Vec<f64> {
        let mut g = vec![];
        for p in &self.pins {
            let pj = rot(q[3 * p.j + 2], p.sj);
            let wj2 = v[3 * p.j + 2].powi(2);
            let (a0, a1) = match p.i { Some(i) => { let pi = rot(q[3 * i + 2], p.si); let w2 = v[3 * i + 2].powi(2); (pi[0] * w2, pi[1] * w2) } None => (0.0, 0.0) };
            g.push(a0 - pj[0] * wj2); g.push(a1 - pj[1] * wj2);
        }
        g
    }
    /// acceleration with multipliers; t for the driver
    fn accel(&self, q: &[f64], v: &[f64], t: f64) -> Vec<f64> {
        let n = self.bodies.len() * 3;
        let (mut jac, _) = self.rows(q);
        let mut gam = self.gamma(q, v);
        let mut f = vec![0.0; n];
        for (i, b) in self.bodies.iter().enumerate() { f[3 * i + 1] = -b.m * self.g; }
        if let Some((c, w, _th0)) = self.driver { let mut r = vec![0.0; n]; r[3 * c + 2] = 1.0; jac.push(r); gam.push(0.0); let _ = (w, t); }
        if let Some((c, w, kd)) = self.servo { f[3 * c + 2] += kd * (w - v[3 * c + 2]); }
        let m = jac.len();
        let mut a = vec![vec![0.0; n + m]; n + m];
        let mut rhs = vec![0.0; n + m];
        for (i, b) in self.bodies.iter().enumerate() { a[3 * i][3 * i] = b.m; a[3 * i + 1][3 * i + 1] = b.m; a[3 * i + 2][3 * i + 2] = b.j; }
        for r in 0..m { for k in 0..n { a[k][n + r] = -jac[r][k]; a[n + r][k] = jac[r][k]; } rhs[n + r] = gam[r]; }
        for k in 0..n { rhs[k] = f[k]; }
        solve_lin(a, rhs)[..n].to_vec()
    }
    fn project(&self, q: &mut [f64], v: &mut [f64], t: f64) {
        let n = q.len();
        for _ in 0..3 {
            let (mut jac, mut phi) = self.rows(q);
            if let Some((c, w, th0)) = self.driver { let mut r = vec![0.0; n]; r[3 * c + 2] = 1.0; jac.push(r); phi.push(q[3 * c + 2] - th0 - w * t); }
            let m = jac.len();
            // minimum-norm correction: dq = -J^T (J J^T)^-1 phi
            let mut jj = vec![vec![0.0; m]; m];
            for a in 0..m { for b in 0..m { jj[a][b] = (0..n).map(|k| jac[a][k] * jac[b][k]).sum(); } }
            let lam = solve_lin(jj.clone(), phi.clone());
            for k in 0..n { q[k] -= (0..m).map(|r| jac[r][k] * lam[r]).sum::<f64>(); }
        }
        // velocity projection J v = d(driver)/dt
        let (mut jac, _) = self.rows(q);
        let mut rhs: Vec<f64> = jac.iter().map(|r| (0..n).map(|k| r[k] * v[k]).sum()).collect();
        if let Some((c, w, _)) = self.driver { let mut r = vec![0.0; n]; r[3 * c + 2] = 1.0; rhs.push(v[3 * c + 2] - w); jac.push(r); }
        let m = jac.len();
        let mut jj = vec![vec![0.0; m]; m];
        for a in 0..m { for b in 0..m { jj[a][b] = (0..n).map(|k| jac[a][k] * jac[b][k]).sum(); } }
        let lam = solve_lin(jj, rhs);
        for k in 0..n { v[k] -= (0..m).map(|r| jac[r][k] * lam[r]).sum::<f64>(); }
    }
    pub fn step(&self, q: &mut Vec<f64>, v: &mut Vec<f64>, t: f64, dt: f64) {
        let n = q.len();
        let f = |q: &[f64], v: &[f64]| (v.to_vec(), self.accel(q, v, t));
        let add = |a: &[f64], b: &[f64], s: f64| -> Vec<f64> { (0..n).map(|k| a[k] + s * b[k]).collect() };
        let (k1q, k1v) = f(q, v);
        let (k2q, k2v) = f(&add(q, &k1q, dt / 2.0), &add(v, &k1v, dt / 2.0));
        let (k3q, k3v) = f(&add(q, &k2q, dt / 2.0), &add(v, &k2v, dt / 2.0));
        let (k4q, k4v) = f(&add(q, &k3q, dt), &add(v, &k3v, dt));
        for k in 0..n {
            q[k] += dt / 6.0 * (k1q[k] + 2.0 * k2q[k] + 2.0 * k3q[k] + k4q[k]);
            v[k] += dt / 6.0 * (k1v[k] + 2.0 * k2v[k] + 2.0 * k3v[k] + k4v[k]);
        }
        self.project(q, v, t + dt);
    }
}

fn r_pendulum(dt: f64) -> (f64, f64) {
    let (l, r, g, phi0) = (1.0, 0.01, 9.81, 60f64.to_radians());
    let m = 1000.0 * 4.0 / 3.0 * std::f64::consts::PI * r * r * r;
    let s = Sys { bodies: vec![Body { m, j: 0.4 * m * r * r }], pins: vec![Pin { i: None, si: [0.0, 0.0], j: 0, sj: [0.0, l] }], g, driver: None, servo: None };
    let mut q = vec![l * phi0.sin(), -l * phi0.cos(), phi0];
    let mut v = vec![0.0; 3];
    let mut t = 0.0;
    let mut prev = phi0;
    let mut cross = vec![];
    while t < 12.0 {
        s.step(&mut q, &mut v, t, dt);
        t += dt;
        let phi = q[0].atan2(-q[1]);
        if prev > 0.0 && phi <= 0.0 { cross.push(t - dt + dt * prev / (prev - phi)); }
        prev = phi;
    }
    let per = (cross[cross.len() - 1] - cross[0]) / (cross.len() - 1) as f64;
    (per, exact_period(l, r, g, phi0))
}

/// R four-bar. servo: true = crank torque servo (kd) as L motor; false = prescribed crank angle (kinematic)
fn r_fourbar(grav: bool, servo: bool, dt: f64, secs: f64) -> f64 {
    let (a, b, _p) = truth(0.0);
    let o = [0.0, 0.0];
    let segs = [(o, a), (a, b), (b, Q)];
    let dens = 1000.0 * 0.02 * 0.02;
    let mut bodies = vec![]; let mut q = vec![]; let mut cs = vec![];
    for (p0, p1) in segs {
        let len = ((p1[0] - p0[0]).powi(2) + (p1[1] - p0[1]).powi(2)).sqrt();
        let m = dens * len;
        bodies.push(Body { m, j: m * (len * len + 0.0004) / 12.0 });
        let c = [(p0[0] + p1[0]) / 2.0, (p0[1] + p1[1]) / 2.0];
        let al = (p1[1] - p0[1]).atan2(p1[0] - p0[0]);
        q.extend([c[0], c[1], al]);
        cs.push((c, al));
    }
    let loc = |i: usize, p: [f64; 2]| { let d = [p[0] - cs[i].0[0], p[1] - cs[i].0[1]]; rot(-cs[i].1, d) };
    let pins = vec![
        Pin { i: None, si: o, j: 0, sj: loc(0, o) },
        Pin { i: Some(0), si: loc(0, a), j: 1, sj: loc(1, a) },
        Pin { i: Some(1), si: loc(1, b), j: 2, sj: loc(2, b) },
        Pin { i: None, si: Q, j: 2, sj: loc(2, Q) },
    ];
    let w = std::f64::consts::TAU;
    let sys = Sys { bodies, pins, g: if grav { 9.81 } else { 0.0 }, driver: if servo { None } else { Some((0, w, 0.0)) }, servo: if servo { Some((0, w, 1e4)) } else { None } };
    let (_, _, pt) = truth(0.0);
    let ploc = loc(1, pt);
    let mut v = vec![0.0; 9];
    if !servo { v[2] = w; // consistent initial velocities via projection
    }
    let mut t = 0.0;
    let mut dev = 0.0f64;
    let mut th = 0.0f64; let mut prev = 0.0f64;
    sys.project(&mut q, &mut v, 0.0);
    while t < secs {
        sys.step(&mut q, &mut v, t, dt);
        t += dt;
        let d = q[2] - prev; prev = q[2]; th += d; // q[2] is already unwrapped (integrated)
        let r = rot(q[5], ploc);
        let pl = [q[3] + r[0], q[4] + r[1]];
        let (_, _, tp) = truth(th);
        dev = dev.max(((pl[0] - tp[0]).powi(2) + (pl[1] - tp[1]).powi(2)).sqrt());
    }
    dev
}

pub fn run() -> String {
    let mut out = String::from("### Q5 R oracle (reference integrator: maximal coords, Lagrange multipliers, RK4 + position/velocity projection)\n\n#### Pendulum period (amplitude 60 deg, L = 1 m, bob r = 1 cm, 12 s)\n\n| dt | R period (s) | exact (s) | error |\n|---|---|---|---|\n");
    for dt in [1.0 / 60.0, 1.0 / 240.0, 1.0 / 1000.0] {
        let (p, e) = r_pendulum(dt);
        out += &format!("| {:.5} | {:.6} | {:.6} | {:+.2e} |\n", dt, p, e, p / e - 1.0);
    }
    // K trace
    let (th, pts) = k_trace(720);
    let mut kdev = 0.0f64; let mut kmax_edge = 0.0f64;
    for i in 0..720 {
        let ang = 0.0123 + i as f64 * 0.00873;
        let (_, _, tp) = truth(ang);
        let k = interp(&th, &pts, ang);
        let d = ((k[0] - tp[0]).powi(2) + (k[1] - tp[1]).powi(2)).sqrt();
        kdev = kdev.max(d);
        kmax_edge = kmax_edge.max(d);
    }
    out += &format!("\n#### Four-bar: coupler point P vs exact closed form P(theta), same crank angle\n\nK trace (gradiance-kinematics, 720 samples, linear interpolation in theta): max dev **{:.4} mm** (first K theta sample {:.5}, n = {})\n\n| tracer | gravity | Hz / dt | max P deviation from exact (mm) | extra |\n|---|---|---|---|---|\n", kdev * 1e3, th[0], th.len());
    for (grav, servo) in [(false, false), (true, false)] {
        for dt in [1.0 / 60.0, 1.0 / 240.0] {
            let d = r_fourbar(grav, servo, dt, 3.0);
            out += &format!("| R ({}) | {} | {:.0} Hz | {:.4} | |\n", if servo { "servo kd=1e4, like L motor" } else { "prescribed crank angle" }, grav, 1.0 / dt, d * 1e3);
        }
    }
    for style in [Style::Imp3d, Style::Reduced, Style::Multibody] {
        for grav in [false, true] {
            for (hz, it, pgs) in [(60.0f32, 4usize, 1usize), (60.0, 8, 4), (120.0, 8, 1)] {
                let r = run_fb(style, grav, hz, it, pgs, 3.0);
                out += &format!("| L {:?} | {} | {} Hz iters {}/{} | {:.4} | closure {:.4} mm |\n", style, grav, hz, it, pgs, r.p_dev * 1e3, r.closure * 1e3);
            }
        }
    }
    let _ = kmax_edge;
    out
}
