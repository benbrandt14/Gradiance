use crate::q3::*;
use gradiance_s1::common::*;

fn rest_box(s: f32, lu: f32, hz: f32) -> (f64, f64) {
    let mut w = new_world(1.0 / hz, v(0.0, -9.81, 0.0));
    w.integration_parameters.length_unit = lu;
    let fl = w.insert_body(RigidBodyBuilder::fixed().translation(v(0.0, -s, 0.0)));
    w.insert_collider(ColliderBuilder::cuboid(s * 50.0, s, s * 50.0), Some(fl));
    let b = w.insert_body(RigidBodyBuilder::dynamic().translation(v(0.0, s * 0.5, 0.0)).can_sleep(false));
    w.insert_collider(ColliderBuilder::cuboid(s * 0.5, s * 0.5, s * 0.5).density(1000.0), Some(b));
    let steps = (5.0 * hz) as usize;
    let mut jit = 0.0f64;
    for i in 0..steps {
        w.step();
        if i > steps / 5 {
            jit = jit.max(w.bodies[b].linvel().length() as f64);
        }
    }
    let pen = (s as f64 * 0.5 - w.bodies[b].translation().y as f64) / s as f64; // fraction of size, +ve = sunk
    (jit, pen)
}

pub fn run() -> String {
    let mut out = String::from("### Q4 size sweep (cube/pendulum of size s; density 1000, g 9.81, 60 Hz, iters 4/pgs 1 defaults)\n\nBox: resting cube on a floor, 5 s. jitter = max |v| after the first second; sink = penetration / s (positive = sunk into floor). Pendulum: length s, bob r = s/100, amplitude 60 deg, 10 s (or the stated Hz).\n\n| s | length_unit | box jitter (m/s) | box jitter (s per s) | box sink / s | pendulum Hz | steps per period | pendulum period error | pendulum energy rise |\n|---|---|---|---|---|---|---|---|---|\n");
    for s in [0.001f32, 0.01, 0.1, 1.0, 10.0] {
        for lu in [1.0f32, s] {
            let (jit, pen) = rest_box(s, lu, 60.0);
            let t = exact_period(s as f64, s as f64 / 100.0, 9.81, 60f64.to_radians());
            let hz2 = (100.0 / t).max(60.0) as f32;
            for hz in [60.0f32, hz2] {
                if hz == hz2 && hz2 == 60.0 && false { continue; }
                let l = s;
                let r = s / 100.0;
                let secs = (12.0 * t as f32).min(10.0).max(0.5);
                let pc = PCfg { style: PStyle::Reduced, l, r, hz, iters: 4, pgs: 1, secs, lu, phi0: 60f64.to_radians(), double: false };
                let pr = run_pend(&pc);
                let l = format!("| {} | {} | {:.2e} | {:.2e} | {:.2e} | {:.0} | {:.1} | {:+.3e} | {:+.2e} |\n", s, lu, jit, jit / s as f64, pen, hz, pr.spp, pr.period / pr.exact - 1.0, pr.e_rise);
                eprint!("{l}");
                out += &l;
            }
        }
    }
    out
}
