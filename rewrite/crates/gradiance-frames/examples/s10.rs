#![allow(clippy::all)]
use rapier3d::glamx::{Quat, Vec3};
use rapier3d::prelude::*;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mech { M1, M2i, M2ii, M3, M5 }
impl Mech {
    fn name(&self) -> &'static str { match self { Mech::M1 => "M1", Mech::M2i => "M2i", Mech::M2ii => "M2ii", Mech::M3 => "M3", Mech::M5 => "M5" } }
}
fn v(x: f32, y: f32, z: f32) -> Vector { Vector::new(x, y, z) }
const PLANAR: JointAxesMask = JointAxesMask::from_bits_truncate(JointAxesMask::LIN_Z.bits() | JointAxesMask::ANG_X.bits() | JointAxesMask::ANG_Y.bits());
fn mask_or(a: JointAxesMask, b: JointAxesMask) -> JointAxesMask { JointAxesMask::from_bits_truncate(a.bits() | b.bits()) }
fn envf(k: &str, d: f32) -> f32 { std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(d) }

struct Att { af: Pose, frame: RigidBodyHandle, anchor: Option<RigidBodyHandle>, body: RigidBodyHandle, m: f32, iz: f32, v0: Vector, w0: Vector, moving: bool }
struct Sim { lock: LockedAxes, w: PhysicsWorld, mech: Mech, atts: Vec<Att>, all: Vec<RigidBodyHandle>, reaction: bool }

fn new_sim(mech: Mech, hz: f32, g: Vector) -> Sim {
    let mut w = PhysicsWorld::new();
    w.gravity = g;
    w.integration_parameters.dt = 1.0 / hz;
    w.integration_parameters.num_solver_iterations = envf("ITERS", 8.0) as usize;
    w.integration_parameters.num_internal_pgs_iterations = envf("PGS", 1.0) as usize;
    w.integration_parameters.num_internal_stabilization_iterations = envf("STAB", 1.0) as usize;
    Sim { lock: LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED_X | LockedAxes::ROTATION_LOCKED_Y, w, mech, atts: vec![], all: vec![], reaction: false }
}

/// attach a planar body (joint `mask` locked, in frame coordinates) to `frame`.
/// p_l: body pose in frame coordinates; q: joint anchor in body-local coords.
fn attach(s: &mut Sim, frame: RigidBodyHandle, p_l: Pose, q: Vector, mask: JointAxesMask, coll: ColliderBuilder, moving: bool, iz: f32) -> RigidBodyHandle {
    let fpose = *s.w.bodies[frame].position();
    let wp = fpose * p_l;
    let af = Pose::from_parts(p_l.translation + p_l.rotation * q, p_l.rotation);
    let mut bb = RigidBodyBuilder::dynamic().pose(wp).can_sleep(false);
    if s.mech == Mech::M5 { bb = bb.locked_axes(s.lock); }
    let h = s.w.insert_body(bb);
    s.w.insert_collider(coll, Some(h));
    let m = s.w.bodies[h].mass();
    let fr2 = Pose::from_parts(q, Quat::IDENTITY);
    let mut anchor = None;
    match s.mech {
        Mech::M1 => {
            let j = GenericJointBuilder::new(mask).local_frame1(af).local_frame2(fr2).build();
            s.w.multibody_joints.insert(frame, h, j, true).unwrap();
        }
        Mech::M5 => {
            let red = JointAxesMask::from_bits_truncate(mask.bits() & !PLANAR.bits());
            let j = GenericJointBuilder::new(red).local_frame1(af).local_frame2(fr2).build();
            s.w.insert_impulse_joint(frame, h, j);
        }
        Mech::M3 => {
            let j = GenericJointBuilder::new(mask).local_frame1(af).local_frame2(fr2).build();
            s.w.insert_impulse_joint(frame, h, j);
        }
        Mech::M2i | Mech::M2ii => {
            let apose = fpose * af;
            let j = GenericJointBuilder::new(mask).local_frame1(Pose::IDENTITY).local_frame2(fr2).build();
            let a;
            if !moving || std::env::var("FIXANCH").is_ok() {
                a = s.w.insert_body(RigidBodyBuilder::fixed().pose(apose));
            } else if s.mech == Mech::M2i {
                a = s.w.insert_body((if std::env::var("KPOS").is_ok() { RigidBodyBuilder::kinematic_position_based() } else { RigidBodyBuilder::kinematic_velocity_based() }).pose(apose));
            } else {
                let f = envf("ANCHOR_F", 0.1);
                let mp = MassProperties::new(Vector::ZERO, m * f, Vector::splat(m * f * 0.004 + 1e-4));
                a = s.w.insert_body(RigidBodyBuilder::dynamic().pose(apose).additional_mass_properties(mp).can_sleep(false));
                let wj = GenericJointBuilder::new(JointAxesMask::LOCKED_FIXED_AXES).local_frame1(af).local_frame2(Pose::IDENTITY).build();
                s.w.insert_impulse_joint(frame, a, wj);
                s.all.push(a);
            }
            s.w.multibody_joints.insert(a, h, j, true).unwrap();
            anchor = Some(a);
        }
    }
    s.atts.push(Att { af, frame, anchor, body: h, m, iz, v0: Vector::ZERO, w0: Vector::ZERO, moving });
    s.all.push(h);
    h
}

