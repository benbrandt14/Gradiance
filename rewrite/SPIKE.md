# Gradiance rewrite: spike 1

A throwaway trunk that follows the rewrite plan far enough to make its decisions concrete.
It is not the new architecture. Expect to restart from a revised plan. What this
spike leaves behind is the **findings**, the **measured numbers**
(`docs/spike-results.md`) and the **questions** at the end of this file.

The workspace is separate from the Bevy app (`rewrite/`, with its own `Cargo.lock` and the
same pinned toolchain), and the trunk's code is untouched.

## What exists

| crate | plan item | what it does |
|---|---|---|
| `gradiance-doc` | DR graph document, premises, defaults, op registry | The document is a node graph `id → (kind, props)`. Every prop carries an **origin** (`user`, `agent`, `script`, `tool:x`, `infer:x`, `optimizer`). The canonical save is an s-expression (`(gradiance 1 (next N) (node …) …)`), and that save is also valid Steel. Defaults are never written into the document: they resolve from the stated value, then a scene `defaults` node, then built-in rules, and each resolved default can say *why*. There is one op registry (edits and queries) with a staged `Run` and one undo step per run. Plane frames, depth bands, plane families, and **nogoods** come with their retractions. |
| `gradiance-kinematics` | K rung, synthesis | A maximal-coordinate 3D point solver (Gauss-Newton, minimum-norm; damped when dragging). Mobility comes from the Jacobian rank. Also crank tracing with dead-point and branch-jump detection, Grashof classification, transmission angle, and synthesis: an atlas of three closed-form families (four-bar, slider-crank, geared five-bar) with Fourier descriptors, retrieval, Nelder-Mead and Procrustes. |
| `gradiance-sim` | L rung | Rapier 3D 0.36.1 on simulation planes. Bodies are uniform slab colliders. A `PhysicsHooks` filter does depth bands. The planar constraint is `LockedAxes` (axis-aligned planes) or a `GenericJoint` to a ground anchor (any plane). Snapshot and restore cover the whole pipeline state, and a blake3 state hash makes runs comparable. |
| `gradiance-engine` | evaluators, envelope, verbs | Lowers the document to K (skeleton plus body clusters). The `check`, `trace`, `grashof`, `range-of-motion`, `rollout`, `verify-trace` and `synthesize` queries all return one **envelope**: evaluator, result, assumed defaults, nogoods, provenance. The edits `place-linkage` and `make-bodies` are here too. `examples/spikes.rs` regenerates `docs/spike-results.md`. |
| `gradiance-lisp` | Steel text surface | Steel 0.8.3. Every registry op becomes a Lisp verb. A submitted program is **one run, one undo step**, and the run's journal is kept as Lisp. The document keeps a `library` of definitions beside the nodes. The canonical save re-evaluates in Steel to an identical print. |
| `gradiance-agent` (`gx`) | agent / MCP surface | CLI plus a stdio JSON-RPC MCP server with the tools `ops`, `scene`, `open`, `query`, `call`, `batch` (JSON ops, `dry_run`) and `run-script`; no Lisp from agents. `tools/mcp_roundtrip.py` is the S-9 round trip. |
| `gradiance-app` | editor | An eframe/egui 0.37 shell with the tools select/drag (K), linkage, driver, trace, box body, pin and target curve; play (K or L); XY/XZ/ZY/iso projections; an inspector showing origin glyphs, *retract*, defaults and nogoods; a Lisp console with *history as Lisp*; and scene-as-text. |

### Run it

```sh
cd rewrite
cargo run -p gradiance-app --release -- --demo four-bar     # also: two-plane, pendulum, synth
cargo run -p gradiance-app --release -- --lisp scene.scm
cargo run -p gradiance-engine --release --example spikes    # regenerates docs/spike-results.md
cargo test -p gradiance-kinematics -p gradiance-lisp --release
cargo run -p gradiance-agent -- ops | fixture four-bar | check s.gx | query s.gx trace P #:samples 60 | mcp
python3 tools/mcp_roundtrip.py                              # S-9
```

Headless screenshot: `--screenshot out.ppm` under Xvfb. This needs
`libxkbcommon-x11-0 libgl1 libegl1`. SolidCraft's wgpu gallery also needs
`mesa-vulkan-drivers` (lavapipe).

## Results by spike

The full tables are in `docs/spike-results.md`.

