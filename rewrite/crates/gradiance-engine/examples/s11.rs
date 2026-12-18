//! S-11 measurements: fixtures, mass, filter cost, sphere drift.
use gradiance_doc::model::Origin;
use gradiance_doc::{Session, Sexp};
use gradiance_doc::model::{Document, refv, v2, v3};
use gradiance_engine::{fixtures, registry};
use gradiance_sim::{FilterMode, PlanarMode, Sim, SimOpts};
use std::time::Instant;

fn box_body(d: &mut Document, layer: u64, w: f64, h: f64, at: [f64; 2], extra: Vec<(&str, Sexp)>) -> u64 {
    let mut p = vec![("layer", refv(layer)), ("shape", Sexp::List(vec![Sexp::sym("box"), Sexp::Num(w), Sexp::Num(h)])), ("at", v2(at[0], at[1]))];
    p.extend(extra);
    d.add("body", p, Origin::Script)
}

fn mass_check() {
    let mut d = Document::new();
    let shapes = [("box", vec![0.3, 0.1], 0.3 * 0.1 * 0.02), ("circle", vec![0.07], std::f64::consts::PI * 0.07 * 0.07 * 0.02), ("capsule", vec![0.2, 0.03], (0.2 * 0.06 + std::f64::consts::PI * 0.03 * 0.03) * 0.02)];
    for (n, a, _) in &shapes {
        let mut sh = vec![Sexp::sym(n)];
        sh.extend(a.iter().map(|x| Sexp::Num(*x)));
        d.add("body", vec![("layer", refv(2)), ("shape", Sexp::List(sh)), ("at", v2(0.0, 0.0)), ("density", Sexp::Num(800.0))], Origin::Script);
    }
    let sim = Sim::compile(&d, PlanarMode::Auto);
    for ((n, _, vol), (id, h)) in shapes.iter().zip(sim.bodies.iter()) {
        let _ = id;
        let m = sim.world.bodies[*h].mass() as f64;
        println!("mass {n}: sim {m:.6} kg vs density*exact volume {:.6} kg ({:+.2} %)", 800.0 * vol, 100.0 * (m / (800.0 * vol) - 1.0));
    }
}

fn big(adjacent: bool) -> Document {
    let mut d = Document::new();
    box_body(&mut d, 2, 40.0, 0.1, [0.0, -0.05], vec![("motion", Sexp::sym("static")), ("near", Sexp::Num(0.0)), ("far", Sexp::Num(1.0))]);
    for k in 0..2000 {
        let (i, j) = (k % 50, k / 50);
        let band = (k % 7) as f64 * 0.02;
        let far = if adjacent { band + 0.02 } else { band + 0.03 };
        box_body(&mut d, 2, 0.1, 0.1, [-10.0 + i as f64 * 0.4, 0.06 + j as f64 * 0.11], vec![("near", Sexp::Num(band)), ("far", Sexp::Num(far))]);
    }
    d
}

fn filter_cost() {
    for (label, adjacent) in [("7 overlapping bands (S-2 scene)", false), ("7 adjacent/touching bands", true)] {
        let d = big(adjacent);
        for (fl, m) in [("groups", FilterMode::Groups), ("hook", FilterMode::Hook), ("none", FilterMode::None)] {
            let mut sim = Sim::compile_opts(&d, PlanarMode::Auto, SimOpts { filter: m, ..Default::default() });
            for _ in 0..60 {
                sim.step();
            }
            let t0 = Instant::now();
            for _ in 0..120 {
                sim.step();
            }
            let calls = sim.hook.calls.load(std::sync::atomic::Ordering::Relaxed);
            println!("filter {label} / {fl}: {:.2} ms/step, group bits {}, hooked colliders {}, hook calls {calls}", t0.elapsed().as_secs_f64() * 1e3 / 120.0, sim.group_bits, sim.hooked);
        }
    }
}

