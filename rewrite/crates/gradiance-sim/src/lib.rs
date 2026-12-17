//! The live rung L (DR-3, DR-4, DR-5): compile a document into a Rapier world
//! and step it. Rapier is named by this crate only.
//!
//! SPIKE DECISIONS (exposed, each one a question for the plan):
//! - Same-family planar bodies all sit at the family's mid-depth in the sim
//!   (uniform slab colliders, DR-5). Their *visual* depth comes from the band,
//!   their *contacts* from the hook. So a body's sim z is not its drawn z —
//!   every reader of poses (renderer, probes, agents) has to know that.
//! - Mass comes from collider density × the slab collider's volume, not an
//!   explicit exact-geometry mass (DR-5 says explicit). With uniform slabs,
//!   the collider volume is the *family's* thickness, so mass is wrong unless
//!   the slab equals the body's band: a real reason DR-5 sets mass explicitly.
//! - The document is SI metres; there is no mm↔SI seam to test.

use gradiance_doc::analysis::{self, Frame};
use gradiance_doc::defaults::resolve;
use gradiance_doc::model::{Document, NodeId, as_number};
use rapier3d::glamx::{Mat3, Quat};
use rapier3d::prelude::*;
use std::collections::BTreeMap;

pub const SLAB: f32 = 0.1; // uniform collider thickness for a family (m)

