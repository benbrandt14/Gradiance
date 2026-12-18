# Spike 1 review report

The illustrated version, with screenshots and charts, is the private review page
"Gradiance rewrite spike review" (claude.ai artifact). This file is the plain-text
summary for the repo. The data behind it is in `docs/report-data.md` (re-runs) and
the write-ups are in `docs/spikes/`.

## Conclusion

The plan's core bet holds. Construction frames are dynamic Rapier bodies in one 3D
world, which gives cross-frame contact, implicit cross-frame springs and correct
frame inertia natively. Depth layers as collision groups cost nothing. The spike now
runs as a **Physics workspace inside SolidCraft**, with SolidCraft's full chrome, a
scene tree, an inspector, picking and a Steel console. Open items: stiff tilted
frames (soft for now, by owner decision), Steel sandboxing and allocation caps,
document hosting (sidecar vs embedded), and the unbuilt DR-12 and DR-20.

## Headline numbers

| metric | value | target |
|---|---|---|
| K vs L four-bar deviation (multibody) | 0.27 mm | 0.5 mm |
| 2,000 jointed bodies, ms/step @120 Hz | 1.9–2.3 (after the 8-link multibody cap) | 8.3 for 2 steps/frame |
| collision groups vs no filter vs hook, 2,000 bodies | 11.9 / 11.6 / 18.7 ms | groups ~ none |
| implicit spring energy error, 60 / 120 / 240 Hz | 3.6 / 0.88 / 0.22 % | bounded |
| branch flips over the crank sweep | 0 silent, 42 flagged, 1 false positive | 0 silent |
| plan items: pass / pass with plan change / not built | 4 / 19 / 2 | — |

## SolidCraft host (`solidcraft-host/`)

- **Step 1:** a Physics workspace with its own Session and Sim, drawn in SolidCraft's
  viewport (lit true-depth solids, frames, joints, springs, a world-anchored grid
  clipped at face edges), plus demos and play controls.
- **Step 2:**
  - A scene tree in the Browser slot.
  - An inspector in the Properties slot, showing origins, defaults and live state;
    its edits apply as ops.
  - Click-picking, synced with the tree.
  - A Steel console, the document as Lisp, and run history in the bottom dock.
  - Joint markers that follow live poses.
  - Motion trace.
  - A Place body tool (not exercised).
- **Forced decisions:**
  - **Sidecar document.** Gradiance keeps its own undo and save, separate from the
    CAD document.
  - **Panels.** SolidCraft panels are a closed `Product` enum, so a proper layout
    needs 3 new products upstream.
  - **Bare names in Steel.** `#:plane xy` is an unbound identifier, so the console
    falls back to op forms.
  - **Edits reset the sim.** Each edit recompiles the simulation and resets it to
    t = 0.
  - **Sim thread.** The sim runs on the UI thread.
- **Cost:**
  - `solidcraft-engine` needs about 9 GB of RAM, so build with `-j1`.
  - A cold build takes about 28 min and an incremental ui-egui rebuild about 13 min.
  - The debug binary is 1.7 GB.
  - The patch is 3,019 lines, applied against `fd0647f8`.

## Questions for the next plan iteration

1. Document hosting: sidecar or embedded in the SolidCraft document?
2. Stiff tilted frames: stay soft, build a cross-frame contact layer (M4), or fork
   Rapier's locked axes?
3. Skeleton vs bodies: is the skeleton a sketch or a realisation? Today both lower
   into K.
4. Materiality: run it on demand only? It takes 4.2 s for body traces.
5. Toolchain: adopt SolidCraft's pin (1.99.1) and workspace, or harvest `ui-kit`
   alone?
6. Units: should the document stay SI, with mm only in display?
7. K vs L metric: add stroke/phase checks; is 0.5 mm the band only with multibody?
8. Steel safety: an allowlist engine with allocation caps, or out-of-process scripts?
9. Small parts: substepping by default, or a per-scene setting?
10. Simulation thread: move the sim off the UI thread and publish snapshots
    (0.5 ms at 50k bodies)?