| spike | verdict | headline |
|---|---|---|
| S-1 planar drift | **fail (stacks), overturned by S-1b (solver iterations)** | Drift is within the threshold in every mode: 3.7e-9 m with LockedAxes, 2.4e-5 m with GenericJoint, against 1e-4 m. **Tilt fails everywhere**: 0.04° with LockedAxes, 1.2–5.2° with GenericJoint, against 0.01°. A 50-box stack collapses in every mode at both 60 and 120 Hz. Ten-box stacks stand with LockedAxes and fall with GenericJoint; friction is not the cause. |
| S-2 depth bands | pass (semantics), **unclear (cost)** | Bands behave as specified: the adjacent band passes through and the overlapping band lands on A. With 2,000 bodies the hook costs 10–13 ms/step against 1.8–2.0 ms without it, from 2.5 M hook calls. Filtering also removes contacts, so the comparison is confounded, but interpenetrating filtered pairs being re-tested every step looks pathological. |
| S-4 SolidCraft harvest | **works, but expensive** | `ui-kit` + `window-gpu` + `dynamics`: 305 crates, 380 s cold, 2.8 GB target, and the gallery runs on lavapipe. `viewport-gpu` pulls in solidcore (NURBS, cad-geom). SolidCraft pins rustc 1.99.1 against our 1.100.0, and its build pulls a wasm target. The spike UI therefore uses plain eframe, not the kit. |
| S-5 determinism | pass | A continuous run, a restore mid-run and a fresh compile all give the same hash. Rapier 0.36.1's sets, broad phase and narrow phase are `Clone`, so a snapshot is just a clone. |
| S-9 agent round trip | pass | Two independent MCP sessions give identical query answers and identical rollout hashes. **But** each envelope lists 67 assumed defaults, which is too many to be useful to an agent. |
| K vs L agreement | **3.9× over band** (S-1b: Rapier impulse-joint error; multibody meets it) | The four-bar made into bodies tracks its K trace to 1.97 mm against the plan's 0.5 mm, with gravity on. On the two-plane crank-slider the path deviation is 0.21 mm, but the L slider sweeps z 0.223–0.300 where the analytic range is 0.2–0.3. A **path** metric is blind to phase and amplitude error. |
| Scale | pass | 2,000 jointed bodies compile in 199 ms and step in 4.1–5.0 ms at 120 Hz. |
| Synthesis | pass | The atlas builds in 63 ms. A query returns 8 candidates across the 3 families in 42–52 ms and recovers a four-bar at 0.0064 normalised error. |

## Technical hurdles found (the plan should state these)

1. **Rapier: `LockedAxes` plus a revolute or prismatic joint explodes.** A pendulum diverged within a second. With a body locked to the plane, a 3D revolute over-constrains it. The fix is a reduced-DOF lowering: a hinge becomes a `GenericJoint` locking LIN_X|LIN_Y in the plane frame with the motor on AngZ, and a slider becomes LIN_Y|ANG_Z. → *The planar fast path needs its own joint lowering. It is not "3D joints plus a lock".*
2. **`GenericJoint`-to-anchor planarity is too soft for contact-heavy scenes** (S-1). That makes tilted planes second-class unless they get a Rapier change, or a rotated-frame lock (rebase each plane family into its own axis-aligned world; see Q3).
3. **Uniform slabs make sim z differ from drawn z**, and mass is wrong. Every planar body is a 0.1 m slab at its family's mid-depth, so the visual band and the collider disagree, and density × slab volume is not the authored mass. K–L comparisons must be made in plane coordinates.
4. **Released bodies collide with slab colliders.** DR-5's true-geometry pairs (released against planar) are not built. The app warns about this.
5. **The authored pose rarely closes.** A hand-drawn four-bar has a loop residual of about 4.4e-2. `make-bodies` must solve K first and write the closed pose back as `tool:make-bodies-closed-pose`; otherwise L starts 186 mm off. The plan says nothing about *which pose the document holds*: drawn or closed.
6. **Two lowerings of one mechanism.** After `make-bodies`, the skeleton and the bodies are both lowered into K, giving mobility free 9 and 16 redundant rows. Either bodies supersede the skeleton (and the skeleton becomes a sketch), or bodies *are* the skeleton's realisation (and must not lower twice).
7. **Redundant rows are everywhere.** A crank on a planar point adds one redundant row. Every planar body cluster adds more. The check reports them, but users cannot act on "5 redundant rows". It needs to name the constraints.
8. **An idle DOF spins.** In the two-plane scene the released rod is free to spin about its own axis. Rapier is fine with this, but it shows up as mobility and is never what the user meant.
9. **Synthesis families are Rust, not Lisp.** The two-tier rule pushes closed-form families and descriptors into the kernel. A user-defined family in Lisp would be too slow for the atlas without a compile step.
10. **The geared five-bar commits without its gear.** K has no gear coupling, so committing that candidate yields a two-DOF mechanism.

