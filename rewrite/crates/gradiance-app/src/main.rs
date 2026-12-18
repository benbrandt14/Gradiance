//! The spike's window. Deliberately plain egui 0.37 (eframe), NOT the
//! harvested SolidCraft `ui-kit` — see SPIKE.md § UI for why and what the
//! harvest build measured. Everything here goes through the one registry:
//! every tool gesture is a `Session::run` of ops, journaled as Lisp.

mod view3d;
use egui::{Color32, Key, Pos2, Sense, Stroke, Vec2, vec2};
use gradiance_doc::analysis::{self, Frame, V3, plane_frame};
use view3d::*;
use gradiance_doc::defaults::{RULES, resolve};
use gradiance_doc::model::{NodeId, Origin, as_number, node_sexp};
use gradiance_doc::sexpr::{Sexp, read_all};
use gradiance_doc::{Document, Session};
use gradiance_engine::skeleton::{Lowered, lower};
use gradiance_engine::{fixtures, registry};
use gradiance_kinematics::mech::{self, Trace};
use gradiance_kinematics::solve::{Con, Tag};
use gradiance_lisp::Lisp;
use gradiance_sim::{PlanarMode, Sim};
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tool {
    Select,
    Linkage,
    Driver,
    Trace,
    Body,
    Pin,
    Target,
    Frame,
    Spring,
}

impl Tool {
    const ALL: [(Tool, &'static str, Key, &'static str); 9] = [
        (Tool::Select, "Select / drag", Key::V, "V  drag a pin: least-motion kinematic move (pose only)"),
        (Tool::Linkage, "Linkage", Key::P, "P  click-to-click bars; Shift-click = ground pin; Esc ends the chain"),
        (Tool::Driver, "Drive", Key::D, "D  click a bar with a ground end: it becomes the crank"),
        (Tool::Trace, "Trace", Key::T, "T  click a pin to trace its full-cycle path"),
        (Tool::Body, "Box body", Key::B, "B  drag a rectangle on the active layer"),
        (Tool::Pin, "Pin", Key::J, "J  click on an overlap: pins the top body to the one behind it, or to ground"),
        (Tool::Target, "Target curve", Key::C, "C  draw a closed curve; Synthesize ranks linkages that trace it"),
        (Tool::Frame, "Frame", Key::F, "F  click a body or empty space: child frame. plain = parallel, Shift = perpendicular, Alt = facing the view"),
        (Tool::Spring, "Spring", Key::S, "S  click body A then body B (any frames): spring with rest = current distance"),
    ];
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Proj {
    Xy,
    Xz,
    Zy,
    Iso,
}

struct App {
    sess: Session,
    lisp: Lisp,
    tool: Tool,
    sel: Option<NodeId>,
    kin: Lowered,
    kin_hash: String,
    sim: Option<Sim>,
    playing: bool,
    traced: BTreeSet<NodeId>,
    traces: BTreeMap<NodeId, Trace>,
    check: Json,
    centre: Vec2,
    scale: f32,
    proj: Proj,
    link_from: Option<NodeId>,
    drag: Option<usize>,
    drag_start: Option<Pos2>,
    console: String,
    log: Vec<(String, bool)>,
    show_text: bool,
    stroke: Vec<[f64; 2]>,
    cands: Vec<Json>,
    cand_i: usize,
    status: String,
    frames: u64,
    screenshot: Option<String>,
    active: Option<NodeId>,
    yaw: f64,
    pitch: f64,
    need_fit: bool,
    pick: Vec<(NodeId, Vec<Pos2>, f64)>,
    centres: BTreeMap<NodeId, V3>,
    bframes: BTreeMap<NodeId, Frame>,
    spring_from: Option<NodeId>,
    drag_uv: Option<[f64; 2]>,
    focus: Option<(String, f32)>,
}

struct FrameView {
    id: NodeId,
    name: String,
    fr: Frame,
    sphere: Option<f64>,
    ext: [f64; 4],
    hue: Color32,
}

struct SolidView {
    id: NodeId,
    solid: Solid,
    hue: Color32,
    released: bool,
    name: String,
}

const FRAME_HUES: [Color32; 5] = [Color32::from_rgb(110, 170, 230), Color32::from_rgb(230, 160, 90), Color32::from_rgb(140, 210, 140), Color32::from_rgb(210, 130, 200), Color32::from_rgb(220, 210, 110)];

fn json_num(v: &Json) -> f64 {
    v.as_f64().unwrap_or(f64::NAN)
}

impl App {
    fn new(demo: Option<&str>, screenshot: Option<String>) -> App {
        let reg = registry();
        let mut sess = Session::new(reg.clone());
        let mut traced = BTreeSet::new();
        if let Some(d) = demo {
            let src = match d {
                "two-plane" => fixtures::TWO_PLANE,
                "pendulum" => fixtures::PENDULUM,
                "nested" => fixtures::NESTED,
                "cross" => fixtures::CROSS,
                "globe" => fixtures::GLOBE,
                _ => fixtures::FOUR_BAR,
            };
            let _ = fixtures::run_forms(&mut sess, Origin::User, src);
            if let Some(p) = sess.doc.find("P") {
                traced.insert(p);
            }
        }
        let mut a = App {
            lisp: Lisp::new(reg),
            sess,
            tool: Tool::Linkage,
            sel: None,
            kin: Lowered::default(),
            kin_hash: String::new(),
            sim: None,
            playing: false,
            traced,
            traces: BTreeMap::new(),
            check: Json::Null,
            centre: vec2(0.2, 0.1),
            scale: 900.0,
            proj: Proj::Xy,
            link_from: None,
            drag: None,
            drag_start: None,
            console: String::new(),
            log: vec![("Lisp console: every verb is a registry op, e.g. (point 0.5 0 #:ground #t)  (check)  (g:trace 'P)".into(), true)],
            show_text: false,
            stroke: vec![],
            cands: vec![],
            cand_i: 0,
            status: String::new(),
            frames: 0,
            screenshot,
            active: None,
            yaw: 0.65,
            pitch: 0.45,
            need_fit: true,
            pick: vec![],
            centres: BTreeMap::new(),
            bframes: BTreeMap::new(),
            spring_from: None,
            drag_uv: None,
            focus: None,
        };
        a.refresh();
        a.active = if matches!(demo, Some("nested" | "cross" | "globe")) { a.sess.doc.of_kind("plane").last().map(|p| p.id) } else { a.sess.doc.of_kind("plane").next().map(|p| p.id) };
        a
    }

    /// Re-derive everything from the document when it changes (edit rate).
    fn refresh(&mut self) {
        let h = self.sess.doc.hash();
        if h == self.kin_hash {
            return;
        }
        self.kin_hash = h;
        self.kin = lower(&self.sess.doc);
        self.kin.sys.solve(60, 1e-12);
        self.check = self.sess.peek(Origin::Agent, "check", &[]).unwrap_or(Json::Null);
        self.sim = None;
        self.playing = false;
        self.retrace();
    }

    fn retrace(&mut self) {
        self.traces.clear();
        for id in &self.traced {
            if let Some(&i) = self.kin.index.get(id) {
                self.traces.insert(*id, mech::trace(&self.kin.sys, i, 240));
            }
        }
    }

    fn run(&mut self, origin: Origin, forms: &str) {
        let r = fixtures::run_forms(&mut self.sess, origin, forms);
        match r {
            Ok(()) => self.status = self.sess.journal.last().cloned().unwrap_or_default(),
            Err(e) => self.status = format!("error: {e}"),
        }
        self.refresh();
        if self.active.is_none_or(|a| !self.sess.doc.nodes.contains_key(&a)) {
            self.active = self.sess.doc.of_kind("plane").next().map(|p| p.id);
        }
    }