fn sphere_drift() {
    for (label, nh) in [("1 body", 99usize), ("3 spaced bodies", 0usize), ("30 bodies (collide)", 24)] {
        let nb = if nh == 99 { 1 } else if nh == 0 { 3 } else { 6 };
        let mut src = String::from("(sphere-frame globe #:center (v 0 1 0) #:radius 0.5 #:normal (v 0 0 1) #:xaxis (v 1 0 0))\n");
        for k in 0..nb {
            src += &format!("(body #:name g{k} #:plane globe #:shape (box 0.1 0.1) #:at (v {} {}) #:density 500 #:vel (v 1.5 0))\n", -0.4 - 1.0 * k as f64, 0.5 * k as f64 - 0.5);
        }
        for k in 0..(if nh == 99 { 0 } else { nh }) {
            src += &format!("(body #:name h{k} #:plane globe #:shape (box 0.04 0.04) #:at (v {} {}) #:density 500)\n", 0.2 + 0.25 * (k % 12) as f64, -0.4 + 0.8 * (k / 12) as f64);
        }
        let mut s = Session::new(registry());
        if let Err(e) = fixtures::run_forms(&mut s, Origin::User, &src) {
            println!("sphere build error {e}");
        }
        for mb in [false, true] {
            let mut sim = Sim::compile_opts(&s.doc, PlanarMode::Auto, SimOpts { sphere_multibody: mb, ..Default::default() });
            let t0 = Instant::now();
            let (mut dmax, mut tmax) = (0.0f64, 0.0f64);
            let e0 = sim.energy();
            let mut nan_at = None;
            for k in 0..1200 {
                sim.step();
                if k % 4 == 0 {
                    let (d, t) = sim.planar_drift();
                    dmax = dmax.max(d);
                    tmax = tmax.max(t);
                }
                if nan_at.is_none() && !sim.energy().is_finite() {
                    nan_at = Some(sim.t());
                }
            }
            println!("sphere {label} {} joints: 10 s: max radial drift {dmax:.2e} m, max tilt {tmax:.3} deg, energy {e0:.3} -> {:.3} (nan at {nan_at:?}), {:.3} ms/step", if mb { "multibody" } else { "impulse" }, sim.energy(), t0.elapsed().as_secs_f64() * 1e3 / 1200.0);
        }
    }
}

fn spring_energy() {
    for (lead, iters) in [(0, 4usize), (0, 1)] {
    println!("lead {lead} solver_iterations {iters}");
    for hz in [60.0, 120.0, 240.0, 960.0] {
        let mut d = Document::new();
        d.add("defaults", vec![("world.gravity", v3(0.0, 0.0, 0.0)), ("world.step", Sexp::Num(1.0 / hz))], Origin::User);
        let b = box_body(&mut d, 2, 0.1, 0.1, [0.0, 0.0], vec![("density", Sexp::Num(500.0)), ("vel", v2(1.0, 0.0))]);
        d.add("spring", vec![("a", Sexp::sym("ground")), ("b", refv(b)), ("at-a", v3(0.0, 0.0, -0.01)), ("k", Sexp::Num(50.0)), ("rest", Sexp::Num(0.0))], Origin::User);
        let mut sim = Sim::compile(&d, PlanarMode::Auto);
        sim.world.integration_parameters.num_solver_iterations = iters;
        let e0 = sim.energy();
        let mut worst = 0.0f64;
        for _ in 0..(10.0 * hz) as usize {
            sim.step();
            worst = worst.max((sim.energy() / e0 - 1.0).abs());
        }
        println!("spring oscillator k=50 m=0.1 (omega {:.1} rad/s) {hz} Hz: E0 {e0:.4}, max |E/E0-1| over 10 s {worst:.3e}, final {:+.3e}", (50.0f64 / 0.1).sqrt(), sim.energy() / e0 - 1.0);
    }
    }
}

