# Frames: how a frame's contents should be simulated

Status: **design question, not decided.** The spike decision stands: tilted frames use the soft GenericJoint lock (S-10 M3) and axis-aligned frames use LockedAxes (M5), all in one Rapier world. This note lays out the bigger question the owner raised so it can be answered with full detail. That question is whether the contents of a frame should be simulated as *planar-constrained 3D* at all, or as a reduced frame-local simulation in which layers are collision groups.

## What the owner has said frames must do

1. The contents of different frames interact: by contact, and by constraints such as springs and joints across frames.
2. Frames move as bodies, with correct inertia and rotational acceleration. Reactions from their contents act back on the frame.
3. Frames will stand in essentially **arbitrary relations** to each other, and may be **non-planar** (spherical).
4. A realistic depth limit per frame is acceptable. A frame holds a bounded stack of layers, not an unbounded continuum.

## The measured facts this rests on

| fact | source |
|---|---|
| The LockedAxes world-axis lock is exact, and fast (0.07 ms/step for a 50-box stack at 8 iterations) | S-1b |
| The GenericJoint planar lock is soft: a 50-box stack on a 30° frame collapses | S-1b, S-10 |
| Contact, springs and joints across frames work natively when all frames share one world | S-10 T4/T5 |
| A frame must be a *dynamic* body: Rapier ignores a kinematic multibody root's velocity | S-10 M2i |
| One multibody per frame costs about N³ | S-10 M1 |
| A separate axis-aligned world per frame with rotated gravity holds the tilted stack, but loses native cross-frame contact | S-10 M4 reference |
| The depth-band contact hook costs about 80 % of the step at 2,000 bodies (10.2 ms against 1.8 ms) | S-2 |
| Rapier's SpringJoint loses energy; an explicit spring force gains it as ω²dt | S-10 T5 |

## Two orthogonal choices

