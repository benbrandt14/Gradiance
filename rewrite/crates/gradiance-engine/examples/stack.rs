use gradiance_doc::model::{Document, Origin, refv, v2};
use gradiance_doc::Sexp;
use gradiance_sim::{PlanarMode, Sim};
fn main() {
    for (friction, mode, n) in [(0.5, PlanarMode::Auto, 50), (0.0, PlanarMode::Auto, 50), (0.5, PlanarMode::Auto, 2), (0.5, PlanarMode::Joint, 2), (0.5, PlanarMode::Joint, 10), (0.5, PlanarMode::Auto, 10)] {
        let mut d = Document::new();
        d.add("defaults", vec![("body.friction", Sexp::Num(friction))], Origin::User);
        let mk = |d: &mut Document, w: f64, y: f64, st: bool| { let mut p = vec![("layer", refv(2)), ("shape", Sexp::List(vec![Sexp::sym("box"), Sexp::Num(w), Sexp::Num(0.1)])), ("at", v2(0.0, y))]; if st { p.push(("motion", Sexp::sym("static"))); } d.add("body", p, Origin::Script) };
        mk(&mut d, 200.0, -0.05, true);
        let mut top = 0; for k in 0..n { top = mk(&mut d, 0.1, 0.05 + 0.1 * k as f64, false); }
        let mut sim = Sim::compile(&d, mode);
        let mut maxv = 0.0f32;
        for _ in 0..600 { sim.step(); for h in sim.bodies.values() { maxv = maxv.max(sim.world.bodies[*h].linvel().length()); } }
        let y = sim.plane_pose(top).unwrap().1;
        println!("friction {friction} {mode:?} n={n}: top y {y:.3} (start {:.3}), max |v| {maxv:.2} m/s", 0.05 + 0.1 * (n - 1) as f64);
    }
}
