pub use rapier3d::glamx::{Quat, Vec3};
pub use rapier3d::prelude::*;

pub fn v(x: f32, y: f32, z: f32) -> Vector {
    Vector::new(x, y, z)
}
/// rotation angle (deg) of a quaternion, numerically safe near identity
pub fn tilt_deg(q: &Rotation) -> f64 {
    let s = ((q.x * q.x + q.y * q.y + q.z * q.z) as f64).sqrt();
    2.0 * s.min(1.0).asin().to_degrees()
}
pub fn oop_tilt_deg(q: &Rotation) -> f64 {
    let z = *q * Vector::Z;
    ((z.x * z.x + z.y * z.y) as f64).sqrt().min(1.0).asin().to_degrees()
}
pub fn new_world(dt: f32, g: Vector) -> PhysicsWorld {
    let mut w = PhysicsWorld::new();
    w.gravity = g;
    w.integration_parameters.dt = dt;
    w
}

/// a planar hinge as a GenericJoint whose frames are world-aligned at the *current* poses, so a
/// multibody joint's zero-angle reference equals the authored pose. motor: Some(omega)
pub fn hinge_frames(l1: Vector, r1: Quat, l2: Vector, r2: Quat, motor: Option<f32>) -> GenericJoint {
    let mut g = GenericJointBuilder::new(JointAxesMask::LIN_X | JointAxesMask::LIN_Y | JointAxesMask::LIN_Z | JointAxesMask::ANG_X | JointAxesMask::ANG_Y)
        .local_frame1(Pose::from_parts(l1, r1.inverse()))
        .local_frame2(Pose::from_parts(l2, r2.inverse()));
    if let Some(w) = motor {
        g = g.motor_velocity(JointAxis::AngZ, w, 1e4).motor_max_force(JointAxis::AngZ, 1e6);
    }
    g.build()
}

/// rapier gives every free angular multibody dof a default viscous damping of 0.1; zero it.
pub fn zero_mb_damping(w: &mut PhysicsWorld, bodies: &[RigidBodyHandle]) {
    for b in bodies {
        if let Some(l) = w.multibody_joints.rigid_body_link(*b).copied() {
            if let Some(m) = w.multibody_joints.get_multibody_mut(l.multibody) {
                m.damping_mut().fill(0.0);
            }
        }
    }
}
