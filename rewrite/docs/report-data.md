# Report data (generated; timings contended: 2 vCPU shared with a SolidCraft build)

## 1. Codebase stats per crate (LOC via wc -l; deps = unique `cargo tree --prefix none` lines)

| crate | src LOC | examples LOC | tests LOC | test fns | deps |
|---|---|---|---|---|---|
| gradiance-doc | 1290 | 0 | 0 | 1 | 26 |
| gradiance-kinematics | 1070 | 0 | 0 | 3 | 10 |
| gradiance-sim | 998 | 0 | 0 | 0 | 79 |
| gradiance-engine | 892 | 610 | 0 | 0 | 83 |
| gradiance-lisp | 317 | 198 | 94 | 3 | 212 |
| gradiance-agent (gx) | 211 | 0 | 0 | 0 | 213 |
| gradiance-app (gradiance-spike) | 1579 | 0 | 0 | 0 | 335 |
| gradiance-collide | 196 | 162 | 0 | 0 | 62 |
| gradiance-series | 307 | 213 | 0 | 0 | 60 |
| gradiance-studies | 210 | 259 | 0 | 0 | 92 |
| gradiance-s1 | 45 | 810 | 0 | 0 | 64 |
| gradiance-frames | 1 | 555 | 0 | 0 | 60 |
| steel-wasm-probe | 1 | 0 | 0 | 0 | 161 |
| TOTAL | 7117 | 2807 | 94 | 7 | - |


## Registry ops and release binary sizes

| item | value | previous |
|---|---|---|
| ops total (edit / query) | 26 (18 / 8) | 25 (18 / 7) in stale release gx |
| gx bytes | 12,997,888 | 12,863,320 |
| gradiance-spike bytes | 24,663,440 | 24,251,840 |


## 2. Test results (`nice cargo test --release -p`; wall = run incl. cached build check)

| crate | passed | failed | wall s |
|---|---|---|---|
| gradiance-doc | 1 | 0 | 2.9 |
| gradiance-kinematics | 3 | 0 | 0.28 |
| gradiance-lisp | 3 | 0 | 0.9 |
| all other rewrite crates | 0 | 0 | - |


## 3. Spike re-runs (release; raw stdout in scratchpad/runs/*.txt)

