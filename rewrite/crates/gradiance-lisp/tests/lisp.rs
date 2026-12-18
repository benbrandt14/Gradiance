use gradiance_doc::{Origin, Session};
use gradiance_lisp::Lisp;

fn reg() -> std::sync::Arc<gradiance_doc::Registry> {
    std::sync::Arc::new(gradiance_doc::ops::core_registry())
}

#[test]
fn builds_a_four_bar_and_round_trips() {
    let mut s = Session::new(reg());
    let mut l = Lisp::new(reg());
    let src = r#"
(define (four-bar d a b c)
  (let* ((o (point 0 0 #:ground #t #:name "O"))
         (q (point d 0 #:ground #t #:name "Q"))
         (pa (point a 0 #:name "A"))
         (pb (point (- d 0.05) (* 0.8 c) #:name "B"))
         (crank (bar o pa #:name "crank")))
    (bar pa pb #:length b)
    (bar pb q #:length c)
    (driver crank)
    crank))
(four-bar 0.4 0.1 0.35 0.3)
"#;
    let r = l.eval(&mut s, Origin::Script, src);
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(s.undo.len(), 1, "one run = one undo step");
    let text = s.doc.print();
    eprintln!("{text}");
    // Data-only reader round trip.
    let back = gradiance_doc::Document::read(&text).unwrap();
    assert_eq!(back, *s.doc);
    // Steel evaluates the same text back into an equal document.
    let mut s2 = Session::new(reg());
    let r2 = l.eval(&mut s2, Origin::Script, &text);
    assert!(r2.is_ok(), "{r2:?}");
    assert_eq!(s2.doc.print(), text);
}

#[test]
fn a_failed_run_commits_nothing() {
    let mut s = Session::new(reg());
    let mut l = Lisp::new(reg());
    let r = l.eval(&mut s, Origin::Script, "(point 0 0) (bar 999 998)");
    assert!(r.is_err());
    assert_eq!(s.undo.len(), 0);
}

const FB: &str = r#"
(define (four-bar d a b c)
  (let* ((o (point 0 0 #:ground #t #:name "O"))
         (q (point d 0 #:ground #t #:name "Q"))
         (pa (point a 0 #:name "A"))
         (pb (point (- d 0.05) (* 0.8 c) #:name "B"))
         (crank (bar o pa #:name "crank")))
    (bar pa pb #:length b)
    (bar pb q #:length c)
    crank))
"#;

#[test]
fn library_survives_save_and_reopen_without_regenerating_objects() {
    let mut s = Session::new(reg());
    let mut l = Lisp::new(reg());
    l.eval(&mut s, Origin::User, FB).unwrap();
    assert_eq!(s.doc.library.len(), 1);
    l.eval(&mut s, Origin::User, "(four-bar 0.4 0.1 0.35 0.3) (four-bar 0.8 0.12 0.5 0.4)").unwrap();
    assert!(s.doc.nodes.values().any(|n| n.props.values().any(|p| p.by == Origin::Macro("four-bar".into()))), "provenance names the macro");
    // Library entries are not nodes.
    assert!(s.doc.of_kind("def").next().is_none() && s.doc.of_kind("instance").next().is_none());
    // Redefinition replaces in place.
    l.eval(&mut s, Origin::User, FB).unwrap();
    assert_eq!(s.doc.library.len(), 1);
    let text = s.doc.print();
    assert!(text.contains("(library"));
    // Data-only reader: exact, nothing evaluated.
    assert_eq!(gradiance_doc::Document::read(&text).unwrap(), *s.doc);
    // Steel re-eval of the canonical text: identical print.
    let mut s2 = Session::new(reg());
    let mut l2 = Lisp::new(reg());
    l2.eval(&mut s2, Origin::Script, &text).unwrap();
    assert_eq!(s2.doc.print(), text);
    // Reopen in a fresh Lisp: library callable, objects untouched, print identical.
    let mut s3 = Session::new(reg());
    let mut l3 = Lisp::new(reg());
    let d = gradiance_doc::Document::read(&text).unwrap();
    let n = d.nodes.len();
    l3.load_library(&d).unwrap();
    s3.replace(d);
    assert_eq!(s3.doc.nodes.len(), n);
    assert_eq!(s3.doc.print(), text);
    l3.eval(&mut s3, Origin::User, "(four-bar 0.5 0.1 0.4 0.3)").unwrap();
    assert_eq!(s3.doc.nodes.len(), n + 7);
}