fn zero_damp(s: &mut Sim, extra: &[RigidBodyHandle]) {
    let hs: Vec<_> = s.all.iter().chain(extra.iter()).copied().collect();
    for b in hs {
        if let Some(l) = s.w.multibody_joints.rigid_body_link(b).copied() {
            if let Some(m) = s.w.multibody_joints.get_multibody_mut(l.multibody) { m.damping_mut().fill(0.0); }
        }
    }
}

fn step(s: &mut Sim) {
    let dt = s.w.integration_parameters.dt;
    if s.mech == Mech::M2i {
        for a in s.atts.iter_mut() {
            if !a.moving { continue; }
            let f = &s.w.bodies[a.frame];
            let (pf, vf, wf, c) = (*f.position(), f.linvel(), f.angvel(), f.center_of_mass());
            let tp = pf * a.af;
            let vel = vf + wf.cross(tp.translation - c);
            let an = &mut s.w.bodies[a.anchor.unwrap()];
            if std::env::var("KPOS").is_ok() {
                let dt = s.w.integration_parameters.dt;
                let pn = Pose::from_parts(tp.translation + vel * dt, Quat::from_scaled_axis(wf * dt) * tp.rotation);
                an.set_next_kinematic_position(pn);
            } else {
            an.set_position(tp, true);
            an.set_linvel(vel, true);
            an.set_angvel(wf, true);
            }
            let b = &s.w.bodies[a.body];
            a.v0 = b.linvel();
            a.w0 = b.angvel();
        }
    }
    if std::env::var("PROJ").is_ok() {
        let g = s.w.gravity;
        for a in s.atts.iter() {
            let n = *s.w.bodies[a.frame].rotation() * Vector::Z;
            let f = -n * (g.dot(n) * a.m);
            let b = &mut s.w.bodies[a.body];
            b.reset_forces(false);
            b.add_force(f, true);
        }
    }
    s.w.step();
    if s.mech == Mech::M2i && s.reaction {
        let g = s.w.gravity;
        for a in s.atts.iter() {
            if !a.moving { continue; }
            let b = &s.w.bodies[a.body];
            let j = (b.linvel() - a.v0) * a.m - g * (a.m * dt);
            let jt = (b.angvel() - a.w0) * a.iz;
            let pt = b.translation();
            let f = &mut s.w.bodies[a.frame];
            f.apply_impulse_at_point(-j, pt, true);
            f.apply_torque_impulse(-jt, true);
        }
    }
}

fn rot_x(deg: f32) -> Quat { Quat::from_rotation_x(deg.to_radians()) }
fn lin_ang_mask(lin: bool) -> JointAxesMask { if lin { JointAxesMask::LIN_X } else { JointAxesMask::empty() } }

// ---------- T1 + scale: box piles on a fixed frame ----------
fn build_piles(s: &mut Sim, frame: RigidBodyHandle, cols: usize, rows: usize, moving: bool) -> Vec<RigidBodyHandle> {
    let mut hs = vec![];
    for c in 0..cols {
        for k in 0..rows {
            let x = (c as f32 - (cols as f32 - 1.0) / 2.0) * 0.12;
            let h = attach(s, frame, Pose::translation(x, 0.05 + 0.1 * k as f32, 0.0), Vector::ZERO, PLANAR,
                ColliderBuilder::cuboid(0.05, 0.05, 0.05).density(1000.0).friction(0.5), moving, 0.0);
            hs.push(h);
        }
    }
    hs
}
fn floor_collider(w: f32) -> ColliderBuilder { ColliderBuilder::cuboid(w, 0.5, 0.5).position(Pose::translation(0.0, -0.5, 0.0)).density(0.0) }

