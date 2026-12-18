//! The live rung L (DR-3, DR-4, DR-5): compile a document into a Rapier world
//! and step it. Rapier is named by this crate only.
//!
//! S-11 (true 3D construction planes), replacing the S-1..S-10 slab design:
//! - Every body is a true 3D rigid body in ONE world. A planar body's collider
//!   is its profile extruded over its layer band [near, far] at its real
//!   depth, so sim z == drawn z. Mass is density x that true volume (box,
//!   cylinder exact; the capsule is a 12-segment hull, ~0.4 % light).
//! - Layer separation is geometric (disjoint bands cannot touch). Only bands
//!   that merely *touch* (adjacent layers of one frame) are suppressed, with
//!   `InteractionGroups` (one bit per touching band, 31 bits, bit 31 neutral).
//!   Overflow bands fall back to the `DepthHook`, which is otherwise off.
//! - Frames are bodies (fixed -> ground or alias of the parent frame body;
//!   dynamic -> a dynamic body, never kinematic) in a hierarchy. Bodies are
//!   held to the frame body by `LockedAxes` (fixed + axis-aligned frame) or a
//!   soft `GenericJoint` (everything else); a sphere frame holds bodies with
//!   a spherical joint at its centre.
//! - Springs are explicit forces, reset every step.

use gradiance_doc::analysis::{self, Frame};
use gradiance_doc::defaults::resolve;
use gradiance_doc::model::{Document, NodeId, as_number};
use rapier3d::glamx::{Mat3, Quat};
use rapier3d::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

/// Contact hook: rejects same-frame pairs whose bands merely touch. Only
/// attached to colliders when `FilterMode::Hook` is asked for, or when more
/// touching bands exist than group bits.
#[derive(Clone, Default)]
pub struct DepthHook {
    /// collider user_data -> (plane, near, far)
    pub bands: Vec<(NodeId, f64, f64)>,
    pub skin: f64,
    pub calls: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

fn touching(a: (NodeId, f64, f64), b: (NodeId, f64, f64), skin: f64) -> bool {
    a.0 == b.0 && ((a.2 - b.1).abs() <= skin || (b.2 - a.1).abs() <= skin) && (a.1 != b.1 || a.2 != b.2)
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
        if let (Some(a), Some(b)) = (a, b)
            && touching(*a, *b, self.skin)
        {
            return None;
        }
        Some(SolverFlags::COMPUTE_RIGID_IMPULSES)
    }
}

/// How touching layer bands are kept from colliding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FilterMode {
    /// InteractionGroups bits; the hook only for overflow bands (default).
    Groups,
    /// The hook on every body collider (the S-2 design; for measurement).
    Hook,
    /// No filtering (for measurement).
    None,
}

#[derive(Clone, Copy, Debug)]
pub struct SimOpts {
    pub filter: FilterMode,
    /// Hold sphere-frame bodies with multibody spherical joints instead of impulse joints.
    pub sphere_multibody: bool,
    /// S-12: compile tree-topology planar linkages (hinge/weld joints chained
    /// to the ground or a static body) as Rapier multibodies: one fixed anchor
    /// per chain, damping zeroed, joint frames world-aligned at the authored
    /// pose, each loop closed by one impulse joint.
    pub multibody: bool,
    /// Joint components larger than this stay impulse joints (multibody cost is super-linear in chain length).
    pub multibody_max_links: usize,
    /// S-12: spring integration (see `SpringMode`).
    pub spring: SpringMode,
}

/// How springs are integrated (S-12 item 3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpringMode {
    /// Explicit force from the start-of-step state (S-11; unstable at omega*dt > ~0.05 with substeps).
    Explicit,
    /// Semi-implicit: the force is linearised about the end-of-step state
    /// (`F = F0 - h (k + c/h...)`-style implicit-Euler correction) applied as an
    /// impulse with the effective mass along the spring.
    Implicit,
}