## Decisions the spike made for you (ratify or reverse)

| # | spike choice | why it mattered | plan link |
|---|---|---|---|
| D1 | Props are untyped s-expressions. Each kind's keys are known only to the op that writes them. | It was fast to build. Reading `(ref 3)` vs `3` vs `"name"` is ad hoc. A **schema per node kind** is needed before agents write directly. | document model |
| D2 | The document is in **SI** (m, kg, s). It is not mm. | Rapier and K are SI. The display layer would do mm. | units |
| D3 | **A run sees its own writes.** | This is the reverse of the current trunk's "one snapshot per run" rule. It made `(let ((a (point …))) (bar a …))` work, so the old rule cannot survive a graph document. | scripting rule 3 |
| D4 | **Resolved (owner intent):** macros/functions are scriptable and saved, but are *not objects*. The `Document` has a separate ordered `library` of `define`/`define-syntax` source forms, printed as `(library …)` and read as data (never evaluated by the reader). Objects stay materialized nodes. | Built: console top-level definitions replace same-named library entries in the run's undo step; `Lisp::load_library` re-defines them on open without regenerating objects; calls stamp `Origin::Macro(name)` (`#:by macro:four-bar`). `def`/`instance`/`from` machinery is gone. Editing a call site later is not possible (by design). | DR-11 |
| D5 | Verb names that collide with Scheme get a `g:` prefix (`g:delete`, `g:set`, `g:trace`, …). | `set`, `delete` and `range` are Scheme builtins. It's ugly. Alternatives: a module namespace, or renaming the verbs. | text surface |
| D6 | Query results are **JSON**, not s-expressions. | Easy for MCP. But the text surface then speaks two languages. | agent surface |
| D7 | Retraction victim: the lower-priority origin first. On a tie, the body *without* a ground joint is released. A defaulted hinge becomes spherical. | This is one heuristic. In TWO_PLANE it originally released the slider and broke the mechanism. | nogoods |
| D8 | Envelopes list **every** resolved default (67 for a small scene). | An agent cannot reason about 67 assumptions. Which assumptions are *material*? | S-9, provenance |
| D9 | ~~The spike UI is plain eframe~~ **Reversed (owner):** the spike runs as a Physics workspace inside SolidCraft (`solidcraft-host/`, REPORT.md). | The eframe shell lost all of SolidCraft's UI. | S-4 |
| D10 | **Resolved (owner intent):** Lisp is for humans/scripts; agents do not send Lisp. MCP exposes `call {op,args,kwargs,dry_run}`, `batch` (one undo step) and `query` as JSON straight into the registry, with no Steel involved. `run-script {name,args}` runs a user-authored library function. | Fuel/time limits for Steel remain only for user scripts (`eval_budget`); the agent surface no longer needs them. | agent safety |

## Round 2: the spikes the first pass skipped

The full write-ups are in `docs/spikes/`. Each was built as its own crate or example by a worker session.

