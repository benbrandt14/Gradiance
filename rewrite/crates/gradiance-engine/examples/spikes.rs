//! P0 spike measurements, spike-grade: S-1 (planar drift), S-2 (depth hook),
//! S-5 (snapshot determinism), scale, K vs L. Prints a markdown report.

use gradiance_doc::model::{Document, Origin, refv, v2, v3};
use gradiance_doc::{Session, Sexp};
use gradiance_engine::{fixtures, registry};
use gradiance_sim::{PlanarMode, Sim};
use std::time::Instant;

fn box_body(d: &mut Document, layer: u64, w: f64, h: f64, at: [f64; 2], extra: Vec<(&str, Sexp)>) -> u64 {
    let mut p = vec![("layer", refv(layer)), ("shape", Sexp::List(vec![Sexp::sym("box"), Sexp::Num(w), Sexp::Num(h)])), ("at", v2(at[0], at[1]))];
    p.extend(extra);
    d.add("body", p, Origin::Script)
}

fn stack_doc(tilt_deg: f64, n: usize, dt: f64) -> Document {
    let mut d = Document::new();
    let t = tilt_deg.to_radians();
    // Tilt the default plane about world X.
    let _ = d.set(1, "normal", v3(0.0, -t.sin(), t.cos()), Origin::User);
    let _ = d.set(1, "xaxis", v3(1.0, 0.0, 0.0), Origin::User);
    d.add("defaults", vec![("world.step", Sexp::Num(dt))], Origin::User);
    box_body(&mut d, 2, 200.0, 0.1, [0.0, -0.05], vec![("motion", Sexp::sym("static")), ("near", Sexp::Num(0.0)), ("far", Sexp::Num(0.1))]);
    for k in 0..n {
        box_body(&mut d, 2, 0.1, 0.1, [0.0, 0.05 + 0.1 * k as f64], vec![("near", Sexp::Num(0.0)), ("far", Sexp::Num(0.1))]);
    }
    d
}

fn s1() -> String {
    let mut out = String::from("### S-1 planar drift: 50-box stack, 60 s at 60 Hz\n\n| plane | planar mode | max out-of-plane drift | max tilt | stack | wall ms |\n|---|---|---|---|---|---|\n");
    for (tilt, mode, hz) in [(0.0, PlanarMode::Auto, 60.0), (0.0, PlanarMode::Joint, 60.0), (30.0, PlanarMode::Auto, 60.0), (0.0, PlanarMode::Auto, 120.0), (30.0, PlanarMode::Auto, 120.0)] {
        let d = stack_doc(tilt, 50, 1.0 / hz);
        let mut sim = Sim::compile(&d, mode);
        let top = *sim.bodies.keys().last().unwrap_or(&0);
        let y0 = sim.plane_pose(top).map(|p| p.1).unwrap_or(0.0);
        let (mut drift, mut tilt_max) = (0.0f64, 0.0f64);
        let t0 = Instant::now();
        for _ in 0..(60.0 * hz) as usize {
            sim.step();
            let (dr, tl) = sim.planar_drift();
            drift = drift.max(dr);
            tilt_max = tilt_max.max(tl);
        }
        let y1 = sim.plane_pose(top).map(|p| p.1).unwrap_or(0.0);
        let label = match (tilt == 0.0, mode) {
            (true, PlanarMode::Auto) => "XY (axis-aligned)",
            (true, PlanarMode::Joint) => "XY (axis-aligned)",
            _ => "tilted 30 deg",
        };
        let m = if mode == PlanarMode::Joint || tilt != 0.0 { "GenericJoint to anchor" } else { "LockedAxes" };
        out += &format!("| {label} @ {hz} Hz | {m} | {:.2e} m | {:.4} deg | {} (dy {:.3} m) | {:.0} |\n", drift, tilt_max, if (y1 - y0).abs() > 0.5 { "collapsed" } else { "standing" }, y1 - y0, t0.elapsed().as_secs_f64() * 1e3);
    }
    out + "\nPass threshold (plan): drift <= 1e-4 m, tilt <= 0.01 deg.\n"
}

