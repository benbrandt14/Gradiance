use gradiance_s1::common::*;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode { Free3d, Locked, Joint }

#[derive(Clone, Debug)]
pub struct Cfg {
    pub name: String,
    pub mode: Mode,
    pub s: f32,
    pub n: usize,
    pub hz: f32,
    pub iters: usize,
    pub pgs: usize,
    pub stab: usize,
    pub freq: Option<f32>, // contact natural frequency (both)
    pub zeta: Option<f32>,
    pub length_unit: f32,
    pub sleep: bool,
    pub secs: f32,
}
impl Cfg {
    pub fn new(name: &str, mode: Mode) -> Self {
        Cfg { name: name.into(), mode, s: 0.1, n: 50, hz: 60.0, iters: 4, pgs: 1, stab: 1, freq: None, zeta: None, length_unit: 1.0, sleep: false, secs: 60.0 }
    }
}
pub struct Res { pub drift: f64, pub oop: f64, pub zrot: f64, pub x: f64, pub sag: f64, pub speed: f64, pub ms: f64 }

pub fn run_stack(c: &Cfg) -> Res {
    let mut w = new_world(1.0 / c.hz, v(0.0, -9.81, 0.0));
    let ip = &mut w.integration_parameters;
    ip.num_solver_iterations = c.iters;
    ip.num_internal_pgs_iterations = c.pgs;
    ip.num_internal_stabilization_iterations = c.stab;
    ip.length_unit = c.length_unit;
    if let Some(f) = c.freq {
        ip.contact_softness.natural_frequency = f;
        ip.static_contact_softness.natural_frequency = f;
    }
    if let Some(z) = c.zeta {
        ip.contact_softness.damping_ratio = z;
        ip.static_contact_softness.damping_ratio = z;
    }
    let s = c.s;
    let floor = w.insert_body(RigidBodyBuilder::fixed().translation(v(0.0, -s * 0.5, 0.0)));
    w.insert_collider(ColliderBuilder::cuboid(s * 100.0, s * 0.5, s * 5.0), Some(floor));
    let mut hs = vec![];
    for k in 0..c.n {
        let mut b = RigidBodyBuilder::dynamic().translation(v(0.0, s * 0.5 + s * k as f32, 0.0)).can_sleep(c.sleep);
        if c.mode == Mode::Locked {
            b = b.locked_axes(LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED_X | LockedAxes::ROTATION_LOCKED_Y);
        }
        let h = w.insert_body(b);
        w.insert_collider(ColliderBuilder::cuboid(s * 0.5, s * 0.5, s * 0.5).density(1000.0).friction(0.5), Some(h));
        if c.mode == Mode::Joint {
            let anchor = w.insert_body(RigidBodyBuilder::fixed().translation(v(0.0, s * 0.5 + s * k as f32, 0.0)));
            let j = GenericJointBuilder::new(JointAxesMask::LIN_Z | JointAxesMask::ANG_X | JointAxesMask::ANG_Y).build();
            w.insert_impulse_joint(anchor, h, j);
        }
        hs.push(h);
    }
    let steps = (c.secs * c.hz) as usize;
    let (mut drift, mut oop, mut zrot, mut x, mut speed) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let t0 = Instant::now();
    for i in 0..steps {
        w.step();
        let late = i >= steps / 2;
        for h in &hs {
            let b = &w.bodies[*h];
            let p = b.translation();
            let q = b.rotation();
            drift = drift.max(p.z.abs() as f64);
            x = x.max(p.x.abs() as f64);
            oop = oop.max(oop_tilt_deg(q));
            if late {
                zrot = zrot.max((2.0 * (q.z as f64).atan2(q.w as f64)).to_degrees().abs().min(360.0 - (2.0 * (q.z as f64).atan2(q.w as f64)).to_degrees().abs()));
                speed = speed.max(b.linvel().length() as f64);
            }
        }
    }
    let ms = t0.elapsed().as_secs_f64() * 1e3 / steps as f64;
    let top = w.bodies[*hs.last().unwrap()].translation().y as f64;
    let sag = top - (s as f64 * 0.5 + s as f64 * (c.n - 1) as f64);
    Res { drift, oop, zrot, x, sag, speed, ms }
}

