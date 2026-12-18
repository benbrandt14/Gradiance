//! Engine: the full registry (edit + query ops), `check`, receipts and
//! fixture scenes. Every surface (Lisp, MCP, CLI, UI) goes through `registry()`.

pub mod fixtures;
pub mod material;
pub mod skeleton;

use gradiance_doc::analysis;
use gradiance_doc::defaults::{assumptions, resolve};
use gradiance_doc::model::{Document, NodeId, Origin, as_number, refv, v2};
use gradiance_doc::ops::{OpCtx, OpError, OpKind, Registry, core_registry};
use gradiance_doc::sexpr::Sexp;
use gradiance_kinematics::mech::{self, recognize_four_bar, transmission_range};
use gradiance_kinematics::synth::{self, Atlas, Family};
use gradiance_sim::{PlanarMode, Sim};
use serde_json::{Value as Json, json};
use std::sync::{Arc, OnceLock};

pub const RAPIER: &str = "0.36.1";

/// The reply envelope (DR-19): every answer names its evaluator, the
/// assumptions it leaned on and where it came from.
pub fn envelope(doc: &Document, evaluator: &str, result: Json, extra: Json) -> Json {
    let (_, goods) = analysis::effective(doc);
    let mut e = json!({
        "evaluator": evaluator,
        "result": result,
        "assumed": assumptions(doc),
        "nogoods": goods,
        "provenance": {"scene_hash": doc.hash(), "rapier": if evaluator == "live" { RAPIER } else { "-" }, "determinism": "local"},
    });
    if let (Some(o), Some(x)) = (e.as_object_mut(), extra.as_object()) {
        for (k, v) in x {
            o.insert(k.clone(), v.clone());
        }
    }
    e
}

/// K (the skeleton lowering) knows nothing of frame dynamics: it lowers every
/// frame as fixed at its authored pose. Say so when a scene has dynamic ones.
pub fn frame_dynamics_warning(doc: &Document) -> Option<String> {
    let dyn_n = doc.of_kind("plane").filter(|p| p.get("motion").and_then(|s| s.as_sym()) == Some("dynamic") || p.get("joint").and_then(|s| s.as_sym()) == Some("hinge")).count();
    (dyn_n > 0).then(|| format!("{dyn_n} dynamic frame(s): the kinematic rung (K) lowers frames as fixed at their authored pose and ignores frame motion; only L (rollout) simulates them"))
}

pub fn check(doc: &Document) -> Json {
    let lo = skeleton::lower(doc);
    let mut free = lo.sys.clone();
    free.cons.retain(|(c, _)| !matches!(c, gradiance_kinematics::solve::Con::Crank { .. } | gradiance_kinematics::solve::Con::Pull { .. }));
    let m_free = free.mobility();
    let m = lo.sys.mobility();
    let mut warnings: Vec<String> = vec![];
    let residual = lo.sys.residual();
    if residual > 1e-6 {
        warnings.push(format!("authored pose does not close the loops (residual {residual:.2e}); play solves it first"));
    }
    if m.dof < 0 {
        warnings.push("over-constrained: more independent rows than unknowns".into());
    }
    if m.redundant > 0 {
        warnings.push(format!("{} redundant constraint row(s) — consistent now, may lock under perturbation", m.redundant));
    }
    let fb = recognize_four_bar(&lo.sys).map(|fb| {
        let t = mech::trace(&lo.sys, fb.b, 120);
        let tr = transmission_range(&fb, &t.frames);
        json!({"lengths": fb.lens, "grashof": fb.class, "margin": fb.margin, "transmission_deg": tr, "full_cycle": t.full_cycle})
    });
    let sim = Sim::compile(doc, PlanarMode::Auto);
    warnings.extend(sim.warnings.clone());
    warnings.extend(frame_dynamics_warning(doc));
    json!({
        "mobility": {"free": m_free.dof, "driven": m.dof, "unknowns": m.unknowns, "rows": m.rows, "rank": m.rank, "redundant": m.redundant},
        "four_bar": fb,
        "bodies": sim.info.len(),
        "released": sim.info.values().filter(|i| !i.planar).map(|i| i.node).collect::<Vec<_>>(),
        "warnings": warnings,
    })
}

fn atlas() -> &'static Atlas {
    static A: OnceLock<Atlas> = OnceLock::new();
    A.get_or_init(|| synth::build_atlas(1500, 7))
}

