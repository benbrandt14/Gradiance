//! S-12 measurements: multibody linkages, stable springs, material assumptions.
//! `cargo run -p gradiance-engine --release --example s12 -- mb|spring|material`
use gradiance_doc::model::Origin;
use gradiance_doc::{Session, Sexp};
use gradiance_engine::{fixtures, registry};
use gradiance_doc::model::{Document, refv, v2, v3};
use gradiance_sim::{PlanarMode, Sim, SimOpts, SpringMode};

fn four_bar_bodies() -> Session {
    let mut s = Session::new(registry());
    fixtures::run_forms(&mut s, Origin::Script, fixtures::FOUR_BAR).expect("fixture");
    fixtures::run_forms(&mut s, Origin::User, "(make-bodies #:width 0.02)").expect("make-bodies");
    s
}

fn mb() {
    println!("## item 2: K vs L four-bar made into bodies (verify-trace, 120 Hz default, 3 s)");
    let s = four_bar_bodies();
    let coupler = s.doc.find("coupler").unwrap_or(0);
    let body = s.doc.of_kind("body").find(|b| b.refr("from") == Some(coupler)).map(|b| b.id).unwrap_or(0);
    for (hz, it, pgs) in [(120.0, 4.0, 1.0), (60.0, 4.0, 1.0), (60.0, 8.0, 1.0), (120.0, 8.0, 1.0), (120.0, 8.0, 4.0), (240.0, 8.0, 1.0)] {
        for m in [0.0, 1.0] {
            let t0 = std::time::Instant::now();
            let r = s.peek(Origin::Agent, "verify-trace", &[Sexp::Num(body as f64), Sexp::sym("#:seconds"), Sexp::Num(3.0), Sexp::sym("#:multibody"), Sexp::Num(m), Sexp::sym("#:hz"), Sexp::Num(hz), Sexp::sym("#:iters"), Sexp::Num(it), Sexp::sym("#:pgs"), Sexp::Num(pgs)]).unwrap_or_default();
            println!("{hz} Hz iters {it}/pgs {pgs} multibody={m}: max K-L deviation {:.3} mm ({:.0} ms wall)", r["result"]["max_deviation_m"].as_f64().unwrap_or(f64::NAN) * 1e3, t0.elapsed().as_secs_f64() * 1e3);
        }
    }
    // multibody structure + step cost
    for mbo in [false, true] {
        let mut sim = Sim::compile_opts(&s.doc, PlanarMode::Auto, SimOpts { multibody: mbo, ..Default::default() });
        let nmb = sim.world.multibody_joints.multibodies().count();
        let t0 = std::time::Instant::now();
        for _ in 0..360 {
            sim.step();
        }
        println!("multibody={mbo}: multibodies {nmb}, mb links {}, {:.4} ms/step, energy {:.4}, warnings {:?}", sim.mb_bodies.len(), t0.elapsed().as_secs_f64() * 1e3 / 360.0, sim.energy(), sim.warnings);
    }
    // pin gaps per joint
    for mbo in [false, true] {
        let mut sim = Sim::compile_opts(&s.doc, PlanarMode::Auto, SimOpts { multibody: mbo, ..Default::default() });
        let mut js = vec![];
        for j in s.doc.of_kind("joint") {
            let at = j.v3("at").unwrap_or([0.0; 3]);
            let w = rapier3d::prelude::Vector::new(at[0] as f32, at[1] as f32, 0.0);
            let ha = j.refr("a").and_then(|a| sim.bodies.get(&a)).copied().unwrap_or(sim.ground);
            let hb = sim.bodies[&j.refr("b").unwrap()];
            let (pa, pb) = (*sim.world.bodies[ha].position(), *sim.world.bodies[hb].position());
            js.push((j.id, ha, hb, pa.inverse() * w, pb.inverse() * w));
        }
        let mut gaps = vec![0.0f32; js.len()];
        for _ in 0..360 {
            sim.step();
            for (k, (_, ha, hb, la, lb)) in js.iter().enumerate() {
                let g = (*sim.world.bodies[*ha].position() * *la - *sim.world.bodies[*hb].position() * *lb).length();
                gaps[k] = gaps[k].max(g);
            }
        }
        println!("multibody={mbo} max pin gap (mm) per joint: {:?}", js.iter().zip(&gaps).map(|(j, g)| (j.0, (g * 1e6).round() / 1e3)).collect::<Vec<_>>());
    }
    println!("## fixtures, 10 s rollout, default opts vs multibody off");
    for (n, f) in [("pendulum", fixtures::PENDULUM), ("nested", fixtures::NESTED), ("cross", fixtures::CROSS), ("globe", fixtures::GLOBE), ("two-plane", fixtures::TWO_PLANE)] {
        let mut s = Session::new(registry());
        if let Err(e) = fixtures::run_forms(&mut s, Origin::User, f) {
            println!("{n}: build error {e}");
            continue;
        }
        for mbo in [false, true] {
            let mut sim = Sim::compile_opts(&s.doc, PlanarMode::Auto, SimOpts { multibody: mbo, ..Default::default() });
            let steps = (10.0 / sim.world.integration_parameters.dt as f64) as u64;
            let (mut nan, mut emax) = (false, 0.0f64);
            let t0 = std::time::Instant::now();
            for _ in 0..steps {
                sim.step();
                let e = sim.energy();
                if !e.is_finite() || sim.bodies.values().any(|h| !sim.world.bodies[*h].translation().is_finite()) {
                    nan = true;
                    break;
                }
                emax = emax.max(e.abs());
            }
            let (d, tilt) = sim.planar_drift();
            println!("{n} multibody={mbo}: nan={nan} mb_links={} drift {d:.2e} m tilt {tilt:.3} deg |E|max {emax:.3e} {:.0} ms", sim.mb_bodies.len(), t0.elapsed().as_secs_f64() * 1e3);
        }
    }
}