fn s2() -> String {
    let mut d = Document::new();
    box_body(&mut d, 2, 2.0, 0.1, [0.0, -0.05], vec![("motion", Sexp::sym("static")), ("near", Sexp::Num(0.0)), ("far", Sexp::Num(0.06))]);
    let a = box_body(&mut d, 2, 0.4, 0.1, [0.0, 0.05], vec![("near", Sexp::Num(0.0)), ("far", Sexp::Num(0.02))]);
    let adj = box_body(&mut d, 2, 0.1, 0.1, [-0.1, 0.5], vec![("near", Sexp::Num(0.02)), ("far", Sexp::Num(0.04))]);
    let ovl = box_body(&mut d, 2, 0.1, 0.1, [0.1, 0.5], vec![("near", Sexp::Num(0.01)), ("far", Sexp::Num(0.03))]);
    let mut sim = Sim::compile(&d, PlanarMode::Auto);
    for _ in 0..240 {
        sim.step();
    }
    let y = |id| sim.plane_pose(id).map(|p| p.1).unwrap_or(f64::NAN);
    let mut out = String::from("### S-2 depth bands through the contact hook\n\n| body | band | rests at y | expected |\n|---|---|---|---|\n");
    out += &format!("| A | [0, 0.02] | {:.3} | 0.05 (on floor) |\n", y(a));
    out += &format!("| adjacent | [0.02, 0.04] | {:.3} | 0.05 (passes A, lands on floor) |\n", y(adj));
    out += &format!("| overlapping | [0.01, 0.03] | {:.3} | 0.15 (lands on A) |\n", y(ovl));

    // Hook cost at 2,000 bodies.
    let mut big = Document::new();
    box_body(&mut big, 2, 40.0, 0.1, [0.0, -0.05], vec![("motion", Sexp::sym("static")), ("near", Sexp::Num(0.0)), ("far", Sexp::Num(1.0))]);
    for k in 0..2000 {
        let (i, j) = (k % 50, k / 50);
        let band = (k % 7) as f64 * 0.02;
        box_body(&mut big, 2, 0.1, 0.1, [-10.0 + i as f64 * 0.4, 0.06 + j as f64 * 0.11], vec![("near", Sexp::Num(band)), ("far", Sexp::Num(band + 0.03))]);
    }
    // Hook (S-2 design) vs groups (same filtering, no callback) vs no filtering.
    // Hook and groups produce the same contacts, so their difference is the
    // pure callback cost; `none` is a different (unfiltered) scene.
    let mut rows = vec![];
    for (name, filter) in [("hook", gradiance_sim::FilterMode::Hook), ("groups", gradiance_sim::FilterMode::Groups), ("none", gradiance_sim::FilterMode::None)] {
        let mut sim = Sim::compile_opts(&big, PlanarMode::Auto, gradiance_sim::SimOpts { filter, ..Default::default() });
        for _ in 0..60 {
            sim.step();
        }
        let t0 = Instant::now();
        for _ in 0..120 {
            sim.step();
        }
        let ms = t0.elapsed().as_secs_f64() * 1e3 / 120.0;
        let (cp, cpts) = sim.contact_counts();
        let calls = sim.hook.calls.load(std::sync::atomic::Ordering::Relaxed);
        rows.push((name, ms, cp, cpts, calls));
    }
    out += "\n2,000 boxes in 7 overlapping bands (true-depth prisms), 120 steps after 60 warm-up:\n\n| filter | ms/step | contact pairs | contact points | hook calls |\n|---|---|---|---|---|\n";
    for (n, ms, cp, pts, calls) in &rows {
        out += &format!("| {n} | {ms:.2} | {cp} | {pts} | {calls} |\n");
    }
    out += &format!("\nHook share of step (hook vs groups, identical contacts): {:.0} %, against a 5 % pass threshold. `none` is a different scene (unfiltered true-depth prisms), so it is not a baseline for the hook.\n", 100.0 * (rows[0].1 - rows[1].1).max(0.0) / rows[0].1);
    out
}

fn bodies_four_bar() -> Session {
    let mut s = Session::new(registry());
    fixtures::run_forms(&mut s, Origin::Script, fixtures::FOUR_BAR).expect("fixture");
    fixtures::run_forms(&mut s, Origin::User, "(make-bodies #:width 0.02)").expect("make-bodies");
    s
}