fn pts_arg(s: &Sexp) -> Vec<[f64; 2]> {
    s.as_list()
        .map(|l| {
            l.iter()
                .filter_map(|p| {
                    let q = p.as_list()?;
                    let off = usize::from(q.first().and_then(Sexp::as_sym) == Some("v"));
                    Some([as_number(q.get(off)?)?, as_number(q.get(off + 1)?)?])
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The point a trace follows: a skeleton point or a body's centre.
fn trace_point(c: &OpCtx) -> Result<(skeleton::Lowered, usize), OpError> {
    let id = c.pos_node(0)?;
    let lo = skeleton::lower(c.doc);
    let i = *lo.index.get(&id).ok_or_else(|| c.err("not a point or body"))?;
    Ok((lo, i))
}

pub fn registry() -> Arc<Registry> {
    let mut r = core_registry();
    r.add("check", OpKind::Query, "(check)", "DOF, mobility, loops, recognized mechanisms, nogoods, assumed defaults, warnings.", |c| Ok(envelope(c.doc, "kinematic+geometry", check(c.doc), json!({}))));
    r.add("material", OpKind::Query, "(material #:query k|rollout #:duration s)", "Which assumed defaults/inferences actually move the answer: perturb each (numbers +-10 %, enums to the alternative) and keep those changing the headline (K: trace > 1 mm, Grashof class, mobility; rollout: final position > 1 mm).", |c| {
        let secs = c.args.kw_num("duration").unwrap_or(2.0);
        let rollout = c.args.kw.get("query").and_then(|q| q.as_sym()) == Some("rollout");
        let head: Box<dyn Fn(&Document) -> material::Head> = if rollout { Box::new(move |d| material::headline_l(d, secs)) } else { Box::new(material::headline_k) };
        let rep = material::material_assumptions(c.doc, &*head);
        Ok(envelope(c.doc, if rollout { "live" } else { "kinematic" }, json!({"all": rep.all, "material": rep.material, "immaterial": rep.immaterial, "unchecked": rep.unchecked, "evals": rep.evals, "ms": rep.ms, "items": rep.items.iter().map(material::Material::to_json).collect::<Vec<_>>()}), json!({})))
    });
    r.add("trace", OpKind::Query, "(trace point #:samples n)", "Path of a point over one driver cycle (K rung).", |c| {
        let (lo, i) = trace_point(c)?;
        let n = c.args.kw_num("samples").unwrap_or(120.0) as usize;
        let t0 = std::time::Instant::now();
        let t = mech::trace(&lo.sys, i, n);
        let r = json!({"points": t.pts, "dead_points_rad": t.dead, "full_cycle": t.full_cycle, "branch_jumps": t.jumps, "branch_flips": t.branch_flips, "ms": t0.elapsed().as_secs_f64()*1e3});
        let mut warn = vec![];
        if !t.jumps.is_empty() {
            warn.push(format!("possible branch jump at samples {:?}", t.jumps));
        }
        if !t.branch_flips.is_empty() {
            warn.push(format!("assembly branch flip at samples {:?} (Grashof change point / singular configuration): the curve continues on the other branch", t.branch_flips));
        }
        if c.args.kw_num("material").is_some_and(|m| m != 0.0) {
            return Ok(material::envelope_material(c.doc, "kinematic", r, json!({"warnings": warn}), &material::headline_k));
        }
        Ok(envelope(c.doc, "kinematic", r, json!({"warnings": warn})))
    });
    r.add("grashof", OpKind::Query, "(grashof)", "Grashof class and transmission-angle range of the recognized four-bar.", |c| {
        let lo = skeleton::lower(c.doc);
        let fb = recognize_four_bar(&lo.sys).ok_or_else(|| c.err("no four-bar recognized"))?;
        let t = mech::trace(&lo.sys, fb.b, 120);
        Ok(envelope(c.doc, "kinematic", json!({"class": fb.class, "margin": fb.margin, "lengths": fb.lens, "transmission_deg": transmission_range(&fb, &t.frames)}), json!({})))
    });
    r.add("range-of-motion", OpKind::Query, "(range-of-motion)", "How far the driver turns before the mechanism locks (K rung).", |c| {
        let lo = skeleton::lower(c.doc);
        let ci = mech::crank_of(&lo.sys).ok_or_else(|| c.err("no driver"))?;
        let t = mech::trace(&lo.sys, 0, 360);
        let th0 = mech::measured_theta(&lo.sys, ci);
        let (lo_, hi_) = t.theta.iter().fold((th0, th0), |(a, b), x| (a.min(*x), b.max(*x)));
        Ok(envelope(c.doc, "kinematic", json!({"full_turn": t.full_cycle, "min_rad": lo_, "max_rad": hi_, "locks_at_rad": t.dead}), json!({})))
    });
    r.add("rollout", OpKind::Query, "(rollout #:duration s #:record (body ...) #:expect ((body axis #:max v #:tol t)))", "Run the live rung (Rapier) headless; summary + per-second state hashes.", |c| {
        let dur = c.args.kw_num("duration").unwrap_or(2.0);
        let rec: Vec<NodeId> = c.args.kw.get("record").and_then(|s| s.as_list().map(<[_]>::to_vec)).unwrap_or_default().iter().filter_map(|s| c.node(s).ok()).collect();
        let budget_ms = c.args.kw_num("budget-ms").unwrap_or(2000.0);
        let mut sim = Sim::compile(c.doc, PlanarMode::Auto);
        let steps = (dur / sim.world.integration_parameters.dt as f64).round() as u64;
        let t0 = std::time::Instant::now();
        let mut hashes = vec![];
        let mut series: Vec<(NodeId, Vec<[f64; 3]>)> = rec.iter().map(|id| (*id, vec![])).collect();
        let mut e0 = None;
        let mut emax = f64::MIN;
        let (mut emin, mut elast, mut dmax, mut tmax) = (f64::MAX, 0.0f64, 0.0f64, 0.0f64);
        let mut stopped = Json::Null;
        let per_s = (1.0 / sim.world.integration_parameters.dt as f64).round() as u64;
        for k in 0..steps {
            sim.step();
            let e = sim.energy();
            e0.get_or_insert(e);
            emax = emax.max(e);
            emin = emin.min(e);
            elast = e;
            if k % 4 == 0 {
                let (d, t) = sim.planar_drift();
                dmax = dmax.max(d);
                tmax = tmax.max(t);
            }
            for (id, s) in &mut series {
                if let Some(p) = sim.point(*id, [0.0; 3]) {
                    s.push(p);
                }
            }
            if (k + 1) % per_s == 0 {
                hashes.push(sim.state_hash());
            }
            if t0.elapsed().as_secs_f64() * 1e3 > budget_ms {
                stopped = json!("budget");
                break;
            }
        }
        let summary: serde_json::Map<String, Json> = series
            .iter()
            .map(|(id, s)| {
                let name = c.doc.nodes.get(id).map(|n| n.name()).unwrap_or_default();
                let ax = |k: usize| {
                    let (lo, hi) = s.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[k]), b.max(p[k])));
                    json!({"min": lo, "max": hi})
                };
                (name, json!({"x": ax(0), "y": ax(1), "z": ax(2), "unit": "m"}))
            })
            .collect();
        let mut expect = vec![];
        if let Some(Sexp::List(items)) = c.args.kw.get("expect") {
            for it in items {
                let Some(l) = it.as_list() else { continue };
                let a = gradiance_doc::ops::Args::parse(l);
                let (Some(body), Some(axis)) = (a.pos.first().and_then(|s| c.node(s).ok()), a.pos.get(1).and_then(Sexp::as_sym)) else { continue };
                let k = match axis { "x" => 0, "y" => 1, _ => 2 };
                let s = series.iter().find(|(id, _)| *id == body).map(|x| &x.1);
                let actual = s.map(|s| s.iter().map(|p| p[k]).fold(f64::MIN, f64::max)).unwrap_or(f64::NAN);
                let want = a.kw_num("max").unwrap_or(0.0);
                let tol = a.kw_num("tol").unwrap_or(1e-3);
                expect.push(json!({"channel": format!("{}.{axis}.max", c.doc.nodes.get(&body).map(|n| n.name()).unwrap_or_default()), "expected": want, "actual": actual, "within_tol": (actual - want).abs() <= tol}));
            }
        }
        let mut warnings: Vec<String> = sim.warnings.clone();
        let nan = sim.world.bodies.iter().any(|(_, b)| !b.translation().is_finite());
        if nan {
            warnings.push("NaN/inf in body state".into());
        }
        let (drift, tilt) = sim.planar_drift();
        if drift > 1e-4 || tilt > 0.01 {
            warnings.push(format!("planar-drift {drift:.2e} m, tilt {tilt:.3} deg"));
        }
        let e0 = e0.unwrap_or(0.0);
        Ok(envelope(c.doc, "live", json!({"t_end": sim.t(), "steps": sim.steps, "summary": summary, "energy": {"start": e0, "max": emax, "min": emin, "end": elast}, "planar_drift_max_m": dmax, "tilt_max_deg": tmax, "group_bits": sim.group_bits, "hooked_colliders": sim.hooked, "wall_ms": t0.elapsed().as_secs_f64()*1e3, "series_len": series.first().map(|s| s.1.len())}), json!({
            "stopped_by": stopped, "expect": expect, "warnings": warnings,
            "provenance": {"scene_hash": c.doc.hash(), "rapier": RAPIER, "dt": sim.world.integration_parameters.dt, "seed": 0, "determinism": "local (no enhanced-determinism)", "state_hashes_per_s": hashes}})))
    });
    r.add("verify-trace", OpKind::Query, "(verify-trace body #:revs n)", "Compare a body's K trace with its L (Rapier) path: a fidelity diagnostic (DR-15).", |c| {
        let id = c.pos_node(0)?;
        let (lo, i) = trace_point(c)?;
        let kt = mech::trace(&lo.sys, i, 720);
        let mut opts = gradiance_sim::SimOpts::default();
        if let Some(m) = c.args.kw_num("multibody") {
            opts.multibody = m != 0.0;
        }
        let mut sim = Sim::compile_opts(c.doc, PlanarMode::Auto, opts);
        // S-12 measurement knobs: solver iterations, internal PGS iterations, step.
        if let Some(n) = c.args.kw_num("iters") {
            sim.world.integration_parameters.num_solver_iterations = n as usize;
        }
        if let Some(n) = c.args.kw_num("pgs") {
            sim.world.integration_parameters.num_internal_pgs_iterations = n as usize;
        }
        if let Some(h) = c.args.kw_num("hz") {
            sim.world.integration_parameters.dt = (1.0 / h) as f32;
        }
        let secs = c.args.kw_num("seconds").unwrap_or(2.0);
        let steps = (secs / sim.world.integration_parameters.dt as f64) as u64;
        let mut worst = 0.0f64;
        let mut path = vec![];
        for _ in 0..steps {
            sim.step();
            if let Some(mut p) = sim.point(id, [0.0; 3]) {
                // S-11: sim z is drawn z (bodies sit at their band's mid depth),
                // while K traces live in the plane (depth 0): compare in-plane.
                if let Some(info) = sim.info.get(&id).filter(|i| i.planar) {
                    let n = info.frame[3];
                    let off = (0..3).map(|k| (p[k] - info.frame[0][k]) * n[k]).sum::<f64>();
                    for k in 0..3 {
                        p[k] -= off * n[k];
                    }
                }
                let d = kt.pts.iter().map(|q| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()).fold(f64::MAX, f64::min);
                worst = worst.max(d);
                path.push(p);
            }
        }
        Ok(envelope(c.doc, "kinematic vs live", json!({"max_deviation_m": worst, "k_samples": kt.pts.len(), "l_samples": path.len(), "k_full_cycle": kt.full_cycle}), json!({"warnings": frame_dynamics_warning(c.doc).into_iter().collect::<Vec<_>>()})))
    });
    r.add("synthesize", OpKind::Query, "(synthesize #:target ((x y) ...) #:top 8)", "Ranked linkage candidates across families whose coupler curve fits the target (atlas + refinement).", |c| {
        let target = c.args.kw.get("target").map(pts_arg).unwrap_or_default();
        if target.len() < 4 {
            return Err(c.err("needs #:target with at least 4 points"));
        }
        let top = c.args.kw_num("top").unwrap_or(8.0) as usize;
        let t0 = std::time::Instant::now();
        let a = atlas();
        let t1 = std::time::Instant::now();
        let cands = synth::synthesize(a, &target, top, 150);
        let r = json!({"candidates": cands.iter().map(|k| json!({"family": k.family.name(), "err": k.err, "params": k.params, "align": k.align, "pivots": k.pivots, "curve": k.curve})).collect::<Vec<_>>(),
            "atlas_ms": t1.duration_since(t0).as_secs_f64()*1e3 + if t1.duration_since(t0).as_millis() > 0 { 0.0 } else { 0.0 }, "atlas_build_ms_once": a.build_ms, "synth_ms": t1.elapsed().as_secs_f64()*1e3});
        Ok(envelope(c.doc, "kinematic", r, json!({"warnings": ["err is RMS in normalised units; candidates use the open branch only"]})))
    });
    r.add("place-linkage", OpKind::Edit, "(place-linkage #:family four-bar #:params (..) #:align (scale rot tx ty) #:name s)", "Commit a synthesized candidate as a skeleton (points, bars, driver).", place_linkage);
    r.add("make-bodies", OpKind::Edit, "(make-bodies #:width w)", "Turn every bar into a capsule body with hinges at shared pins; crossing links go on alternating layers.", make_bodies);
    Arc::new(r)
}

fn place_linkage(c: &mut OpCtx) -> Result<Json, OpError> {
    let fam = match c.args.kw.get("family").and_then(Sexp::as_sym) {
        Some("slider-crank") => Family::SliderCrank,
        Some("geared-five-bar") => Family::GearedFiveBar,
        _ => Family::FourBar,
    };
    let p: Vec<f64> = c.args.kw.get("params").and_then(Sexp::as_list).map(|l| l.iter().filter_map(as_number).collect()).unwrap_or_default();
    let al: Vec<f64> = c.args.kw.get("align").and_then(Sexp::as_list).map(|l| l.iter().filter_map(as_number).collect()).unwrap_or_else(|| vec![1.0, 0.0, 0.0, 0.0]);
    let al = synth::Align { err: 0.0, scale: al[0], rot: al[1], trans: [al[2], al[3]] };
    let (piv, mov, tip) = synth::pose(fam, &p, 0.0).ok_or_else(|| c.err("infeasible at theta 0"))?;
    let by = c.origin.clone();
    let mut pt = |c: &mut OpCtx, q: [f64; 2], ground: bool| -> NodeId {
        let q = al.apply(q);
        let mut props = vec![("at", v2(q[0], q[1])), ("plane", refv(1))];
        if ground {
            props.push(("ground", Sexp::sym("true")));
        }
        c.doc.add("point", props, by.clone())
    };
    let g1 = pt(c, piv[0], true);
    let a = pt(c, mov[0], false);
    let t = pt(c, tip, false);
    let mut bar = |c: &mut OpCtx, x: NodeId, y: NodeId| -> NodeId {
        let (px, py) = (c.doc.nodes[&x].v2("at").unwrap_or_default(), c.doc.nodes[&y].v2("at").unwrap_or_default());
        let len = ((px[0] - py[0]).powi(2) + (px[1] - py[1]).powi(2)).sqrt();
        c.doc.add("bar", vec![("a", refv(x)), ("b", refv(y)), ("length", Sexp::Num(len))], Origin::Optimizer)
    };
    let crank = bar(c, g1, a);
    match fam {
        Family::FourBar => {
            let b = pt(c, mov[1], false);
            let g2 = pt(c, piv[1], true);
            bar(c, a, b);
            bar(c, b, g2);
            bar(c, a, t);
            bar(c, b, t);
        }
        Family::SliderCrank => {
            let b = pt(c, mov[1], false);
            bar(c, a, b);
            bar(c, a, t);
            bar(c, b, t);
            let dir = al.apply([1.0, 0.0]);
            let o = al.apply([0.0, 0.0]);
            c.doc.add("slide", vec![("point", refv(b)), ("through", v2(o[0], o[1])), ("dir", v2(dir[0] - o[0], dir[1] - o[1]))], Origin::Optimizer);
        }
        Family::GearedFiveBar => {
            // SPIKE GAP: the gear coupling between the two cranks has no node
            // kind yet; the second crank is placed but left undriven (2 DOF).
            let a2 = pt(c, mov[1], false);
            let g2 = pt(c, piv[1], true);
            bar(c, a2, g2);
            bar(c, a, t);
            bar(c, a2, t);
        }
    }
    c.doc.add("driver", vec![("bar", refv(crank))], by);
    Ok(json!({"tracer": t, "family": fam.name()}))
}

fn make_bodies(c: &mut OpCtx) -> Result<Json, OpError> {
    let width = c.args.kw_num("width").unwrap_or(0.02);
    let layers: Vec<NodeId> = c.doc.of_kind("layer").map(|l| l.id).collect();
    let plane = c.doc.of_kind("plane").next().map(|p| p.id).unwrap_or(1);
    // Ensure two layers so crossing links alternate (adjacent slabs never collide).
    let back = if layers.len() >= 2 {
        layers[1]
    } else {
        c.doc.add("layer", vec![("name", Sexp::Str("back".into())), ("plane", refv(plane)), ("near", Sexp::Num(0.02)), ("far", Sexp::Num(0.04))], Origin::Tool("make-bodies".into()))
    };
    let front = layers[0];
    // FINDING: bodies must be built from the *solved* skeleton pose, not the
    // drawn one — a drawn pose need not close its loops, and stated bar
    // lengths win over drawn distances. Solve on K first, then write the
    // closed pose back to the points (a tool premise).
    let mut lo = skeleton::lower(c.doc);
    lo.sys.solve(60, 1e-12);
    for (id, &i) in &lo.index {
        if c.doc.nodes.get(id).is_some_and(|n| n.kind == "point") {
            let p = lo.sys.pts[i];
            let _ = c.doc.set(*id, "at", v2(p[0], p[1]), Origin::Tool("make-bodies-closed-pose".into()));
        }
    }
    let bars: Vec<_> = c.doc.of_kind("bar").cloned().collect();
    let mut made = vec![];
    let mut body_of_point: std::collections::BTreeMap<NodeId, Vec<NodeId>> = Default::default();
    for (k, b) in bars.iter().enumerate() {
        let (Some(pa), Some(pb)) = (b.refr("a"), b.refr("b")) else { continue };
        let (qa, qb) = (c.doc.nodes[&pa].v2("at").unwrap_or_default(), c.doc.nodes[&pb].v2("at").unwrap_or_default());
        let len = ((qa[0] - qb[0]).powi(2) + (qa[1] - qb[1]).powi(2)).sqrt();
        let ang = (qb[1] - qa[1]).atan2(qb[0] - qa[0]);
        let mid = [(qa[0] + qb[0]) / 2.0, (qa[1] + qb[1]) / 2.0];
        let layer = if k % 2 == 0 { front } else { back };
        let id = c.doc.add("body", vec![
            ("layer", refv(layer)),
            ("shape", Sexp::List(vec![Sexp::sym("capsule"), Sexp::Num(len), Sexp::Num(width / 2.0)])),
            ("at", v2(mid[0], mid[1])),
            ("angle", Sexp::Num(ang)),
            ("from", refv(b.id)),
        ], c.origin.clone());
        let _ = c.doc.set(id, "layer", refv(layer), Origin::Infer("alternate-crossing-links".into()));
        made.push(id);
        for p in [pa, pb] {
            body_of_point.entry(p).or_default().push(id);
        }
    }
    let driver_bar = c.doc.of_kind("driver").next().and_then(|d| d.refr("bar"));
    let speed = c.doc.of_kind("driver").next().and_then(|d| resolve(c.doc, d.id, "speed")).and_then(|(v, _)| as_number(&v));
    let mut joints = vec![];
    for (p, bodies) in &body_of_point {
        let pn = &c.doc.nodes[p];
        let at = pn.v2("at").unwrap_or_default();
        let ground = pn.flag("ground");
        if ground {
            for b in bodies {
                let from = c.doc.nodes[b].refr("from");
                let mut props = vec![("a", Sexp::sym("ground")), ("b", refv(*b)), ("at", v2(at[0], at[1]))];
                if from == driver_bar && let Some(w) = speed {
                    props.push(("motor", Sexp::Num(w)));
                }
                joints.push(c.doc.add("joint", props, Origin::Infer("pin-at-shared-point".into())));
            }
        } else {
            for w in bodies.windows(2) {
                joints.push(c.doc.add("joint", vec![("a", refv(w[0])), ("b", refv(w[1])), ("at", v2(at[0], at[1]))], Origin::Infer("pin-at-shared-point".into())));
            }
        }
    }
    let _ = plane;
    Ok(json!({"bodies": made, "joints": joints}))
}