| spike | verdict | headline | write-up |
|---|---|---|---|
| S-1b stacks, multibody, energy, sizes, R oracle | **S-1 overturned: pass with settings** | The stack collapse was **solver setup**: default 4 iterations. LockedAxes with `num_solver_iterations = 8` holds 50 boxes for 60 s with out-of-plane drift and tilt **exactly 0**, at 0.07 ms/step. Stable height is about 6 × iterations. The GenericJoint plane collapses at **every** setting, even at 5 boxes. Rapier **does** merge every child of one anchor into a single multibody: 401 links at 197 ms/step, so use one anchor per chain. A multibody four-bar is 0.005–0.07 mm from the exact path; impulse joints are 0.3–2.3 mm. The R oracle (RK4 plus projection) has period error 4e-8 and **confirms the 1.97 mm K–L gap is Rapier's constraint error**, not the comparison. Impulse joints only lose energy (−13 % over 10 s at 60 Hz). Multibody energy oscillates by about 1 % without drift. Soft contact sinks everything by 69 µm whatever the size, so bodies under about 1 cm need substeps. | `S-1b.md` |
| S-3 collider derivation | pass | earcut, then Hertel–Mehlhorn, then hull prisms. A 90-vertex holed gear rebuilds in 0.27 ms; 1,046 vertices take 8.4 ms. A drag costs 0.27/0.42 ms (p50/p99). Holes are real: a ball passes through. HM matches the exact area (IoU 1.0); VHACD gives IoU 0.71–0.93 at 13–192 ms, so **reject VHACD**. Contact feature ids map to profile edges only through a per-piece table, because HM diagonals are ghost faces. Exact mass matches the compound to 4e-5. | `S-3.md` |
| S-6 Lisp runtime | mostly pass, two gaps | The 5,000-node print→read round trip is exact: 6.9 ms print, 12.4 ms read, 386 ms Steel re-eval. A 1,000-command batch takes 12.6 ms. An interrupt-based budget lands within 1 ms of a 100 ms deadline for pure loops. Applicable structs work (`#:prop:procedure`). steel-core **compiles** for wasm32, though the watchdog thread won't exist there. **Gaps:** `new_sandboxed` still allows `command`/`spawn-process`, so a denylist was added; builtins can't be interrupted (`range 1e8` allocates 3 GB). The `define-node` sketch was replaced by the document `library` (D4). | `S-6.md` |
| S-7 batch / world / fit | pass | 1,000 rollouts on 1 and 2 threads are bit-identical; 2 threads take 1.10 s. `enhanced-determinism` costs +8–20 %. Columnar publish at 50k bodies is 0.4–0.5 ms with flat copy-on-write; 1,024-row chunks are *worse* at 100 % dirty (2.6 ms). CMA-ES recovers hidden lengths to within 1 % on 10/10 seeds at a median 2.9k evals. | `S-7-S-9.md` |
| S-8 signals | pass, apart from event timing | Recording 2,000 × 8 channels costs 0.21 ms/step with tiled staging; naive columns cost 0.62 ms. The contact relation costs 0.003 ms/step from collision events and equals the narrow phase every step. Backfill replay is **byte-identical** at 1.0× cost, including a logged drag. A 10⁷-sample M4 view takes 10 µs. Event localization reaches 2.5e-8 to 1.3e-6 s, limited by f32. | `S-8.md` |
| S-9 Jansen / evolve / branches | evolve passes; **branch safety fails** | The perturbed Jansen leg is recovered on 5/5 seeds within 30 s, but needs a time budget rather than an eval cap. `trace` catches assembly loss but **silently flips branch** at a Grashof change point: both signs appear with `jumps = 0`. Unresolved: the dyad topology was reconstructed without checking it against the reference drawing, and the gait does not look like Jansen's. | `S-7-S-9.md` |

### What round 2 changes in the plan