fn s5() -> String {
    let s = bodies_four_bar();
    let mut a = Sim::compile(&s.doc, PlanarMode::Auto);
    for _ in 0..120 {
        a.step();
    }
    let snap = a.snapshot();
    for _ in 0..180 {
        a.step();
    }
    let h1 = a.state_hash();
    a.restore(&snap);
    for _ in 0..180 {
        a.step();
    }
    let h2 = a.state_hash();
    let mut b = Sim::compile(&s.doc, PlanarMode::Auto);
    for _ in 0..300 {
        b.step();
    }
    let h3 = b.state_hash();
    format!("### S-5 snapshot determinism (four-bar bodies, motor on)\n\n- continuous 300 steps: `{h1}`\n- restore at 120, step 180: `{h2}` - {}\n- fresh compile, 300 steps: `{h3}` - {}\n\nThe snapshot holds the Rapier sets, islands, broad phase and narrow phase (all `Clone` in 0.36.1). It has no graph, kernel, RNG or force-accumulator state yet, because none exists.\n", if h1 == h2 { "bit-identical" } else { "**DIFFERS**" }, if h1 == h3 { "bit-identical" } else { "**DIFFERS**" })
}

fn kl() -> String {
    let s = bodies_four_bar();
    let coupler = s.doc.find("coupler").unwrap_or(0);
    let body = s.doc.of_kind("body").find(|b| b.refr("from") == Some(coupler)).map(|b| b.id).unwrap_or(0);
    let r = s.peek(Origin::Agent, "verify-trace", &[Sexp::Num(body as f64), Sexp::sym("#:seconds"), Sexp::Num(3.0)]).unwrap_or_default();
    let chk = s.peek(Origin::Agent, "check", &[]).unwrap_or_default();
    format!("### K vs L: four-bar made into bodies, motor 1 rev/s\n\n- coupler body path, max distance from its kinematic trace over 3 s: **{:.2} mm** (plan band: 0.5 mm at 60 rpm)\n- `check` after *Make bodies*: mobility {} (skeleton + bodies are lowered together; the bodies duplicate the skeleton)\n", r["result"]["max_deviation_m"].as_f64().unwrap_or(f64::NAN) * 1e3, chk["result"]["mobility"])
}

fn scale() -> String {
    let mut d = Document::new();
    let mut n = 0;
    let len: usize = std::env::var("SCALE_LEN").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
    for c in 0..2000 / len {
        let x0 = (c % 20) as f64 * std::env::var("SCALE_DX").ok().and_then(|s| s.parse().ok()).unwrap_or(1.0);
        let y0 = (c / 20) as f64 * -1.5;
        let mut prev: Option<u64> = None;
        for k in 0..len {
            let layer = 2;
            let b = box_body(&mut d, layer, 0.1, 0.02, [x0 + 0.1 * k as f64 + 0.05, y0], vec![]);
            let at = v2(x0 + 0.1 * k as f64, y0);
            let mut p = vec![("b", refv(b)), ("at", at)];
            p.push(("a", prev.map(refv).unwrap_or_else(|| Sexp::sym("ground"))));
            d.add("joint", p, Origin::Script);
            prev = Some(b);
            n += 1;
        }
    }
    let t0 = Instant::now();
    let mut sim = Sim::compile(&d, PlanarMode::Auto);
    let compile = t0.elapsed().as_secs_f64() * 1e3;
    let t1 = Instant::now();
    for _ in 0..120 {
        sim.step();
    }
    let per = t1.elapsed().as_secs_f64() * 1e3 / 120.0;
    if std::env::var("SCALE_VARIANTS").is_ok() {
        for (name, mb, filter) in [("mb+groups", true, gradiance_sim::FilterMode::Groups), ("impulse+groups", false, gradiance_sim::FilterMode::Groups), ("mb+none", true, gradiance_sim::FilterMode::None), ("impulse+none", false, gradiance_sim::FilterMode::None)] {
            let mut s = Sim::compile_opts(&d, PlanarMode::Auto, gradiance_sim::SimOpts { filter, multibody: mb, ..Default::default() });
            let t = Instant::now();
            for _ in 0..120 {
                s.step();
            }
            eprintln!("scale variant {name}: {:.2} ms/step", t.elapsed().as_secs_f64() * 1e3 / 120.0);
        }
    }
    format!("### Scale: {n} jointed bodies (200 ten-link chains, one layer)\n\ncompile {compile:.0} ms; step {per:.2} ms at 120 Hz on this container (2 steps/frame = {:.1} ms of a 16.7 ms frame). The chains collide with each other: one layer.\n", per * 2.0)
}

fn main() {
    println!("# Spike measurements (generated by `cargo run --release -p gradiance-engine --example spikes`)\n");
    println!("{}\n{}\n{}\n{}\n{}", s1(), s2(), s5(), kl(), scale());
}