fn spring() {
    println!("## item 3: undamped spring oscillator k=50 m=0.1 (omega 22.4 rad/s), 10 s: max |E/E0-1| / final");
    for iters in [8usize, 4] {
        for hz in [60.0, 120.0, 240.0] {
            for mode in [SpringMode::Explicit, SpringMode::Implicit] {
                let mut d = Document::new();
                d.add("defaults", vec![("world.gravity", v3(0.0, 0.0, 0.0)), ("world.step", Sexp::Num(1.0 / hz))], Origin::User);
                let b = d.add("body", vec![("layer", refv(2)), ("shape", Sexp::List(vec![Sexp::sym("box"), Sexp::Num(0.1), Sexp::Num(0.1)])), ("at", v2(0.0, 0.0)), ("density", Sexp::Num(500.0)), ("vel", v2(1.0, 0.0))], Origin::Script);
                d.add("spring", vec![("a", Sexp::sym("ground")), ("b", refv(b)), ("at-a", v3(0.0, 0.0, -0.01)), ("k", Sexp::Num(50.0)), ("rest", Sexp::Num(0.0))], Origin::User);
                let mut sim = Sim::compile_opts(&d, PlanarMode::Auto, SimOpts { spring: mode, ..Default::default() });
                sim.world.integration_parameters.num_solver_iterations = iters;
                let e0 = sim.energy();
                let (mut worst, mut fin) = (0.0f64, 0.0);
                for _ in 0..(10.0 * hz) as usize {
                    sim.step();
                    let r = sim.energy() / e0 - 1.0;
                    if !r.is_finite() { worst = f64::INFINITY; break; }
                    worst = worst.max(r.abs());
                    fin = r;
                }
                println!("iters {iters} {hz:>3} Hz {mode:?}: max {worst:.3e} final {fin:+.3e}");
            }
        }
    }
    println!("## stiff spring k=5000 (omega*dt = 3.7 at 60 Hz), 10 s, iters 8");
    for hz in [60.0, 120.0] {
        for mode in [SpringMode::Explicit, SpringMode::Implicit] {
            let mut d = Document::new();
            d.add("defaults", vec![("world.gravity", v3(0.0, 0.0, 0.0)), ("world.step", Sexp::Num(1.0 / hz))], Origin::User);
            let b = d.add("body", vec![("layer", refv(2)), ("shape", Sexp::List(vec![Sexp::sym("box"), Sexp::Num(0.1), Sexp::Num(0.1)])), ("at", v2(0.02, 0.0)), ("density", Sexp::Num(500.0))], Origin::Script);
            d.add("spring", vec![("a", Sexp::sym("ground")), ("b", refv(b)), ("at-a", v3(0.0, 0.0, -0.01)), ("k", Sexp::Num(5000.0)), ("rest", Sexp::Num(0.0))], Origin::User);
            let mut sim = Sim::compile_opts(&d, PlanarMode::Auto, SimOpts { spring: mode, ..Default::default() });
            let e0 = sim.energy();
            let (mut worst, mut fin) = (0.0f64, 0.0);
            for _ in 0..(10.0 * hz) as usize {
                sim.step();
                let r = sim.energy() / e0 - 1.0;
                if !r.is_finite() { worst = f64::INFINITY; break; }
                worst = worst.max(r.abs());
                fin = r;
            }
            println!("{hz:>3} Hz {mode:?}: max {worst:.3e} final {fin:+.3e}");
        }
    }
    println!("## CROSS fixture (spring crate<->weight across frames), 10 s; k = 1.5 (authored) and 1500");
    for kk in ["#:k 1.5", "#:k 1500"] {
    let mut s = Session::new(registry());
    fixtures::run_forms(&mut s, Origin::User, &fixtures::CROSS.replace("#:k 1.5", kk)).unwrap();
    println!("{kk}");
    for iters in [8usize] {
        for mode in [SpringMode::Explicit, SpringMode::Implicit] {
            let mut sim = Sim::compile_opts(&s.doc, PlanarMode::Auto, SimOpts { spring: mode, ..Default::default() });
            sim.world.integration_parameters.num_solver_iterations = iters;
            let steps = (10.0 / sim.world.integration_parameters.dt as f64) as u64;
            let (mut emax, mut spmax, mut nan) = (0.0f64, 0.0f64, false);
            let e0 = sim.energy();
            let t0 = std::time::Instant::now();
            for _ in 0..steps {
                sim.step();
                let e = sim.energy();
                if !e.is_finite() { nan = true; break; }
                emax = emax.max(e);
                let sp = &sim.springs[0];
                let p = |h: Option<rapier3d::prelude::RigidBodyHandle>, l| h.map_or(l, |h| *sim.world.bodies[h].position() * l);
                spmax = spmax.max(((p(sp.b, sp.lb) - p(sp.a, sp.la)).length() - sp.rest).abs() as f64);
            }
            println!("  iters {iters} {mode:?}: nan={nan} E0 {e0:.4} Emax {emax:.4} final {:.4} max spring extension {spmax:.3} m, {:.0} ms", sim.energy(), t0.elapsed().as_secs_f64() * 1e3);
        }
    }
    }
}

