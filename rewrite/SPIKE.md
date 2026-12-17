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
| `gradiance-lisp` | Steel text surface | Steel 0.8.3. Every registry op becomes a Lisp verb. A submitted program is **one run, one undo step**, and the run's journal is kept as Lisp. The canonical save re-evaluates in Steel to an identical print. |
| `gradiance-agent` (`gx`) | agent / MCP surface | CLI plus a stdio JSON-RPC MCP server with the tools `ops`, `scene`, `open`, `query` and `execute` (`dry_run`). `tools/mcp_roundtrip.py` is the S-9 round trip. |
| `gradiance-app` | editor | An eframe/egui 0.37 shell with the tools select/drag (K), linkage, driver, trace, box body, pin and target curve; play (K or L); XY/XZ/ZY/iso projections; an inspector showing origin glyphs, *retract*, defaults and nogoods; a Lisp console with *history as Lisp*; and scene-as-text. |

### Run it

```sh
cd rewrite
cargo run -p gradiance-app --release -- --demo four-bar     # also: two-plane, pendulum, synth
cargo run -p gradiance-app --release -- --lisp scene.scm
cargo run -p gradiance-engine --release --example spikes    # regenerates docs/spike-results.md
cargo test -p gradiance-kinematics -p gradiance-lisp --release
cargo run -p gradiance-agent -- ops | fixture four-bar | check s.gx | query s.gx '(trace "P")' | mcp
python3 tools/mcp_roundtrip.py                              # S-9
```

Headless screenshot: `--screenshot out.ppm` under Xvfb. This needs
`libxkbcommon-x11-0 libgl1 libegl1`. SolidCraft's wgpu gallery also needs
`mesa-vulkan-drivers` (lavapipe).

## Results by spike

The full tables are in `docs/spike-results.md`.

| spike | verdict | headline |
|---|---|---|
| S-1 planar drift | **fail (stacks)**, pass (drift) | Drift is within the threshold in every mode: 3.7e-9 m with LockedAxes, 2.4e-5 m with GenericJoint, against 1e-4 m. **Tilt fails everywhere**: 0.04° with LockedAxes, 1.2–5.2° with GenericJoint, against 0.01°. A 50-box stack collapses in every mode at both 60 and 120 Hz. Ten-box stacks stand with LockedAxes and fall with GenericJoint; friction is not the cause. |
| S-2 depth bands | pass (semantics), **unclear (cost)** | Bands behave as specified: the adjacent band passes through and the overlapping band lands on A. With 2,000 bodies the hook costs 10–13 ms/step against 1.8–2.0 ms without it, from 2.5 M hook calls. Filtering also removes contacts, so the comparison is confounded, but interpenetrating filtered pairs being re-tested every step looks pathological. |
| S-4 SolidCraft harvest | **works, but expensive** | `ui-kit` + `window-gpu` + `dynamics`: 305 crates, 380 s cold, 2.8 GB target, and the gallery runs on lavapipe. `viewport-gpu` pulls in solidcore (NURBS, cad-geom). SolidCraft pins rustc 1.99.1 against our 1.100.0, and its build pulls a wasm target. The spike UI therefore uses plain eframe, not the kit. |
| S-5 determinism | pass | A continuous run, a restore mid-run and a fresh compile all give the same hash. Rapier 0.36.1's sets, broad phase and narrow phase are `Clone`, so a snapshot is just a clone. |
| S-9 agent round trip | pass | Two independent MCP sessions give identical query answers and identical rollout hashes. **But** each envelope lists 67 assumed defaults, which is too many to be useful to an agent. |
| K vs L agreement | **3.9× over band** | The four-bar made into bodies tracks its K trace to 1.97 mm against the plan's 0.5 mm, with gravity on. On the two-plane crank-slider the path deviation is 0.21 mm, but the L slider sweeps z 0.223–0.300 where the analytic range is 0.2–0.3. A **path** metric is blind to phase and amplitude error. |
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
| D4 | Lisp **functions leave only their expansion** in the graph. Only the journal keeps the procedure. | `(four-bar …)` becomes 4 points and 4 bars. Editing "the four-bar" later is impossible. A `procedure` node kind (a call site with params that re-expands) would fix this, but that makes the document partly a program. | DR-11 |
| D5 | Verb names that collide with Scheme get a `g:` prefix (`g:delete`, `g:set`, `g:trace`, …). | `set`, `delete` and `range` are Scheme builtins. It's ugly. Alternatives: a module namespace, or renaming the verbs. | text surface |
| D6 | Query results are **JSON**, not s-expressions. | Easy for MCP. But the text surface then speaks two languages. | agent surface |
| D7 | Retraction victim: the lower-priority origin first. On a tie, the body *without* a ground joint is released. A defaulted hinge becomes spherical. | This is one heuristic. In TWO_PLANE it originally released the slider and broke the mechanism. | nogoods |
| D8 | Envelopes list **every** resolved default (67 for a small scene). | An agent cannot reason about 67 assumptions. Which assumptions are *material*? | S-9, provenance |
| D9 | The spike UI is plain eframe, not the harvested kit. | S-4's cost (see above). | S-4 |
| D10 | Steel has no budget, sandbox or wasm work. | It wasn't needed to expose the rest. Fuel or time limits for agent-submitted Lisp are still open. | agent safety |

## Questions that need your intent

These questions are how to refine the plan. Each one maps to a hurdle or decision above.

1. **Is planar-on-tilted-planes a first-class feature?** If yes, S-1 says we need rotated-world plane families (each family simulated in its own axis-aligned frame, with coupling between families only through released bodies) or a Rapier fork. If no, tilted planes are kinematic-only (K), and L supports axis-aligned planes only.
2. **Do stacks matter?** With LockedAxes a 50-box stack collapses but a 10-box stack stands. If "Algodoo-like piles" are core, the L rung needs solver tuning (iterations, stabilization) as a spike of its own, or a different engine for planar bodies (2D avian or Rapier2D per plane family, with 3D only for released bodies).
3. **What does the document store as a body's pose: drawn or solved?** (Hurdle 5.) Options: (a) the drawn pose is authored and the closed pose is derived; (b) closing writes back with a tool origin (the spike's choice); (c) the drawn pose is a premise that a nogood can retract.
4. **Skeleton vs bodies** (hurdle 6): is the skeleton a sketch that bodies replace, or the mechanism that bodies realise?
5. **Should Lisp procedures survive in the graph?** (D4.) That is, should a `(four-bar …)` call stay editable as one thing?
6. **What makes an assumption "material"?** (D8.) A proposal: a default is material if perturbing it changes the query result beyond a tolerance. That costs one extra evaluation per default, but S-2 and the scale numbers say we can afford it for K.
7. **The K vs L agreement metric**: is it path deviation, phase-aligned deviation, or range of motion per joint? The plan's 0.5 mm band currently fails at 1.97 mm with gravity on, and the path metric hid a 10 % stroke error.
8. **Mass on slabs** (hurdle 3): is authored mass a density × *band* volume, or a stated mass? The two give different L results today.
9. **SolidCraft harvest scope**: take `ui-kit` alone (pure egui) and skip `window-gpu` and `viewport-gpu`? Or accept solidcore in the build and align the toolchains?
10. **Agent Lisp safety**: fuel limits in Steel, or run agent Lisp as data only (the `data_only` reader that already exists) and let agents call ops through MCP alone?

## Screenshots

Ad-hoc screenshots are not committed (repo rule). They were shown in the session that made this spike. Regenerate them with `--screenshot`.