/// Contact hook (DR-5): same-family planar pairs collide only where their
/// depth bands overlap (with a skin); other pairs use default rules.
#[derive(Clone, Default)]
pub struct DepthHook {
    /// collider user_data → (family, near, far, planar)
    pub bands: Vec<(NodeId, f64, f64, bool)>,
    pub skin: f64,
    pub calls: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl PhysicsHooks for DepthHook {
    fn filter_contact_pair(&self, c: &PairFilterContext) -> Option<SolverFlags> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // The hook replaces Rapier's default pair rule, so reject
        // non-dynamic pairs ourselves.
        let dyn_of = |h: Option<RigidBodyHandle>| h.and_then(|h| c.bodies.get(h)).is_some_and(|b| b.is_dynamic());
        if !dyn_of(c.rigid_body1) && !dyn_of(c.rigid_body2) {
            return None;
        }
        let a = self.bands.get(c.colliders[c.collider1].user_data as usize);
        let b = self.bands.get(c.colliders[c.collider2].user_data as usize);
        match (a, b) {
            (Some(a), Some(b)) if a.3 && b.3 && a.0 == b.0 => {
                let overlap = a.1.max(b.1) < a.2.min(b.2) - self.skin;
                overlap.then_some(SolverFlags::COMPUTE_RIGID_IMPULSES)
            }
            (Some(a), Some(b)) if a.3 != b.3 && (a.3 || b.3) => {
                // Slab collider vs true-geometry collider: DR-5 says never.
                // SPIKE: we only have slab colliders, so a released body
                // would pass through planar ones. Allow it and flag it.
                Some(SolverFlags::COMPUTE_RIGID_IMPULSES)
            }
            _ => Some(SolverFlags::COMPUTE_RIGID_IMPULSES),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlanarMode {
    /// DR-4: `LockedAxes` for axis-aligned planes, a `GenericJoint` otherwise.
    Auto,
    /// Always the generic planar joint to a fixed anchor (for comparison).
    Joint,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct BodyInfo {
    pub node: NodeId,
    pub family: NodeId,
    pub frame: [[f64; 3]; 4], // o, x, y, n of its plane
    pub band: (f64, f64),
    pub planar: bool,
    /// Planar via `LockedAxes` (true) or via the planar GenericJoint (false).
    pub locked: bool,
    pub shape: String,
}

pub struct Sim {
    pub world: PhysicsWorld,
    pub hook: DepthHook,
    pub bodies: BTreeMap<NodeId, RigidBodyHandle>,
    pub info: BTreeMap<NodeId, BodyInfo>,
    pub joints: BTreeMap<NodeId, ImpulseJointHandle>,
    pub planar_joints: Vec<ImpulseJointHandle>,
    pub ground: RigidBodyHandle,
    pub steps: u64,
    pub warnings: Vec<String>,
    pub nogoods: Vec<analysis::Nogood>,
}

fn v(a: [f64; 3]) -> Vector {
    Vector::new(a[0] as f32, a[1] as f32, a[2] as f32)
}

fn frame_rot(f: &Frame) -> Quat {
    Quat::from_mat3(&Mat3::from_cols(v(f.x), v(f.y), v(f.n))).normalize()
}

#[derive(Clone)]
pub struct Snapshot {
    bodies: RigidBodySet,
    colliders: ColliderSet,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    islands: IslandManager,
    broad_phase: BroadPhaseBvh,
    narrow_phase: NarrowPhase,
    steps: u64,
}

impl Sim {
    pub fn compile(doc: &Document, mode: PlanarMode) -> Sim {
        let (eff, nogoods) = analysis::effective(doc);
        let doc = &eff;
        let mut world = PhysicsWorld::new();
        let g = resolve(doc, 0, "gravity").or_else(|| gradiance_doc::defaults::resolve_kind(doc, "world", "gravity"));
        if let Some((gv, _)) = g
            && let Some(l) = gv.as_list()
            && l.len() == 4
        {
            world.gravity = Vector::new(l[1].as_num().unwrap_or(0.0) as f32, l[2].as_num().unwrap_or(-9.81) as f32, l[3].as_num().unwrap_or(0.0) as f32);
        }
        let step = gradiance_doc::defaults::resolve_kind(doc, "world", "step").and_then(|(v, _)| as_number(&v)).unwrap_or(1.0 / 120.0);
        world.integration_parameters.dt = step as f32;
        let ground = world.insert_body(RigidBodyBuilder::fixed());
        let mut sim = Sim { world, hook: DepthHook { skin: 1e-6, ..Default::default() }, bodies: BTreeMap::new(), info: BTreeMap::new(), joints: BTreeMap::new(), planar_joints: vec![], ground, steps: 0, warnings: vec![], nogoods };

        for b in doc.of_kind("body") {
            let Some((fam, near, far)) = analysis::body_band(doc, b.id) else { continue };
            let Some(plane) = analysis::body_plane(doc, b.id) else { continue };
            let pf = analysis::plane_frame(doc, plane);
            let ff = analysis::plane_frame(doc, fam);
            let at = b.v2("at").unwrap_or([0.0, 0.0]);
            let angle = b.num("angle").unwrap_or(0.0);
            let planar = resolve(doc, b.id, "freedom").and_then(|(v, _)| v.as_sym().map(str::to_owned)).as_deref() != Some("free");
            let motion = resolve(doc, b.id, "motion").and_then(|(v, _)| v.as_sym().map(str::to_owned)).unwrap_or_default();
            // Sim position: in-plane point at the family's mid slab depth.
            let mut p = pf.world(at[0], at[1], 0.0);
            let (_, _, d) = ff.local(p);
            let mid = if planar { SLAB as f64 / 2.0 } else { (near + far) / 2.0 };
            for k in 0..3 {
                p[k] += (d - mid) * ff.n[k];
            }
            let rot = frame_rot(&pf) * Quat::from_rotation_z(angle as f32);
            let builder = match motion.as_str() {
                "static" => RigidBodyBuilder::fixed(),
                "kinematic" => RigidBodyBuilder::kinematic_position_based(),
                _ => RigidBodyBuilder::dynamic(),
            };
            let mut builder = builder.pose(Pose::from_parts(v(p), rot)).user_data(b.id as u128);
            let aligned = pf.axis_aligned();
            if planar && motion != "static" && mode == PlanarMode::Auto && let Some(k) = aligned {
                let mut la = match k {
                    0 => LockedAxes::TRANSLATION_LOCKED_X,
                    1 => LockedAxes::TRANSLATION_LOCKED_Y,
                    _ => LockedAxes::TRANSLATION_LOCKED_Z,
                };
                for r in 0..3 {
                    if r != k {
                        la |= [LockedAxes::ROTATION_LOCKED_X, LockedAxes::ROTATION_LOCKED_Y, LockedAxes::ROTATION_LOCKED_Z][r];
                    }
                }
                builder = builder.locked_axes(la);
            }
            let h = sim.world.insert_body(builder);
            let thick = if planar { SLAB } else { (far - near).max(1e-3) as f32 };
            let shape = b.get("shape").cloned();
            let sh = shape.as_ref().and_then(|s| s.as_list()).map(|l| l.to_vec()).unwrap_or_default();
            let num = |i: usize| sh.get(i).and_then(as_number).unwrap_or(0.1) as f32;
            let coll = match sh.first().and_then(|s| s.as_sym()) {
                Some("circle") => ColliderBuilder::cylinder(thick / 2.0, num(1)).rotation(Vector::new(std::f32::consts::FRAC_PI_2, 0.0, 0.0)),
                Some("capsule") => ColliderBuilder::capsule_from_endpoints(Vector::new(-num(1) / 2.0, 0.0, 0.0), Vector::new(num(1) / 2.0, 0.0, 0.0), num(2)),
                _ => ColliderBuilder::cuboid(num(1) / 2.0, num(2) / 2.0, thick / 2.0),
            };
            let density = resolve(doc, b.id, "density").and_then(|(v, _)| as_number(&v)).unwrap_or(1000.0) as f32;
            let friction = resolve(doc, b.id, "friction").and_then(|(v, _)| as_number(&v)).unwrap_or(0.5) as f32;
            let rest = resolve(doc, b.id, "restitution").and_then(|(v, _)| as_number(&v)).unwrap_or(0.0) as f32;
            let idx = sim.hook.bands.len();
            sim.hook.bands.push((fam, near, far, planar));
            let coll = coll.density(density).friction(friction).restitution(rest).user_data(idx as u128).active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS);
            sim.world.insert_collider(coll, Some(h));
            if planar && motion != "static" && (mode == PlanarMode::Joint || aligned.is_none()) {
                // DR-4: impulse GenericJoint to a fixed anchor, locking the
                // out-of-plane translation and the two tilts in the plane frame.
                let locks = JointAxesMask::LIN_Z | JointAxesMask::ANG_X | JointAxesMask::ANG_Y;
                let f1 = Pose::from_parts(v(p), frame_rot(&pf));
                let f2 = Pose::from_parts(Vector::ZERO, Quat::from_rotation_z(-angle as f32));
                let j = GenericJointBuilder::new(locks).local_frame1(f1).local_frame2(f2).build();
                let jh = sim.world.insert_impulse_joint(ground, h, j);
                sim.planar_joints.push(jh);
            }
            sim.bodies.insert(b.id, h);
            sim.info.insert(b.id, BodyInfo { node: b.id, family: fam, frame: [pf.o, pf.x, pf.y, pf.n], band: (near, far), planar, locked: planar && motion != "static" && mode == PlanarMode::Auto && aligned.is_some(), shape: shape.map(|s| s.to_string()).unwrap_or_default() });
        }

        for j in doc.of_kind("joint") {
            let Some(hb) = j.refr("b").and_then(|b| sim.bodies.get(&b)).copied() else { continue };
            let ha = j.refr("a").and_then(|a| sim.bodies.get(&a)).copied().unwrap_or(ground);
            let kind = resolve(doc, j.id, "kind").and_then(|(v, _)| v.as_sym().map(str::to_owned)).unwrap_or_default();
            let bnode = j.refr("b").unwrap_or(0);
            let binfo = sim.info.get(&bnode).cloned();
            let bf = binfo.as_ref().map(|i| Frame { o: i.frame[0], x: i.frame[1], y: i.frame[2], n: i.frame[3] });
            // Anchor: `at` is plane-local (u v) on b's plane, or world (x y z).
            let world_at = match j.v3("at") {
                Some(a3) if j.get("at").and_then(|s| s.as_list()).is_some_and(|l| l.len() == 4) => v(a3),
                Some(a2) => match bf {
                    Some(f) => v(f.world(a2[0], a2[1], 0.0)),
                    None => v(a2),
                },
                None => sim.world.bodies[hb].translation(),
            };
            // No depth snap: a joint anchor is one world point fixed in both
            // bodies, so the uniform-slab z offset cancels out.
            let la = sim.world.bodies[ha].position().inverse() * world_at;
            let lb = sim.world.bodies[hb].position().inverse() * world_at;
            let axis_w = j.v3("axis").map(v).unwrap_or_else(|| bf.map(|f| v(f.n)).unwrap_or(Vector::Z));
            let ax_a = sim.world.bodies[ha].rotation().inverse() * axis_w;
            let ax_b = sim.world.bodies[hb].rotation().inverse() * axis_w;
            let motor = j.num("motor");
            // FINDING (S-1): a revolute joint on a `LockedAxes` body diverges in
            // rapier 0.36.1 — the joint's rows on already-locked axes have zero
            // effective mass. Lower a hinge between locked (or ground) bodies to
            // an in-plane pin that constrains only LIN_X|LIN_Y in the plane frame.
            let locked_or_ground = |h: RigidBodyHandle| h == ground || sim.info.values().any(|i| i.locked && sim.bodies.get(&i.node) == Some(&h));
            let reduced = (kind == "hinge" || kind.is_empty()) && locked_or_ground(ha) && locked_or_ground(hb) && sim.info.get(&bnode).is_some_and(|i| i.locked);
            if reduced && let Some(f) = bf {
                let rp = frame_rot(&f);
                let fa = Pose::from_parts(la, sim.world.bodies[ha].rotation().inverse() * rp);
                let fb2 = Pose::from_parts(lb, sim.world.bodies[hb].rotation().inverse() * rp);
                let mut g = GenericJointBuilder::new(JointAxesMask::LIN_X | JointAxesMask::LIN_Y).local_frame1(fa).local_frame2(fb2);
                if let Some(w) = motor {
                    g = g.motor_velocity(JointAxis::AngZ, w as f32, 1e4).motor_max_force(JointAxis::AngZ, 1e6);
                }
                let h = sim.world.insert_impulse_joint(ha, hb, g.build());
                sim.joints.insert(j.id, h);
                continue;
            }
            if kind == "slider" && locked_or_ground(ha) && sim.info.get(&bnode).is_some_and(|i| i.locked) && let Some(f) = bf {
                // Same finding for prismatics: express the rail in the plane's
                // reduced DOFs (lock the in-plane perpendicular and the spin).
                let n = v(f.n);
                let ax = axis_w.normalize();
                let rp = Quat::from_mat3(&Mat3::from_cols(ax, n.cross(ax), n)).normalize();
                let fa = Pose::from_parts(la, sim.world.bodies[ha].rotation().inverse() * rp);
                let fb2 = Pose::from_parts(lb, sim.world.bodies[hb].rotation().inverse() * rp);
                let g = GenericJointBuilder::new(JointAxesMask::LIN_Y | JointAxesMask::ANG_Z).local_frame1(fa).local_frame2(fb2).build();
                let h = sim.world.insert_impulse_joint(ha, hb, g);
                sim.joints.insert(j.id, h);
                continue;
            }
            let joint: GenericJoint = match kind.as_str() {
                "weld" => FixedJointBuilder::new().local_anchor1(la).local_anchor2(lb).build().into(),
                "spherical" => SphericalJointBuilder::new().local_anchor1(la).local_anchor2(lb).build().into(),
                "slider" => PrismaticJointBuilder::new(ax_a).local_anchor1(la).local_anchor2(lb).build().into(),
                _ => {
                    let mut r = RevoluteJointBuilder::new(ax_a).local_anchor1(la).local_anchor2(lb);
                    if let Some(w) = motor {
                        r = r.motor_velocity(w as f32, 1e4).motor_max_force(1e6);
                    }
                    let mut g: GenericJoint = r.build().into();
                    g.set_local_axis2(ax_b);
                    g
                }
            };
            let h = sim.world.insert_impulse_joint(ha, hb, joint);
            sim.joints.insert(j.id, h);
        }
        for b in sim.bodies.values() {
            if let Some(rb) = sim.world.bodies.get_mut(*b) {
                rb.set_allow_fast_rotation(true);
            }
        }
        if sim.info.values().any(|i| !i.planar) && sim.info.values().any(|i| i.planar) {
            sim.warnings.push("released bodies use slab colliders against planar ones (DR-5 true-geometry pairs not built in the spike)".into());
        }
        sim
    }

    pub fn step(&mut self) {
        let hook = self.hook.clone();
        self.world.step_with_events(&hook, &());
        self.steps += 1;
    }

    pub fn t(&self) -> f64 {
        self.steps as f64 * self.world.integration_parameters.dt as f64
    }

    pub fn snapshot(&self) -> Snapshot {
        let w = &self.world;
        Snapshot { bodies: w.bodies.clone(), colliders: w.colliders.clone(), impulse_joints: w.impulse_joints.clone(), multibody_joints: w.multibody_joints.clone(), islands: w.islands.clone(), broad_phase: w.broad_phase.clone(), narrow_phase: w.narrow_phase.clone(), steps: self.steps }
    }

    pub fn restore(&mut self, s: &Snapshot) {
        let w = &mut self.world;
        w.bodies = s.bodies.clone();
        w.colliders = s.colliders.clone();
        w.impulse_joints = s.impulse_joints.clone();
        w.multibody_joints = s.multibody_joints.clone();
        w.islands = s.islands.clone();
        w.broad_phase = s.broad_phase.clone();
        w.narrow_phase = s.narrow_phase.clone();
        self.steps = s.steps;
    }

    /// Per-step state hash (receipts, determinism tests).
    pub fn state_hash(&self) -> String {
        let mut h = blake3::Hasher::new();
        for (id, bh) in &self.bodies {
            let b = &self.world.bodies[*bh];
            h.update(&id.to_le_bytes());
            let p = b.position();
            for f in [p.translation.x, p.translation.y, p.translation.z, p.rotation.x, p.rotation.y, p.rotation.z, p.rotation.w, b.linvel().x, b.linvel().y, b.linvel().z] {
                h.update(&f.to_bits().to_le_bytes());
            }
        }
        h.finalize().to_hex()[..16].to_owned()
    }

    /// World position of a body-local point.
    pub fn point(&self, body: NodeId, local: [f64; 3]) -> Option<[f64; 3]> {
        let b = &self.world.bodies[*self.bodies.get(&body)?];
        let p = b.position() * v(local);
        Some([p.x as f64, p.y as f64, p.z as f64])
    }

    /// Plane-local pose (u, v, angle) of a planar body, for drawing.
    pub fn plane_pose(&self, body: NodeId) -> Option<(f64, f64, f64)> {
        let i = self.info.get(&body)?;
        let f = Frame { o: i.frame[0], x: i.frame[1], y: i.frame[2], n: i.frame[3] };
        let b = &self.world.bodies[*self.bodies.get(&body)?];
        let t = b.translation();
        let (u, vv, _) = f.local([t.x as f64, t.y as f64, t.z as f64]);
        let xb = b.rotation() * Vector::X;
        let ang = (xb.dot(v(f.y)) as f64).atan2(xb.dot(v(f.x)) as f64);
        Some((u, vv, ang))
    }

    /// Kinetic + potential energy of all dynamic bodies.
    pub fn energy(&self) -> f64 {
        let g = self.world.gravity;
        let mut e = 0.0;
        for h in self.bodies.values() {
            let b = &self.world.bodies[*h];
            if !b.is_dynamic() {
                continue;
            }
            let m = b.mass() as f64;
            let lv = b.linvel();
            let av = b.angvel();
            let inertia = b.mass_properties().effective_world_inv_inertia;
            let _ = inertia;
            let ii = b.mass_properties().local_mprops.principal_inertia();
            let wl = b.rotation().inverse() * av;
            e += 0.5 * m * lv.length_squared() as f64;
            e += 0.5 * (ii.x * wl.x * wl.x + ii.y * wl.y * wl.y + ii.z * wl.z * wl.z) as f64;
            let com = b.center_of_mass();
            e -= m * g.dot(com) as f64;
        }
        e
    }

    /// Max distance of planar bodies from their plane, and max tilt (deg).
    pub fn planar_drift(&self) -> (f64, f64) {
        let (mut d, mut tilt) = (0.0f64, 0.0f64);
        for (id, i) in &self.info {
            if !i.planar {
                continue;
            }
            let b = &self.world.bodies[self.bodies[id]];
            if !b.is_dynamic() {
                continue;
            }
            let n = v(i.frame[3]);
            let o = v(i.frame[0]);
            // Expected distance: mid slab below the family plane is constant
            // per body; measure against the initial value via user_data? Use the
            // body's start depth recorded in the rest frame: SLAB/2 for planar.
            let off = (b.translation() - o).dot(n) as f64;
            d = d.max((off + SLAB as f64 / 2.0).abs());
            let bn = b.rotation() * Vector::Z;
            tilt = tilt.max((bn.dot(n).clamp(-1.0, 1.0) as f64).acos().to_degrees());
        }
        (d, tilt)
    }
}
