use crate::mech::*;
use crate::solve::*;
use crate::synth::*;

/// Planar four-bar on z = 0: ground (0,0),(4,0); crank 1; coupler 3.5; rocker 3.
pub fn four_bar() -> (System, usize) {
    let z = [0.0, 0.0, 1.0];
    let mut s = System::default();
    let tag = |w| Tag { node: 0, what: w };
    s.pts = vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [1.0, 0.0, 0.0], [3.5, 2.9, 0.0], [2.0, 2.0, 0.0]];
    s.fixed = vec![true, true, false, false, false];
    for p in 2..5 {
        s.cons.push((Con::OnPlane { p, o: [0.0; 3], n: z }, tag("planar")));
    }
    s.cons.push((Con::Dist { a: 0, b: 2, len: 1.0 }, tag("bar")));
    s.cons.push((Con::Dist { a: 2, b: 3, len: 3.5 }, tag("bar")));
    s.cons.push((Con::Dist { a: 3, b: 1, len: 3.0 }, tag("bar")));
    s.cons.push((Con::Dist { a: 2, b: 4, len: 2.0 }, tag("bar")));
    s.cons.push((Con::Dist { a: 3, b: 4, len: 2.0 }, tag("bar")));
    s.cons.push((Con::Crank { c: 0, t: 2, n: z, u: [1.0, 0.0, 0.0], theta: 0.0 }, tag("driver")));
    s.solve(50, 1e-12);
    (s, 4)
}

#[test]
fn four_bar_mobility_and_grashof() {
    let (mut s, p) = four_bar();
    let m = s.mobility();
    assert_eq!(m.dof, 0, "{m:?}"); // driven: 0 DOF left
    s.cons.pop();
    assert_eq!(s.mobility().dof, 1);
    let fb = recognize_four_bar(&four_bar().0).unwrap();
    assert_eq!(fb.class, Grashof::CrankRocker);
    let t = trace(&four_bar().0, p, 180);
    assert!(t.full_cycle, "{:?}", t.dead);
    assert!(t.jumps.is_empty());
    let (lo, hi) = transmission_range(&fb, &t.frames).unwrap();
    assert!(lo > 20.0 && hi <= 90.0, "{lo} {hi}");
}

#[test]
fn synthesis_recovers_a_four_bar() {
    let p = [0.3, 1.2, 0.9, 0.6, 0.4];
    let target: Vec<P2> = curve(Family::FourBar, &p).unwrap().iter().map(|q| [q[0] * 2.0 + 5.0, q[1] * 2.0 - 1.0]).collect();
    let atlas = build_atlas(1500, 7);
    let t0 = std::time::Instant::now();
    let c = synthesize(&atlas, &target, 8, 150);
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    eprintln!("atlas {:.0} ms, synth {:.0} ms, best {:?} err {:.4}", atlas.build_ms, ms, c[0].family, c[0].err);
    assert_eq!(c.len(), 8);
    let fams: std::collections::BTreeSet<_> = c.iter().map(|c| c.family.name()).collect();
    assert!(fams.len() >= 3, "{fams:?}");
    assert!(c[0].err < 0.02, "{}", c[0].err);
}
