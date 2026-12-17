use crate::fb::*;
use gradiance_s1::common::*;
use std::time::Instant;

/// merge test + cost: N two-link chains hanging from one anchor
fn merge_and_cost() -> String {
    let mut out = String::from("#### Multibody merge test: N two-link pendulums\n\n| scheme | N | multibodies | links in largest | ms/step (120 steps avg after 60 warm) |\n|---|---|---|---|---|\n");
    for n in [5usize, 50, 200] {
        for scheme in ["impulse", "mb, one shared fixed anchor", "mb, one fixed anchor per chain"] {
            let mut w = new_world(1.0 / 60.0, v(0.0, -9.81, 0.0));
            let shared = w.insert_body(RigidBodyBuilder::fixed());
            for i in 0..n {
                let x = i as f32 * 0.5;
                let anchor = if scheme.contains("per chain") { w.insert_body(RigidBodyBuilder::fixed().translation(v(x, 0.0, 0.0))) } else { shared };
                let mut prev = anchor;
                let mut prev_tip = v(x, 0.0, 0.0);
                for k in 0..2 {
                    let c = prev_tip + v(0.2, 0.0, 0.0) * 0.5;
                    let h = w.insert_body(RigidBodyBuilder::dynamic().translation(c + v(0.0, 0.0, 0.0)));
                    w.insert_collider(ColliderBuilder::cuboid(0.1, 0.01, 0.01).density(1000.0).collision_groups(InteractionGroups::none()), Some(h));
                    let la = if k == 0 && !scheme.contains("per chain") { prev_tip } else if k == 0 { v(0.0, 0.0, 0.0) } else { v(0.1, 0.0, 0.0) };
                    let j = RevoluteJointBuilder::new(Vector::Z).local_anchor1(la).local_anchor2(v(-0.1, 0.0, 0.0)).build();
                    if scheme == "impulse" {
                        w.insert_impulse_joint(prev, h, j);
                    } else {
                        let _ = w.multibody_joints.insert(prev, h, j, true);
                    }
                    prev = h;
                    prev_tip = c + v(0.1, 0.0, 0.0);
                }
            }
            for _ in 0..60 {
                w.step();
            }
            let t = Instant::now();
            for _ in 0..120 {
                w.step();
            }
            let ms = t.elapsed().as_secs_f64() * 1e3 / 120.0;
            let (mut nmb, mut big) = (0, 0);
            for m in w.multibody_joints.multibodies() {
                nmb += 1;
                big = big.max(m.num_links());
            }
            out += &format!("| {scheme} | {n} | {nmb} | {big} | {ms:.3} |\n");
        }
    }
    out
}

pub fn run() -> String {
    let mut out = String::from("### Q2 four-bar: impulse vs multibody (crank 0.1, coupler 0.35, rocker 0.3, ground 0.4; motor 1 rev/s; P = coupler point)\n\nDeviation = |P_L - exact P(theta_L)| at the *measured* crank angle theta_L, so phase lag does not count. 5 s = 5 revolutions.\n\n| style | gravity | Hz | iters/pgs | multibodies | max P dev (mm) | max pin gap at B (mm) | crank rate error | ms/step |\n|---|---|---|---|---|---|---|---|---|\n");
    for style in [Style::Imp3d, Style::Reduced, Style::Multibody] {
        for grav in [false, true] {
            for (hz, it, pgs) in [(60.0f32, 4usize, 1usize), (60.0, 8, 4), (120.0, 8, 1)] {
                let r = run_fb(style, grav, hz, it, pgs, 5.0);
                let l = format!("| {:?} | {} | {} | {}/{} | {} | {:.4} | {:.4} | {:+.2e} | {:.3} |\n", style, grav, hz, it, pgs, r.nmb, r.p_dev * 1e3, r.closure * 1e3, r.rate_err, r.ms);
                eprint!("{l}");
                out += &l;
            }
        }
    }
    out += "\n";
    out += &merge_and_cost();
    out
}
