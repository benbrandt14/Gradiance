//! four-bar geometry: closed-form truth, K trace, rapier L build
use gradiance_kinematics::solve::*;
use gradiance_s1::common::*;

pub const A_LEN: f64 = 0.1;
pub const B_LEN: f64 = 0.35;
pub const C_LEN: f64 = 0.3;
pub const Q: [f64; 2] = [0.4, 0.0];
pub fn ap() -> f64 { (0.1f64 * 0.1 + 0.25 * 0.25).sqrt() }
pub fn bp() -> f64 { (0.16f64 * 0.16 + 0.046 * 0.046).sqrt() }

/// exact pose at crank angle th: (A, B, P)
pub fn truth(th: f64) -> ([f64; 2], [f64; 2], [f64; 2]) {
    let a = [A_LEN * th.cos(), A_LEN * th.sin()];
    let d = [Q[0] - a[0], Q[1] - a[1]];
    let dl = (d[0] * d[0] + d[1] * d[1]).sqrt();
    let e = [d[0] / dl, d[1] / dl];
    let x = (dl * dl + B_LEN * B_LEN - C_LEN * C_LEN) / (2.0 * dl);
    let h = (B_LEN * B_LEN - x * x).max(0.0).sqrt();
    let b = [a[0] + x * e[0] - h * e[1], a[1] + x * e[1] + h * e[0]];
    // branch: upper at theta=0 means +perp  (perp=(-ey,ex)); at th=0 e=(1,0)-> b.y>0 with +h. Keep +.
    let u = [(b[0] - a[0]) / B_LEN, (b[1] - a[1]) / B_LEN];
    let xp = (B_LEN * B_LEN + ap() * ap() - bp() * bp()) / (2.0 * B_LEN);
    let yp = (ap() * ap() - xp * xp).max(0.0).sqrt();
    let p = [a[0] + xp * u[0] - yp * u[1], a[1] + xp * u[1] + yp * u[0]];
    (a, b, p)
}

/// K trace (gradiance-kinematics) of P: (thetas, pts)
pub fn k_trace(samples: usize) -> (Vec<f64>, Vec<[f64; 2]>) {
    let z = [0.0, 0.0, 1.0];
    let (a, b, p) = truth(0.0);
    let mut s = System::default();
    s.pts = vec![[0.0, 0.0, 0.0], [Q[0], Q[1], 0.0], [a[0], a[1], 0.0], [b[0], b[1], 0.0], [p[0], p[1], 0.0]];
    s.fixed = vec![true, true, false, false, false];
    let tag = |w| Tag { node: 0, what: w };
    for i in 2..5 {
        s.cons.push((Con::OnPlane { p: i, o: [0.0; 3], n: z }, tag("planar")));
    }
    s.cons.push((Con::Dist { a: 0, b: 2, len: A_LEN }, tag("bar")));
    s.cons.push((Con::Dist { a: 2, b: 3, len: B_LEN }, tag("bar")));
    s.cons.push((Con::Dist { a: 3, b: 1, len: C_LEN }, tag("bar")));
    s.cons.push((Con::Dist { a: 2, b: 4, len: ap() }, tag("bar")));
    s.cons.push((Con::Dist { a: 3, b: 4, len: bp() }, tag("bar")));
    s.cons.push((Con::Crank { c: 0, t: 2, n: z, u: [1.0, 0.0, 0.0], theta: 0.0 }, tag("driver")));
    s.solve(50, 1e-12);
    let t = gradiance_kinematics::mech::trace(&s, 4, samples);
    (t.theta, t.pts.iter().map(|p| [p[0], p[1]]).collect())
}

