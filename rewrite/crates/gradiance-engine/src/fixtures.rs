//! Fixture scenes, written as op forms (the same text the Lisp console and
//! MCP `execute` accept). Each form is `(op args...)`; refs are by name.

use gradiance_doc::model::Origin;
use gradiance_doc::ops::{OpError, Session};
use gradiance_doc::sexpr::read_all;

/// Run a sequence of op forms as one undo step (no Steel involved).
pub fn run_forms(s: &mut Session, origin: Origin, src: &str) -> Result<(), OpError> {
    let forms = read_all(src).map_err(|e| OpError::Bad { op: "read".into(), msg: e.to_string() })?;
    s.run(origin, |r| {
        for f in &forms {
            let l = f.as_list().unwrap_or(&[]);
            let op = l.first().and_then(|x| x.as_sym()).unwrap_or("");
            r.call(op, &l[1..])?;
        }
        Ok(())
    })
}

/// Planar four-bar skeleton (Grashof crank-rocker) with a coupler point P.
pub const FOUR_BAR: &str = r#"
(point 0 0 #:ground true #:name O)
(point 0.4 0 #:ground true #:name Q)
(point 0.1 0 #:name A)
(point 0.36 0.296 #:name B)
(point 0.2 0.25 #:name P)
(bar O A #:name crank)
(bar A B #:length 0.35 #:name coupler)
(bar B Q #:length 0.3 #:name rocker)
(bar A P)
(bar B P)
(driver crank #:name input)
"#;

/// Success criterion 2: a crank on one plane driving a slider on a
/// perpendicular plane — no DOF typed. The rod is drawn on the XY layer; the
/// cross-plane joint is a nogood whose default retraction releases it.
pub const TWO_PLANE: &str = r#"
(plane #:name side #:origin (v 0.25 0 0) #:normal (v 1 0 0) #:xaxis (v 0 0 1))
(layer #:name side-front #:plane side #:near 0 #:far 0.02)
(body #:name crank #:shape (box 0.1 0.02) #:at (v 0.025 0) #:density 500)
(body #:name rod #:shape (box 0.05 0.01) #:at (v 0.15 0) #:density 500)
(body #:name slider #:layer side-front #:shape (box 0.04 0.04) #:at (v 0.3 0) #:density 500)
(joint ground crank #:at (v 0 0) #:motor 6.283185307179586 #:name drive)
(joint crank rod #:at (v 0.05 0 0) #:name pin)
(joint rod slider #:at (v 0.25 0 0.3) #:name link)
(joint ground slider #:kind slider #:axis (v 0 0 1) #:at (v 0.25 0 0.3) #:name rail)
"#;

/// A pendulum (passive, conservative): energy-drift reference.
pub const PENDULUM: &str = r#"
(body #:name bob #:shape (box 0.2 0.02) #:at (v 0.1 0) #:density 800)
(joint ground bob #:at (v 0 0) #:name pivot)
"#;

/// S-11: a dynamic turntable frame (horizontal plane, hinged to the ground
/// about the vertical axis) carrying a tilted child frame (fixed joint to the
/// turntable body) with a box stack and a pendulum on it.
pub const NESTED: &str = r#"
(plane #:name turntable #:origin (v 0 0 0) #:normal (v 0 1 0) #:xaxis (v 1 0 0) #:motion dynamic #:joint hinge #:axis (v 0 1 0) #:pivot (v 0 0 0) #:mass 20 #:inertia (v 2 2 4) #:spin 1.0)
(plane #:name tray #:parent turntable #:origin (v 0.6 0.05 0) #:normal (v 0 -0.3420201433256687 0.9396926207859084) #:xaxis (v 1 0 0) #:motion dynamic #:mass 5 #:inertia (v 0.2 0.2 0.4))
(body #:name tray-floor #:plane tray #:shape (box 1.6 0.04) #:at (v 0 -0.02) #:motion static #:friction 0.8)
(body #:name b1 #:plane tray #:shape (box 0.1 0.1) #:at (v -0.2 0.05) #:density 500 #:friction 0.8)
(body #:name b2 #:plane tray #:shape (box 0.1 0.1) #:at (v -0.2 0.15) #:density 500 #:friction 0.8)
(body #:name b3 #:plane tray #:shape (box 0.1 0.1) #:at (v -0.2 0.25) #:density 500 #:friction 0.8)
(body #:name pivot #:plane tray #:shape (box 0.02 0.02) #:at (v 0.2 0.4) #:motion static)
(body #:name bob #:plane tray #:shape (box 0.2 0.02) #:at (v 0.3 0.4) #:density 800)
(joint pivot bob #:at (v 0.2 0.4) #:name pin)
"#;

/// S-11: two non-parallel frames (the default XY plane and a YZ wall plane).
/// A crate slides down a ramp on XY, off its end onto a platform of the wall
/// frame (contact across frames) and is tied by a spring to a light weight on
/// the wall frame (spring across frames).
pub const CROSS: &str = r#"
(plane #:name wall #:origin (v 0.8 0 0) #:normal (v 1 0 0) #:xaxis (v 0 0 -1))
(body #:name ramp #:shape (box 0.8 0.04) #:at (v 0 0.5) #:angle -0.35 #:motion static #:friction 0.02)
(body #:name crate #:shape (box 0.1 0.1) #:at (v -0.3 0.685) #:angle -0.35 #:density 500 #:friction 0.02)
(body #:name platform #:plane wall #:shape (box 0.4 0.04) #:at (v 0 0.12) #:near 0 #:far 0.4 #:motion static)
(body #:name weight #:plane wall #:shape (box 0.06 0.06) #:at (v 0 0.2) #:density 100)
(spring crate weight #:k 1.5 #:rest 0.5 #:damping 0.1 #:name tie)
"#;

/// S-11: a sphere frame with three bodies on it (spherical joint to its
/// centre) and a planar floor frame the bodies can hit.
pub const GLOBE: &str = r#"
(sphere-frame globe #:center (v 0 1 0) #:radius 0.5 #:normal (v 0 0 1) #:xaxis (v 1 0 0))
(plane #:name floor #:origin (v 0 0.485 0) #:normal (v 0 1 0) #:xaxis (v 1 0 0))
(body #:name floor-slab #:plane floor #:shape (box 1.4 1.4) #:at (v 0 0) #:motion static)
(body #:name g1 #:plane globe #:shape (box 0.18 0.14) #:at (v -1.2 0.3) #:density 500)
(body #:name g2 #:plane globe #:shape (box 0.16 0.16) #:at (v -2.2 0.6) #:density 500 #:angle 0.5)
(body #:name g3 #:plane globe #:shape (circle 0.07) #:world (v 0.3 1.3 0.2) #:density 500)
(body #:name g4 #:plane globe #:shape (box 0.2 0.1) #:at (v 0.4 1.0) #:density 500)
(body #:name g5 #:plane globe #:shape (circle 0.06) #:at (v 2.4 0.2) #:density 500)
"#;
