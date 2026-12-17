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