    // ---- view ----
    fn basis(&self) -> (V3, V3, V3) {
        match self.proj {
            Proj::Xy => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            Proj::Xz => ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
            Proj::Zy => ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
            Proj::Iso => {
                let (sy, cy, sp, cp) = (self.yaw.sin(), self.yaw.cos(), self.pitch.sin(), self.pitch.cos());
                let tv = [cp * sy, sp, cp * cy];
                let right = [cy, 0.0, -sy];
                (right, cross(tv, right), tv)
            }
        }
    }
    fn w2s(&self, rect: egui::Rect, p: V3) -> Pos2 {
        let (r, u, _) = self.basis();
        rect.center() + vec2((dot(p, r) as f32 - self.centre.x) * self.scale, -(dot(p, u) as f32 - self.centre.y) * self.scale)
    }
    fn ray(&self, rect: egui::Rect, s: Pos2) -> (V3, V3) {
        let (r, u, tv) = self.basis();
        let d = s - rect.center();
        let (sx, sy) = ((d.x / self.scale + self.centre.x) as f64, (-d.y / self.scale + self.centre.y) as f64);
        (add(add(mul(r, sx), mul(u, sy)), mul(tv, 50.0)), mul(tv, -1.0))
    }
    fn frame_now(&self, doc: &Document, p: NodeId) -> Frame {
        if let Some(pose) = self.sim.as_ref().and_then(|s| s.frame_pose(p)) {
            let q = [pose.rotation.x as f64, pose.rotation.y as f64, pose.rotation.z as f64, pose.rotation.w as f64];
            return Frame { o: [pose.translation.x as f64, pose.translation.y as f64, pose.translation.z as f64], x: quat_rot(q, [1.0, 0.0, 0.0]), y: quat_rot(q, [0.0, 1.0, 0.0]), n: quat_rot(q, [0.0, 0.0, 1.0]) };
        }
        plane_frame(doc, p)
    }
    fn sphere_radius(doc: &Document, p: NodeId) -> Option<f64> {
        let n = doc.nodes.get(&p)?;
        if n.get("shape").and_then(Sexp::as_sym) == Some("sphere") { n.num("radius") } else { None }
    }
    /// Mouse ray against the active frame: planar (u, v, world) or sphere (lon, lat, world).
    fn active_hit(&self, rect: egui::Rect, s: Pos2) -> Option<(Frame, bool, f64, f64, V3)> {
        let doc = &self.sess.doc;
        let pid = self.active?;
        let fr = self.frame_now(doc, pid);
        let (ro, rd) = self.ray(rect, s);
        if let Some(r) = Self::sphere_radius(doc, pid) {
            let oc = sub(ro, fr.o);
            let (b, c) = (dot(oc, rd), dot(oc, oc) - r * r);
            let disc = b * b - c;
            if disc < 0.0 {
                return None;
            }
            let p = add(ro, mul(rd, -b - disc.sqrt()));
            let d = sub(p, fr.o);
            let l = [dot(d, fr.x), dot(d, fr.y), dot(d, fr.n)];
            return Some((fr, true, l[1].atan2(l[0]), (l[2] / r).clamp(-1.0, 1.0).asin(), p));
        }
        let den = dot(rd, fr.n);
        if den.abs() < 1e-6 {
            return None;
        }
        let p = add(ro, mul(rd, dot(sub(fr.o, ro), fr.n) / den));
        let d = sub(p, fr.o);
        Some((fr, false, dot(d, fr.x), dot(d, fr.y), p))
    }
    fn pick_bodies(&self, s: Pos2) -> Vec<NodeId> {
        let mut h: Vec<(f64, NodeId)> = self.pick.iter().filter(|p| in_convex(&p.1, s)).map(|p| (p.2, p.0)).collect();
        h.sort_by(|a, b| b.0.total_cmp(&a.0));
        h.into_iter().map(|x| x.1).collect()
    }
    fn s2w(&self, rect: egui::Rect, s: Pos2) -> [f64; 2] {
        let d = s - rect.center();
        [(d.x / self.scale + self.centre.x) as f64, (-d.y / self.scale + self.centre.y) as f64]
    }

    fn rung(&self) -> &'static str {
        if self.sess.doc.of_kind("body").next().is_some() { "L  live (Rapier)" } else { "K  kinematic" }
    }

    fn point_nodes(&self) -> Vec<(NodeId, usize)> {
        self.kin.index.iter().filter(|(id, _)| self.sess.doc.nodes.get(id).is_some_and(|n| n.kind == "point")).map(|(a, b)| (*a, *b)).collect()
    }

    fn pick_point(&self, rect: egui::Rect, s: Pos2) -> Option<(NodeId, usize)> {
        self.point_nodes().into_iter().map(|(id, i)| (id, i, self.w2s(rect, self.kin.sys.pts[i]).distance(s))).filter(|x| x.2 < 12.0).min_by(|a, b| a.2.total_cmp(&b.2)).map(|x| (x.0, x.1))
    }