The question splits into two choices that can be made independently. (The earlier option (b), "a separate world per frame plus a custom contact layer", is choice A = R2. The owner's layers idea is choice B, which applies under either answer to A.)

### Choice A: how a body is held to its frame

**R1, constrained 3D (today).** Every body is a 6-DOF Rapier body in one shared world, held to its frame by a lock.
- *Plane:* LockedAxes when the frame keeps a world-axis orientation (exact). GenericJoint to the frame body otherwise (soft).
- *Sphere:* a body on a spherical frame moves by rotations about the sphere's centre, which is exactly a **spherical joint to the centre**. That is reduced-coordinate and exact as a multibody link, and a pure joint with no new physics.
- *Cylinder:* a cylindrical joint (revolute plus prismatic about the axis).
- *Arbitrary surface:* no Rapier joint fits, so it needs a custom constraint.
- *Gains:* one world, so cross-frame contact, joints and springs are native (S-10). Arbitrary relations between frames cost nothing extra. Frame inertia is exact, because the frame is just a body.
- *Losses:* the solver works on 6 DOF per body where 3 would do. Tilted and moving planes are soft. Depth bands need the hook (cost) or collision groups (see B).

**R2, reduced frame-local simulation.** Each flat frame gets its own world in frame coordinates, either `rapier2d` or `rapier3d` with LockedAxes (exact and stable for stacks at any tilt).
- *Frame motion* enters as fictitious forces on every body: −m·a₀, −m·α×r, −2m·ω×v and −m·ω×(ω×r), projected in-plane. The out-of-plane parts plus the contact reactions sum to a wrench applied to the frame body in the parent world.
- *Cross-frame interaction* is the hard part, and it is all explicit co-simulation:
  - Contacts between bodies of different frames need a separate 3D narrow phase (parry, over the frames' bodies). The resulting impulses are exchanged between worlds once per step.
  - Springs and joints across frames become exchanged forces, so they have the explicit-coupling energy and stability limits S-10 T5 measured.
  - A stack *across* frames (a box on frame A resting on a box on frame B) is an explicitly coupled contact. Expect jitter, because contact is stiff.
- *Frame inertia* is exchanged explicitly too. A light frame under heavy contents is the classic added-mass instability: a tray heavier in its load than in itself oscillates or diverges unless the coupling is implicit or substepped.
- *Spherical frames are impossible in R2:* a sphere is curved, so no 2D world represents rigid motion on it. R2 is a flat-frame optimisation only.

**R3, hybrid.** Bodies are reduced (R2) while they interact only within their frame, and are promoted to R1 (shared 3D world) when they come near another frame's body or acquire a cross-frame joint. This generalises the existing "released body". It is the fastest design and the most complex: promotion and demotion must conserve state exactly, and determinism (S-5, S-8 backfill) must survive the switches.

### Choice B: how layers inside one frame avoid each other

Within one frame, collision layer ≡ depth band (the current rule). With a **bounded** number of layers per frame (owner point 4), the layers can be **collision groups**:
- A frame owns up to *k* group bits. A body in layer *i* has membership bit *i* and a filter of the layers it overlaps. Rapier tests group bits before the narrow phase at almost no cost, so the hook is not involved.
- This replaces S-2's per-pair interval test, and its 80 % hook cost, for same-frame pairs.
- The hook (`FILTER_CONTACT_PAIRS`) is enabled only on colliders that can meet another frame's colliders. Rapier calls a hook only when one of the pair carries the flag.
- Under R2, groups are the *whole* story inside a frame, because there is no other frame in the world.
- **Limit:** Rapier has 32 group bits shared by every frame. Options: each frame family gets a bit range (for example 8 frames × 4 layers); or groups are reused across frames whose bodies cannot meet (spatially separated frames), with the hook as the backstop.
- **What it gives up:** continuous overlapping bands, where a body spans [0.01, 0.03] and partly overlaps two layers. The interval test expresses those exactly. Discrete layers express them as "this body is in layers 1 and 2", which is coarser but probably what users mean.

## How the choices meet the requirements

| requirement | R1 + groups | R2 + groups | R3 + groups |
|---|---|---|---|
| Cross-frame contact | native | explicit narrow phase plus impulse exchange; stiff stacks jitter | native once promoted |
| Cross-frame springs and joints | native joints; springs as forces | exchanged forces | native once promoted |
| Frame inertia and rotational acceleration | exact (frame is a body) | explicit wrench exchange; added-mass risk | exact once promoted; reduced interior needs fictitious forces |
| Arbitrary frame relations | free | every pair of frames needs coupling | free for promoted bodies |
| Spherical and cylindrical frames | joints (spherical, cylindrical), exact | **not possible** | promoted bodies only |
| Tall stacks on tilted planes | soft (S-10 T1 fails) | exact | exact in the interior |
| Cost per body | 6-DOF solver | 3-DOF solver | 3-DOF interior, 6 at boundaries |
| Determinism and backfill | proven (S-5, S-8) | needs a fixed coupling order | needs deterministic promotion |
| Implementation size | small | large (coupling layer) | largest |

**The reading this note proposes:**
- **R1 + groups** is the general representation. It is the only one that covers the owner's points 1–3, including spherical frames, without a coupling layer.
- **Groups** settle the layer question and the hook cost.
- The one thing R1 lacks is **stiff tilted stacks**. That is either an accepted limit (the spike decision), or later a Rapier change that lets a locked axis take a reference frame (option (c) in SPIKE.md), which removes the reason for R2.
- **R2 and R3** are worth their complexity only if 3-DOF cost matters at the scale users build. S-1 shows 2,000 jointed bodies at 4–5 ms/step with R1, so it does not yet.

## What to measure before answering (proposed S-11, about one brief)

1. Groups against the hook: 2,000 bodies, 7 layers, same S-2 scene. Step cost with group bits only, against the hook, against no filtering.
2. A 32-bit budget allocator. Given a scene of *n* frames × *k* layers with their spatial adjacency, assign bit ranges or reuse bits and report when the hook must fill in.
3. A spherical frame in R1: bodies held by spherical multibody joints to a dynamic centre body, as in a globe or a ball-in-socket tray. Measure drift from the sphere (expected 0, because the joint is reduced), stacking on the sphere, contact with a planar frame's bodies, and the sphere's spin-up reaction.
4. The R2 coupling cost, only if R2 or R3 stays on the table: two frame worlds plus a cross-frame narrow phase, a box on A resting on a box on B, and a light tray under a heavy load. Measure jitter and the stability limit against the R1 baseline.
5. Rapier fork feasibility for option (c): read how `LockedAxes` reaches the solver (the per-axis effective inverse mass and inertia) and estimate the change to a projected, arbitrary-frame lock. Read only; nothing is built.

## Questions for the owner

1. **Spherical frames:** are they *bodies moving on a sphere's surface* (a globe, a ball bearing's cage), or *planar frames whose orientation is free about a point* (a plane on a gimbal)? The first is a spherical joint per body. The second is a planar frame whose frame body has a spherical joint, which R1 already does.
2. **Layers:** are discrete, named layers per frame acceptable? The current continuous bands would become sets of layers. And what is a realistic maximum per frame, 4, 8 or 16?
3. **How common is cross-frame interaction** in the scenes you picture? Occasional (a ball passing between two mechanisms on different planes) favours R3's promotion. Pervasive (stacking across frames, frames nested on frames) favours R1.
4. **Light frames under heavy contents** (a tray carrying a load, a vehicle carrying a mechanism): must they be stiff and stable? This decides whether explicit coupling (R2) is acceptable at all.

## Owner answers (2026-12-18), and the resulting design for the spike

1. **Spherical frames:** bodies moving on a sphere's surface (the simpler case). Each body gets a spherical joint to the frame's centre body.
2. **Layers:** a limited number of discrete layers is fine, but layers keep **continuous depth**, because that is what makes the tool more than 2D. → **R1 with true-depth geometry.** A body's collider is its profile extruded over its layer's real band. Disjoint bands therefore separate geometrically, and partly overlapping bands collide as real 3D. Collision groups are used only so that adjacent layers, whose bands touch, don't collide. Sim depth equals drawn depth, and mass comes from the true volume. Slabs and the depth hook leave the default path.
3. **Cross-frame interaction is both occasional and pervasive.** The workflow is a 3D construction-plane, physics-authoring workflow: frames are children of other frames, or are anchored to a body on another frame. → **Frames are bodies in a hierarchy, all in one world.** A frame is fixed or dynamic (never kinematic). A child frame is jointed to its parent frame's body. A frame anchored to a body uses that body.
4. **Light frames under heavy loads:** this is accepted as a trade-off. True 3D bodies with constraints are simpler to develop for the spike. → R1. Stability limits are measured, not designed away.

Implementation: brief S-11 (`docs/spikes/S-11.md`).