fn material() {
    use gradiance_engine::material::*;
    println!("## item 4: material assumptions (tol 1 mm / class / mobility)");
    println!("| fixture | query | all | material | immaterial | unchecked | evals | ms |");
    println!("|---|---|---|---|---|---|---|---|");
    let mut fx: Vec<(&str, Session)> = vec![];
    fx.push(("four-bar skeleton", { let mut s = Session::new(registry()); fixtures::run_forms(&mut s, Origin::Script, fixtures::FOUR_BAR).unwrap(); s }));
    fx.push(("four-bar bodies", four_bar_bodies()));
    for (n, f) in [("pendulum", fixtures::PENDULUM), ("two-plane", fixtures::TWO_PLANE), ("nested", fixtures::NESTED), ("cross", fixtures::CROSS), ("globe", fixtures::GLOBE)] {
        let mut s = Session::new(registry());
        fixtures::run_forms(&mut s, Origin::User, f).unwrap();
        fx.push((n, s));
    }
    for (n, s) in &fx {
        if s.doc.of_kind("point").next().is_some() {
            let t0 = std::time::Instant::now();
            let _ = headline_k(&s.doc);
            println!("one K headline ({n}): {:.1} ms", t0.elapsed().as_secs_f64() * 1e3);
        }
        let t0 = std::time::Instant::now();
        let _ = headline_l(&s.doc, 2.0);
        println!("one rollout headline ({n}): {:.1} ms", t0.elapsed().as_secs_f64() * 1e3);
    }
    let mut detail = String::new();
    for (n, s) in &fx {
        let has_pts = s.doc.of_kind("point").next().is_some();
        let mut qs: Vec<(&str, Box<dyn Fn(&gradiance_doc::model::Document) -> Head>)> = vec![];
        if has_pts { qs.push(("trace/K", Box::new(headline_k))); }
        qs.push(("rollout 2 s", Box::new(|d| headline_l(d, 2.0))));
        for (qn, q) in qs {
            let r = material_assumptions(&s.doc, &*q);
            println!("| {n} | {qn} | {} | {} | {} | {} | {} | {:.0} |", r.all, r.material, r.immaterial, r.unchecked, r.evals, r.ms);
            if *n == "four-bar bodies" || *n == "four-bar skeleton" {
                let mut by: std::collections::BTreeMap<String, (usize, usize)> = Default::default();
                for it in &r.items { let e = by.entry(format!("{}.{}", s.doc.nodes.get(&it.node).map_or("world", |x| x.kind.as_str()), it.key)).or_default(); e.0 += 1; if it.verdict != "immaterial" { e.1 += 1; } }
                detail += &format!("{n} / {qn}: {}\n", by.iter().map(|(k, (a, m))| format!("{k} {m}/{a}")).collect::<Vec<_>>().join(", "));
            }
        }
    }
    println!("\nper kind.key (kept/total):\n{}", detail.replace("\\n", "\n"));
}

fn main() {
    let a = std::env::args().nth(1).unwrap_or_default();
    match a.as_str() {
        "mb" => mb(),
        "spring" => spring(),
        "material" => material(),
        _ => {
            mb();
        }
    }
    let _ = SpringMode::Explicit;
}