| spike | criterion | plan threshold | measured | verdict | previous recorded |
|---|---|---|---|---|---|
| S-1 | 50-box stack, XY LockedAxes @60 Hz: out-of-plane drift / tilt / stack | drift<=1e-4 m, tilt<=0.01 deg, stands | 2.24e-10 m / 0.0396 deg / collapsed (dy -4.90) | drift pass; tilt FAIL; stack FAIL | 3.73e-9 m / 0.0396 deg / collapsed (dy -12.44) |
| S-1 | XY GenericJoint @60 Hz | same | 2.24e-10 m / 0.2819 deg / standing (dy -0.44) | drift pass; tilt FAIL; stack stands | 2.44e-5 m / 5.2372 deg / collapsed |
| S-1 | 30 deg tilted GenericJoint @60 Hz | same | 9.11e-5 m / 9.38 deg / collapsed (after: S-1 boxes are 0.1 m cubes again; before-fix re-run, boxes had silently become 0.02 m plates: 5.25e-3 m / 17.78 deg) | FAIL (drift pass, tilt, stack; collapsed stack, metrics chaotic) | 2.35e-5 m / 1.8605 deg / collapsed (old code re-measured under same load: identical) |
| S-1 | XY LockedAxes @120 Hz | same | 2.24e-10 m / 0.0198 deg / standing (dy -0.42) | drift pass; tilt FAIL; stack stands | 3.73e-9 m / 0.0396 deg / collapsed |
| S-1 | 30 deg tilted GenericJoint @120 Hz | same | 8.51e-4 m / 4.23 deg / standing (dy -0.48) | FAIL (drift, tilt) | 3.51e-6 m / 1.1813 deg / collapsed |
| S-1b Q1 | LockedAxes iters4 pgs4, n=50, 60 s | stands, no tilt | dy -0.4249, z drift 0, PASS (106/106 Q1 rows identical to doc except ms/step) | pass | identical |
| S-1b Q1 | LockedAxes iters4 pgs1 default, n=50 | stands | collapsed | fail (default settings) | collapsed |
| S-1b Q1 | GenericJoint-to-anchor defaults, n=50 | stands | collapsed, tilt 12.63 deg | fail | identical |
| S-1b Q2/Q5 | four-bar P deviation, Multibody 60 Hz 4/1 (no gravity) mm | band 0.5 mm | 0.0720 (Imp3d 2.2739) | pass | 0.0719 (Imp3d 2.2739) |
| S-1b Q2/Q5 | four-bar P deviation, Multibody 120 Hz 8/1 (no gravity) mm | band 0.5 mm | 0.0050 (Imp3d 0.4576) | pass | 0.0046 (Imp3d 0.4576) |
| S-1b all | 208 table rows, 135 s wall (contended) | - | all non-timing cells equal doc except 3 Multibody P-deviation cells at the 4th decimal (0.0719->0.0720, 0.0046->0.0050, 0.0085->0.0086) | reproduced | - |
| S-2 | adjacent band passes / overlapping lands on A | y=0.05 / 0.15 | 0.050 / 0.150 | pass | 0.050 / 0.150 |
| S-2 | hook share of step, 2,000 boxes, 7 bands, 120 steps | <=5 % | after: hook 19.07 vs groups 11.47 vs none 11.14 ms/step; pairs 7448 / 7037 / 7037 (hook share 40 % of identical-contact step; 2.36 M hook calls). Before-fix re-run: hook 18.74-20.95 vs none 10.32-11.66 | FAIL (hook costs ~0.4 us/call; groups = none) | hook 10.18 vs none 1.79 ms (82 %), 2.47 M calls; old code re-measured: none 1.89-1.97 ms, 2000 pairs (old hook 5137 pairs). S-11 doc: hook 19.9 vs none 11.2 |
| S-5 | snapshot determinism hash (continuous / restore / fresh) | bit-identical | ed91946f3aea478a x3 | pass | 0a5fa6f153f2652e x3 (hash differs: scene changed since, but equality holds) |
| K vs L | four-bar bodies, coupler path max dev from K trace, 3 s | <=0.5 mm | 0.27 mm (multibody default) | pass | 1.97 mm in doc (slab, impulse); 0.87 mm (S-11), 0.273 (S-12) |
| Scale | 2,000 jointed bodies (200 ten-link chains), step @120 Hz; 2 steps/frame vs 16.7 ms | 60 fps | after: 1.92-2.32 ms, compile 250-290 ms; 2 steps = 4-5 ms (before fix: 13.58 / 14.39 ms) | pass (fixed: multibody only for components <= 8 links) | 4.11 ms, compile 199 ms, 8.2 ms/frame (old code re-measured 4.7 ms under same load) |
| S-11 | mass vs density*exact volume: box / circle / capsule | <=1 % | 0.00 % / 0.00 % / -0.22 % | pass | same |
| S-11 | filter cost 2,000 bodies, overlapping bands: groups / hook / none ms/step | groups ~ none | 11.94 / 18.74 / 11.62 | pass (groups free, hook +7 ms) | 12.2 / 19.9 / 11.2 |
| S-11 | filter cost, 7 touching bands: groups / hook / none | - | 9.72 / 14.35 / 14.64 (groups use 7 bits) | pass | 8.9 / 17.4 / 16.9 |
| S-11 | K vs L four-bar (verify-trace) | <=0.5 mm | 0.27 mm | pass | 0.87 mm (S-11 doc) |
| S-11 | 10 s rollouts no NaN: pendulum/nested/cross/globe drift m; tilt deg | no NaN | 2.1e-9/8.1e-6/8.6e-9/5.0e-5 (rollout metric; globe 4.0e-4 radial in s11 report); tilt 0.028-0.77 | pass | 8e-6 nested, 8.6e-9 cross, 3.0e-4 globe, 2e-10 pendulum |
| S-11 | spring oscillator energy error max/E/E0-1/ (implicit, 60/120/240/960 Hz, iters 4) | bounded | 3.6e-2 / 8.8e-3 / 2.2e-3 / 1.6e-4 | pass | 60 Hz 3.6 %, 120 Hz 0.88 %, 240 Hz 0.22 % (S-12 doc) |
| S-11 | sphere frame 30 colliding bodies: impulse / multibody radial drift, tilt, ms/step | - | 2.19e-3 m, 5.28 deg, 0.108 / 2.86e-5 m, 0.61 deg, 4.74 | pass-with-change (impulse default) | 2.2e-3 m, 5.3 deg, 0.11 / 2.9e-5, 0.6, 5.1 |
| S-12 | branch safety: silent flips over crank sweep 2.30-2.70 | 0 | 0 silent; flagged 42; flips reported at 2.495 and 2.500; 1 false positive (2.495) | pass | 0 silent, 42 flagged, 1 false positive (doc) |
| S-12 | K vs L four-bar multibody=1 @120 Hz 4/1 / impulse | <=0.5 mm | 0.273 mm / 0.870 mm | pass | 0.273 / 0.870 |
| S-12 | multibody cost, 5-body linkage ms/step (impulse / multibody) | - | 0.0134 / 0.0417 | pass | 0.013-0.016 / 0.042-0.053 |
| S-12 | pin gap max (mm) impulse / multibody | - | 1.246 / 0.078 | pass | 1.246 / 0.078 |
| S-12 | spring implicit 60 Hz iters 8 max/E/E0-1/ (explicit) | bounded | 3.60e-2 (explicit 2.2e5) | pass | 3.6 % (x2.2e5) |
| S-12 | material assumptions: four-bar skeleton trace/K kept of all | - | 3 of 8 material, 5 immaterial (13 ms, 17 evals); bodies trace/K 24 of 67 material, 12 unchecked (4216 ms, 94 evals) | pass-with-caveat (bodies query slow) | same table in doc not re-checked cell by cell |
| S-3 | rebuild 90 flat verts | <16 ms | 0.33 ms (re-run not needed; +22 %) | pass | 0.27 ms |
| S-3 | rebuild 1046 flat verts | <16 ms | 9.17 ms (hull 6.2, HM 2.5) | pass | 8.4 ms |
| S-3 | drag p50/p99 1046 flat | <16 ms | 7.3 / 9.1 ms | pass | 6.8 / 10.3 ms |
| S-3 | HM IoU / VHACD IoU (48, 90 verts); VHACD time | HM exact | HM 0.9999 / 1.0000; VHACD 0.928 (165.6 ms) / 0.706 (11.7 ms) | pass (reject VHACD) | 0.9999/1.0000; 0.93 (192 ms)/0.71 (12.8 ms) |
| S-3 | mass exact vs compound rel err (mass, Izz) 15 teeth | <=3e-4 | 3.9e-5, 2.6e-4 | pass | 4e-5, 2.6e-4 |
| S-3 | ball through round hole / blocked at solid | passes / blocked | z=-5.5 passed / z=0.05 blocked | pass | same |
| S-6 | engine binds only registry ops (sandboxed blocks fs/process) | none reachable | new_sandboxed still REACHABLE: command, read-line, time/sleep-ms; fs blocked; shadowing denylist works (s6b) | gap | gap (doc) |
| S-6 | per-run budget 100 ms, pure loops return in | <=1 ms over | 100.25-100.53 ms (alloc loop 122, op loop 176-194) | pass pure / gap alloc+op | within 1 ms (pure) |
| S-6 | collection caps: make-vector 1e8 / range 1e8 | stoppable | 1539 ms, 1694 MB / 3437 ms, 3088 MB | FAIL | 1.4 s, 1.5 GB / 3.0 s, 3.1 GB |
| S-6 | 5,000-node print / read / Steel re-eval | exact round trip | 7.15 / 11.74 / 394 ms, 531 KB, identical | pass | 6.9 / 12.4 / 386 ms |
| S-6 | 1,000-command batch, one undo step | <1 s | 14.2 ms (sandboxed 13.9) | pass | 12.6 ms |
| S-6 | applicable structs; non-Steel reader on fixtures | works | 42; 4/4 reprint identical | pass | pass |
| S-6 | define-node sketch (item 6) | - | parse error, 0 nodes (sketch removed; replaced by library, D4) | superseded | sketch works (doc) |
| S-8 | 2000 bodies x 8 ch record | <=0.5 ms/step | 0.230 ms (extract 0.115 + tiled 0.115; naive 0.565) | pass | 0.21 ms (naive 0.62) |
| S-8 | contact relation, 6000 live pairs | <=0.3 ms/step | 0.0031 ms, 0 mismatches | pass | 0.003 ms |
| S-8 | backfill replay of channel set B, 3600 steps | identical, <=2x | byte-identical, 1.04x (18.06 vs 17.36 s) | pass | byte-identical, 1.00x |
| S-8 | replay with logged drag input | identical | identical; without log differs | pass | same |
| S-8 | 1e7-sample M4 view @2000 px | <=2 ms | 9.4 us median, 22.3 us p99 | pass | 10 us / 21 us |
| S-8 | projectile apex err v0=1/3/10 (linear-vy) | <=1e-6 s | 2.45e-8 / 1.98e-7 / 1.33e-6 s | marginal fail at v0=10 | 2.5e-8 / 2.0e-7 / 1.3e-6 |
| S-8 | zero crossings, 13 in 20 s, max err | <=1e-6 s | 2.89e-6 s (1.12e-4 vs nominal omega) | marginal fail | 2.9e-6 / 1.1e-4 |
| S-7 | 1,000 Rapier four-bar rollouts 1 thr / 2 thr | scaling, bit-identical | 2465 ms / 1293 ms (1.91x); bit-identical true; rerun identical true | pass | 2.04 s / 1.10 s (1.86x) |
| S-7 | 1,000 kinematic curves 1 / 2 thr | - | 12.7 / 6.3 ms | pass | 10-20 / 6.6-11 ms |
| S-7 | rapier rig vs kinematic coupler (max dev, ground=1) | match | 0.2655 | FAIL (rig unresolved; K-vs-L later fixed by planar lowering, S-12) | 0.1-0.3 |
| S-7 | columnar publish 50k bodies, 100 % dirty flat COW / chunked | <=1 ms | 0.573 / 2.982 ms (1 %: 0.452 / 0.168) | pass (flat) | 0.51 / 2.6 ms (0.40 / 0.19) |
| S-7 | reader snapshot load / load_full | - | 15.2 / 24.6 ns | pass | 13-14 / 22 ns |
| S-7 | CMA-ES four-bar fit phase-known / phase-free | <=20k evals, 1 % | 10/10 median 2944 evals 8 ms / 9/10 median 3864 evals 47 ms | pass | 10/10 2.9k / 9/10 3.9k |
| S-9 | Jansen perturbed +-20 % evolve 30 s cap | <=10 % of start err | 5/5 PASS (seed 0 hit cap, ratio 0.021) | pass | 5/5 |
| S-9 | Jansen sanity (flat-bottom fraction best branch 01010) | ~0.33 flat | 0.22 (width 49.9, lift 65.4) | inconclusive (topology unverified) | 0.22 |
| S-9 | branch safety (studies E) | 0 silent flips | 0 silent, 42 flagged, 1 false positive | pass-with-change (fixed in S-12) | silent flip at 2.5 (original S-9) |
| S-10 T0 | N=50 ms/step M1/M2i/M2ii/M3/M5 | - | 72.4 / 0.85 / 1.21 / 0.28 / 0.22 | pass (cost ranking) | 70 / 1.2 / - / 0.29 / 0.22 |
| S-10 T1 | 50-box stack 30 deg tilt 60 Hz: sag, collapsed(by doc rule) | stands | M1 timeout 150 s; M2i -4.90 oop tilt 3.8e-6 deg; M3 -4.80 tilt 5.4 deg; M5 -101 (wrongly locked, collapsed) | FAIL all frames-in-world mechanisms | M1 collapsed; M2 collapsed at 30 deg; M3 collapsed |
| S-10 T2 | turntable L drift / r err M1,M3,M5 | small | 6.6e-3/1.7e-2; 7.8e-4/2.2e-2; 7.8e-4/2.2e-2; M2i invalid (r err 21.4) | pass M1/M3/M5; M2i invalid | 6.6e-3/1.7e-2; 7.8e-4/2.2e-2; M2i invalid |
| S-10 T3 | cart+pendulum max/dx/ / max/dphi/ M1,M3,M5 (60 Hz) | O(dt) | 4.0e-3 / 1.6e-2 (M3 = M5 4.0e-3/1.6e-2); M2i 3.9e-2/0.20; M2ii 7.1e-3/3.3e-2 | pass M1/M3/M5 | 4.0e-3/1.6e-2 |
| S-10 T4 | cross-frame contact, penetration M1/M3 | no tunnel | 0.0197 m, hit true (M5 n/a: no hit) | pass | 1.97 cm |
| S-10 T5 | cross-frame spring force energy rise M1 / M3 | - | 1.0e6 / 1.1e4 | fail (explicit force; fixed by implicit in S-12) | 1.0e6 / 1.1e4 |
| S-10 T6 | 4 frames x 500 bodies median ms/step M3 / M5 / M2i / M2ii / M1 | 60 fps | 12.6 / 11.7 / 60.5 / 80.0 / timeout 150 s | pass M3/M5 | 11.9 / 11.2 / 59 / 68 / >90 s |