    fn pick_bar(&self, rect: egui::Rect, s: Pos2) -> Option<NodeId> {
        let mut best = None;
        for b in self.sess.doc.of_kind("bar") {
            let (Some(&a), Some(&c)) = (b.refr("a").and_then(|x| self.kin.index.get(&x)), b.refr("b").and_then(|x| self.kin.index.get(&x))) else { continue };
            let (p, q) = (self.w2s(rect, self.kin.sys.pts[a]), self.w2s(rect, self.kin.sys.pts[c]));
            let t = ((s - p).dot(q - p) / (q - p).length_sq().max(1e-6)).clamp(0.0, 1.0);
            let d = (p + (q - p) * t).distance(s);
            if d < 8.0 && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((b.id, d));
            }
        }
        best.map(|b| b.0)
    }

    /// Bodies under a plane-local point, front (smallest near) first.
    fn bodies_at(&self, w: [f64; 2]) -> Vec<NodeId> {
        let mut hits: Vec<(f64, NodeId)> = vec![];
        for b in self.sess.doc.of_kind("body") {
            let at = b.v2("at").unwrap_or_default();
            let ang = b.num("angle").unwrap_or(0.0);
            let sh = b.get("shape").and_then(Sexp::as_list).map(<[_]>::to_vec).unwrap_or_default();
            let n = |i: usize| sh.get(i).and_then(as_number).unwrap_or(0.1);
            let (dx, dy) = (w[0] - at[0], w[1] - at[1]);
            let (lx, ly) = (dx * ang.cos() + dy * ang.sin(), -dx * ang.sin() + dy * ang.cos());
            let inside = match sh.first().and_then(Sexp::as_sym) {
                Some("circle") => lx.hypot(ly) <= n(1),
                Some("capsule") => (lx.abs() <= n(1) / 2.0 && ly.abs() <= n(2)) || (lx.abs() - n(1) / 2.0).hypot(ly) <= n(2),
                _ => lx.abs() <= n(1) / 2.0 && ly.abs() <= n(2) / 2.0,
            };
            if inside {
                let near = analysis::body_band(&self.sess.doc, b.id).map(|x| x.1).unwrap_or(0.0);
                hits.push((near, b.id));
            }
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        hits.into_iter().map(|h| h.1).collect()
    }

    fn step(&mut self, dt: f64) {
        if !self.playing {
            return;
        }
        if self.sess.doc.of_kind("body").next().is_some() {
            let sim = self.sim.get_or_insert_with(|| Sim::compile(&self.sess.doc, PlanarMode::Auto));
            let n = (dt / sim.world.integration_parameters.dt as f64).round().max(1.0) as usize;
            for _ in 0..n.min(4) {
                sim.step();
            }
        } else {
            // K rung "play": every crank advances at its driver speed.
            let speed = self.sess.doc.of_kind("driver").next().and_then(|d| resolve(&self.sess.doc, d.id, "speed")).and_then(|(v, _)| as_number(&v)).unwrap_or(std::f64::consts::TAU);
            let mut s = self.kin.sys.clone();
            for k in 0..s.cons.len() {
                if let Con::Crank { theta, .. } = &mut s.cons[k].0 {
                    *theta += speed * dt;
                }
            }
            if s.solve(30, 1e-9).converged {
                self.kin.sys = s;
            } else {
                self.status = "dead point: the driver cannot turn further (K rung)".into();
                self.playing = false;
            }
        }
    }

    fn keep_pose(&mut self) {
        let mut forms = String::new();
        for (id, i) in self.point_nodes() {
            let p = self.kin.sys.pts[i];
            forms.push_str(&format!("(move-point {id} {} {})\n", p[0], p[1]));
        }
        self.run(Origin::User, &forms);
    }

    fn synthesize(&mut self, target: Vec<[f64; 2]>) {
        let pts = Sexp::List(target.iter().map(|p| Sexp::List(vec![Sexp::Num(p[0]), Sexp::Num(p[1])])).collect());
        match self.sess.peek(Origin::User, "synthesize", &[Sexp::sym("#:target"), pts, Sexp::sym("#:top"), Sexp::Num(8.0)]) {
            Ok(r) => {
                self.cands = r["result"]["candidates"].as_array().cloned().unwrap_or_default();
                self.cand_i = 0;
                self.status = format!("{} candidates in {:.0} ms (atlas built once: {:.0} ms). Tab cycles, Enter commits, Esc drops.", self.cands.len(), json_num(&r["result"]["synth_ms"]), json_num(&r["result"]["atlas_build_ms_once"]));
            }
            Err(e) => self.status = format!("synthesize: {e}"),
        }
    }

    fn commit_candidate(&mut self) {
        let Some(c) = self.cands.get(self.cand_i).cloned() else { return };
        let params: Vec<String> = c["params"].as_array().map(|a| a.iter().map(|x| x.to_string()).collect()).unwrap_or_default();
        let al = &c["align"];
        let form = format!("(place-linkage #:family {} #:params ({}) #:align ({} {} {} {}))", c["family"].as_str().unwrap_or("four-bar"), params.join(" "), al["scale"], al["rot"], al["trans"][0], al["trans"][1]);
        self.run(Origin::User, &form);
        self.cands.clear();
        if let Some(t) = self.sess.doc.nodes.values().filter(|n| n.kind == "point" && !n.flag("ground")).map(|n| n.id).max() {
            self.traced.insert(t);
            self.retrace();
        }
    }

    // ---- panels ----
    fn inspector(&mut self, ui: &mut egui::Ui) {
        ui.heading("Inspector");
        let Some(id) = self.sel else {
            ui.label("Nothing selected. Click a pin, bar or body with V.");
            self.nogoods(ui);
            return;
        };
        let Some(n) = self.sess.doc.nodes.get(&id).cloned() else {
            self.sel = None;
            return;
        };
        ui.label(egui::RichText::new(format!("{} #{} — {}", n.kind, n.id, n.name())).strong());
        if n.kind == "plane" {
            let mut sets: Vec<String> = vec![];
            let sym = |k: &str, d: &'static str| n.get(k).and_then(Sexp::as_sym).unwrap_or(d).to_owned();
            ui.horizontal(|ui| {
                ui.label("motion");
                for m in ["fixed", "dynamic"] {
                    if ui.selectable_label(sym("motion", "fixed") == m, m).clicked() {
                        sets.push(format!("(set {id} motion {m})"));
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label("joint ");
                for m in ["fixed", "hinge"] {
                    if ui.selectable_label(sym("joint", "fixed") == m, m).clicked() {
                        sets.push(format!("(set {id} joint {m})"));
                    }
                }
            });
            let (mut mass, mut spin) = (n.num("mass").unwrap_or(10.0), n.num("spin").unwrap_or(0.0));
            ui.horizontal(|ui| {
                ui.label("mass kg");
                if ui.add(egui::DragValue::new(&mut mass).speed(0.1).range(0.01..=1e4)).changed() {
                    sets.push(format!("(set {id} mass {mass:.4})"));
                }
                ui.label("spin rad/s");
                if ui.add(egui::DragValue::new(&mut spin).speed(0.05)).changed() {
                    sets.push(format!("(set {id} spin {spin:.4})"));
                }
            });
            if ui.button("make active frame").clicked() {
                self.active = Some(id);
            }
            if !sets.is_empty() {
                self.run(Origin::User, &sets.join(" "));
            }
            ui.separator();
        }
        let mut retract: Option<String> = None;
        egui::Grid::new("props").striped(true).show(ui, |ui| {
            for (k, p) in &n.props {
                ui.label(k);
                ui.monospace(p.v.to_string());
                ui.label(egui::RichText::new(p.by.glyph()).color(match p.by {
                    Origin::User => Color32::LIGHT_GREEN,
                    Origin::Infer(_) | Origin::Tool(_) => Color32::from_rgb(240, 190, 90),
                    _ => Color32::LIGHT_BLUE,
                }))
                .on_hover_text(p.by.to_sexp().to_string());
                if !matches!(k.as_str(), "a" | "b" | "plane" | "layer" | "bar" | "point") && ui.small_button("retract").on_hover_text("Drop this premise; the value falls back to its rule").clicked() {
                    retract = Some(k.clone());
                }
                ui.end_row();
            }
            for r in RULES.iter().filter(|r| r.kind == n.kind && !n.props.contains_key(r.key)) {
                if let Some((v, src)) = resolve(&self.sess.doc, id, r.key) {
                    ui.label(egui::RichText::new(r.key).italics());
                    ui.monospace(v.to_string());
                    ui.label(egui::RichText::new("default").color(Color32::GRAY)).on_hover_text(format!("{} — {}", src.label(), r.why));
                    ui.label("");
                    ui.end_row();
                }
            }
        });
        if let Some(k) = retract {
            self.run(Origin::User, &format!("(retract {id} {k})"));
        }
        ui.separator();
        ui.label("As a Lisp form (the canonical print):");
        ui.add(egui::TextEdit::multiline(&mut node_sexp(&n).to_string()).code_editor().desired_rows(3));
        if ui.button("Delete (and dependents)").clicked() {
            self.run(Origin::User, &format!("(delete {id})"));
            self.sel = None;
        }
        self.nogoods(ui);
    }

    fn nogoods(&self, ui: &mut egui::Ui) {
        let (_, goods) = analysis::effective(&self.sess.doc);
        if goods.is_empty() {
            return;
        }
        ui.separator();
        ui.heading("Conflicts (nogoods)");
        for g in goods {
            ui.label(egui::RichText::new(&g.why).color(Color32::from_rgb(240, 120, 90)));
            for p in &g.premises {
                ui.label(format!("  • {p}"));
            }
            ui.label(egui::RichText::new(format!("  -> {}", g.retraction)).italics());
        }
    }

    fn browser(&mut self, ui: &mut egui::Ui) {
        ui.heading("Scene");
        let doc = self.sess.doc.clone();
        let eff = analysis::effective(&doc).0;
        let mut pick = None;
        let mut act = None;
        let roots: Vec<NodeId> = doc.of_kind("plane").filter(|p| p.refr("parent").is_none_or(|q| !doc.nodes.contains_key(&q))).map(|p| p.id).collect();
        for r in roots {
            frame_tree(ui, &doc, &eff, r, self.sel, self.active, &mut pick, &mut act);
        }
        if act.is_some() {
            self.active = act;
        }
        egui::CollapsingHeader::new("joints").default_open(true).show(ui, |ui| {
            for j in doc.of_kind("joint") {
                let kind = resolve(&doc, j.id, "kind").map(|x| x.0.to_string()).unwrap_or_default();
                if ui.selectable_label(self.sel == Some(j.id), format!("{kind} {}", j.name())).clicked() {
                    pick = Some(j.id);
                }
            }
        });
        if pick.is_some() {
            self.sel = pick;
        }
        ui.separator();
        ui.heading("Load");
        for (name, src) in [("four-bar skeleton", fixtures::FOUR_BAR), ("two-plane crank-slider", fixtures::TWO_PLANE), ("pendulum", fixtures::PENDULUM), ("nested frames", fixtures::NESTED), ("cross-frame", fixtures::CROSS), ("globe", fixtures::GLOBE)] {
            if ui.button(name).clicked() {
                self.sess.replace(Document::new());
                self.traced.clear();
                self.run(Origin::User, src);
                if let Some(p) = self.sess.doc.find("P") {
                    self.traced.insert(p);
                    self.retrace();
                }
                self.active = if matches!(name, "nested frames" | "cross-frame" | "globe") { self.sess.doc.of_kind("plane").last().map(|p| p.id) } else { self.sess.doc.of_kind("plane").next().map(|p| p.id) };
                self.need_fit = true;
            }
        }
        if ui.button("Save scenes/scene.gx").clicked() {
            let _ = std::fs::create_dir_all("scenes");
            self.status = match std::fs::write("scenes/scene.gx", self.sess.doc.print()) {
                Ok(()) => "saved scenes/scene.gx".into(),
                Err(e) => e.to_string(),
            };
        }
        if ui.button("Open scenes/scene.gx").clicked() {
            match std::fs::read_to_string("scenes/scene.gx").map_err(|e| e.to_string()).and_then(|t| Document::read(&t).map_err(|e| e.to_string())) {
                Ok(d) => {
                    let _ = self.lisp.load_library(&d);
                    self.sess.replace(d);
                    self.refresh();
                }
                Err(e) => self.status = e,
            }
        }
    }

    fn console(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("λ");
            let r = ui.add(egui::TextEdit::singleline(&mut self.console).code_editor().desired_width(ui.available_width() - 260.0).hint_text("(bar 'A 'B)  (check)  (g:trace \"P\")  (synthesize #:target '((0 0) (1 0) (1 1)))"));
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let src = std::mem::take(&mut self.console);
                let out = self.lisp.eval(&mut self.sess, Origin::User, &src);
                self.log.push((format!("> {src}"), true));
                match out {
                    Ok(v) => self.log.push((v.chars().take(2000).collect(), true)),
                    Err(e) => self.log.push((e, false)),
                }
                self.refresh();
                r.request_focus();
            }
            ui.checkbox(&mut self.show_text, "scene as text");
            if ui.button("history as Lisp").clicked() {
                self.log.push(("; every committed run, oldest first — replaying these reproduces the scene".into(), true));
                for j in self.sess.journal.clone() {
                    self.log.push((j, true));
                }
            }
        });
        egui::ScrollArea::vertical().stick_to_bottom(true).max_height(110.0).show(ui, |ui| {
            for (l, ok) in &self.log {
                ui.label(egui::RichText::new(l).monospace().color(if *ok { Color32::LIGHT_GRAY } else { Color32::from_rgb(240, 120, 90) }));
            }
        });
    }

    /// Frames and body solids at their current pose (sim if running, else authored).
    fn scene_views(&self, doc: &Document, eff: &Document) -> (Vec<FrameView>, Vec<SolidView>) {
        let planes: Vec<NodeId> = doc.of_kind("plane").map(|p| p.id).collect();
        let mut solids = vec![];
        for b in doc.of_kind("body") {
            let Some(pid) = analysis::body_plane(doc, b.id) else { continue };
            let fr = self.frame_now(doc, pid);
            let radius = Self::sphere_radius(doc, pid);
            let layer = b.refr("layer").and_then(|l| doc.nodes.get(&l));
            let near = b.num("near").or_else(|| layer.and_then(|l| l.num("near"))).unwrap_or(0.0);
            let far = b.num("far").or_else(|| layer.and_then(|l| l.num("far"))).unwrap_or(0.02);
            let sh = b.get("shape").and_then(Sexp::as_list).map(<[_]>::to_vec).unwrap_or_default();
            let n = |i: usize| sh.get(i).and_then(as_number).unwrap_or(0.1);
            let kind = sh.first().and_then(Sexp::as_sym).unwrap_or("box").to_owned();
            let prof = profile(&kind, &n);
            let live = self.sim.as_ref().filter(|s| s.bodies.contains_key(&b.id)).and_then(|s| s.plane_pose(b.id));
            let (u, v, ang) = live.unwrap_or_else(|| {
                let ang = b.num("angle").unwrap_or(0.0);
                if let (Some(r), None) = (radius, b.v2("at"))
                    && let Some(w) = b.v3("world")
                {
                    let d = sub(w, fr.o);
                    let l = [dot(d, fr.x), dot(d, fr.y), dot(d, fr.n)];
                    let _ = r;
                    return (l[1].atan2(l[0]), (l[2] / dot(l, l).sqrt().max(1e-9)).clamp(-1.0, 1.0).asin(), ang);
                }
                let at = b.v2("at").unwrap_or_default();
                (at[0], at[1], ang)
            });
            let place = match radius {
                Some(r) => Place::Sphere(&fr, r),
                None => Place::Plane(&fr),
            };
            let solid = build(&place, u, v, ang, near, far, &prof);
            let pi = planes.iter().position(|p| *p == pid).unwrap_or(0);
            let released = eff.nodes.get(&b.id).and_then(|n| n.get("freedom")).and_then(Sexp::as_sym) == Some("free");
            solids.push(SolidView { id: b.id, solid, hue: FRAME_HUES[pi % FRAME_HUES.len()], released, name: b.name() });
        }
        let mut frames = vec![];
        for (pi, &pid) in planes.iter().enumerate() {
            let fr = self.frame_now(doc, pid);
            let mut ext = [-0.35f64, 0.35, -0.35, 0.35];
            for s in solids.iter().filter(|s| analysis::body_plane(doc, s.id) == Some(pid)) {
                for p in &s.solid.verts {
                    let d = sub(*p, fr.o);
                    let (uu, vv) = (dot(d, fr.x), dot(d, fr.y));
                    ext = [ext[0].min(uu - 0.12), ext[1].max(uu + 0.12), ext[2].min(vv - 0.12), ext[3].max(vv + 0.12)];
                }
            }
            frames.push(FrameView { id: pid, name: doc.nodes[&pid].name(), fr, sphere: Self::sphere_radius(doc, pid), ext, hue: FRAME_HUES[pi % FRAME_HUES.len()] });
        }
        (frames, solids)
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = resp.rect;
        painter.rect_filled(rect, 0.0, Color32::from_rgb(28, 30, 34));
        let alt = ui.input(|i| i.modifiers.alt);
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.scale = (self.scale * (1.0 + scroll * 0.002)).clamp(50.0, 20000.0);
            }
        }
        let orbit = self.proj == Proj::Iso && (resp.dragged_by(egui::PointerButton::Middle) || (alt && resp.dragged_by(egui::PointerButton::Primary)));
        if orbit {
            self.yaw -= resp.drag_delta().x as f64 * 0.01;
            self.pitch = (self.pitch + resp.drag_delta().y as f64 * 0.01).clamp(-1.5, 1.5);
        } else if resp.dragged_by(egui::PointerButton::Middle) || resp.dragged_by(egui::PointerButton::Secondary) {
            self.centre -= vec2(resp.drag_delta().x, -resp.drag_delta().y) / self.scale;
        }
        let doc = self.sess.doc.clone();
        let eff = analysis::effective(&doc).0;
        let (frames, mut solids) = self.scene_views(&doc, &eff);
        let (rt, up, tv) = self.basis();
        // Fit the view to everything (on load / projection change / Home).
        if self.need_fit {
            self.need_fit = false;
            let mut pts: Vec<V3> = solids.iter().flat_map(|s| s.solid.verts.iter().copied()).collect();
            for f in &frames {
                if let Some(r) = f.sphere {
                    for a in [f.fr.x, f.fr.y, f.fr.n] {
                        pts.push(add(f.fr.o, mul(a, r)));
                        pts.push(add(f.fr.o, mul(a, -r)));
                    }
                } else if f.ext != [-0.35, 0.35, -0.35, 0.35] || f.id == self.active.unwrap_or(0) {
                    for (u, v) in [(f.ext[0], f.ext[2]), (f.ext[1], f.ext[2]), (f.ext[1], f.ext[3]), (f.ext[0], f.ext[3])] {
                        pts.push(f.fr.world(u, v, 0.0));
                    }
                }
            }
            if !pts.is_empty() {
                let xs: Vec<f64> = pts.iter().map(|p| dot(*p, rt)).collect();
                let ys: Vec<f64> = pts.iter().map(|p| dot(*p, up)).collect();
                let (x0, x1) = (xs.iter().cloned().fold(f64::MAX, f64::min), xs.iter().cloned().fold(f64::MIN, f64::max));
                let (y0, y1) = (ys.iter().cloned().fold(f64::MAX, f64::min), ys.iter().cloned().fold(f64::MIN, f64::max));
                let (bw, bh) = ((x1 - x0).max(0.2) as f32, (y1 - y0).max(0.2) as f32);
                self.scale = (rect.width() / bw).min(rect.height() / bh).mul_add(0.8, 0.0).clamp(50.0, 20000.0);
                self.centre = vec2(((x0 + x1) / 2.0) as f32, ((y0 + y1) / 2.0) as f32);
            }
        }
        if let Some((name, zoom)) = self.focus.take()
            && let Some(sv) = solids.iter().find(|s| s.name == name)
        {
            self.scale = zoom;
            self.centre = vec2(dot(sv.solid.basis.o, rt) as f32, dot(sv.solid.basis.o, up) as f32);
        }
        let light = unit(add(add(mul(tv, 0.7), mul(up, 0.5)), mul(rt, 0.3)));
        let (minor, major) = grid_steps(self.scale);
        let (c0, sc) = (self.centre, self.scale);
        let sp = move |p: V3| rect.center() + vec2((dot(p, rt) as f32 - c0.x) * sc, -(dot(p, up) as f32 - c0.y) * sc);
        // Painter's order: frame quads and solids by centre depth, far to near.
        let mut order: Vec<(f64, bool, usize)> = vec![];
        for (i, f) in frames.iter().enumerate().filter(|(_, f)| f.sphere.is_none()) {
            order.push((dot(f.fr.world((f.ext[0] + f.ext[1]) / 2.0, (f.ext[2] + f.ext[3]) / 2.0, 0.0), tv), true, i));
        }
        for (i, s) in solids.iter().enumerate() {
            order.push((dot(s.solid.basis.o, tv), false, i));
        }
        for (i, f) in frames.iter().enumerate().filter(|(_, f)| f.sphere.is_some()) {
            order.push((dot(f.fr.o, tv) - 0.3 * f.sphere.unwrap_or(0.0), true, i));
        }
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, is_frame, i) in order {
            if frames.get(i).is_some_and(|f| f.sphere.is_some()) && is_frame {
                let f = &frames[i];
            let active = Some(f.id) == self.active;
            for line in sphere_wire(&f.fr, f.sphere.unwrap_or(0.5)) {
                for w in line.windows(2) {
                    let front = dot(sub(add(w[0], w[1]), mul(f.fr.o, 2.0)), tv) > 0.0;
                    let a = if front { if active { 150 } else { 90 } } else { 35 };
                    painter.line_segment([sp(w[0]), sp(w[1])], Stroke::new(1.0, Color32::from_rgba_unmultiplied(f.hue.r(), f.hue.g(), f.hue.b(), a)));
                }
            }
            painter.text(sp(add(f.fr.o, mul(f.fr.n, f.sphere.unwrap_or(0.5)))), egui::Align2::CENTER_BOTTOM, format!("sphere {}", f.name), egui::FontId::proportional(11.0), f.hue);
            } else if is_frame {
                let f = &frames[i];
                let active = Some(f.id) == self.active;
                let q: Vec<Pos2> = [(f.ext[0], f.ext[2]), (f.ext[1], f.ext[2]), (f.ext[1], f.ext[3]), (f.ext[0], f.ext[3])].iter().map(|(u, v)| sp(f.fr.world(*u, *v, 0.0))).collect();
                painter.add(egui::Shape::convex_polygon(q.clone(), Color32::from_rgba_unmultiplied(f.hue.r(), f.hue.g(), f.hue.b(), if active { 38 } else { 20 }), Stroke::new(if active { 2.0 } else { 1.0 }, if active { Color32::YELLOW } else { f.hue })));
                if active {
                    let gc = Color32::from_rgba_unmultiplied(255, 240, 150, 45);
                    let mut k = (f.ext[0] / minor).ceil();
                    while k * minor <= f.ext[1] {
                        let major_l = ((k * minor / major).round() * major - k * minor).abs() < 1e-9;
                        painter.line_segment([sp(f.fr.world(k * minor, f.ext[2], 0.0)), sp(f.fr.world(k * minor, f.ext[3], 0.0))], Stroke::new(if major_l { 1.2 } else { 0.6 }, gc));
                        k += 1.0;
                    }
                    let mut k = (f.ext[2] / minor).ceil();
                    while k * minor <= f.ext[3] {
                        let major_l = ((k * minor / major).round() * major - k * minor).abs() < 1e-9;
                        painter.line_segment([sp(f.fr.world(f.ext[0], k * minor, 0.0)), sp(f.fr.world(f.ext[1], k * minor, 0.0))], Stroke::new(if major_l { 1.2 } else { 0.6 }, gc));
                        k += 1.0;
                    }
                }
                painter.text(q[3], egui::Align2::LEFT_BOTTOM, format!("{}{}", if active { "* " } else { "" }, f.name), egui::FontId::proportional(12.0), if active { Color32::YELLOW } else { f.hue });
            } else {
                let s = &solids[i];
                let c = s.solid.basis.o;
                let mut vis: Vec<(f64, usize, V3)> = vec![];
                for (fi, face) in s.solid.faces.iter().enumerate() {
                    let n = face_normal(face, c);
                    if dot(n, tv) > 1e-6 {
                        vis.push((dot(centroid(face), tv), fi, n));
                    }
                }
                vis.sort_by(|a, b| a.0.total_cmp(&b.0));
                let selected = self.sel == Some(s.id);
                for (_, fi, n) in vis {
                    let face = &s.solid.faces[fi];
                    let sh = 0.45 + 0.55 * dot(n, light).max(0.0) as f32;
                    let col = Color32::from_rgba_unmultiplied((s.hue.r() as f32 * sh) as u8, (s.hue.g() as f32 * sh) as u8, (s.hue.b() as f32 * sh) as u8, if s.released { 150 } else { 235 });
                    let pts: Vec<Pos2> = face.iter().map(|p| sp(*p)).collect();
                    painter.add(egui::Shape::convex_polygon(pts, col, Stroke::new(if selected { 2.0 } else { 0.8 }, if selected { Color32::WHITE } else { Color32::from_rgb(20, 20, 24) })));
                    // World-anchored scale grid, clipped exactly to this face.
                    let mut lines = vec![];
                    face_grid(face, minor, major, &mut lines);
                    for (p, q, is_major) in lines {
                        let (r, g, b) = (s.hue.r().saturating_add(70), s.hue.g().saturating_add(70), s.hue.b().saturating_add(70));
                        painter.line_segment([sp(p), sp(q)], Stroke::new(if is_major { 1.3 } else { 0.7 }, Color32::from_rgba_unmultiplied(r, g, b, if is_major { (140.0 * sh) as u8 } else { (70.0 * sh) as u8 })));
                    }
                }
                painter.text(sp(c), egui::Align2::CENTER_CENTER, &s.name, egui::FontId::proportional(10.0), Color32::from_rgba_unmultiplied(255, 255, 255, 170));
                if s.released {
                    painter.text(sp(c) + vec2(0.0, 10.0), egui::Align2::CENTER_TOP, "released", egui::FontId::proportional(10.0), s.hue);
                }
            }
        }
        // Frame axes + parent links.
        for f in &frames {
            let l = 0.12;
            for (a, col) in [(f.fr.x, Color32::from_rgb(235, 90, 90)), (f.fr.y, Color32::from_rgb(110, 220, 110)), (f.fr.n, Color32::from_rgb(110, 150, 255))] {
                painter.line_segment([sp(f.fr.o), sp(add(f.fr.o, mul(a, l)))], Stroke::new(2.0, col));
            }
            painter.circle_filled(sp(f.fr.o), 3.0, Color32::WHITE);
            let Some(par) = doc.nodes.get(&f.id).and_then(|n| n.refr("parent")) else { continue };
            let to = match doc.nodes.get(&par).map(|n| n.kind.as_str()) {
                Some("plane") => frames.iter().find(|g| g.id == par).map(|g| g.fr.o),
                Some(_) => solids.iter().find(|s| s.id == par).map(|s| s.solid.basis.o),
                None => None,
            };
            if let Some(to) = to {
                painter.extend(egui::Shape::dashed_line(&[sp(f.fr.o), sp(to)], Stroke::new(1.5, Color32::from_rgb(250, 210, 120)), 6.0, 4.0));
            }
        }
        // Springs: zig-zag lines.
        for sp_n in doc.of_kind("spring") {
            let end = |k: &str, kat: &str| -> Option<V3> {
                if let Some(a) = sp_n.v3(kat) {
                    return Some(a);
                }
                let id = sp_n.refr(k)?;
                solids.iter().find(|s| s.id == id).map(|s| s.solid.basis.o)
            };
            let (Some(a), Some(b)) = (end("a", "at-a"), end("b", "at-b")) else { continue };
            let (pa, pb) = (sp(a), sp(b));
            let d = pb - pa;
            let len = d.length().max(1.0);
            let perp = vec2(-d.y, d.x) / len;
            let mut pts = vec![pa];
            for k in 1..14 {
                let t = k as f32 / 14.0;
                pts.push(pa + d * t + perp * if k % 2 == 0 { 6.0 } else { -6.0 });
            }
            pts.push(pb);
            painter.add(egui::Shape::line(pts, Stroke::new(1.6, Color32::from_rgb(255, 120, 190))));
        }
        self.pick.clear();
        self.centres.clear();
        self.bframes.clear();
        for s in solids.drain(..) {
            self.pick.push((s.id, hull(s.solid.verts.iter().map(|p| sp(*p)).collect()), dot(s.solid.basis.o, tv)));
            self.centres.insert(s.id, s.solid.basis.o);
            self.bframes.insert(s.id, s.solid.basis);
        }
        // Joints.
        let eff = analysis::effective(&doc).0;
        for j in doc.of_kind("joint") {
            let at = match j.get("at").and_then(Sexp::as_list).map(<[_]>::len) {
                Some(4) => j.v3("at").unwrap_or_default(),
                _ => {
                    let a = j.v2("at").unwrap_or_default();
                    [a[0], a[1], 0.0]
                }
            };
            let p = self.w2s(rect, at);
            let kind = resolve(&eff, j.id, "kind").map(|x| x.0.to_string()).unwrap_or_default();
            painter.circle_stroke(p, 5.0, Stroke::new(1.5, if kind == "spherical" { Color32::from_rgb(240, 120, 90) } else { Color32::WHITE }));
            if j.num("motor").is_some() {
                painter.circle_stroke(p, 9.0, Stroke::new(1.0, Color32::YELLOW));
            }
        }
        // Traces.
        for (id, t) in &self.traces {
            let pts: Vec<Pos2> = t.pts.iter().map(|q| self.w2s(rect, *q)).collect();
            painter.add(egui::Shape::line(pts, Stroke::new(1.5, Color32::from_rgb(250, 210, 80))));
            for d in &t.dead {
                let _ = d;
            }
            if let Some(l) = t.pts.last() {
                let name = doc.nodes.get(id).map(|n| n.name()).unwrap_or_default();
                painter.text(self.w2s(rect, *l), egui::Align2::LEFT_TOP, format!("trace {name}{}", if t.full_cycle { "" } else { " (locks)" }), egui::FontId::proportional(11.0), Color32::from_rgb(250, 210, 80));
            }
        }
        // Synthesis ghosts.
        for (k, c) in self.cands.iter().enumerate() {
            let pts: Vec<Pos2> = c["curve"].as_array().map(|a| a.iter().map(|p| self.w2s(rect, [json_num(&p[0]), json_num(&p[1]), 0.0])).collect()).unwrap_or_default();
            let on = k == self.cand_i;
            let mut closed = pts.clone();
            if let Some(f) = pts.first() {
                closed.push(*f);
            }
            painter.add(egui::Shape::line(closed, Stroke::new(if on { 2.0 } else { 0.8 }, Color32::from_rgba_unmultiplied(120, 220, 255, if on { 255 } else { 70 }))));
            if on {
                for p in c["pivots"].as_array().cloned().unwrap_or_default() {
                    painter.circle_stroke(self.w2s(rect, [json_num(&p[0]), json_num(&p[1]), 0.0]), 6.0, Stroke::new(1.5, Color32::from_rgb(120, 220, 255)));
                }
                painter.text(rect.left_bottom() + vec2(10.0, -30.0), egui::Align2::LEFT_BOTTOM, format!("candidate {}/{}: {}  err {:.4}", k + 1, self.cands.len(), c["family"].as_str().unwrap_or(""), json_num(&c["err"])), egui::FontId::proportional(14.0), Color32::from_rgb(120, 220, 255));
            }
        }
        // Target stroke.
        if self.stroke.len() > 1 {
            let pts: Vec<Pos2> = self.stroke.iter().map(|p| self.w2s(rect, [p[0], p[1], 0.0])).collect();
            painter.add(egui::Shape::line(pts, Stroke::new(2.0, Color32::from_rgb(255, 120, 200))));
        }
        // Skeleton (from the live K state).
        for b in doc.of_kind("bar") {
            let (Some(&a), Some(&c)) = (b.refr("a").and_then(|x| self.kin.index.get(&x)), b.refr("b").and_then(|x| self.kin.index.get(&x))) else { continue };
            let driver = doc.of_kind("driver").any(|d| d.refr("bar") == Some(b.id));
            painter.line_segment([self.w2s(rect, self.kin.sys.pts[a]), self.w2s(rect, self.kin.sys.pts[c])], Stroke::new(if self.sel == Some(b.id) { 4.0 } else { 2.5 }, if driver { Color32::from_rgb(250, 160, 60) } else { Color32::from_gray(210) }));
        }
        for (id, i) in self.point_nodes() {
            let p = self.w2s(rect, self.kin.sys.pts[i]);
            let ground = doc.nodes.get(&id).is_some_and(|n| n.flag("ground"));
            if ground {
                painter.add(egui::Shape::convex_polygon(vec![p + vec2(0.0, -2.0), p + vec2(7.0, 9.0), p + vec2(-7.0, 9.0)], Color32::from_gray(90), Stroke::new(1.0, Color32::WHITE)));
            }
            painter.circle_filled(p, if self.sel == Some(id) { 5.5 } else { 4.0 }, if Some(id) == self.link_from { Color32::YELLOW } else { Color32::WHITE });
            if let Some(n) = doc.nodes.get(&id).and_then(|n| n.get("name")) {
                painter.text(p + vec2(6.0, -6.0), egui::Align2::LEFT_BOTTOM, n.to_string().trim_matches('"'), egui::FontId::proportional(11.0), Color32::from_gray(170));
            }
        }
        self.readouts(&painter, rect);
        self.canvas_input(&resp, rect);
    }

    fn readouts(&self, painter: &egui::Painter, rect: egui::Rect) {
        let c = &self.check["result"];
        let mut lines = vec![format!("rung  {}", self.rung())];
        if let Some(sim) = &self.sim {
            lines.push(format!("t = {:.2} s   E = {:.4} J", sim.t(), sim.energy()));
        }
        let m = &c["mobility"];
        if m.is_object() {
            lines.push(format!("mobility  free {}  ·  driven {}  ·  redundant rows {}", m["free"], m["driven"], m["redundant"]));
        }
        if c["four_bar"].is_object() {
            let fb = &c["four_bar"];
            let tr = &fb["transmission_deg"];
            lines.push(format!("four-bar  {}  (margin {:.3})   transmission {:.0}°–{:.0}°", fb["grashof"].as_str().unwrap_or(""), json_num(&fb["margin"]), json_num(&tr[0]), json_num(&tr[1])));
        }
        let ng = self.check["nogoods"].as_array().map_or(0, Vec::len);
        let assumed = self.check["assumed"].as_array().map_or(0, Vec::len);
        lines.push(format!("assumptions {assumed}   conflicts {ng}"));
        for w in c["warnings"].as_array().cloned().unwrap_or_default() {
            lines.push(format!("! {}", w.as_str().unwrap_or("")));
        }
        for (k, l) in lines.iter().enumerate() {
            painter.text(rect.left_top() + vec2(10.0, 8.0 + 16.0 * k as f32), egui::Align2::LEFT_TOP, l, egui::FontId::monospace(12.0), if l.starts_with('!') { Color32::from_rgb(240, 190, 90) } else { Color32::from_gray(200) });
        }
        let tool = Tool::ALL.iter().find(|t| t.0 == self.tool).map(|t| t.3).unwrap_or("");
        painter.text(rect.left_bottom() + vec2(10.0, -8.0), egui::Align2::LEFT_BOTTOM, format!("{tool}    ·  Space play/pause  ·  R reset  ·  Ctrl+Z undo  ·  wheel zoom, right-drag pan"), egui::FontId::proportional(12.0), Color32::from_gray(150));
    }

    fn canvas_input(&mut self, resp: &egui::Response, rect: egui::Rect) {
        let (shift, alt) = resp.ctx.input(|i| (i.modifiers.shift, i.modifiers.alt));
        let Some(hover) = resp.hover_pos().or(resp.interact_pointer_pos()) else { return };
        if alt {
            return;
        }
        let w = self.s2w(rect, hover);
        let xy = self.proj == Proj::Xy;
        let act = self.active;
        let act_s = act.map(|a| a.to_string()).unwrap_or_default();
        let hit = self.active_hit(rect, hover);
        match self.tool {
            Tool::Select => {
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    self.drag = self.pick_point(rect, hover).filter(|(id, _)| !self.sess.doc.nodes.get(id).is_some_and(|n| n.flag("ground"))).map(|x| x.1);
                }
                if let (Some(i), true) = (self.drag, resp.dragged_by(egui::PointerButton::Primary) && xy) {
                    let mut s = self.kin.sys.clone();
                    s.cons.retain(|(c, _)| !matches!(c, Con::Crank { .. }));
                    s.cons.push((Con::Pull { p: i, to: [w[0], w[1], 0.0] }, Tag { node: 0, what: "drag" }));
                    s.solve(20, 1e-9);
                    let mut keep = self.kin.sys.clone();
                    keep.pts = s.pts;
                    for k in 0..keep.cons.len() {
                        if let Con::Crank { .. } = keep.cons[k].0 {
                            let th = mech::measured_theta(&keep, k);
                            mech::set_theta(&mut keep, k, th);
                        }
                    }
                    self.kin.sys = keep;
                }
                if resp.drag_stopped() {
                    self.drag = None;
                    self.status = "pose moved on K (not authored). 'Keep pose' writes it as one command.".into();
                }
                if resp.clicked() {
                    self.sel = self.pick_point(rect, hover).map(|x| x.0).or_else(|| self.pick_bar(rect, hover)).or_else(|| self.pick_bodies(hover).first().copied());
                }
            }
            Tool::Linkage if resp.clicked() => {
                let Some((_, sphere, u, v, _)) = hit else { return };
                if sphere {
                    self.status = "linkage points need a planar active frame".into();
                    return;
                }
                let found = self.pick_point(rect, hover).map(|x| x.0);
                let ground = if shift { " #:ground #t" } else { "" };
                let (target, mut forms) = match found {
                    Some(id) => (format!("{id}"), String::new()),
                    None => (String::from("new"), format!("(point {u} {v} #:plane {act_s}{ground})")),
                };
                if let Some(a) = self.link_from {
                    let b = if target == "new" { format!("{}", self.sess.doc.next_id) } else { target.clone() };
                    forms.push_str(&format!(" (bar {a} {b})"));
                }
                let next_id = self.sess.doc.next_id;
                if !forms.is_empty() {
                    self.run(Origin::User, &forms);
                }
                self.link_from = Some(found.unwrap_or(next_id));
            }
            Tool::Driver if resp.clicked() => {
                if let Some(b) = self.pick_bar(rect, hover) {
                    self.run(Origin::User, &format!("(driver {b})"));
                }
            }
            Tool::Trace if resp.clicked() => {
                if let Some((id, _)) = self.pick_point(rect, hover) {
                    if !self.traced.remove(&id) {
                        self.traced.insert(id);
                    }
                    self.retrace();
                }
            }
            Tool::Body => {
                let sphere = hit.as_ref().is_some_and(|h| h.1);
                if sphere {
                    if resp.clicked()
                        && let Some((_, _, lon, lat, _)) = hit
                    {
                        self.run(Origin::User, &format!("(body #:plane {act_s} #:shape (box 0.1 0.1) #:at (v {lon:.4} {lat:.4}))"));
                    }
                } else {
                    if resp.drag_started_by(egui::PointerButton::Primary) {
                        self.drag_uv = hit.as_ref().map(|h| [h.2, h.3]);
                    }
                    if let (Some(a), Some((fr, _, u, v, _))) = (self.drag_uv, hit.as_ref())
                        && resp.dragged_by(egui::PointerButton::Primary)
                    {
                        let painter = resp.ctx.layer_painter(resp.layer_id).with_clip_rect(rect);
                        let pts: Vec<Pos2> = [(a[0], a[1]), (*u, a[1]), (*u, *v), (a[0], *v), (a[0], a[1])].iter().map(|(x, y)| self.w2s(rect, fr.world(*x, *y, 0.0))).collect();
                        painter.add(egui::Shape::line(pts, Stroke::new(2.0, Color32::YELLOW)));
                    }
                    if resp.drag_stopped()
                        && let Some(a) = self.drag_uv.take()
                        && let Some((_, _, u, v, _)) = hit
                    {
                        let (cx, cy, ww, hh) = ((a[0] + u) / 2.0, (a[1] + v) / 2.0, (a[0] - u).abs(), (a[1] - v).abs());
                        if ww > 1e-3 && hh > 1e-3 {
                            self.run(Origin::User, &format!("(body #:plane {act_s} #:shape (box {ww:.4} {hh:.4}) #:at (v {cx:.4} {cy:.4}))"));
                        }
                    }
                }
            }
            Tool::Pin if resp.clicked() => {
                let under = self.pick_bodies(hover);
                let at = |id: NodeId| -> String {
                    let (ro, rd) = self.ray(rect, hover);
                    let (c, n) = (self.centres.get(&id).copied().unwrap_or_default(), self.bframes.get(&id).map(|f| f.n).unwrap_or([0.0, 0.0, 1.0]));
                    let den = dot(rd, n);
                    let p = if den.abs() > 1e-6 { add(ro, mul(rd, dot(sub(c, ro), n) / den)) } else { c };
                    fmt3(p)
                };
                let form = match under.as_slice() {
                    [] => String::new(),
                    [one] => format!("(joint ground {one} #:at {})", at(*one)),
                    [front, back, ..] => format!("(joint {back} {front} #:at {})", at(*front)),
                };
                if !form.is_empty() {
                    self.run(Origin::User, &form);
                }
            }
            Tool::Target if xy => {
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    self.stroke.clear();
                }
                if resp.dragged_by(egui::PointerButton::Primary) && self.stroke.last().is_none_or(|l| (l[0] - w[0]).hypot(l[1] - w[1]) > 0.003) {
                    self.stroke.push(w);
                }
                if resp.drag_stopped() && self.stroke.len() > 8 {
                    let t = std::mem::take(&mut self.stroke);
                    self.synthesize(t);
                }
            }
            Tool::Frame if resp.clicked() => {
                let (_, _, tv) = self.basis();
                let (rt, _, _) = self.basis();
                let under = self.pick_bodies(hover).first().copied();
                let next = self.sess.doc.next_id;
                // (origin, basis frame the new frame is relative to, parent)
                let (o, bf, parent): (V3, Frame, String) = match (under, &hit) {
                    (Some(b), _) => (self.centres.get(&b).copied().unwrap_or_default(), self.bframes.get(&b).copied().unwrap_or(Frame { o: [0.0; 3], x: [1.0, 0.0, 0.0], y: [0.0, 1.0, 0.0], n: [0.0, 0.0, 1.0] }), format!("{b}")),
                    (None, Some((fr, sphere, _, _, p))) => {
                        let mut f = *fr;
                        if *sphere {
                            let n = unit(sub(*p, fr.o));
                            let x = unit(cross(cross(fr.n, n), n));
                            f = Frame { o: *p, x, y: cross(n, x), n };
                        }
                        (*p, f, act_s.clone())
                    }
                    _ => {
                        self.status = "frame tool: no body or active frame under the cursor".into();
                        return;
                    }
                };
                let (n, x) = if alt { (tv, rt) } else if shift { (bf.y, bf.x) } else { (bf.n, bf.x) };
                let joint = if under.is_none() { " #:joint fixed" } else { "" };
                self.run(Origin::User, &format!("(plane #:name f{next} #:origin {} #:normal {} #:xaxis {} #:parent {parent}{joint})", fmt3(o), fmt3(n), fmt3(x)));
                if self.sess.doc.nodes.contains_key(&next) {
                    self.active = Some(next);
                    self.sel = Some(next);
                }
            }
            Tool::Spring if resp.clicked() => {
                let Some(b) = self.pick_bodies(hover).first().copied() else { return };
                match self.spring_from.take() {
                    None => {
                        self.spring_from = Some(b);
                        self.status = format!("spring: from {b}; click the second body");
                    }
                    Some(a) if a != b => {
                        let d = dist(self.centres.get(&a).copied().unwrap_or_default(), self.centres.get(&b).copied().unwrap_or_default());
                        self.run(Origin::User, &format!("(spring {a} {b} #:rest {d:.4} #:k 1.5 #:damping 0.1)"));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frames += 1;
        let ctx = ui.ctx().clone();
        let dt = ctx.input(|i| i.stable_dt.min(0.05)) as f64;
        let typing = ctx.memory(|m| m.focused().is_some());
        if !typing {
            ctx.input(|i| {
                for (t, _, k, _) in Tool::ALL {
                    if i.key_pressed(k) && !i.modifiers.command {
                        self.tool = t;
                        self.link_from = None;
                        self.spring_from = None;
                    }
                }
            });
            if ctx.input(|i| i.key_pressed(Key::Space)) {
                self.playing = !self.playing;
            }
            if ctx.input(|i| i.key_pressed(Key::R) && !i.modifiers.command) {
                self.kin_hash.clear();
                self.refresh();
            }
            if ctx.input(|i| i.key_pressed(Key::Home)) {
                self.need_fit = true;
            }
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.link_from = None;
                self.spring_from = None;
                self.cands.clear();
            }
            if ctx.input(|i| i.key_pressed(Key::Tab)) && !self.cands.is_empty() {
                self.cand_i = (self.cand_i + 1) % self.cands.len();
            }
            if ctx.input(|i| i.key_pressed(Key::Enter)) && !self.cands.is_empty() {
                self.commit_candidate();
            }
            if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::Z)) {
                if ctx.input(|i| i.modifiers.shift) { self.sess.redo(); } else { self.sess.undo(); }
                self.refresh();
            }
        }
        self.step(dt);

        egui::Panel::top("bar").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Gradiance rewrite spike");
                ui.separator();
                for (t, label, k, tip) in Tool::ALL {
                    if ui.selectable_label(self.tool == t, format!("{label} ({k:?})")).on_hover_text(tip).clicked() {
                        self.tool = t;
                        self.link_from = None;
                    }
                }
                ui.separator();
                if ui.button(if self.playing { "|| pause" } else { "> play" }).clicked() {
                    self.playing = !self.playing;
                }
                if ui.button("reset").clicked() {
                    self.kin_hash.clear();
                    self.refresh();
                }
                if ui.button("keep pose").on_hover_text("Write the current K pose back to the document (one command)").clicked() {
                    self.keep_pose();
                }
                if ui.button("make bodies").on_hover_text("Bars → capsule bodies on alternating layers, pinned at shared points").clicked() {
                    self.run(Origin::User, "(make-bodies #:width 0.02)");
                }
                if ui.button("synthesize from trace").on_hover_text("Use the first traced pin's curve as the target").clicked()
                    && let Some(t) = self.traces.values().next()
                {
                    let target: Vec<[f64; 2]> = t.pts.iter().map(|p| [p[0], p[1]]).collect();
                    self.synthesize(target);
                }
                ui.separator();
                for (p, l) in [(Proj::Xy, "XY"), (Proj::Xz, "XZ"), (Proj::Zy, "ZY"), (Proj::Iso, "iso")] {
                    if ui.selectable_label(self.proj == p, l).clicked() {
                        self.proj = p;
                        self.need_fit = true;
                    }
                }
                if ui.button("fit").clicked() {
                    self.need_fit = true;
                }
                ui.separator();
                ui.label("frame");
                let names: Vec<(NodeId, String)> = self.sess.doc.of_kind("plane").map(|p| (p.id, p.name())).collect();
                let cur = names.iter().find(|n| Some(n.0) == self.active).map(|n| n.1.clone()).unwrap_or_default();
                egui::ComboBox::from_id_salt("active-frame").selected_text(cur).show_ui(ui, |ui| {
                    for (id, n) in &names {
                        ui.selectable_value(&mut self.active, Some(*id), n);
                    }
                });
            });
        });
        egui::Panel::bottom("console").resizable(true).default_size(170.0).show(ui, |ui| {
            ui.label(egui::RichText::new(&self.status).color(Color32::from_gray(160)).monospace());
            self.console(ui);
        });
        egui::Panel::left("browser").resizable(true).default_size(220.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.browser(ui));
        });
        egui::Panel::right("inspector").resizable(true).default_size(330.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.inspector(ui));
        });
        egui::CentralPanel::default().show(ui, |ui| {
            if self.show_text {
                let mut t = self.sess.doc.print();
                egui::ScrollArea::both().show(ui, |ui| ui.add(egui::TextEdit::multiline(&mut t).code_editor().desired_width(f32::INFINITY)));
            } else {
                self.canvas(ui);
            }
        });
        if self.playing || self.drag.is_some() {
            ctx.request_repaint();
        }
        // Headless screenshots for the PR / review (no image crate: PPM).
        if let Some(path) = self.screenshot.clone() {
            if self.frames == 40 {
                ctx.request_screenshot(move |img| {
                    let mut out = format!("P6\n{} {}\n255\n", img.size[0], img.size[1]).into_bytes();
                    for p in &img.pixels {
                        out.extend_from_slice(&[p.r(), p.g(), p.b()]);
                    }
                    let _ = std::fs::write(&path, out);
                    std::process::exit(0);
                });
            }
            ctx.request_repaint();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn frame_tree(ui: &mut egui::Ui, doc: &Document, eff: &Document, pid: NodeId, sel: Option<NodeId>, active: Option<NodeId>, pick: &mut Option<NodeId>, act: &mut Option<NodeId>) {
    let Some(p) = doc.nodes.get(&pid) else { return };
    let tag = if p.get("shape").and_then(Sexp::as_sym) == Some("sphere") { "sphere" } else { "frame" };
    let dynamic = p.get("motion").and_then(Sexp::as_sym) == Some("dynamic") || p.get("joint").and_then(Sexp::as_sym) == Some("hinge");
    let label = format!("{}{} {}{}", if active == Some(pid) { "* " } else { "" }, tag, p.name(), if dynamic { " (dyn)" } else { "" });
    let r = egui::CollapsingHeader::new(egui::RichText::new(label).color(if active == Some(pid) { Color32::YELLOW } else { Color32::LIGHT_GRAY })).id_salt(("frame", pid)).default_open(true).show(ui, |ui| {
        for l in doc.of_kind("layer").filter(|l| l.refr("plane") == Some(pid)) {
            egui::CollapsingHeader::new(format!("layer {} [{}, {}]", l.name(), l.num("near").unwrap_or(0.0), l.num("far").unwrap_or(0.0))).id_salt(("layer", l.id)).default_open(true).show(ui, |ui| {
                for b in doc.of_kind("body").filter(|b| b.refr("layer") == Some(l.id)) {
                    let released = eff.nodes.get(&b.id).and_then(|n| n.get("freedom")).and_then(Sexp::as_sym) == Some("free");
                    if ui.selectable_label(sel == Some(b.id), format!("{}body {}", if released { "[rel] " } else { "" }, b.name())).clicked() {
                        *pick = Some(b.id);
                    }
                    for c in doc.of_kind("plane").filter(|c| c.refr("parent") == Some(b.id)) {
                        ui.indent(("bc", c.id), |ui| frame_tree(ui, doc, eff, c.id, sel, active, pick, act));
                    }
                }
            });
        }
        let pts: Vec<_> = doc.of_kind("point").filter(|q| q.refr("plane") == Some(pid)).collect();
        if !pts.is_empty() {
            egui::CollapsingHeader::new("skeleton").id_salt(("skel", pid)).default_open(false).show(ui, |ui| {
                for q in pts {
                    if ui.selectable_label(sel == Some(q.id), format!("{} {}", if q.flag("ground") { "#" } else { "*" }, q.name())).clicked() {
                        *pick = Some(q.id);
                    }
                }
                for b in doc.of_kind("bar").chain(doc.of_kind("driver")).chain(doc.of_kind("slide")) {
                    if ui.selectable_label(sel == Some(b.id), format!("{} {}", b.kind, b.name())).clicked() {
                        *pick = Some(b.id);
                    }
                }
            });
        }
        for c in doc.of_kind("plane").filter(|c| c.refr("parent") == Some(pid)) {
            frame_tree(ui, doc, eff, c.id, sel, active, pick, act);
        }
    });
    if r.header_response.clicked() {
        *act = Some(pid);
        *pick = Some(pid);
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let demo = args.iter().position(|a| a == "--demo").and_then(|i| args.get(i + 1)).cloned();
    let shot = args.iter().position(|a| a == "--screenshot").and_then(|i| args.get(i + 1)).cloned();
    let script = args.iter().position(|a| a == "--lisp").and_then(|i| args.get(i + 1)).cloned();
    let opts = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1500.0, 920.0]), ..Default::default() };
    eframe::run_native(
        "Gradiance rewrite spike",
        opts,
        Box::new(move |_cc| {
            let demo = demo.as_deref();
            let mut app = App::new(demo, shot);
            let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
            if let Some(v) = arg("--view") {
                app.proj = match v.as_str() { "xz" => Proj::Xz, "zy" => Proj::Zy, "iso" => Proj::Iso, _ => Proj::Xy };
            }
            if let Some(c) = arg("--camera") {
                let v: Vec<f64> = c.split(',').filter_map(|x| x.parse().ok()).collect();
                if v.len() == 2 { app.yaw = v[0]; app.pitch = v[1]; }
            }
            if let Some(src) = script.and_then(|p| std::fs::read_to_string(p).ok()) {
                let r = app.lisp.eval(&mut app.sess, Origin::User, &src);
                app.log.push((format!("{r:?}").chars().take(300).collect(), r.is_ok()));
                app.refresh();
                if let Some(p) = app.sess.doc.find("P") {
                    app.traced.insert(p);
                    app.retrace();
                }
            }
            if let Some(n) = arg("--play-frames").and_then(|n| n.parse::<usize>().ok()) {
                let sim = app.sim.get_or_insert_with(|| Sim::compile(&app.sess.doc, PlanarMode::Auto));
                for _ in 0..n * 2 {
                    sim.step();
                }
            }
            if let Some(f) = arg("--focus") {
                let v: Vec<&str> = f.split(',').collect();
                if v.len() == 2 {
                    app.focus = Some((v[0].to_owned(), v[1].parse().unwrap_or(2000.0)));
                    app.need_fit = false;
                }
            }
            if let Some(a) = arg("--active").and_then(|n| app.sess.doc.find(&n)) {
                app.active = Some(a);
            }
            if demo == Some("synth") {
                let t: Vec<[f64; 2]> = (0..40).map(|k| { let a = k as f64 / 40.0 * std::f64::consts::TAU; [0.25 + 0.12 * a.cos() + 0.03 * (2.0 * a).cos(), 0.25 + 0.05 * a.sin()] }).collect();
                app.stroke = t.clone();
                app.synthesize(t);
            }
            let _ = read_all;
            Ok(Box::new(app))
        }),
    )
}
