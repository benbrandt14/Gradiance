# Gradiance inside SolidCraft (hosting spike, step 1)

The Gradiance spike's own eframe UI was rejected as "dramatically worse than base SolidCraft".
This directory hosts Gradiance as a **built-in "Physics" workspace inside the real SolidCraft desktop
app**, so the menus, ribbon, browser, status bar, GPU viewport (navigation, view cube, grid, lighting,
shading) and theme are SolidCraft's own.

Base: `tangency-labs/solidcraft` @ `fd0647f8` (rustc 1.99.1, pinned by its `rust-toolchain.toml`).

## Run

```sh
rewrite/solidcraft-host/build.sh          # clone (or $SOLIDCRAFT_DIR), apply patch, symlink, cargo build -p solidcraft
$CARGO_TARGET_DIR/debug/solidcraft        # then: workspace switcher (top-left "Design") -> Physics
# headless / screenshots (Xvfb + lavapipe): load a demo, step it N times, stop
GRADIANCE_DEMO=nested GRADIANCE_PLAY=90 solidcraft --control 7878 --new-instance
#   ... then  ui.screenshot {"path": "..."}  over the control port (docs/control-protocol.md)
```

`GRADIANCE_DEMO` = `four-bar | pendulum | nested | cross | globe | two-plane`. `GRADIANCE_PLAY=N` steps the
sim N times after loading (and leaves it paused). The Physics ribbon has the demo buttons plus Fit, Play/Pause, Step, Reset.

Build cost: a cold `cargo build -p solidcraft` is ~1000 crates; `solidcraft-engine` alone needs ~9 GB RAM
(on a 15 GB / 4-core box use `-j1`/`-j2`, never build anything else at the same time) and the target dir is ~35 GB
with incremental data. `CARGO_INCREMENTAL=0` forces a full rebuild.

## What is hosted where

