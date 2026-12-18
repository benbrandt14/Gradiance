//! The spike's window. Deliberately plain egui 0.37 (eframe), NOT the
//! harvested SolidCraft `ui-kit` — see SPIKE.md § UI for why and what the
//! harvest build measured. Everything here goes through the one registry:
//! every tool gesture is a `Session::run` of ops, journaled as Lisp.

use egui::{Color32, Key, Pos2, Sense, Stroke, Vec2, pos2, vec2};
use gradiance_doc::analysis::{self, plane_frame};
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
}

impl Tool {
    const ALL: [(Tool, &'static str, Key, &'static str); 7] = [
        (Tool::Select, "Select / drag", Key::V, "V  drag a pin: least-motion kinematic move (pose only)"),
        (Tool::Linkage, "Linkage", Key::P, "P  click-to-click bars; Shift-click = ground pin; Esc ends the chain"),
        (Tool::Driver, "Drive", Key::D, "D  click a bar with a ground end: it becomes the crank"),
        (Tool::Trace, "Trace", Key::T, "T  click a pin to trace its full-cycle path"),
        (Tool::Body, "Box body", Key::B, "B  drag a rectangle on the active layer"),
        (Tool::Pin, "Pin", Key::J, "J  click on an overlap: pins the top body to the one behind it, or to ground"),
        (Tool::Target, "Target curve", Key::C, "C  draw a closed curve; Synthesize ranks linkages that trace it"),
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
}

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
        };
        a.refresh();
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
    }

    // ---- view ----
    fn w2s(&self, rect: egui::Rect, p: [f64; 3]) -> Pos2 {
        let (x, y) = match self.proj {
            Proj::Xy => (p[0], p[1]),
            Proj::Xz => (p[0], -p[2]),
            Proj::Zy => (-p[2], p[1]),
            Proj::Iso => (p[0] - 0.55 * p[2], p[1] - 0.3 * p[2]),
        };
        rect.center() + vec2((x as f32 - self.centre.x) * self.scale, -(y as f32 - self.centre.y) * self.scale)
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
        let mut pick = None;
        for p in doc.of_kind("plane") {
            egui::CollapsingHeader::new(format!("plane {}", p.name())).default_open(true).show(ui, |ui| {
                for l in doc.of_kind("layer").filter(|l| l.refr("plane") == Some(p.id)) {
                    egui::CollapsingHeader::new(format!("layer {} [{}, {}]", l.name(), l.num("near").unwrap_or(0.0), l.num("far").unwrap_or(0.0))).default_open(true).show(ui, |ui| {
                        for b in doc.of_kind("body").filter(|b| b.refr("layer") == Some(l.id)) {
                            let released = analysis::effective(&doc).0.nodes.get(&b.id).and_then(|n| n.get("freedom")).and_then(Sexp::as_sym) == Some("free");
                            if ui.selectable_label(self.sel == Some(b.id), format!("{}body {}", if released { "[rel] " } else { "" }, b.name())).clicked() {
                                pick = Some(b.id);
                            }
                        }
                    });
                }
                let pts: Vec<_> = doc.of_kind("point").filter(|q| q.refr("plane") == Some(p.id)).collect();
                if !pts.is_empty() {
                    egui::CollapsingHeader::new("skeleton").default_open(false).show(ui, |ui| {
                        for q in pts {
                            if ui.selectable_label(self.sel == Some(q.id), format!("{} {}", if q.flag("ground") { "#" } else { "•" }, q.name())).clicked() {
                                pick = Some(q.id);
                            }
                        }
                        for b in doc.of_kind("bar").chain(doc.of_kind("driver")).chain(doc.of_kind("slide")) {
                            if ui.selectable_label(self.sel == Some(b.id), format!("{} {}", b.kind, b.name())).clicked() {
                                pick = Some(b.id);
                            }
                        }
                    });
                }
            });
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
        for (name, src) in [("four-bar skeleton", fixtures::FOUR_BAR), ("two-plane crank-slider", fixtures::TWO_PLANE), ("pendulum", fixtures::PENDULUM)] {
            if ui.button(name).clicked() {
                self.sess.replace(Document::new());
                self.traced.clear();
                self.run(Origin::User, src);
                if let Some(p) = self.sess.doc.find("P") {
                    self.traced.insert(p);
                    self.retrace();
                }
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

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = resp.rect;
        painter.rect_filled(rect, 0.0, Color32::from_rgb(28, 30, 34));
        // Zoom / pan.
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.scale = (self.scale * (1.0 + scroll * 0.002)).clamp(50.0, 20000.0);
            }
        }
        if resp.dragged_by(egui::PointerButton::Middle) || resp.dragged_by(egui::PointerButton::Secondary) {
            self.centre -= vec2(resp.drag_delta().x, -resp.drag_delta().y) / self.scale;
        }
        // Grid of the active (XY) plane.
        let grid = 0.05f32;
        let (lo, hi) = (self.s2w(rect, rect.left_bottom()), self.s2w(rect, rect.right_top()));
        if self.proj == Proj::Xy {
            let mut x = (lo[0] as f32 / grid).floor() * grid;
            while x < hi[0] as f32 {
                let a = self.w2s(rect, [x as f64, lo[1], 0.0]);
                painter.line_segment([pos2(a.x, rect.top()), pos2(a.x, rect.bottom())], Stroke::new(1.0, if x.abs() < 1e-4 { Color32::from_gray(70) } else { Color32::from_gray(40) }));
                x += grid;
            }
            let mut y = (lo[1] as f32 / grid).floor() * grid;
            while y < hi[1] as f32 {
                let a = self.w2s(rect, [lo[0], y as f64, 0.0]);
                painter.line_segment([pos2(rect.left(), a.y), pos2(rect.right(), a.y)], Stroke::new(1.0, if y.abs() < 1e-4 { Color32::from_gray(70) } else { Color32::from_gray(40) }));
                y += grid;
            }
        }
        let doc = self.sess.doc.clone();
        // Other planes drawn as their outline square.
        for p in doc.of_kind("plane").skip(1) {
            let f = plane_frame(&doc, p.id);
            let c: Vec<Pos2> = [(-0.3, -0.3), (0.3, -0.3), (0.3, 0.3), (-0.3, 0.3), (-0.3, -0.3)].iter().map(|(u, v)| self.w2s(rect, f.world(*u, *v, 0.0))).collect();
            painter.add(egui::Shape::line(c, Stroke::new(1.0, Color32::from_rgb(90, 110, 160))));
            painter.text(self.w2s(rect, f.world(-0.3, 0.3, 0.0)), egui::Align2::LEFT_BOTTOM, format!("plane {}", p.name()), egui::FontId::proportional(11.0), Color32::from_rgb(120, 140, 190));
        }
        // Bodies.
        let eff = analysis::effective(&doc).0;
        for b in doc.of_kind("body") {
            let sh = b.get("shape").and_then(Sexp::as_list).map(<[_]>::to_vec).unwrap_or_default();
            let n = |i: usize| sh.get(i).and_then(as_number).unwrap_or(0.1);
            let kind = sh.first().and_then(Sexp::as_sym).unwrap_or("box").to_owned();
            let layer_ix = doc.of_kind("layer").position(|l| Some(l.id) == b.refr("layer")).unwrap_or(0);
            let hue = [Color32::from_rgb(110, 170, 230), Color32::from_rgb(230, 160, 90), Color32::from_rgb(140, 210, 140), Color32::from_rgb(210, 130, 200)][layer_ix % 4];
            let released = eff.nodes.get(&b.id).and_then(|n| n.get("freedom")).and_then(Sexp::as_sym) == Some("free");
            let outline: Vec<[f64; 3]> = match kind.as_str() {
                "circle" => (0..24).map(|k| { let a = k as f64 * std::f64::consts::TAU / 24.0; [n(1) * a.cos(), n(1) * a.sin(), 0.0] }).collect(),
                "capsule" => { let (l, r) = (n(1) / 2.0, n(2)); let mut v: Vec<[f64; 3]> = (0..=8).map(|k| { let a = -std::f64::consts::FRAC_PI_2 + k as f64 * std::f64::consts::PI / 8.0; [l + r * a.cos(), r * a.sin(), 0.0] }).collect(); v.extend((0..=8).map(|k| { let a = std::f64::consts::FRAC_PI_2 + k as f64 * std::f64::consts::PI / 8.0; [-l + r * a.cos(), r * a.sin(), 0.0] })); v }
                _ => vec![[-n(1) / 2.0, -n(2) / 2.0, 0.0], [n(1) / 2.0, -n(2) / 2.0, 0.0], [n(1) / 2.0, n(2) / 2.0, 0.0], [-n(1) / 2.0, n(2) / 2.0, 0.0]],
            };
            let world: Vec<[f64; 3]> = if let Some(sim) = self.sim.as_ref().filter(|s| s.bodies.contains_key(&b.id)) {
                outline.iter().filter_map(|l| sim.point(b.id, *l)).collect()
            } else if let Some(plane) = analysis::body_plane(&doc, b.id) {
                let f = plane_frame(&doc, plane);
                let at = b.v2("at").unwrap_or_default();
                let a = b.num("angle").unwrap_or(0.0);
                outline.iter().map(|l| f.world(at[0] + l[0] * a.cos() - l[1] * a.sin(), at[1] + l[0] * a.sin() + l[1] * a.cos(), 0.0)).collect()
            } else {
                vec![]
            };
            let pts: Vec<Pos2> = world.iter().map(|w| self.w2s(rect, *w)).collect();
            if pts.len() > 2 {
                let fill = Color32::from_rgba_unmultiplied(hue.r(), hue.g(), hue.b(), if released { 40 } else { 70 });
                painter.add(egui::Shape::convex_polygon(pts.clone(), fill, Stroke::new(if self.sel == Some(b.id) { 2.5 } else { 1.2 }, hue)));
                if released {
                    painter.text(pts[0], egui::Align2::RIGHT_BOTTOM, "released", egui::FontId::proportional(10.0), hue);
                }
            }
        }
        // Joints.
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
        let shift = resp.ctx.input(|i| i.modifiers.shift);
        let Some(hover) = resp.hover_pos().or(resp.interact_pointer_pos()) else { return };
        let w = self.s2w(rect, hover);
        let xy = self.proj == Proj::Xy;
        match self.tool {
            Tool::Select => {
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    self.drag = self.pick_point(rect, hover).filter(|(id, _)| !self.sess.doc.nodes.get(id).is_some_and(|n| n.flag("ground"))).map(|x| x.1);
                }
                if let (Some(i), true) = (self.drag, resp.dragged_by(egui::PointerButton::Primary) && xy) {
                    // Least-motion drag on K: a soft pull, solved every frame (pose only).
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
                    self.sel = self.pick_point(rect, hover).map(|x| x.0).or_else(|| self.pick_bar(rect, hover)).or_else(|| self.bodies_at(w).first().copied());
                }
            }
            Tool::Linkage if resp.clicked() && xy => {
                let hit = self.pick_point(rect, hover).map(|x| x.0);
                let ground = if shift { " #:ground #t" } else { "" };
                let (target, mut forms) = match hit {
                    Some(id) => (format!("{id}"), String::new()),
                    None => (String::from("new"), format!("(point {} {}{ground})", w[0], w[1])),
                };
                if let Some(a) = self.link_from {
                    let b = if target == "new" { format!("{}", self.sess.doc.next_id) } else { target.clone() };
                    forms.push_str(&format!(" (bar {a} {b})"));
                }
                let next_id = self.sess.doc.next_id;
                if !forms.is_empty() {
                    self.run(Origin::User, &forms);
                }
                self.link_from = Some(hit.unwrap_or(next_id));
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
            Tool::Body if xy => {
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    self.drag_start = Some(hover);
                }
                if resp.drag_stopped()
                    && let Some(s0) = self.drag_start.take()
                {
                    let (a, b) = (self.s2w(rect, s0), w);
                    let (cx, cy, ww, hh) = ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[0] - b[0]).abs(), (a[1] - b[1]).abs());
                    if ww > 1e-3 && hh > 1e-3 {
                        self.run(Origin::User, &format!("(body #:shape (box {ww} {hh}) #:at (v {cx} {cy}))"));
                    }
                }
            }
            Tool::Pin if resp.clicked() && xy => {
                let under = self.bodies_at(w);
                let form = match under.as_slice() {
                    [] => String::new(),
                    [one] => format!("(joint ground {one} #:at (v {} {}))", w[0], w[1]),
                    [front, back, ..] => format!("(joint {back} {front} #:at (v {} {}))", w[0], w[1]),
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
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.link_from = None;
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
            ui.horizontal(|ui| {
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
                    }
                }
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

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let demo = args.iter().position(|a| a == "--demo").and_then(|i| args.get(i + 1)).map(String::as_str);
    let shot = args.iter().position(|a| a == "--screenshot").and_then(|i| args.get(i + 1)).cloned();
    let script = args.iter().position(|a| a == "--lisp").and_then(|i| args.get(i + 1)).cloned();
    let opts = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1500.0, 920.0]), ..Default::default() };
    eframe::run_native(
        "Gradiance rewrite spike",
        opts,
        Box::new(move |_cc| {
            let mut app = App::new(demo, shot);
            if let Some(src) = script.and_then(|p| std::fs::read_to_string(p).ok()) {
                let r = app.lisp.eval(&mut app.sess, Origin::User, &src);
                app.log.push((format!("{r:?}").chars().take(300).collect(), r.is_ok()));
                app.refresh();
                if let Some(p) = app.sess.doc.find("P") {
                    app.traced.insert(p);
                    app.retrace();
                }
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