- **DR-4 flips.** LockedAxes in an axis-aligned frame is the planar mechanism. A tilted plane family is **rebased** into its own axis-aligned frame instead of being constrained by a GenericJoint. GenericJoint planarity should be rejected (it can't hold 5 boxes). Defaults: 8 solver iterations, 1 PGS iteration (4 for tall stacks or tight linkages), `length_unit = 1`.
- **Coordinate joints mean multibody, with one anchor per chain.** The plan's "may compile to a multibody" becomes the default for tree topology. Three caveats: zero Rapier's default 0.1 joint damping, align the joint frames at the authored pose, and close each loop with one impulse joint. A shared anchor merges every chain into one multibody and costs 1,000×.
- **DR-15 bands.** The 0.5 mm K–L band holds only with multibody or 8+ iterations. The R oracle is cheap (about 150 lines), so keep it in CI and don't harvest SolidCraft `dynamics` for this.
- **The S-8 event-time target becomes about 1e-5 s**, or the run store keeps f64 state.
- **The recording budget is demand-driven by necessity.** Recording 2,000 × 8 channels for an hour would take 13.8 GB.
- **`Trace` needs a branch-orientation invariant.** Sweeps flip silently today.
- **Steel safety needs an allowlist engine** (start from `new_raw` and bind only what's needed) and allocation caps inside builtins. Interrupts alone are not enough. The browser needs a fuel counter, not a watchdog thread.
- **Unify the world columns, but don't chunk them** at 50k bodies.

### Round 3: frames (S-10, after owner feedback)

| need | result |
|---|---|
| Contact and constraints across frames | **Native in one Rapier world.** No tunnelling; 2 cm penetration at 3.4 m/s at 60 Hz. The struck body stays in its plane. |
| Frames as dynamic bodies (inertia, rotational acceleration) | **Works** with world-axis LockedAxes (M5) or GenericJoint-to-frame (M3). The turntable conserves angular momentum to 8e-4, and the cart + pendulum matches an RK4 reference to O(dt). **Kinematic or fixed anchors cannot work:** rapier 0.36.1 ignores a kinematic multibody root's velocity and exposes no multibody joint reaction. |
| Tall stacks on a *tilted* frame | **Unsolved in one world.** M3 and one-multibody-per-frame collapse, and per-body multibody anchors stand at some angles only. Only a separate axis-aligned world with rotated gravity (M4) holds 50 boxes, and that loses native cross-frame contact. |
| One multibody per frame | Dead end: about N³ (200 bodies take 3.25 s/step). |
| Springs across frames | The Rapier SpringJoint loses 52–90 % of the energy, or blows up between multibody links. An explicit force gains energy as ω²dt, so it needs a high rate or damping. |
| Cost, 4 frames × 500 bodies | 11–12 ms/step (M3 and M5). |

**Implied design:** one world with frames as dynamic bodies. A frame whose motion keeps its plane orientation (axis-aligned, rotating about its normal, translating) uses LockedAxes, which is exact and fast. A frame that tilts, or tilts *while moving*, uses GenericJoint-to-frame and inherits its softness. The remaining gap is a stiff planar lock in an arbitrary, moving orientation. Options: (a) accept soft tilted frames (stack height limited); (b) build M4's custom cross-frame contact layer; (c) fork Rapier so locked axes take a reference frame (its effective inverse mass is per-world-axis diagonal, so that change is not local). See `docs/spikes/S-10.md`.

**Decision (owner, for this spike): soft tilted frames (a).** Frames will eventually stand in arbitrary relations, possibly spherical. Whether a frame's contents should be planar-constrained 3D at all, or a reduced frame-local simulation with layers as collision groups, is open and laid out in `docs/frames-design.md`.

## Questions that need your intent

Revised after round 2. The old questions on tilted planes and stacks are answered by measurement: rebase tilted planes, and use 8 iterations.

1. ~~Rebasing tilted plane families~~ **Answered (owner):** frames may simulate separately, but frame contents must interact (collision, cross-frame constraints such as springs), and frames must move with correct inertia and rotational acceleration. Tested in S-10 (`docs/spikes/S-10.md`).
2. ~~Drawn or solved pose~~ **Decided (owner left it to the use cases):** the document holds the **drawn** pose, because it is what the user authored. The solved (closed) pose is derived, shown as a ghost, and is where play and traces start. Bodies *generated* from a skeleton (`make-bodies`) are created at the solved pose, since they are new objects with a tool origin. "Keep pose" is an explicit command that writes the solved pose back.
3. **Skeleton vs bodies:** is the skeleton a sketch that bodies replace, or the mechanism that bodies realise?
4. ~~Should procedures live in the graph?~~ Resolved by D4: they live in a separate library, not as nodes.
5. **What makes an assumption "material"?** A proposal: a default is material if perturbing it changes the query result beyond a tolerance. That costs one extra K evaluation per default, which is affordable now that K curves cost about 10 µs.
6. **The K vs L agreement metric:** path deviation plus a stroke/phase check? And is the band 0.5 mm with multibody (achievable) or looser for impulse loops?
7. **Mass:** is it exact profile area × band thickness × density (S-3 shows this is cheap and matches)? That replaces the uniform-slab mass.
8. **SolidCraft harvest scope:** take `ui-kit` alone, or accept solidcore in the build and align the toolchains?
9. ~~Agent Lisp~~ **Answered (owner):** Lisp is the user's scripting language. Agents call ops through MCP (`call`, `batch`, `query`, each taking `{op, args, kwargs}`) and never send Lisp source. `run-script` runs a user-authored library function by name.
10. **Small parts:** under about 1 cm, the 69 µm contact sink is visible. Do you want substepping by default, or a per-scene "small parts" setting?

## Screenshots

Ad-hoc screenshots are not committed (repo rule). They were shown in the session that made this spike. Regenerate them with `--screenshot`.