| piece | where |
|---|---|
| Gradiance crates (`-doc`, `-sim`, `-engine`; kinematics comes along) | path deps of `crates/ui-egui` via the `gradiance` symlink in the SolidCraft root -> `rewrite/` |
| workspace module: state, demos, sim stepping, scene builder, ribbon | `crates/ui-egui/src/gradiance_host.rs` (new) |
| solids / world-anchored grid / wire spheres (copied from `gradiance-app/src/view3d.rs`, minus screen-space picking) | `crates/ui-egui/src/gradiance_host/geom.rs` (new) |
| switcher entry ("Physics" next to Design/Render/Drawing) | `context_menu.rs` (item + action id), `workspace.rs` (`enter("physics")`, leaving it from the others) |
| ribbon takeover + switcher label + hiding the Model tabs | `toolbar.rs` (same hook the plugin workspaces use) |
| drawing into SolidCraft's viewport | `viewport.rs`: the frame's preview slot (`pv_slot`/`pv_key`, the transient scene tool previews use) is replaced by the Gradiance `GpuScene` while the workspace is open |
| per-frame tick (launch env vars, sim stepping, scene rebuild, delayed fit) | `lib.rs` next to `render_workspace::tick` |
| workspace excluded from the SolidCraft cargo workspace | root `Cargo.toml`: `exclude += "gradiance"` (needed: a path dependency under the root otherwise inherits *SolidCraft's* `workspace.package`) |

Drawing: `GpuScene::tri` (lit opaque solids, true-depth prisms: boxes, 20-gon cylinders, capsules, sphere-shell slabs
as convex faces), `trans_tri` (translucent frame quads), `line` (frame outlines/axes, joints, zig-zag springs,
wire spheres, face outlines, and the procedural scale grid). The grid is world-anchored (0.05 m minor, 0.25 m major):
each world plane `x_a = k*s` is clipped exactly against each convex face (`face_grid`), so segments end on face edges
and continue across adjacent faces; no texture, so no wrapping. Coordinates: Gradiance (x right, y up, z toward viewer,
metres) -> SolidCraft (x, -z, y) in millimetres (x1000), so Gradiance's ground is SolidCraft's ground grid.

## Decisions this exposes

1. **Two documents.** The workspace owns a Gradiance `Session` (graph document, ops, undo) and a live `Sim`, held in
   `SolveApp.gradiance`. It is *not* SolidCraft's CAD document: the CAD design is untouched, the Browser/History/File
   menu still show/save the CAD design ("Untitled"), and Save does not write the Gradiance scene. Step 2 must decide:
   keep Gradiance a sidecar document (own file type, own undo; Browser tree swapped for the Gradiance node graph while
   the workspace is open) or serialise it as a SolidCraft document section.
2. **Gradiance bodies are not SolidCraft bodies.** They are drawn as a transient display scene, so there is no B-rep,
   no SolidCraft selection/hover highlight, no picking, no section/measure. If we want selection and the inspector,
   either add a pick path against the Gradiance solids (they are convex faces; a screen-space hull pick already exists in
   `gradiance-app`) or mirror each body as a SolidCraft display body. Mirroring buys SolidCraft's selection/shading
   pipeline but drags in its document model; the transient scene keeps the two worlds cleanly apart.
3. **Toolchain / dependencies.** SolidCraft pins rustc 1.99.1; Gradiance pins 1.100.0 in its own `rust-toolchain.toml`,
   but its crates build unchanged on 1.99.1 (two unused-`mut` warnings only). The Gradiance crates inherit
   `version/edition/publish` and dependency versions from *their* workspace root, which Cargo resolves because the
   symlinked path is excluded from SolidCraft's workspace. New in `Cargo.lock` (+301 lines): rapier3d 0.36.1, parry3d,
   nalgebra/glam(x), blake3, plus the small ones. No conflicts: SolidCraft had no rapier/nalgebra/glam, and its own
   `dynamics` crate is separate. `gradiance-lisp` (steel-core 0.8.3) is **not** linked yet (`steel` is not in SolidCraft's
   lock); SolidCraft has its own `craft-script`/Rhai-style scripting, so how Lisp is hosted is a step-2 question.
   Gradiance's `rapier3d`/`serde` pins were not touched.
4. **Reused vs added SolidCraft UI.** Reused unchanged: title bar and File/Edit menus, the workspace switcher, the browser
   panel and History bar (both still showing the CAD document), the status bar and message system, notices, GPU viewport
   with view cube, navigation bar, grid, camera/fit, lighting and the theme tokens (the Physics ribbon uses
   `ui_kit::button`). Added: the Physics switcher entry and ribbon, and the preview-slot override. The Model tabs are
   hidden while the workspace is open (as for plugin workspaces); nothing else is hidden.
5. **Switching mechanism.** Implemented beside, not through, the panel-layout/plugin-workspace machinery (`app.ui.tab
   = "PLUGIN"` plus an `active` flag). A proper layout (`layout.workspace.select`) with Gradiance panels (frame tree,
   inspector, nogoods, console) is the natural step-2 form.

## Not in step 1 (kept for history; step 2 below fixes several)

No authoring tools (box/pin/linkage/frame/spring tools), no picking/selection, no inspector/console panels, no Lisp,
joint markers are drawn at their authored anchors (they do not follow moving frames), traces and synthesis are not shown,
no K-rung play (only bodies/Sim play). The sim runs on the UI thread.

## Step 2: panels, picking, Lisp console

Commit `ab45f362` on branch `gradiance-host` (patch is `fd0647f8..HEAD`). New: `gradiance_host/panels.rs`; hooks in
`panel_runtime/production.rs`, `viewport.rs`; `gradiance-lisp` (steel-core 0.8.3) added as a path dep (+~490 lock lines, no existing crate bumped).

| feature | how |
|---|---|
| Frame tree (frames -> layers -> bodies, nested frames under bodies, joints, springs, linkage; `#:by macro:four-bar` notes) | replaces the Browser panel body while Physics is active (`Product::Browser` arm; title "Scene") |
| Properties inspector (name/plane/layer/band/shape/density, live pose, velocity, mass, all props with origin, defaults; density/friction/motion edits and Delete go through ops) | reuses the `DrawingInspector` right-hand panel slot (visible/available while Physics is active) |
| Lisp console, printed document tab, journal tab | reuses the `History` bottom-row slot ("Lisp console"; resize it with `engine.execute panel.resize`, it opens thin). Steel on the UI thread; a form that fails with FreeIdentifier is retried as plain op forms so `#:plane xy` (bare names) works |
| Click picking + highlight | `viewport::viewport_input` hook; ray (SolidCraft mm/z-up -> Gradiance) vs each body's convex face planes; selection synced with the tree, yellow outline |
| Joint markers follow | each joint's anchor is stored in its `b` body's local frame at compile time and mapped through the live body pose |
| Motion trace of the selected body | polyline of the body origin per sim step (toggle "Trace") |
| Place body | ribbon toggle; ray vs the active frame (plane or sphere), snaps 5 mm, one op |

Launch automation for screenshots: `GRADIANCE_SELECT=<node name>`, `GRADIANCE_LISP='<forms>'`, `GRADIANCE_TRACE=1`.
The "Four-bar" demo is now a body-built mechanism authored by a Lisp macro (the old skeleton fixture drew nothing in the sim).
Build hazard: `-j2` was OOM-killed on `solidcraft-engine`; use `-j1` (cold ~30 min, incremental ui-egui ~13 min).