pub fn row(c: &Cfg) -> String {
    let r = run_stack(c);
    let stands = r.x < 0.5 * c.s as f64 && r.zrot < 10.0 && r.sag.abs() < 0.5 * c.s as f64 * c.n as f64;
    let pass = stands && r.drift <= 1e-4 && r.oop <= 0.01 && r.zrot <= 0.01;
    let l = format!("| {} | {} | {:.4} | {:.2e} | {:.2e} | {:.4} | {:.4} | {:.2e} | {:.3} | {} |\n", c.name, c.n, r.sag, r.x, r.drift, r.oop, r.zrot, r.speed, r.ms, if pass { "**PASS**" } else if stands { "stands, tilt over" } else { "collapsed" });
    eprint!("{l}");
    l
}

pub fn run() -> String {
    let hdr = "| settings | n | final top sag (m) | max x (m) | out-of-plane z drift (m) | out-of-plane tilt (deg) | in-plane rot, last 30 s (deg) | max speed last 30 s (m/s) | ms/step | verdict |\n|---|---|---|---|---|---|---|---|---|---|\n";
    let mut out = String::from("### Q1 stack, 60 s at 60 Hz, sleeping off, cube side 0.1 m unless stated\n\n");
    out += hdr;
    let modes = [("3D free cubes", Mode::Free3d), ("LockedAxes", Mode::Locked), ("GenericJoint-to-anchor", Mode::Joint)];
    // A: height ladder at defaults
    for (n, m) in modes {
        for h in [5usize, 10, 20, 30, 50] {
            let mut c = Cfg::new(&format!("{n}, defaults"), m);
            c.n = h;
            out += &row(&c);
        }
    }
    out += "\n#### n = 50: solver iterations x contact frequency x pgs (60 Hz)\n\n";
    out += hdr;
    for (n, m) in modes {
        for it in [4usize, 8, 16] {
            for f in [None, Some(60.0f32)] {
                for pgs in [1usize, 4] {
                    let mut c = Cfg::new(&format!("{n}, iters={it} pgs={pgs} f={}", f.map(|x| x.to_string()).unwrap_or("30/60 default".into())), m);
                    c.iters = it; c.pgs = pgs; c.freq = f;
                    out += &row(&c);
                }
            }
        }
    }
    out += "\n#### n = 50: more (stab iterations, zeta, 120 Hz, sleeping)\n\n";
    out += hdr;
    for (n, m) in modes {
        let mut c = Cfg::new(&format!("{n}, iters=8 stab=4"), m); c.iters = 8; c.stab = 4; out += &row(&c);
        let mut c = Cfg::new(&format!("{n}, iters=8 f=120"), m); c.iters = 8; c.freq = Some(120.0); out += &row(&c);
        let mut c = Cfg::new(&format!("{n}, iters=8 zeta=1"), m); c.iters = 8; c.zeta = Some(1.0); out += &row(&c);
        let mut c = Cfg::new(&format!("{n}, iters=8 120 Hz"), m); c.iters = 8; c.hz = 120.0; out += &row(&c);
        let mut c = Cfg::new(&format!("{n}, iters=16 120 Hz f=60"), m); c.iters = 16; c.hz = 120.0; c.freq = Some(60.0); out += &row(&c);
        let mut c = Cfg::new(&format!("{n}, defaults, sleeping allowed"), m); c.sleep = true; out += &row(&c);
    }
    out += "\n#### Box size (n = 50, iters=8)\n\n";
    out += hdr;
    for (n, m) in modes {
        for s in [0.1f32, 1.0] {
            for lu in [1.0f32, s] {
                if s == 1.0 && lu == 1.0 { /* identical to default length_unit run */ }
                let mut c = Cfg::new(&format!("{n}, s={s} m, length_unit={lu}"), m);
                c.iters = 8; c.s = s; c.length_unit = lu;
                out += &row(&c);
            }
        }
    }
    out += "\n#### LockedAxes margin: iterations x stack height (60 Hz, pgs=1, default softness)\n\n";
    out += hdr;
    for it in [4usize, 5, 6, 8] {
        for h in [30usize, 40, 50, 70, 100] {
            let mut c = Cfg::new(&format!("LockedAxes, iters={it}"), Mode::Locked);
            c.iters = it; c.n = h;
            out += &row(&c);
        }
    }
    out
}