impl Default for SimOpts {
    fn default() -> Self {
        SimOpts { filter: FilterMode::Groups, sphere_multibody: false, multibody: true, multibody_max_links: 8, spring: SpringMode::Implicit }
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
    /// The frame (plane node) this body is held on.
    pub plane: NodeId,
    /// Authored mid depth (planar: into the screen; sphere: outward radial offset).
    pub mid: f64,
    /// Sphere frame radius, if the body is on one.
    pub radius: Option<f64>,
}

/// A frame as the sim holds it: the body it rides and its authored pose in that body.
#[derive(Clone, Copy, Debug)]
pub struct FrameRef {
    pub body: RigidBodyHandle,
    pub rel: Pose,
    /// True when the frame body is the fixed ground.
    pub world_fixed: bool,
}

#[derive(Clone, Debug)]
pub struct SpringDef {
    pub a: Option<RigidBodyHandle>,
    pub b: Option<RigidBodyHandle>,
    pub la: Vector,
    pub lb: Vector,
    pub rest: f32,
    pub k: f32,
    pub c: f32,
}

pub struct Sim {
    pub world: PhysicsWorld,
    pub hook: DepthHook,
    pub opts: SimOpts,
    pub mode: PlanarMode,
    pub bodies: BTreeMap<NodeId, RigidBodyHandle>,
    pub info: BTreeMap<NodeId, BodyInfo>,
    pub frames: BTreeMap<NodeId, FrameRef>,
    pub joints: BTreeMap<NodeId, ImpulseJointHandle>,
    pub planar_joints: Vec<ImpulseJointHandle>,
    pub springs: Vec<SpringDef>,
    pub ground: RigidBodyHandle,
    pub steps: u64,
    pub warnings: Vec<String>,
    pub nogoods: Vec<analysis::Nogood>,
    /// Group bits handed out / colliders left to the hook (overflow) / colliders hooked.
    pub group_bits: usize,
    pub hooked: usize,
    building: Vec<NodeId>,
    mb_set: BTreeSet<NodeId>,
    mb_ok: BTreeSet<NodeId>,
    /// Bodies held as multibody links, and how many multibodies were made.
    pub mb_bodies: Vec<RigidBodyHandle>,
    cols: Vec<(ColliderHandle, (NodeId, f64, f64))>,
}

fn v(a: [f64; 3]) -> Vector {
    Vector::new(a[0] as f32, a[1] as f32, a[2] as f32)
}

fn frame_rot(f: &Frame) -> Quat {
    Quat::from_mat3(&Mat3::from_cols(v(f.x), v(f.y), v(f.n))).normalize()
}

fn sym_of(doc: &Document, id: NodeId, key: &str) -> Option<String> {
    doc.nodes.get(&id).and_then(|n| n.get(key)).and_then(|s| s.as_sym().map(str::to_owned))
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

const NEUTRAL: u32 = 1 << 31;


/// Bodies eligible for multibody links: members of a joint component that
/// touches the ground (or a static body) and holds only hinge/weld joints.
fn multibody_set(doc: &Document, max_links: usize) -> BTreeSet<NodeId> {
    let is_static = |id: NodeId| resolve(doc, id, "motion").and_then(|(v, _)| v.as_sym().map(str::to_owned)).as_deref() == Some("static");
    let mut parent: BTreeMap<NodeId, NodeId> = BTreeMap::new();
    fn find(p: &mut BTreeMap<NodeId, NodeId>, x: NodeId) -> NodeId {
        let q = *p.entry(x).or_insert(x);
        if q == x { x } else { let r = find(p, q); p.insert(x, r); r }
    }
    let mut bad: BTreeSet<NodeId> = BTreeSet::new();
    let mut anchored: BTreeSet<NodeId> = BTreeSet::new();
    let mut js = vec![];
    for j in doc.of_kind("joint") {
        let Some(b) = j.refr("b") else { continue };
        let kind = resolve(doc, j.id, "kind").and_then(|(v, _)| v.as_sym().map(str::to_owned)).unwrap_or_default();
        let a = j.refr("a").filter(|a| !is_static(*a));
        js.push((a, b, kind, a.is_none()));
        if let Some(a) = a {
            let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
            parent.insert(ra, rb);
        } else {
            find(&mut parent, b);
        }
    }
    for (a, b, kind, grounded) in &js {
        let r = find(&mut parent, *b);
        let _ = a;
        if !(kind == "hinge" || kind == "weld" || kind.is_empty()) || is_static(*b) {
            bad.insert(r);
        }
        if *grounded {
            anchored.insert(r);
        }
    }
    let bad: BTreeSet<NodeId> = bad.into_iter().map(|r| find(&mut parent, r)).collect();
    let anchored: BTreeSet<NodeId> = anchored.into_iter().map(|r| find(&mut parent, r)).collect();
    let ids: Vec<NodeId> = parent.keys().copied().collect();
    // Regression fix: Rapier's multibody cost grows super-linearly with chain
    // length (2,000 bodies: 6 ms at 2 links, 73 ms at 20, against 1.6-3.7 ms
    // as impulse joints), so only short chains get the accuracy benefit.
    let mut size: BTreeMap<NodeId, usize> = BTreeMap::new();
    for id in &ids {
        *size.entry(find(&mut parent, *id)).or_default() += 1;
    }
    ids.into_iter().filter(|id| { let r = find(&mut parent, *id); anchored.contains(&r) && !bad.contains(&r) && size[&r] <= max_links }).collect()
}

impl Sim {
    /// Spanning forest of the joint graph over `mb_ok` bodies: joint id ->
    /// (child is `a`, parent is the ground-like end). Joints left out close loops.
    fn plan_multibody(&self, doc: &Document) -> BTreeMap<NodeId, (bool, bool)> {
        let mut plan = BTreeMap::new();
        let mut in_tree: std::collections::HashSet<RigidBodyHandle> = Default::default();
        let ground_like = |h: RigidBodyHandle| h == self.ground || self.world.bodies[h].is_fixed();
        let joints: Vec<_> = doc.of_kind("joint").collect();
        // One anchor per chain: a chain is a component of the body-body joint
        // graph, and only its first ground joint roots it; any other ground
        // joint closes a loop (impulse).
        let mut comp: BTreeMap<NodeId, NodeId> = BTreeMap::new();
        fn root(c: &mut BTreeMap<NodeId, NodeId>, x: NodeId) -> NodeId {
            let q = *c.entry(x).or_insert(x);
            if q == x { x } else { let r = root(c, q); c.insert(x, r); r }
        }
        for j in &joints {
            if let (Some(a), Some(b)) = (j.refr("a"), j.refr("b")) {
                let (ra, rb) = (root(&mut comp, a), root(&mut comp, b));
                comp.insert(ra, rb);
            }
        }
        let mut rooted: BTreeSet<NodeId> = BTreeSet::new();
        loop {
            let mut progress = false;
            for j in &joints {
                if plan.contains_key(&j.id) {
                    continue;
                }
                let Some(nb) = j.refr("b") else { continue };
                let Some(&hb) = self.bodies.get(&nb) else { continue };
                let ha = j.refr("a").and_then(|a| self.bodies.get(&a)).copied().unwrap_or(self.ground);
                let okb = self.mb_ok.contains(&nb);
                let oka = ground_like(ha) || j.refr("a").is_some_and(|a| self.mb_ok.contains(&a));
                if !okb || !oka {
                    continue;
                }
                let kind = resolve(doc, j.id, "kind").and_then(|(v, _)| v.as_sym().map(str::to_owned)).unwrap_or_default();
                if !(kind == "hinge" || kind == "weld" || kind.is_empty()) {
                    continue;
                }
                if ground_like(ha) && !in_tree.contains(&hb) && rooted.insert(root(&mut comp, nb)) {
                    plan.insert(j.id, (false, true));
                    in_tree.insert(hb);
                    progress = true;
                } else if !ground_like(ha) && in_tree.contains(&ha) && !in_tree.contains(&hb) {
                    plan.insert(j.id, (false, false));
                    in_tree.insert(hb);
                    progress = true;
                } else if !ground_like(ha) && in_tree.contains(&hb) && !in_tree.contains(&ha) {
                    plan.insert(j.id, (true, false));
                    in_tree.insert(ha);
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
        plan
    }

    pub fn compile(doc: &Document, mode: PlanarMode) -> Sim {
        Sim::compile_opts(doc, mode, SimOpts::default())
    }

    /// The frame (plane node) as a body of the world, memoised. Fixed frames
    /// with a fixed joint to their parent are *aliases* of the parent's frame
    /// body (no extra body); anything else gets its own body and a joint.
    fn frame(&mut self, doc: &Document, plane: NodeId) -> FrameRef {
        if let Some(f) = self.frames.get(&plane) {
            return *f;
        }
        let ground_ref = FrameRef { body: self.ground, rel: Pose::IDENTITY, world_fixed: true };
        if self.building.contains(&plane) {
            self.warnings.push(format!("frame {plane}: parent cycle; treated as fixed to the world"));
            return ground_ref;
        }
        self.building.push(plane);
        let pf = analysis::plane_frame(doc, plane);
        let w = Pose::from_parts(v(pf.o), frame_rot(&pf));
        let node = &doc.nodes[&plane];
        let motion = sym_of(doc, plane, "motion").unwrap_or_else(|| "fixed".into());
        let joint = sym_of(doc, plane, "joint").unwrap_or_else(|| "fixed".into());
        let parent = node.refr("parent").and_then(|p| doc.nodes.get(&p).map(|n| (p, n.kind.clone())));
        let (ph, pworld) = match parent {
            Some((p, kind)) if kind == "plane" => {
                let fr = self.frame(doc, p);
                (Some(fr.body), fr.world_fixed)
            }
            Some((p, _)) => match self.body(doc, p) {
                Some(h) => (Some(h), false),
                None => (None, true),
            },
            None => (None, true),
        };
        let hinge = joint == "hinge";
        let dynamic = motion == "dynamic" || hinge;
        let out = if !dynamic {
            match ph {
                Some(h) => {
                    let wp = *self.world.bodies[h].position();
                    FrameRef { body: h, rel: wp.inverse() * w, world_fixed: pworld && h == self.ground }
                }
                None => FrameRef { body: self.ground, rel: w, world_fixed: true },
            }
        } else {
            let mass = node.num("mass").unwrap_or(10.0) as f32;
            let inertia = node.v3("inertia").map(v).unwrap_or(Vector::splat(mass * 0.5));
            let mut rb = RigidBodyBuilder::dynamic().pose(w).additional_mass_properties(MassProperties::new(Vector::ZERO, mass, inertia)).can_sleep(false);
            let axis = node.v3("axis").map(v).unwrap_or_else(|| v(pf.n)).normalize();
            if let Some(spin) = node.num("spin") {
                rb = rb.angvel(axis * spin as f32);
            }
            let h = self.world.insert_body(rb);
            self.world.bodies[h].set_allow_fast_rotation(true);
            let parent_h = ph.unwrap_or(self.ground);
            let wp = *self.world.bodies[parent_h].position();
            if hinge {
                let pivot = node.v3("pivot").map(v).unwrap_or_else(|| v(pf.o));
                let mut r = RevoluteJointBuilder::new(wp.rotation.inverse() * axis).local_anchor1(wp.inverse() * pivot).local_anchor2(w.inverse() * pivot);
                if let Some(m) = node.num("motor") {
                    r = r.motor_velocity(m as f32, 1e4).motor_max_force(1e6);
                }
                let mut g: GenericJoint = r.build().into();
                g.set_local_axis2(w.rotation.inverse() * axis);
                self.world.insert_impulse_joint(parent_h, h, g);
            } else if ph.is_some() {
                let j = FixedJointBuilder::new().local_frame1(wp.inverse() * w).local_frame2(Pose::IDENTITY).build();
                self.world.insert_impulse_joint(parent_h, h, j);
            }
            FrameRef { body: h, rel: Pose::IDENTITY, world_fixed: false }
        };
        self.building.pop();
        self.frames.insert(plane, out);
        out
    }

    /// A document body as a Rapier body, memoised (a frame may hang on it).
    fn body(&mut self, doc: &Document, id: NodeId) -> Option<RigidBodyHandle> {
        if let Some(h) = self.bodies.get(&id) {
            return Some(*h);
        }
        if self.building.contains(&id) {
            self.warnings.push(format!("body {id}: frame cycle"));
            return None;
        }
        let b = doc.nodes.get(&id)?;
        let layer = doc.nodes.get(&b.refr("layer")?)?;
        let plane = layer.refr("plane")?;
        self.building.push(id);
        let fr = self.frame(doc, plane);
        self.building.pop();
        let pf = analysis::plane_frame(doc, plane);
        let fam = analysis::family_of(doc, plane);
        let pnode = &doc.nodes[&plane];
        let sphere = (sym_of(doc, plane, "shape").as_deref() == Some("sphere")).then(|| pnode.num("radius").unwrap_or(1.0));
        let near = b.num("near").or_else(|| layer.num("near")).unwrap_or(0.0);
        let far = b.num("far").or_else(|| layer.num("far")).unwrap_or(0.02);
        let mid = (near + far) / 2.0;
        let thick = (far - near).max(1e-3) as f32;
        let at = b.v2("at").unwrap_or([0.0, 0.0]);
        let angle = b.num("angle").unwrap_or(0.0);
        let planar = resolve(doc, id, "freedom").and_then(|(v, _)| v.as_sym().map(str::to_owned)).as_deref() != Some("free");
        let motion = resolve(doc, id, "motion").and_then(|(v, _)| v.as_sym().map(str::to_owned)).unwrap_or_default();

        // Authored pose, true depth: sim z == drawn z.
        let mut tang = (v(pf.x), v(pf.y));
        let (p, rot) = if let Some(r) = sphere {
            let (lon, lat) = match b.v3("world").filter(|_| b.v2("at").is_none()) {
                Some(wp) => {
                    let d = [wp[0] - pf.o[0], wp[1] - pf.o[1], wp[2] - pf.o[2]];
                    let dot = |a: [f64; 3]| d[0] * a[0] + d[1] * a[1] + d[2] * a[2];
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-12);
                    (dot(pf.y).atan2(dot(pf.x)), (dot(pf.n) / len).clamp(-1.0, 1.0).asin())
                }
                None => (at[0], at[1]),
            };
            let (sl, cl, so, co) = (lat.sin(), lat.cos(), lon.sin(), lon.cos());
            let comb = |a: f64, bb: f64, c: f64| -> Vector { v(pf.x) * a as f32 + v(pf.y) * bb as f32 + v(pf.n) * c as f32 };
            let radial = comb(cl * co, cl * so, sl);
            let east = comb(-so, co, 0.0);
            let north = comb(-sl * co, -sl * so, cl);
            let q = Quat::from_mat3(&Mat3::from_cols(east, north, radial)).normalize() * Quat::from_rotation_z(angle as f32);
            tang = (east, north);
            (v(pf.o) + radial * (r + mid) as f32, q)
        } else {
            (v(pf.world(at[0], at[1], mid)), frame_rot(&pf) * Quat::from_rotation_z(angle as f32))
        };
        let fbp = *self.world.bodies[fr.body].position();
        let on_moving = fr.body != self.ground;
        let builder = match motion.as_str() {
            "static" if !on_moving => RigidBodyBuilder::fixed(),
            "kinematic" => RigidBodyBuilder::kinematic_position_based(),
            _ => RigidBodyBuilder::dynamic(),
        };
        let mut builder = builder.pose(Pose::from_parts(p, rot)).user_data(id as u128);
        if let Some(vl) = b.v2("vel") {
            builder = builder.linvel(tang.0 * vl[0] as f32 + tang.1 * vl[1] as f32);
        }
        let held_static = motion == "static" && on_moving;
        let aligned = pf.axis_aligned();
        let mut locked = false;
        let in_mb = self.mb_set.contains(&id) && sphere.is_none() && !on_moving && motion != "static" && motion != "kinematic";
        if in_mb {
            self.mb_ok.insert(id);
        }
        if planar && sphere.is_none() && motion != "static" && !on_moving && !in_mb && self.mode == PlanarMode::Auto && let Some(k) = aligned {
            let mut la = [LockedAxes::TRANSLATION_LOCKED_X, LockedAxes::TRANSLATION_LOCKED_Y, LockedAxes::TRANSLATION_LOCKED_Z][k];
            for r in 0..3 {
                if r != k {
                    la |= [LockedAxes::ROTATION_LOCKED_X, LockedAxes::ROTATION_LOCKED_Y, LockedAxes::ROTATION_LOCKED_Z][r];
                }
            }
            builder = builder.locked_axes(la);
            locked = true;
        }
        let h = self.world.insert_body(builder);
        let shape = b.get("shape").cloned();
        let sh = shape.as_ref().and_then(|s| s.as_list()).map(|l| l.to_vec()).unwrap_or_default();
        let num = |i: usize| sh.get(i).and_then(as_number).unwrap_or(0.1) as f32;
        let coll = match sh.first().and_then(|s| s.as_sym()) {
            Some("circle") => ColliderBuilder::cylinder(thick / 2.0, num(1)).rotation(Vector::new(std::f32::consts::FRAC_PI_2, 0.0, 0.0)),
            Some("capsule") => {
                // stadium prism: profile extruded over the band (convex hull)
                let (l, r) = (num(1) / 2.0, num(2));
                let mut pts = vec![];
                // right cap: x = l + r cos a ; left cap: x = -l - r cos a (mirror)
                for i in 0..=12 {
                    let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 12.0;
                    for z in [-thick / 2.0, thick / 2.0] {
                        pts.push(Vector::new(l + r * a.cos(), r * a.sin(), z));
                        pts.push(Vector::new(-l - r * a.cos(), r * a.sin(), z));
                    }
                }
                ColliderBuilder::convex_hull(&pts).unwrap_or_else(|| ColliderBuilder::cuboid(l + r, r, thick / 2.0))
            }
            _ => ColliderBuilder::cuboid(num(1) / 2.0, num(2) / 2.0, thick / 2.0),
        };
        let density = resolve(doc, id, "density").and_then(|(v, _)| as_number(&v)).unwrap_or(1000.0) as f32;
        let friction = resolve(doc, id, "friction").and_then(|(v, _)| as_number(&v)).unwrap_or(0.5) as f32;
        let rest = resolve(doc, id, "restitution").and_then(|(v, _)| as_number(&v)).unwrap_or(0.0) as f32;
        let idx = self.hook.bands.len();
        self.hook.bands.push((plane, near, far));
        let ch = self.world.insert_collider(coll.density(density).friction(friction).restitution(rest).user_data(idx as u128), Some(h));
        self.cols.push((ch, (plane, near, far)));

        // Hold the body to its frame body.
        if let Some(r) = sphere {
            if motion != "static" || on_moving {
                let center = v(pf.o);
                let _ = r;
                let a1 = fbp.inverse() * center;
                let a2 = Pose::from_parts(p, rot).inverse() * center;
                let j = SphericalJointBuilder::new().local_anchor1(a1).local_anchor2(a2).build();
                let mb = self.opts.sphere_multibody.then(|| self.world.insert_multibody_joint(fr.body, h, j)).flatten();
                if mb.is_none() {
                    self.world.insert_impulse_joint(fr.body, h, j);
                }
            }
        } else if held_static {
            let j = FixedJointBuilder::new().local_frame1(fbp.inverse() * Pose::from_parts(p, rot)).local_frame2(Pose::IDENTITY).build();
            self.world.insert_impulse_joint(fr.body, h, j);
        } else if planar && motion != "static" && !locked && !in_mb {
            // Soft planar hold in the frame's local coordinates (S-10 M3).
            let locks = JointAxesMask::LIN_Z | JointAxesMask::ANG_X | JointAxesMask::ANG_Y;
            let f1 = fbp.inverse() * Pose::from_parts(p, frame_rot(&pf));
            let f2 = Pose::from_parts(Vector::ZERO, Quat::from_rotation_z(-angle as f32));
            let j = GenericJointBuilder::new(locks).local_frame1(f1).local_frame2(f2).build();
            let jh = self.world.insert_impulse_joint(fr.body, h, j);
            self.planar_joints.push(jh);
        }
        self.bodies.insert(id, h);
        self.info.insert(id, BodyInfo { node: id, family: if sphere.is_some() { plane } else { fam }, frame: [pf.o, pf.x, pf.y, pf.n], band: (near, far), planar, locked, shape: shape.map(|s| s.to_string()).unwrap_or_default(), plane, mid, radius: sphere });
        Some(h)
    }

    pub fn compile_opts(doc: &Document, mode: PlanarMode, opts: SimOpts) -> Sim {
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
        let mut sim = Sim { world, hook: DepthHook { skin: 1e-6, ..Default::default() }, opts, mode, bodies: BTreeMap::new(), info: BTreeMap::new(), frames: BTreeMap::new(), joints: BTreeMap::new(), planar_joints: vec![], springs: vec![], ground, steps: 0, warnings: vec![], nogoods, group_bits: 0, hooked: 0, building: vec![], mb_set: BTreeSet::new(), mb_ok: BTreeSet::new(), mb_bodies: vec![], cols: vec![] };
        if opts.multibody {
            sim.mb_set = multibody_set(doc, opts.multibody_max_links);
        }
        // Frames first (dynamic frames exist even when empty), then bodies.
        let planes: Vec<NodeId> = doc.of_kind("plane").map(|p| p.id).collect();
        for p in planes {
            sim.frame(doc, p);
        }
        let body_ids: Vec<NodeId> = doc.of_kind("body").map(|b| b.id).collect();
        for id in body_ids {
            sim.body(doc, id);
        }
        sim.assign_filters();

        let mb_plan = sim.plan_multibody(doc);
        let mut mb_made: Vec<RigidBodyHandle> = vec![];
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
            if let Some(&(swap, ground_parent)) = mb_plan.get(&j.id) {
                // S-12: a tree edge of a multibody chain. Frames are world-aligned
                // (zero-angle reference == authored pose); the hinge axis is the plane normal.
                let (hp0, hc0) = if swap { (hb, ha) } else { (ha, hb) };
                let hp = if ground_parent { sim.world.insert_body(RigidBodyBuilder::fixed().pose(*sim.world.bodies[hp0].position())) } else { hp0 };
                let rp = bf.map(|f| frame_rot(&f)).unwrap_or(Quat::IDENTITY);
                let (pp, pc) = (*sim.world.bodies[hp].position(), *sim.world.bodies[hc0].position());
                let (lp, lc) = (pp.inverse() * world_at, pc.inverse() * world_at);
                let (fp, fc) = (Pose::from_parts(lp, pp.rotation.inverse() * rp), Pose::from_parts(lc, pc.rotation.inverse() * rp));
                let locks = if kind == "weld" { JointAxesMask::LOCKED_FIXED_AXES } else { JointAxesMask::LIN_X | JointAxesMask::LIN_Y | JointAxesMask::LIN_Z | JointAxesMask::ANG_X | JointAxesMask::ANG_Y };
                let mut g = GenericJointBuilder::new(locks).local_frame1(fp).local_frame2(fc).contacts_enabled(false);
                if let Some(w) = motor.filter(|_| kind != "weld") {
                    let w = if swap { -w } else { w };
                    g = g.motor_velocity(JointAxis::AngZ, w as f32, 1e4).motor_max_force(JointAxis::AngZ, 1e6);
                }
                if sim.world.insert_multibody_joint(hp, hc0, g.build()).is_some() {
                    mb_made.push(hc0);
                    sim.mb_bodies.push(hc0);
                    continue;
                }
                sim.warnings.push(format!("joint {}: multibody insert refused (loop); fell back to an impulse joint", j.id));
            }
            // FINDING (S-1): a revolute joint on a `LockedAxes` body diverges in
            // rapier 0.36.1 — the joint's rows on already-locked axes have zero
            // effective mass. Lower a hinge between locked (or ground) bodies to
            // an in-plane pin that constrains only LIN_X|LIN_Y in the plane frame.
            let locked_or_ground = |h: RigidBodyHandle| h == ground || sim.world.bodies[h].is_fixed() || sim.info.values().any(|i| i.locked && sim.bodies.get(&i.node) == Some(&h));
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
            let mb_closure = sim.opts.multibody && (ha == ground || sim.mb_ok.contains(&j.refr("a").unwrap_or(0)));
            let joint: GenericJoint = match kind.as_str() {
                "weld" => FixedJointBuilder::new().local_anchor1(la).local_anchor2(lb).build().into(),
                "spherical" => SphericalJointBuilder::new().local_anchor1(la).local_anchor2(lb).build().into(),
                "slider" => PrismaticJointBuilder::new(ax_a).local_anchor1(la).local_anchor2(lb).build().into(),
                _ if sim.mb_ok.contains(&bnode) && mb_closure => {
                    // Loop closure of a multibody chain: the same world-aligned hinge frames.
                    let rp = bf.map(|f| frame_rot(&f)).unwrap_or(Quat::IDENTITY);
                    let (pa, pb) = (*sim.world.bodies[ha].position(), *sim.world.bodies[hb].position());
                    let fa = Pose::from_parts(la, pa.rotation.inverse() * rp);
                    let fb = Pose::from_parts(lb, pb.rotation.inverse() * rp);
                    GenericJointBuilder::new(JointAxesMask::LIN_X | JointAxesMask::LIN_Y | JointAxesMask::LIN_Z | JointAxesMask::ANG_X | JointAxesMask::ANG_Y).local_frame1(fa).local_frame2(fb).build()
                }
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
        // Rapier gives every free angular multibody dof viscous damping 0.1: zero it.
        for h in &mb_made {
            if let Some(l) = sim.world.multibody_joints.rigid_body_link(*h).copied()
                && let Some(m) = sim.world.multibody_joints.get_multibody_mut(l.multibody)
            {
                m.damping_mut().fill(0.0);
            }
        }
        // Jointed bodies do not collide with each other (a pin's overlapping
        // end caps would otherwise push the pin apart).
        for h in sim.joints.values() {
            if let Some(j) = sim.world.impulse_joints.get_mut(*h, false) {
                j.data.contacts_enabled = false;
            }
        }
        for b in sim.bodies.values() {
            if let Some(rb) = sim.world.bodies.get_mut(*b) {
                rb.set_allow_fast_rotation(true);
            }
        }
        for sp in doc.of_kind("spring") {
            let end = |s: &mut Sim, key: &str, at: &str| -> Option<(Option<RigidBodyHandle>, Vector)> {
                let world_at = sp.v3(at).map(v);
                match sp.get(key) {
                    Some(x) if x.as_sym() == Some("ground") => world_at.map(|p| (None, p)),
                    Some(x) => {
                        let h = *s.bodies.get(&gradiance_doc::model::as_ref(x)?)?;
                        let pose = *s.world.bodies[h].position();
                        let p = world_at.unwrap_or(pose.translation);
                        Some((Some(h), pose.inverse() * p))
                    }
                    None => None,
                }
            };
            let (Some((a, la)), Some((b, lb))) = (end(&mut sim, "a", "at-a"), end(&mut sim, "b", "at-b")) else {
                sim.warnings.push(format!("spring {}: an end is missing (a `ground` end needs #:at-a/#:at-b)", sp.name()));
                continue;
            };
            let wa = a.map_or(la, |h| *sim.world.bodies[h].position() * la);
            let wb = b.map_or(lb, |h| *sim.world.bodies[h].position() * lb);
            let rest = sp.num("rest").map_or((wb - wa).length(), |r| r as f32);
            let m_eff = [a, b].into_iter().flatten().map(|h| sim.world.bodies[h].mass()).filter(|m| *m > 0.0).fold(f32::MAX, f32::min);
            let w_dt = (sp.num("k").unwrap_or(100.0) as f32 / m_eff).sqrt() * sim.world.integration_parameters.dt;
            if w_dt > 0.05 && sim.opts.spring == SpringMode::Explicit {
                sim.warnings.push(format!("spring {}: omega*dt = {w_dt:.2}; explicit spring forces gain energy under Rapier's solver substeps (~omega^2*dt per s): use a higher step rate, damping, or num_solver_iterations = 1", sp.name()));
            }
            sim.springs.push(SpringDef { a, b, la, lb, rest, k: sp.num("k").unwrap_or(100.0) as f32, c: sp.num("damping").unwrap_or(0.0) as f32 });
        }
        sim
    }

    /// Layer filtering: groups for touching bands, hook for overflow (or forced).
    fn assign_filters(&mut self) {
        let q = |x: f64| (x * 1e9).round() as i64;
        let mut keys: Vec<(NodeId, i64, i64)> = vec![];
        for (_, (p, n, f)) in &self.cols {
            let k = (*p, q(*n), q(*f));
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        let band = |k: (NodeId, i64, i64)| (k.0, k.1 as f64 / 1e9, k.2 as f64 / 1e9);
        let skin = self.hook.skin;
        let nbrs: Vec<Vec<usize>> = keys.iter().map(|a| keys.iter().enumerate().filter(|(_, b)| touching(band(*a), band(**b), skin)).map(|(j, _)| j).collect()).collect();
        let mut bit_of: Vec<Option<u32>> = vec![None; keys.len()];
        let mut next = 0;
        if self.opts.filter == FilterMode::Groups {
            for (i, n) in nbrs.iter().enumerate() {
                if !n.is_empty() && next < 31 {
                    bit_of[i] = Some(1 << next);
                    next += 1;
                }
            }
        }
        self.group_bits = next as usize;
        let cols = std::mem::take(&mut self.cols);
        for (ch, (p, n, f)) in &cols {
            let i = keys.iter().position(|k| *k == (*p, q(*n), q(*f))).unwrap_or(0);
            let Some(c) = self.world.colliders.get_mut(*ch) else { continue };
            match self.opts.filter {
                FilterMode::None => {}
                FilterMode::Hook => {
                    c.set_active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS);
                    self.hooked += 1;
                }
                FilterMode::Groups => {
                    let overflow = !nbrs[i].is_empty() && bit_of[i].is_none();
                    let member = bit_of[i].unwrap_or(NEUTRAL);
                    let blocked: u32 = nbrs[i].iter().filter_map(|j| bit_of[*j]).fold(0, |a, b| a | b);
                    c.set_collision_groups(InteractionGroups::new(Group::from_bits_retain(member), Group::from_bits_retain(!blocked), InteractionTestMode::And));
                    if overflow || nbrs[i].iter().any(|j| bit_of[*j].is_none()) {
                        c.set_active_hooks(ActiveHooks::FILTER_CONTACT_PAIRS);
                        self.hooked += 1;
                    }
                }
            }
        }
        self.cols = cols;
        if self.hooked > 0 && self.opts.filter == FilterMode::Groups {
            self.warnings.push(format!("{} touching layer bands need more than 31 group bits; {} colliders fall back to the DepthHook", keys.iter().enumerate().filter(|(i, _)| !nbrs[*i].is_empty()).count(), self.hooked));
        }
    }


    /// (contact pairs with at least one touching point, all manifold points) this step.
    pub fn contact_counts(&self) -> (usize, usize) {
        let (mut pairs, mut pts) = (0, 0);
        for cp in self.world.narrow_phase.contact_pairs() {
            let n: usize = cp.manifolds().iter().map(|m| m.points.len()).sum();
            if n > 0 {
                pairs += 1;
                pts += n;
            }
        }
        (pairs, pts)
    }

    pub fn step(&mut self) {
        // Springs are explicit forces, recomputed every step (rapier keeps
        // user forces until reset).
        if self.opts.spring == SpringMode::Implicit {
            self.implicit_springs(false);
        }
        for s in &self.springs {
            for h in [s.a, s.b].into_iter().flatten() {
                self.world.bodies[h].reset_forces(false);
            }
        }
        if self.opts.spring == SpringMode::Explicit {
            self.explicit_springs();
        }
        let hook = self.hook.clone();
        self.world.step_with_events(&hook, &());
        if self.opts.spring == SpringMode::Implicit {
            // kick-drift-kick: the second half-kick uses the end-of-step state
            self.implicit_springs(true);
        }
        self.steps += 1;
    }

    /// Effective inverse mass of a body at world point `p` along unit `u`.
    fn inv_mass_along(&self, h: Option<RigidBodyHandle>, p: Vector, u: Vector) -> f32 {
        let Some(h) = h else { return 0.0 };
        let b = &self.world.bodies[h];
        if !b.is_dynamic() {
            return 0.0;
        }
        let mp = b.mass_properties();
        let lin = mp.effective_inv_mass * u;
        let r = p - mp.world_com;
        let w = mp.effective_world_inv_inertia * r.cross(u);
        u.dot(lin) + w.length_squared()
    }

    /// S-12 item 3: springs as a semi-implicit (theta-method) velocity update,
    /// applied as two half-kicks around the solver step (kick-drift-kick, 2nd order).
    /// The spring force is linearised about the end-of-step state and solved
    /// for the relative velocity along the spring using the effective mass
    /// there; the impulse is applied before the solver step, so Rapier's TGS
    /// substeps never see a stiff force held constant while positions move.
    /// Unconditionally stable in omega*dt (theta >= 0.5).
    fn implicit_springs(&mut self, after: bool) {
        let dt = self.world.integration_parameters.dt;
        for i in 0..self.springs.len() {
            let s = self.springs[i].clone();
            let end = |sim: &Sim, hh: Option<RigidBodyHandle>, l: Vector| -> (Vector, Vector) {
                match hh {
                    Some(hh) => {
                        let p = sim.world.bodies[hh].position() * l;
                        (p, sim.world.bodies[hh].velocity_at_point(p))
                    }
                    None => (l, Vector::ZERO),
                }
            };
            let ((pa, va), (pb, vb)) = (end(self, s.a, s.la), end(self, s.b, s.lb));
            let d = pb - pa;
            let len = d.length();
            if len < 1e-9 {
                continue;
            }
            let u = d / len;
            let inv_mu = self.inv_mass_along(s.a, pa, u) + self.inv_mass_along(s.b, pb, u);
            if inv_mu <= 0.0 {
                continue;
            }
            let mu = 1.0 / inv_mu;
            let (x, v) = (len - s.rest, (vb - va).dot(u));
            // Soft spring (h*omega <= 1): kick-drift-kick with theta = 0 (symplectic, 2nd order).
            // Stiff spring: one backward-Euler kick (theta = 1) at the start of the step, none after:
            // unconditionally stable and dissipative, which is the right failure mode.
            let soft = dt * dt * s.k / mu <= 1.0;
            if after && !soft {
                continue;
            }
            let (h, theta) = if soft { (dt / 2.0, 0.0) } else { (dt, 1.0) };
            let num = v * (mu / h - (1.0 - theta) * s.c) - s.k * x;
            let den = mu / h + theta * (s.k * h + s.c);
            let j = mu * (num / den - v);
            if let Some(a) = s.a {
                self.world.bodies[a].apply_impulse_at_point(-u * j, pa, true);
            }
            if let Some(b) = s.b {
                self.world.bodies[b].apply_impulse_at_point(u * j, pb, true);
            }
        }
    }

    fn explicit_springs(&mut self) {
        for s in &self.springs {
            let end = |h: Option<RigidBodyHandle>, l: Vector| -> (Vector, Vector) {
                match h {
                    Some(h) => {
                        let p = self.world.bodies[h].position() * l;
                        (p, self.world.bodies[h].velocity_at_point(p))
                    }
                    None => (l, Vector::ZERO),
                }
            };
            let ((pa, va), (pb, vb)) = (end(s.a, s.la), end(s.b, s.lb));
            let d = pb - pa;
            let len = d.length();
            if len < 1e-9 {
                continue;
            }
            let dir = d / len;
            let f = dir * (s.k * (len - s.rest) + s.c * (vb - va).dot(dir));
            if let Some(h) = s.a {
                self.world.bodies[h].add_force_at_point(f, pa, true);
            }
            if let Some(h) = s.b {
                self.world.bodies[h].add_force_at_point(-f, pb, true);
            }
        }
    }

    /// Current world pose of a frame (its authored pose carried by its frame body).
    pub fn frame_pose(&self, plane: NodeId) -> Option<Pose> {
        let f = self.frames.get(&plane)?;
        Some(*self.world.bodies[f.body].position() * f.rel)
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

    /// Plane-local pose (u, v, angle) of a planar body, for drawing; on a
    /// sphere frame (lon, lat, angle from east). Uses the frame's current pose.
    pub fn plane_pose(&self, body: NodeId) -> Option<(f64, f64, f64)> {
        let i = self.info.get(&body)?;
        let fp = self.frame_pose(i.plane)?;
        let b = &self.world.bodies[*self.bodies.get(&body)?];
        let l = fp.inverse() * b.translation();
        let xb = fp.rotation.inverse() * (b.rotation() * Vector::X);
        if i.radius.is_some() {
            let (lon, lat) = ((l.y as f64).atan2(l.x as f64), (l.z / l.length().max(1e-9)).clamp(-1.0, 1.0).asin() as f64);
            let (so, co, sl, cl) = (lon.sin() as f32, lon.cos() as f32, lat.sin() as f32, lat.cos() as f32);
            let east = Vector::new(-so, co, 0.0);
            let north = Vector::new(-sl * co, -sl * so, cl);
            return Some((lon, lat, (xb.dot(north) as f64).atan2(xb.dot(east) as f64)));
        }
        Some((l.x as f64, l.y as f64, (xb.y as f64).atan2(xb.x as f64)))
    }

    /// Kinetic + potential energy of every dynamic body (frames included) plus spring energy.
    pub fn energy(&self) -> f64 {
        let g = self.world.gravity;
        let mut e = 0.0;
        for (_, b) in self.world.bodies.iter() {
            if !b.is_dynamic() {
                continue;
            }
            let m = b.mass() as f64;
            let lv = b.linvel();
            let mp = b.mass_properties().local_mprops;
            let ii = mp.principal_inertia();
            let q = b.rotation() * mp.principal_inertia_local_frame;
            let wl = q.inverse() * b.angvel();
            e += 0.5 * m * lv.length_squared() as f64;
            e += 0.5 * (ii.x * wl.x * wl.x + ii.y * wl.y * wl.y + ii.z * wl.z * wl.z) as f64;
            e -= m * g.dot(b.center_of_mass()) as f64;
        }
        for s in &self.springs {
            let p = |h: Option<RigidBodyHandle>, l: Vector| h.map_or(l, |h| self.world.bodies[h].position() * l);
            let len = (p(s.b, s.lb) - p(s.a, s.la)).length() as f64;
            e += 0.5 * s.k as f64 * (len - s.rest as f64).powi(2);
        }
        e
    }

    /// Max distance of planar bodies from their frame's surface, and max tilt (deg).
    /// Measured against the frame's *current* pose, so a moving frame is fair.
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
            let Some(fp) = self.frame_pose(i.plane) else { continue };
            let rel = b.translation() - fp.translation;
            let bn = b.rotation() * Vector::Z;
            let (off, fn_) = match i.radius {
                Some(r) => {
                    let rl = rel.length();
                    (rl as f64 - (r + i.mid), if rl > 1e-9 { rel / rl } else { Vector::Z })
                }
                None => {
                    let n = fp.rotation * Vector::Z;
                    (rel.dot(n) as f64 + i.mid, n)
                }
            };
            d = d.max(off.abs());
            tilt = tilt.max((bn.dot(fn_).clamp(-1.0, 1.0) as f64).acos().to_degrees());
        }
        (d, tilt)
    }
}