fn kl() {
    let mut s = Session::new(registry());
    let _ = fixtures::run_forms(&mut s, Origin::Script, fixtures::FOUR_BAR);
    let _ = fixtures::run_forms(&mut s, Origin::User, "(make-bodies #:width 0.02)");
    let coupler = s.doc.find("coupler").unwrap_or(0);
    let body = s.doc.of_kind("body").find(|b| b.refr("from") == Some(coupler)).map(|b| b.id).unwrap_or(0);
    let r = s.peek(Origin::Agent, "verify-trace", &[Sexp::Num(body as f64), Sexp::sym("#:seconds"), Sexp::Num(3.0)]).unwrap_or_default();
    println!("K vs L four-bar coupler: {:.2} mm", r["result"]["max_deviation_m"].as_f64().unwrap_or(f64::NAN) * 1e3);
}

fn fixture(name: &str, src: &str) {
    let mut s = Session::new(registry());
    if let Err(e) = fixtures::run_forms(&mut s, Origin::User, src) {
        println!("{name}: build error {e}");
        return;
    }
    let chk = s.peek(Origin::Agent, "check", &[]).unwrap_or_default();
    let r = s.peek(Origin::Agent, "rollout", &[Sexp::sym("#:duration"), Sexp::Num(10.0), Sexp::sym("#:budget-ms"), Sexp::Num(60000.0), Sexp::sym("#:record"), Sexp::List(s.doc.of_kind("body").map(|b| Sexp::Num(b.id as f64)).collect())]).unwrap_or_default();
    let res = &r["result"];
    if std::env::var("V").is_ok() {
        println!("{}", serde_json::to_string(&r["result"]["summary"]).unwrap_or_default());
    }
    println!("{name}: warnings(check) {} | rollout energy {} drift {:.2e} m tilt {:.3} deg wall {:.0} ms | {}", chk["result"]["warnings"], res["energy"], res["planar_drift_max_m"].as_f64().unwrap_or(f64::NAN), res["tilt_max_deg"].as_f64().unwrap_or(f64::NAN), res["wall_ms"].as_f64().unwrap_or(0.0), r["warnings"]);
}

const MISC: &str = r#"
(plane #:name tt #:origin (v 0 0 0) #:normal (v 0 1 0) #:xaxis (v 1 0 0) #:motion dynamic #:joint hinge #:axis (v 0 1 0) #:mass 10 #:inertia (v 1 1 2) #:spin 1)
(plane #:name alias #:parent tt #:origin (v 0 0 0) #:normal (v 0 1 0) #:xaxis (v 1 0 0))
(body #:name ab #:plane alias #:shape (box 0.1 0.1) #:at (v 0.5 0) #:density 500)
(body #:name pv #:shape (box 0.02 0.02) #:at (v 0 1) #:motion static)
(body #:name bob #:shape (box 0.3 0.02) #:at (v 0.15 1) #:density 800)
(joint pv bob #:at (v 0 1) #:name pin)
(plane #:name riding #:parent bob #:origin (v 0.3 1 0.3) #:normal (v 0 0 1) #:xaxis (v 1 0 0))
(body #:name rider #:plane riding #:shape (box 0.04 0.04) #:at (v 0 0.05) #:density 500)
"#;

fn main() {
    fixture("misc(alias+body-parent)", MISC);
    let lines: Vec<&str> = MISC.lines().filter(|l| !l.is_empty()).collect();
    fixture("misc-A tt+alias", &lines[..3].join("\n"));
    fixture("misc-B bob+riding", &lines[3..].join("\n"));
    fixture("misc-C bob only", &lines[3..7].join("\n"));
    mass_check();
    kl();
    spring_energy();
    sphere_drift();
    filter_cost();
    for (n, f) in [("pendulum", fixtures::PENDULUM), ("nested", fixtures::NESTED), ("cross", fixtures::CROSS), ("globe", fixtures::GLOBE)] {
        fixture(n, f);
    }
}
