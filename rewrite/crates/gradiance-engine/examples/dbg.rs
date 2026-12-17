use gradiance_doc::{Origin, Session};
use gradiance_engine::{fixtures, registry};
use gradiance_sim::{PlanarMode, Sim};
fn main() {
    let mut p = Session::new(registry());
    fixtures::run_forms(&mut p, Origin::User, fixtures::PENDULUM).unwrap();
    for mode in [PlanarMode::Auto, PlanarMode::Joint] {
        let mut sim = Sim::compile(&p.doc, mode);
        for (id, h) in &sim.bodies { let b = &sim.world.bodies[*h]; println!("{mode:?} body {id} pos {:?} mass {} inv_inertia {:?}", b.translation(), b.mass(), b.mass_properties().effective_world_inv_inertia); }
        for k in 0..6 { sim.step(); let b = &sim.world.bodies[sim.bodies[&3]]; println!("  step {k} pos {:?} angvel {:?}", b.translation(), b.angvel()); }
    }
}
