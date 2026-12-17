use gradiance_s1::common::*;
fn main() {
    let mut w = new_world(1.0 / 60.0, v(0.0, -9.81, 0.0));
    let g = w.insert_body(RigidBodyBuilder::fixed());
    let phi0 = 60f32.to_radians();
    let l = 1.0f32;
    let pos = v(l * phi0.sin(), -l * phi0.cos(), 0.0);
    let h = w.insert_body(RigidBodyBuilder::dynamic().pose(Pose::from_parts(pos, Quat::from_rotation_z(phi0))).can_sleep(false));
    w.insert_collider(ColliderBuilder::ball(0.01).density(1000.0).collision_groups(InteractionGroups::none()), Some(h));
    let j = hinge_frames(Vec3::ZERO, Quat::IDENTITY, v(0.0, l, 0.0), Quat::from_rotation_z(phi0), None);
    let r = w.multibody_joints.insert(g, h, j, true);
    println!("{:?} start {:?}", r.is_some(), w.bodies[h].translation());
    for i in 0..300 {
        w.step();
        if i % 20 == 0 { println!("{i} {:?} {:?}", w.bodies[h].translation(), w.bodies[h].linvel()); }
    }
}