## MCP round trip (tools/mcp_roundtrip.py)

| item | value |
|---|---|
| result | pass, 1.79 s |
| evaluators | check kinematic+geometry; grashof kinematic; range kinematic; rollout live |
| assumed defaults | 67 |
| rollout hashes identical across runs | true (0112318bcd6328ef, 686de5948721d68a) |
| tools | ops, scene, open, query, call, batch, run-script |
| grashof | CrankRocker, transmission [54.3, 89.7] |


## Timing notes and skipped parts

| note |
|---|
| Regression hunt (see docs/spikes/S-12.md 'Regressions'): Scale, S-1 tilted and S-2 rows above carry the after-fix values. |
| 2-vCPU box shared with a heavy SolidCraft build; all wall times contended. Re-run once: spikes example (S-1/S-2/Scale). Scale 13.58 -> 14.39 ms (confirms 3x regression vs 4.11 recorded), S-2 hook 20.95 -> 18.74 ms, no-hook 11.66 -> 10.32 ms. Others within 30 % of recorded except Scale (genuine change) and S-2 (stale doc). |
| S-10 M1 T1 and T6 hit the 150 s per-call cap (matches doc: collapsed / >90 s per step) |
| S-10 invoked with default args per test; sub-variants (e.g. 240 Hz, ccd) not run |
| no spike was skipped otherwise; s1b all finished in 135 s |