/// interpolate a closed trace (theta increasing from th0+step .. th0+2pi)
pub fn interp(th: &[f64], pts: &[[f64; 2]], q: f64) -> [f64; 2] {
    let n = th.len();
    let t0 = th[0] - (th[1] - th[0]); // th0
    let tau = std::f64::consts::TAU;
    let mut x = (q - t0).rem_euclid(tau) + t0; // in [t0, t0+2pi)
    if x < th[0] {
        x += 0.0;
    }
    // find segment, with wraparound between pts[n-1] and pts[0]
    let step = th[1] - th[0];
    let f = (x - th[0]) / step;
    let i = f.floor() as i64;
    let fr = f - i as f64;
    let (i0, i1) = (i.rem_euclid(n as i64) as usize, (i + 1).rem_euclid(n as i64) as usize);
    [pts[i0][0] * (1.0 - fr) + pts[i1][0] * fr, pts[i0][1] * (1.0 - fr) + pts[i1][1] * fr]
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style { Imp3d, Reduced, Multibody }

pub struct FbRes { pub p_dev: f64, pub closure: f64, pub rate_err: f64, pub oop: f64, pub ms: f64, pub nmb: usize }

fn local(c: [f64; 2], alpha: f64, p: [f64; 2]) -> Vector {
    let (s, co) = alpha.sin_cos();
    let d = [p[0] - c[0], p[1] - c[1]];
    v((co * d[0] + s * d[1]) as f32, (-s * d[0] + co * d[1]) as f32, 0.0)
}

pub fn run_fb(style: Style, grav: bool, hz: f32, iters: usize, pgs: usize, secs: f32) -> FbRes {
    let mut w = new_world(1.0 / hz, if grav { v(0.0, -9.81, 0.0) } else { Vector::ZERO });
    w.integration_parameters.num_solver_iterations = iters;
    w.integration_parameters.num_internal_pgs_iterations = pgs;
    let (a, b, p) = truth(0.0);
    let o = [0.0, 0.0];
    let segs = [(o, a), (a, b), (b, Q)];
    let ground = w.insert_body(RigidBodyBuilder::fixed());
    let mut hs = vec![];
    let mut cs = vec![];
    for (p0, p1) in segs {
        let c = [(p0[0] + p1[0]) / 2.0, (p0[1] + p1[1]) / 2.0];
        let len = ((p1[0] - p0[0]).powi(2) + (p1[1] - p0[1]).powi(2)).sqrt();
        let alpha = (p1[1] - p0[1]).atan2(p1[0] - p0[0]);
        let mut bb = RigidBodyBuilder::dynamic().pose(Pose::from_parts(v(c[0] as f32, c[1] as f32, 0.0), Quat::from_rotation_z(alpha as f32)));
        if style == Style::Reduced {
            bb = bb.locked_axes(LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED_X | LockedAxes::ROTATION_LOCKED_Y);
        }
        let h = w.insert_body(bb);
        w.insert_collider(ColliderBuilder::cuboid(len as f32 / 2.0, 0.01, 0.01).density(1000.0).collision_groups(InteractionGroups::none()), Some(h));
        hs.push(h);
        cs.push((c, alpha));
    }
    let omega = std::f32::consts::TAU;
    // joint between body (or ground) i and j at world point
    let jt = |w: &mut PhysicsWorld, b1: Option<usize>, b2: usize, pt: [f64; 2], motor: bool, mb: bool| {
        let (h1, l1) = match b1 { Some(i) => (hs[i], local(cs[i].0, cs[i].1, pt)), None => (ground, v(pt[0] as f32, pt[1] as f32, 0.0)) };
        let l2 = local(cs[b2].0, cs[b2].1, pt);
        let rq1 = match b1 { Some(i) => Quat::from_rotation_z(cs[i].1 as f32), None => Quat::IDENTITY };
        let rq2 = Quat::from_rotation_z(cs[b2].1 as f32);
        let jj: GenericJoint = if mb {
            hinge_frames(l1, rq1, l2, rq2, if motor { Some(omega) } else { None })
        } else if style == Style::Reduced {
            let mut g = GenericJointBuilder::new(JointAxesMask::LIN_X | JointAxesMask::LIN_Y).local_anchor1(l1).local_anchor2(l2);
            if motor {
                g = g.motor_velocity(JointAxis::AngZ, omega, 1e4).motor_max_force(JointAxis::AngZ, 1e6);
            }
            g.build()
        } else {
            let mut r = RevoluteJointBuilder::new(Vector::Z).local_anchor1(l1).local_anchor2(l2);
            if motor {
                r = r.motor_velocity(omega, 1e4).motor_max_force(1e6);
            }
            r.build().into()
        };
        if mb {
            let _ = w.multibody_joints.insert(h1, hs[b2], jj, true);
        } else {
            w.insert_impulse_joint(h1, hs[b2], jj);
        }
    };
    let mb = style == Style::Multibody;
    jt(&mut w, None, 0, o, true, mb);
    jt(&mut w, Some(0), 1, a, false, mb);
    jt(&mut w, Some(1), 2, b, false, mb);
    jt(&mut w, None, 2, Q, false, false); // loop closure always impulse
    if style == Style::Multibody && std::env::var("MB_DAMP").is_err() { zero_mb_damping(&mut w, &hs); }
    let nmb = w.multibody_joints.multibodies().count();
    let p_loc = local(cs[1].0, cs[1].1, p);
    let steps = (secs * hz) as usize;
    let (mut dev, mut clo, mut oop) = (0.0f64, 0.0f64, 0.0f64);
    let mut ang = 0.0f64;
    let mut prev = 0.0f64;
    let t0 = std::time::Instant::now();
    for _ in 0..steps {
        w.step();
        let c = &w.bodies[hs[0]];
        let q = c.rotation();
        let raw = (2.0 * (q.w as f64) * (q.z as f64)).atan2(1.0 - 2.0 * (q.z as f64) * (q.z as f64));
        let mut d = raw - prev;
        while d > std::f64::consts::PI { d -= std::f64::consts::TAU; }
        while d < -std::f64::consts::PI { d += std::f64::consts::TAU; }
        ang += d;
        prev = raw;
        let cp = w.bodies[hs[1]].position();
        let pl = cp * p_loc;
        let (_, _, tp) = truth(ang);
        dev = dev.max(((pl.x as f64 - tp[0]).powi(2) + (pl.y as f64 - tp[1]).powi(2)).sqrt());
        // closure at B: coupler end vs rocker start
        let cb = w.bodies[hs[1]].position() * local_inv(cs[1].0, cs[1].1, b, true);
        let rb = w.bodies[hs[2]].position() * local(cs[2].0, cs[2].1, b);
        clo = clo.max((cb - rb).length() as f64);
        for h in &hs {
            oop = oop.max(w.bodies[*h].translation().z.abs() as f64).max(oop_tilt_deg(w.bodies[*h].rotation()) * 1e-3);
        }
    }
    let ms = t0.elapsed().as_secs_f64() * 1e3 / steps as f64;
    let rate = ang / secs as f64;
    FbRes { p_dev: dev, closure: clo, rate_err: rate / omega as f64 - 1.0, oop, ms, nmb }
}
fn local_inv(c: [f64; 2], a: f64, p: [f64; 2], _x: bool) -> Vector { local(c, a, p) }
