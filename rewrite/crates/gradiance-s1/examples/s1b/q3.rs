use gradiance_s1::common::*;
use std::time::Instant;

pub fn agm(mut a: f64, mut b: f64) -> f64 {
    for _ in 0..40 {
        let (an, bn) = ((a + b) / 2.0, (a * b).sqrt());
        a = an;
        b = bn;
    }
    a
}
/// exact period of a physical pendulum (ball radius r at distance l), amplitude phi0
pub fn exact_period(l: f64, r: f64, g: f64, phi0: f64) -> f64 {
    let leff = (0.4 * r * r + l * l) / l;
    let k = agm(1.0, (phi0 / 2.0).cos());
    4.0 * (leff / g).sqrt() * std::f64::consts::PI / (2.0 * k)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PStyle { Rev3d, Reduced, Multibody }

#[derive(Clone, Debug)]
pub struct PCfg { pub style: PStyle, pub l: f32, pub r: f32, pub hz: f32, pub iters: usize, pub pgs: usize, pub secs: f32, pub lu: f32, pub phi0: f64, pub double: bool }
pub struct PRes { pub e_rise: f64, pub e_drop: f64, pub period: f64, pub exact: f64, pub spp: f64, pub ms: f64 }

pub fn run_pend(c: &PCfg) -> PRes {
    let g = 9.81f32;
    let mut w = new_world(1.0 / c.hz, v(0.0, -g, 0.0));
    let ip = &mut w.integration_parameters;
    ip.num_solver_iterations = c.iters;
    ip.num_internal_pgs_iterations = c.pgs;
    ip.length_unit = c.lu;
    let ground = w.insert_body(RigidBodyBuilder::fixed());
    let nb = if c.double { 2 } else { 1 };
    let mut hs = vec![];
    let phi0 = c.phi0;
    let mut pivot = Vec3::ZERO;
    let mut prev = ground;
    let mass = 1000.0 * 4.0 / 3.0 * std::f32::consts::PI * c.r.powi(3);
    for _ in 0..nb {
        let (s, co) = (phi0.sin() as f32, phi0.cos() as f32);
        let pos = pivot + v(c.l * s, -c.l * co, 0.0);
        let mut bb = RigidBodyBuilder::dynamic().pose(Pose::from_parts(pos, Quat::from_rotation_z(phi0 as f32))).can_sleep(false);
        if c.style == PStyle::Reduced {
            bb = bb.locked_axes(LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED_X | LockedAxes::ROTATION_LOCKED_Y);
        }
        let h = w.insert_body(bb);
        w.insert_collider(ColliderBuilder::ball(c.r).density(1000.0).collision_groups(InteractionGroups::none()), Some(h));
        // anchor on previous body: local (0,-l) for the 2nd; world pivot for the ground
        let a1 = if prev == ground { pivot } else { Vec3::ZERO };
        let a2 = v(0.0, c.l, 0.0);
        if c.style == PStyle::Reduced {
            let j = GenericJointBuilder::new(JointAxesMask::LIN_X | JointAxesMask::LIN_Y).local_anchor1(a1).local_anchor2(a2).build();
            w.insert_impulse_joint(prev, h, j);
        } else {
            let r1 = if prev == ground { Quat::IDENTITY } else { w.bodies[prev].rotation().clone() };
            let r2 = Quat::from_rotation_z(phi0 as f32);
            let j: GenericJoint = if c.style == PStyle::Multibody { hinge_frames(a1, r1, a2, r2, None) } else { RevoluteJointBuilder::new(Vector::Z).local_anchor1(a1).local_anchor2(a2).build().into() };
            if c.style == PStyle::Multibody {
                let _ = w.multibody_joints.insert(prev, h, j, true);
            } else {
                w.insert_impulse_joint(prev, h, j);
            }
        }
        pivot = pos + Vec3::new(0.0, 0.0, 0.0);
        // next pivot is the bob centre: second link hangs from the first bob (centre), rotated same angle
        prev = h;
        hs.push(h);
    }
    if c.style == PStyle::Multibody && std::env::var("MB_DAMP").is_err() { zero_mb_damping(&mut w, &hs); }
    let energy = |w: &PhysicsWorld| -> f64 {
        let mut e = 0.0;
        for h in &hs {
            let b = &w.bodies[*h];
            let lv = b.linvel();
            let av = b.angvel();
            let m = mass as f64;
            let icm = 0.4 * m * (c.r as f64).powi(2);
            e += 0.5 * m * (lv.length_squared() as f64) + 0.5 * icm * (av.length_squared() as f64) + (mass * g * b.translation().y) as f64;
        }
        e
    };
    // for the double pendulum the 2nd link hangs below the 1st bob: pivot of body2 is body1's centre
    let e0 = energy(&w);
    let ground_e: f64 = (0..nb).map(|i| -(mass * g) as f64 * ((i + 1) as f32 * c.l) as f64).sum();
    let scale = e0 - ground_e;
    let steps = (c.secs * c.hz) as usize;
    let (mut rise, mut drop) = (0.0f64, 0.0f64);
    let mut prev_phi = phi0;
    let mut cross: Vec<f64> = vec![];
    let t0 = Instant::now();
    for i in 0..steps {
        w.step();
        let e = (energy(&w) - e0) / scale;
        rise = rise.max(e);
        drop = drop.min(e);
        if !c.double {
            let p = w.bodies[hs[0]].translation();
            let phi = (p.x as f64).atan2(-(p.y as f64));
            if prev_phi > 0.0 && phi <= 0.0 {
                let f = prev_phi / (prev_phi - phi);
                cross.push((i as f64 + f - 1.0 + 1.0) / c.hz as f64);
            }
            prev_phi = phi;
        }
    }
    let ms = t0.elapsed().as_secs_f64() * 1e3 / steps as f64;
    let exact = exact_period(c.l as f64, c.r as f64, g as f64, phi0);
    let period = if cross.len() >= 2 { (cross[cross.len() - 1] - cross[0]) / (cross.len() - 1) as f64 } else { f64::NAN };
    PRes { e_rise: rise, e_drop: drop, period, exact, spp: exact * c.hz as f64, ms }
}

pub fn run() -> String {
    let mut out = String::from("### Q3 passive energy and period (frictionless, 10 s, amplitude 60 deg, L = 1 m, bob r = 1 cm)\n\nEnergy change is relative to (E0 - E_lowest). Period = mean of descending zero-crossings; exact = physical-pendulum large-amplitude period via AGM. The double pendulum (2 x 0.5 m links, 90 deg start) has no closed-form period (n/a). `MB_DAMP=1` env keeps rapier's default multibody damping (0.1 per angular dof).\n\n| system | style | Hz | iters/pgs | max energy rise | max energy drop | period (s) | exact (s) | period error | ms/step |\n|---|---|---|---|---|---|---|---|---|---|\n");
    for double in [false, true] {
        for style in [PStyle::Rev3d, PStyle::Reduced, PStyle::Multibody] {
            for (hz, it, pgs) in [(60.0f32, 4usize, 1usize), (60.0, 8, 4), (120.0, 8, 1), (240.0, 8, 1)] {
                let c = PCfg { style, l: if double { 0.5 } else { 1.0 }, r: 0.01, hz, iters: it, pgs, secs: 10.0, lu: 1.0, phi0: if double { 90f64.to_radians() } else { 60f64.to_radians() }, double };
                let r = run_pend(&c);
                let l = format!("| {} | {:?} | {} | {}/{} | {:+.3e} | {:+.3e} | {} | {:.5} | {} | {:.4} |\n", if double { "double (2x0.5 m, 90 deg)" } else { "single" }, style, hz, it, pgs, r.e_rise, r.e_drop, if double { "n/a".to_string() } else { format!("{:.5}", r.period) }, r.exact, if double { "n/a".to_string() } else { format!("{:+.3e}", r.period / r.exact - 1.0) }, r.ms);
                eprint!("{l}");
                out += &l;
            }
        }
    }
    out
}