fn t1(mech: Mech, n: usize, secs: f32) {
    let mut s = new_sim(mech, 60.0, v(0.0, -9.81, 0.0));
    let mut fp = Pose::from_parts(Vector::ZERO, if std::env::var("AXISY").is_ok() { Quat::from_rotation_y(envf("TILT", 30.0).to_radians()) } else { rot_x(envf("TILT", 30.0)) });
    let frame = s.w.insert_body(RigidBodyBuilder::fixed().pose(fp));
    s.w.insert_collider(floor_collider(10.0), Some(frame));
    let hs = if std::env::var("REF").is_ok() {
        // reference: LockedAxes in the world xy plane, gravity rotated into frame coords
        let tl = envf("TILT", 30.0).to_radians();
        s.w.gravity = v(0.0, -9.81 * tl.cos(), 9.81 * tl.sin());
        let fr = s.w.insert_body(RigidBodyBuilder::fixed());
        s.w.insert_collider(floor_collider(10.0), Some(fr));
        let mut hs = vec![];
        for k in 0..n {
            let h = s.w.insert_body(RigidBodyBuilder::dynamic().translation(v(0.0, 0.05 + 0.1 * k as f32, 0.0)).locked_axes(LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED_X | LockedAxes::ROTATION_LOCKED_Y).can_sleep(false));
            s.w.insert_collider(ColliderBuilder::cuboid(0.05, 0.05, 0.05).density(1000.0).friction(0.5), Some(h));
            hs.push(h);
        }
        fp = Pose::IDENTITY;
        hs
    } else { build_piles(&mut s, frame, 1, n, false) };
    zero_damp(&mut s, &[]);
    let steps = (secs * 60.0) as usize;
    let (mut zd, mut tilt, mut xd, mut ipr) = (0f32, 0f32, 0f32, 0f32);
    let inv = fp.inverse();
    let y0 = 0.05 + 0.1 * (n - 1) as f32;
    let t0 = Instant::now();
    let mut collapsed = false;
    for _ in 0..steps {
        step(&mut s);
        for h in &hs {
            let b = &s.w.bodies[*h];
            let l = inv * *b.position();
            zd = zd.max(l.translation.z.abs());
            xd = xd.max(l.translation.x.abs());
            let z = l.rotation * Vector::Z;
            tilt = tilt.max((z.x * z.x + z.y * z.y).sqrt().min(1.0).asin().to_degrees());
            ipr = (2.0 * l.rotation.z.atan2(l.rotation.w)).to_degrees().abs();
            if !(l.translation.y.abs() < 100.0) { collapsed = true; }
        }
        if collapsed { break; }
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / steps as f64;
    let top = inv * *s.w.bodies[*hs.last().unwrap()].position();
    println!("T1 {} n={} sag={:.4} xdrift={:.2e} zdrift={:.2e} oop_tilt_deg={:.3e} last_inplane_rot_deg={:.3} collapsed={} ms/step={:.3}", mech.name(), n, top.translation.y - y0, xd, zd, tilt, ipr, collapsed, ms);
}

fn scale(mech: Mech, n: usize, steps: usize) {
    let mut s = new_sim(mech, 60.0, v(0.0, -9.81, 0.0));
    let frame = s.w.insert_body(RigidBodyBuilder::fixed());
    s.w.insert_collider(floor_collider(0.12 * (n as f32 / 10.0).max(1.0) / 2.0 + 1.0), Some(frame));
    let t0 = Instant::now();
    build_piles(&mut s, frame, (n / 10).max(1), 10.min(n), false);
    zero_damp(&mut s, &[]);
    let tb = t0.elapsed().as_secs_f64();
    for _ in 0..3 { step(&mut s); }
    let t0 = Instant::now();
    for _ in 0..steps { step(&mut s); }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / steps as f64;
    let nmb = s.w.multibody_joints.multibodies().count();
    let big = s.w.multibody_joints.multibodies().map(|m| m.num_links()).max().unwrap_or(0);
    println!("T0 {} n={} ms/step={:.3} multibodies={} largest={} build_s={:.2}", mech.name(), n, ms, nmb, big, tb);
}

// ---------- T2 turntable ----------
fn t2(mech: Mech, hz: f32, reaction: bool) {
    let g0 = v(0.0, 0.0, 0.0);
    let mut s = new_sim(mech, hz, g0);
    s.reaction = reaction;
    s.lock = LockedAxes::TRANSLATION_LOCKED_Y | LockedAxes::ROTATION_LOCKED_X | LockedAxes::ROTATION_LOCKED_Z;
    let f = rot_x(-90.0);
    let fp = Pose::from_parts(Vector::ZERO, f);
    let (w0, r0, rd0) = (1.5f32, 0.5f32, -0.3f32);
    let ground = s.w.insert_body(RigidBodyBuilder::fixed());
    let mut fb = RigidBodyBuilder::dynamic().pose(fp).can_sleep(false);
    if mech != Mech::M1 { fb = fb.locked_axes(LockedAxes::TRANSLATION_LOCKED | LockedAxes::ROTATION_LOCKED_X | LockedAxes::ROTATION_LOCKED_Z); }
    let frame = s.w.insert_body(fb);
    s.w.insert_collider(ColliderBuilder::cuboid(1.0, 1.0, 0.05).density(5.0).collision_groups(InteractionGroups::none()), Some(frame));
    let mf = s.w.bodies[frame].mass();
    let i_f = mf * (4.0 + 4.0) / 12.0;
    if mech == Mech::M1 {
        let mask = JointAxesMask::LOCKED_REVOLUTE_AXES; // all but ANG_X? checked below
        let _ = mask;
        let m5 = mask_or(mask_or(JointAxesMask::LIN_X, JointAxesMask::LIN_Y), mask_or(mask_or(JointAxesMask::LIN_Z, JointAxesMask::ANG_X), JointAxesMask::ANG_Y));
        let j = GenericJointBuilder::new(m5).local_frame1(fp).local_frame2(Pose::IDENTITY).build();
        s.w.multibody_joints.insert(ground, frame, j, true).unwrap();
    } else {
        s.w.bodies[frame].set_angvel(v(0.0, w0, 0.0), true);
    }
    let pr = 0.05f32;
    let puck = attach(&mut s, frame, Pose::translation(r0, 0.0, 0.0), Vector::ZERO,
        mask_or(mask_or(JointAxesMask::LIN_Y, JointAxesMask::LIN_Z), mask_or(JointAxesMask::ANG_X, JointAxesMask::ANG_Y)),
        ColliderBuilder::ball(pr).density(1000.0).collision_groups(InteractionGroups::none()), true, 0.4 * 1.0 * pr * pr);
    let m = s.w.bodies[puck].mass();
    s.atts.last_mut().unwrap().iz = 0.4 * m * pr * pr;
    // initial velocities (world): puck = w x r + rd0 * xdir ; spin 0
    let xdir = Vector::X; // frame local x == world x initially
    let vp = v(0.0, w0, 0.0).cross(v(r0, 0.0, 0.0)) + xdir * rd0;
    s.w.bodies[puck].set_linvel(vp, true);
    if mech == Mech::M1 {
        step(&mut s); // collapses the fixed root's dofs (resting state: nothing moves)
        let l = s.w.multibody_joints.rigid_body_link(frame).copied().unwrap();
        let mb = s.w.multibody_joints.get_multibody_mut(l.multibody).unwrap();
        let mut gv = mb.generalized_velocity_mut();
        if std::env::var("DBG").is_ok() { println!("ndofs {}", gv.len()); }
        if std::env::var("DBG").is_ok() { println!("gv {:?}", gv.iter().collect::<Vec<_>>()); }
        gv[0] = w0; gv[1] = rd0; gv[2] = -w0;
    }
    zero_damp(&mut s, &[frame]);
    // reference ode
    let ll = (i_f + m * r0 * r0) * w0;
    let rhs = |st: [f64; 3]| -> [f64; 3] {
        let (r, rd, _th) = (st[0], st[1], st[2]);
        let om = ll as f64 / (i_f as f64 + m as f64 * r * r);
        [rd, r * om * om, om]
    };
    let mut st = [r0 as f64, rd0 as f64, 0.0];
    let dtr = 1e-4;
    let secs = 10.0;
    let steps = (secs * hz) as usize;
    let (mut l_drift, mut r_err, mut rmax) = (0.0f64, 0.0f64, 0.0f64);
    let ang_l = |s: &Sim| -> f64 {
        let f = &s.w.bodies[frame];
        let p = &s.w.bodies[puck];
        let (pos, vel) = (p.translation(), p.linvel());
        (i_f as f64) * f.angvel().y as f64 + (s.atts.last().unwrap().iz as f64) * p.angvel().y as f64 + m as f64 * (pos.z as f64 * vel.x as f64 - pos.x as f64 * vel.z as f64)
    };
    let l0 = ll as f64;
    let t0 = Instant::now();
    let mut tref = 0.0f64;
    for i in 0..steps {
        step(&mut s);
        let t = (i + 1) as f64 / hz as f64;
        while tref < t - 1e-9 {
            let h = dtr;
            let k1 = rhs(st);
            let k2 = rhs([st[0] + h / 2.0 * k1[0], st[1] + h / 2.0 * k1[1], st[2] + h / 2.0 * k1[2]]);
            let k3 = rhs([st[0] + h / 2.0 * k2[0], st[1] + h / 2.0 * k2[1], st[2] + h / 2.0 * k2[2]]);
            let k4 = rhs([st[0] + h * k3[0], st[1] + h * k3[1], st[2] + h * k3[2]]);
            for j in 0..3 { st[j] += h / 6.0 * (k1[j] + 2.0 * k2[j] + 2.0 * k3[j] + k4[j]); }
            tref += h;
        }
        let fr = &s.w.bodies[frame];
        let xl = fr.rotation() * Vector::X;
        let r = s.w.bodies[puck].translation().dot(xl) as f64;
        r_err = r_err.max((r - st[0]).abs());
        rmax = rmax.max(st[0].abs());
        l_drift = l_drift.max(((ang_l(&s) - l0) / l0).abs());
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / steps as f64;
    let fr = &s.w.bodies[frame];
    let wf = fr.angvel().y;
    println!("T2 {} hz={} react={} L_drift_rel={:.3e} r_err_max={:.3e} (r_max={:.2}) final_w_frame={:.4} ref_w={:.4} ms/step={:.4}", mech.name(), hz, reaction, l_drift, r_err, rmax, wf, ll as f64 / (i_f as f64 + m as f64 * st[0] * st[0]), ms);
}

// ---------- T3 cart + pendulum ----------
fn t3(mech: Mech, hz: f32, phi0: f32, x0: f32, reaction: bool) {
    let mut s = new_sim(mech, hz, v(0.0, -9.81, 0.0));
    s.reaction = reaction;
    s.lock = LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED_X | LockedAxes::ROTATION_LOCKED_Y;
    let (kk, ll_, br) = (20.0f32, 0.5f32, 0.05f32);
    let ground = s.w.insert_body(RigidBodyBuilder::fixed());
    let mut fb = RigidBodyBuilder::dynamic().translation(v(x0, 0.0, 0.0)).can_sleep(false);
    if mech != Mech::M1 { fb = fb.locked_axes(LockedAxes::TRANSLATION_LOCKED_Y | LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED); }
    let frame = s.w.insert_body(fb);
    s.w.insert_collider(ColliderBuilder::cuboid(0.2, 0.1, 0.05).density(250.0).collision_groups(InteractionGroups::none()), Some(frame));
    let mc = s.w.bodies[frame].mass();
    if mech == Mech::M1 {
        let m5 = mask_or(mask_or(JointAxesMask::LIN_Y, JointAxesMask::LIN_Z), mask_or(mask_or(JointAxesMask::ANG_X, JointAxesMask::ANG_Y), JointAxesMask::ANG_Z));
        let j = GenericJointBuilder::new(m5).local_frame1(Pose::translation(x0, 0.0, 0.0)).local_frame2(Pose::IDENTITY).build();
        s.w.multibody_joints.insert(ground, frame, j, true).unwrap();
    }
    let piv = v(0.0, 0.3, 0.0);
    let (sn, cs) = (phi0.sin(), phi0.cos());
    let pl = Pose::from_parts(piv + v(ll_ * sn, -ll_ * cs, 0.0), Quat::from_rotation_z(phi0));
    let hinge = mask_or(mask_or(JointAxesMask::LIN_X, JointAxesMask::LIN_Y), mask_or(JointAxesMask::LIN_Z, mask_or(JointAxesMask::ANG_X, JointAxesMask::ANG_Y)));
    let bob = attach(&mut s, frame, pl, v(0.0, ll_, 0.0), hinge, ColliderBuilder::ball(br).density(1000.0).collision_groups(InteractionGroups::none()), true, 0.0);
    let m = s.w.bodies[bob].mass();
    let ic = 0.4 * m * br * br;
    s.atts.last_mut().unwrap().iz = ic;
    zero_damp(&mut s, &[frame]);
    let (mf, gg) = (mc as f64 + 0.0, 9.81f64);
    let (md, lf, icd, kd) = (m as f64, ll_ as f64, ic as f64, kk as f64);
    let rhs = |st: [f64; 4]| -> [f64; 4] {
        let (x, xd, p, pd) = (st[0], st[1], st[2], st[3]);
        // (M+m) xdd + m L cos p pdd = m L sin p pd^2 - k x ; m L cos p xdd + (mL^2+Ic) pdd = -m g L sin p
        let a11 = mf + md; let a12 = md * lf * p.cos(); let b1 = md * lf * p.sin() * pd * pd - kd * x;
        let a21 = md * lf * p.cos(); let a22 = md * lf * lf + icd; let b2 = -md * gg * lf * p.sin();
        let det = a11 * a22 - a12 * a21;
        [xd, (b1 * a22 - a12 * b2) / det, pd, (a11 * b2 - a21 * b1) / det]
    };
    let mut st = [0.0f64, 0.0, phi0 as f64, 0.0];
    let dtr = 1e-4;
    let steps = (10.0 * hz) as usize;
    let (mut ex, mut ep, mut xa, mut pa) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut tref = 0.0;
    let t0 = Instant::now();
    for i in 0..steps {
        {
            let c = &mut s.w.bodies[frame];
            c.reset_forces(false);
            let x = c.translation().x - x0;
            c.add_force(v(-kk * x, 0.0, 0.0), true);
        }
        step(&mut s);
        let t = (i + 1) as f64 / hz as f64;
        while tref < t - 1e-9 {
            let h = dtr;
            let k1 = rhs(st);
            let k2 = rhs([0, 1, 2, 3].map(|j| st[j] + h / 2.0 * k1[j]));
            let k3 = rhs([0, 1, 2, 3].map(|j| st[j] + h / 2.0 * k2[j]));
            let k4 = rhs([0, 1, 2, 3].map(|j| st[j] + h * k3[j]));
            for j in 0..4 { st[j] += h / 6.0 * (k1[j] + 2.0 * k2[j] + 2.0 * k3[j] + k4[j]); }
            tref += h;
        }
        let c = s.w.bodies[frame].translation();
        let b = s.w.bodies[bob].translation();
        let x = (c.x - x0) as f64;
        let pw = c + piv;
        let ph = ((b.x - pw.x) as f64).atan2(-(b.y - pw.y) as f64);
        let mut dp = ph - st[2];
        while dp > std::f64::consts::PI { dp -= 2.0 * std::f64::consts::PI; }
        while dp < -std::f64::consts::PI { dp += 2.0 * std::f64::consts::PI; }
        if std::env::var("DBG").is_ok() && i % (hz as usize / 4) == 0 { println!("t={:.2} x={:.4} xref={:.4} phi={:.4} phiref={:.4} vcart={:.4}", t, x, st[0], ph, st[2], s.w.bodies[frame].linvel().x); }
        ex = ex.max((x - st[0]).abs());
        ep = ep.max(dp.abs());
        xa = xa.max(st[0].abs());
        pa = pa.max(st[2].abs());
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / steps as f64;
    println!("T3 {} hz={} phi0={} x0={} react={} max|dx|={:.3e} (x amp {:.3}) max|dphi|={:.3e} rad (phi amp {:.3}) ms/step={:.4}", mech.name(), hz, phi0, x0, reaction, ex, xa, ep, pa, ms);
}

// ---------- T4 cross-frame contact ----------
fn t4(mech: Mech, hz: f32, ccd: bool) {
    let mut s = new_sim(mech, hz, v(0.0, -9.81, 0.0));
    let fa = Pose::from_parts(Vector::ZERO, rot_x(30.0));
    let frame_a = s.w.insert_body(RigidBodyBuilder::fixed().pose(fa));
    let frame_b = s.w.insert_body(RigidBodyBuilder::fixed());
    s.w.insert_collider(ColliderBuilder::cuboid(1.0, 0.1, 0.1).position(Pose::translation(0.0, -0.2, 0.0)), Some(frame_b));
    let s0 = 0.9f32;
    let ha = attach(&mut s, frame_a, Pose::translation(0.0, s0, 0.0), Vector::ZERO, PLANAR, ColliderBuilder::cuboid(0.1, 0.1, 0.1).density(1000.0).friction(0.0), false, 0.0);
    let hb = attach(&mut s, frame_b, Pose::translation(0.0, 0.0, 0.0), Vector::ZERO, PLANAR, ColliderBuilder::cuboid(0.1, 0.1, 0.1).density(1000.0).friction(0.0), false, 0.0);
    if ccd { s.w.bodies[ha].enable_ccd(true); s.w.bodies[hb].enable_ccd(true); }
    zero_damp(&mut s, &[]);
    let (ca, cb) = (s.w.bodies[ha].colliders()[0], s.w.bodies[hb].colliders()[0]);
    let inv = fa.inverse();
    let (mut pen, mut zb, mut tb, mut vbmax, mut vapre, mut vapost, mut vbpost) = (0f32, 0f32, 0f32, 0f32, 0f32, 0f32, 0f32);
    let mut hit = false;
    let n = v(0.0, -(30f32).to_radians().cos(), -(30f32).to_radians().sin()); // A's motion direction
    for i in 0..(2.0 * hz) as usize {
        let va = s.w.bodies[ha].linvel();
        step(&mut s);
        for pair in s.w.narrow_phase.contact_pairs() {
            if (pair.collider1 == ca && pair.collider2 == cb) || (pair.collider1 == cb && pair.collider2 == ca) {
                for mf in pair.manifolds().iter() { for p in mf.points.iter() { pen = pen.max(-p.dist); if p.dist < 0.0 && !hit { hit = true; vapre = va.dot(n); } } }
            }
        }
        let b = &s.w.bodies[hb];
        zb = zb.max(b.translation().z.abs());
        let z = *b.rotation() * Vector::Z;
        tb = tb.max((z.x * z.x + z.y * z.y).sqrt().asin().to_degrees());
        vbmax = vbmax.max(b.linvel().length());
        let _ = i;
    }
    // after settle: A velocity along n, B velocity
    vapost = s.w.bodies[ha].linvel().dot(n);
    vbpost = s.w.bodies[hb].linvel().length();
    let _ = inv;
    let ya = (inv * *s.w.bodies[ha].position()).translation;
    println!("T4 {} hz={} ccd={} hit={} maxpen={:.4}m B_zdrift={:.2e} B_oop_tilt={:.2e} A_v_pre_along_n={:.3} A_v_end={:.3} B_vmax={:.3} B_v_end={:.3} A_final_s={:.3}", mech.name(), hz, ccd, hit, pen, zb, tb, vapre, vapost, vbmax, vbpost, ya.y);
}

// ---------- T5 cross-frame spring ----------
fn t5(mech: Mech, hz: f32, grav: bool, joint: bool) {
    let mut s = new_sim(mech, hz, if grav { v(0.0, -9.81, 0.0) } else { Vector::ZERO });
    let fa = Pose::from_parts(Vector::ZERO, rot_x(30.0));
    let frame_a = s.w.insert_body(RigidBodyBuilder::fixed().pose(fa));
    let frame_b = s.w.insert_body(RigidBodyBuilder::fixed());
    let ball = || ColliderBuilder::ball(0.05).density(1000.0).collision_groups(InteractionGroups::none());
    let ha = attach(&mut s, frame_a, Pose::translation(0.3, 0.2, 0.0), Vector::ZERO, PLANAR, ball(), false, 0.0);
    let hb = attach(&mut s, if std::env::var("SAME").is_ok() { frame_a } else { frame_b }, Pose::translation(-0.3, 0.2, 0.0), Vector::ZERO, PLANAR, ball(), false, 0.0);
    zero_damp(&mut s, &[]);
    let (k, l0) = (envf("K", 50.0), envf("L0", 0.0));
    let m = s.w.bodies[ha].mass();
    if joint {
        let sj = SpringJointBuilder::new(l0, k, 0.0).local_anchor1(Vector::ZERO).local_anchor2(Vector::ZERO);
        s.w.insert_impulse_joint(ha, hb, sj.build());
    }
    let energy = |s: &Sim| -> f64 {
        let (a, b) = (&s.w.bodies[ha], &s.w.bodies[hb]);
        let d = (b.translation() - a.translation()).length() - l0;
        let ke = 0.5 * m as f64 * ((a.linvel().length_squared() + b.linvel().length_squared()) as f64) + 0.5 * 0.4 * m as f64 * 0.0025 * ((a.angvel().length_squared() + b.angvel().length_squared()) as f64);
        let pe = if grav { m as f64 * 9.81 * (a.translation().y + b.translation().y) as f64 } else { 0.0 };
        ke + 0.5 * k as f64 * (d * d) as f64 + pe
    };
    let e0 = energy(&s);
    let steps = (10.0 * hz) as usize;
    let (mut emax, mut emin, mut zmax, mut tmax) = (0f64, 0f64, 0f32, 0f32);
    let (inva, t0) = (fa.inverse(), Instant::now());
    for i in 0..steps {
        if !joint {
            let hh = if std::env::var("HALF").is_ok() { 0.5 / hz } else { 0.0 };
            let (pa, pb) = (s.w.bodies[ha].translation() + s.w.bodies[ha].linvel() * hh, s.w.bodies[hb].translation() + s.w.bodies[hb].linvel() * hh);
            let d = pb - pa;
            let len = d.length();
            let f = d / len * (k * (len - l0));
            s.w.bodies[ha].reset_forces(false); s.w.bodies[hb].reset_forces(false);
            s.w.bodies[ha].add_force(f, true);
            s.w.bodies[hb].add_force(-f, true);
        }
        step(&mut s);
        let e = (energy(&s) - e0) / e0.abs();
        if std::env::var("DBG").is_ok() && i % 30 == 0 { println!("i={} e={:.4} pa={:?} pb={:?}", i, e, s.w.bodies[ha].translation(), s.w.bodies[hb].translation()); }
        emax = emax.max(e); emin = emin.min(e);
        zmax = zmax.max((inva * *s.w.bodies[ha].position()).translation.z.abs()).max(s.w.bodies[hb].translation().z.abs());
        let za = (inva * *s.w.bodies[ha].position()).rotation * Vector::Z;
        tmax = tmax.max((za.x * za.x + za.y * za.y).sqrt().asin().to_degrees());
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / steps as f64;
    println!("T5 {} hz={} grav={} spring={} E_rise={:.3e} E_drop={:.3e} (E0={:.4}) max_oop_z={:.2e} max_oop_tilt={:.2e} ms/step={:.4}", mech.name(), hz, grav, if joint { "joint" } else { "force" }, emax, emin, e0, zmax, tmax, ms);
}

// ---------- T6 4 frames x N ----------
fn t6(mech: Mech, per: usize, steps: usize) {
    let mut s = new_sim(mech, 60.0, v(0.0, -9.81, 0.0));
    let ground = s.w.insert_body(RigidBodyBuilder::fixed());
    let cols = per / 10;
    let t0 = Instant::now();
    let mut cart = None;
    for fi in 0..4 {
        let xoff = 20.0 * fi as f32;
        let rot = match fi { 1 => rot_x(30.0), 2 => rot_x(-30.0), _ => Quat::IDENTITY };
        let fp = Pose::from_parts(v(xoff, 0.0, 0.0), rot);
        let moving = fi == 3;
        let fr = if moving {
            let mut b = RigidBodyBuilder::dynamic().pose(fp).additional_mass(100.0).can_sleep(false);
            if mech != Mech::M1 { b = b.locked_axes(LockedAxes::TRANSLATION_LOCKED_Y | LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED); }
            s.w.insert_body(b)
        } else { s.w.insert_body(RigidBodyBuilder::fixed().pose(fp)) };
        s.w.insert_collider(floor_collider(0.12 * cols as f32 / 2.0 + 1.0), Some(fr));
        if moving {
            if mech == Mech::M1 {
                let m5 = mask_or(mask_or(JointAxesMask::LIN_Y, JointAxesMask::LIN_Z), mask_or(mask_or(JointAxesMask::ANG_X, JointAxesMask::ANG_Y), JointAxesMask::ANG_Z));
                let j = GenericJointBuilder::new(m5).local_frame1(Pose::translation(xoff, 0.0, 0.0)).local_frame2(Pose::IDENTITY).build();
                s.w.multibody_joints.insert(ground, fr, j, true).unwrap();
            }
            cart = Some(fr);
            s.w.bodies[fr].set_linvel(v(1.2, 0.0, 0.0), true); // start moving (offset-free)
        }
        build_piles(&mut s, fr, cols, 10, moving);
    }
    zero_damp(&mut s, &[]);
    let tb = t0.elapsed().as_secs_f64();
    let cart = cart.unwrap();
    let x0 = 60.0;
    let kk = 1480.0f32;
    let t0 = Instant::now();
    let mut worst = 0f64;
    let mut times: Vec<f64> = vec![];
    let mut xmax = 0f32;
    for _ in 0..steps {
        let c = &mut s.w.bodies[cart];
        c.reset_forces(false);
        let x = c.translation().x - x0;
        xmax = xmax.max(x.abs());
        c.add_force(v(-kk * x, 0.0, 0.0), true);
        let t1 = Instant::now();
        step(&mut s);
        let dtm = t1.elapsed().as_secs_f64(); worst = worst.max(dtm); times.push(dtm);
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / steps as f64;
    let nmb = s.w.multibody_joints.multibodies().count();
    let big = s.w.multibody_joints.multibodies().map(|m| m.num_links()).max().unwrap_or(0);
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let med = times[times.len() / 2] * 1000.0;
    println!("T6 {} 4x{} median_ms={:.3} mean_ms/step={:.3} worst={:.1}ms multibodies={} largest={} cart_x_amp={:.3} build_s={:.2} (steps incl. settle)", mech.name(), per, med, ms, worst * 1000.0, nmb, big, xmax, tb);
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let t = a.get(1).map(|s| s.as_str()).unwrap_or("all");
    let mechs_arg = a.get(2).map(|s| s.as_str()).unwrap_or("all");
    let all = [Mech::M1, Mech::M2i, Mech::M2ii, Mech::M3, Mech::M5];
    let mechs: Vec<Mech> = all.iter().copied().filter(|m| mechs_arg == "all" || m.name() == mechs_arg).collect();
    let arg = |i: usize, d: f32| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    for m in mechs {
        match t {
            "t1" => t1(m, arg(3, 50.0) as usize, arg(4, 60.0)),
            "t0" => scale(m, arg(3, 50.0) as usize, arg(4, 20.0) as usize),
            "t2" => { t2(m, arg(3, 60.0), arg(4, 1.0) > 0.0) }
            "t3" => { t3(m, arg(3, 60.0), arg(4, 0.1), arg(5, 0.0), arg(6, 1.0) > 0.0) }
            "t4" => t4(m, arg(3, 60.0), arg(4, 0.0) > 0.0),
            "t5" => t5(m, arg(3, 60.0), arg(4, 0.0) > 0.0, arg(5, 0.0) > 0.0),
            "t6" => t6(m, arg(3, 500.0) as usize, arg(4, 30.0) as usize),
            _ => println!("unknown"),
        }
    }
}