## 4. Status per plan item

| item | title | what the spike built | evidence | verdict | note |
|---|---|---|---|---|---|
| DR-1 | Fork shape: harvest, not delete-down | SolidCraft host build script only (solidcraft-host/build.sh); nothing harvested | SPIKE.md S-4; solidcraft-host/ | not-built | S-4 measured harvest cost (305 crates, 380 s cold, 2.8 GB); spike UI uses plain eframe (D9) |
| DR-4 | Planar default (anchor + impulse GenericJoint; LockedAxes if axis-aligned) | sim: LockedAxes and GenericJoint planar modes, frames as bodies, M1-M5 compared | docs/spikes/S-1b.md, S-10.md, frames-design.md; spike-results.md | pass-with-change | LockedAxes at 8 iters/pgs 4 stands; GenericJoint tilted stack collapses; tilted frames accepted as soft (owner decision); multibody is default for tree joints (S-12) |
| DR-5 | Contact model for depth (bands, hook) | depth bands via hook (S-2) then true-depth prisms + InteractionGroups (S-11) | S-2 in spike-results.md; docs/spikes/S-11.md | pass-with-change | hook costs ~8-10 ms per 2,000 bodies; replaced by geometry + groups (free) with hook only for >31 touching bands |
| DR-7 | Units: SI simulation, doc in plan-defined mm | document is SI (D2); no mm display layer | SPIKE.md D2 | pass-with-change | deviates from plan (doc in mm); decision pending ratification |
| DR-10 | Language: Steel Lisp | gradiance-lisp: all ops as verbs, one run=one undo, library, budget, sandbox | docs/spikes/S-6.md; crates/gradiance-lisp/tests | pass-with-change | budget ok for pure loops; allocation caps FAIL; sandbox needs allowlist (command still reachable); g: prefix for colliding verbs |
| DR-12 | Animation (key tracks, easings) | none | - | not-built | no spike |
| DR-13/14 | Document / premises / nogoods | gradiance-doc: node graph, origins, defaults resolve with reasons, canonical s-expr save, nogoods + retraction | SPIKE.md; docs/spikes/S-6.md; docs/spikes/S-12.md section 4 | pass-with-change | untyped props (D1), 67 listed defaults per envelope (D8); material-assumption filter added in S-12; premise layers (units/support sets) only partly built |
| DR-15 | Three evaluators (K, L, R) | K = kinematics, L = Rapier rollout, K-vs-L verify-trace; R oracle in S-1b only | docs/spikes/S-1b.md Q5; S-12; envelope in engine | pass-with-change | K vs L 0.273 mm with multibody; R oracle is spike-only, not in engine |
| DR-16 | Studies, design spaces, alternatives | studies crate: batch rollouts, CMA-ES fit, Jansen evolve, atlas synthesis in kinematics | docs/spikes/S-7-S-9.md; crates/gradiance-studies | pass-with-change | batch/determinism pass; no Choice/Range/Study nodes in the document |
| DR-17 | Grammar of signals | series crate: columns, tiled record, contact relation, replay backfill, M4 view, event localisation | docs/spikes/S-8.md | pass-with-change | performance pass; event-time target 1e-6 s marginal (f32); no six-verb grammar surface |
| DR-18 | Backend: derived world, query service, run store | columnar COW publish bench only (studies B); snapshot/restore hashes | docs/spikes/S-7-S-9.md section B; S-5 | pass-with-change | flat COW meets 1 ms at 50k; chunking not needed; no query service or run store |
| DR-19 | Agent surface | gx CLI + stdio MCP: ops, scene, open, query, call, batch, run-script; envelope | tools/mcp_roundtrip.py; this report 'mcp_roundtrip' | pass | round trip identical across runs; no Lisp from agents; 26 ops (18 edit, 8 query) |
| DR-20 | Extensions over built-ins | none | - | not-built | no spike |
| S-1 | Planar drift and scale | 50-stack across modes, four-bar, scale (S-1b follow-up) | spike-results.md; docs/spikes/S-1b.md | pass-with-change | S-1 original failed (tilt); S-1b: overturned by 8 iterations/pgs; GenericJoint planar rejected; scale now 13.6 ms/step (fail at 2 steps/frame) |
| S-2 | Contact model | bands via hook, then groups | spike-results.md; S-11 | pass-with-change | semantics pass; cost fail for hook; groups cost nothing |
| S-3 | Collider derivation | earcut + Hertel-Mehlhorn + prisms, feature ids, mass | docs/spikes/S-3.md | pass | 0.33 ms/90 verts, 9.2 ms/1046; reject VHACD |
| S-4 | Harvest build | build script + measurement only | SPIKE.md; solidcraft-host/build.sh | pass-with-change | works but expensive; spike UI is plain eframe; toolchain mismatch 1.99.1 vs 1.100.0 |
| S-5 | Scrub determinism | snapshot/restore blake3 hash | spike-results.md | pass | 3 hashes identical; no graph/kernel/RNG state exists yet |
| S-6 | Lisp runtime and graph text | gradiance-lisp + steel-wasm-probe | docs/spikes/S-6.md | pass-with-change | round trip exact; caps fail; wasm32 compiles; define-node superseded by library |
| S-7 | Backend skeleton (world, geom2d, spatial) | world table + batch + CMA-ES only | docs/spikes/S-7-S-9.md | pass-with-change | geom2d (line/arc booleans) and spatial index not built |
| S-8 | Signals at scale | gradiance-series | docs/spikes/S-8.md | pass-with-change | all budgets pass; event localisation marginal fail (f32) |
| S-9 | Kinematics, studies, agents | kinematics + studies + agent round trip | docs/spikes/S-7-S-9.md; S-12.md | pass-with-change | evolve passes; branch-flip failure fixed in S-12; Jansen topology unverified |
| S-10 | Simulation frames | gradiance-frames: M1/M2i/M2ii/M3/M5 mechanisms, T0-T6 | docs/spikes/S-10.md; frames-design.md | pass-with-change | no single mechanism passes all; tiered one-world design; tilted stacks soft |
| S-11 | True-3D construction planes | true-depth prisms, groups, frames-as-bodies, springs, sphere frames, fixtures | docs/spikes/S-11.md | pass-with-change | explicit springs unstable under substeps (fixed in S-12); sphere multibody too slow above ~10 bodies |
| S-12 | Branch safety, multibody, springs, materials | mech.rs flips, SimOpts.multibody/spring, material.rs | docs/spikes/S-12.md | pass | K vs L 0.273 mm; 0 silent flips; implicit spring bounded; energy loss remains (0.89 -> 0.80 J) |
