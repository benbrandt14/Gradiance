use gradiance_doc::sexpr::{Sexp, read};
use gradiance_doc::{Document, Origin, Session};
use gradiance_lisp::Lisp;
use std::time::{Duration, Instant};
use steel::steel_vm::engine::Engine;

fn reg() -> std::sync::Arc<gradiance_doc::Registry> {
    gradiance_engine::registry()
}
fn rss_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let l = s.lines().find(|l| l.starts_with("VmHWM")).unwrap();
    l.split_whitespace().nth(1).unwrap().parse::<f64>().unwrap() / 1024.0
}
fn probe(label: &str, mut e: Engine) {
    println!("== item1 engine {label}");
    for p in [
        "(+ 1 2)", "(open-input-file \"/etc/hostname\")", "(read-to-string (open-input-file \"/etc/hostname\"))",
        "(command \"ls\" '())", "(require \"steel/process\")", "(require \"steel/filesystem\")", "(read-dir \"/\")",
        "(current-directory)", "(getenv \"HOME\")", "(system \"ls\")", "(read-line)", "(time/sleep-ms 1)", "(current-milliseconds)",
        "(file-exists? \"/etc/hostname\")", "(load \"/x.scm\")", "(require \"steel/time\")", "(thread/spawn (lambda () 1))", "(spawn-thread (lambda () 1))",
        "(display \"hi\")", "(exit 0)",
    ] {
        if p == "(exit 0)" { continue; }
        let r = e.compile_and_run_raw_program(p.to_string());
        match r {
            Ok(v) => println!("  REACHABLE {p} -> {:?}", v.last().map(|x| x.to_string()).unwrap_or_default().chars().take(40).collect::<String>()),
            Err(er) => println!("  blocked   {p} -> {}", er.to_string().lines().next().unwrap_or("").chars().take(70).collect::<String>()),
        }
    }
}

fn big_doc(n: usize) -> Document {
    let mut d = Document::new();
    let plane = d.of_kind("plane").next().unwrap().id;
    let mut pts = vec![];
    for i in 0..n / 2 {
        let id = d.add("point", vec![("at", gradiance_doc::model::v2(i as f64 * 0.013, (i as f64 * 0.7).sin() * 0.37)), ("plane", gradiance_doc::model::refv(plane)), ("name", Sexp::Str(format!("p\"{i}")))], if i % 3 == 0 { Origin::Agent } else { Origin::User });
        pts.push(id);
    }
    for i in 1..pts.len() {
        d.add("bar", vec![("a", gradiance_doc::model::refv(pts[i - 1])), ("b", gradiance_doc::model::refv(pts[i])), ("length", Sexp::Num(0.1234567891234 * i as f64))], Origin::Tool("t".into()));
    }
    d
}

fn walk(s: &Sexp, heads: &mut std::collections::BTreeSet<String>, syms: &mut std::collections::BTreeSet<String>, kinds: &mut std::collections::BTreeSet<&'static str>) {
    match s {
        Sexp::Num(n) => { kinds.insert(if *n == n.trunc() { "int" } else { "float(shortest roundtrip, no exponent)" }); }
        Sexp::Str(_) => { kinds.insert("string"); }
        Sexp::Sym(x) => { kinds.insert("symbol"); let k = if x.starts_with("tool:") { "tool:*".to_string() } else if x.starts_with("infer:") { "infer:*".into() } else { x.clone() }; if x.starts_with('#') || x.contains(':') || matches!(x.as_str(), "true"|"false"|"user"|"agent"|"script"|"optimizer") { syms.insert(k); } }
        Sexp::List(l) => { kinds.insert("list"); if let Some(h) = s.head() { heads.insert(h.to_string()); } for x in l { walk(x, heads, syms, kinds); } }
    }
}

fn main() {
    let which: Vec<String> = std::env::args().skip(1).collect();
    let all = which.is_empty();
    let on = |k: &str| all || which.iter().any(|w| w == k);
    if on("1") {
        probe("Engine::new()", Engine::new());
        probe("Engine::new_sandboxed()", Engine::new_sandboxed());
        let t = Instant::now(); let _ = Engine::new(); let a = t.elapsed();
        let t = Instant::now(); let _ = Engine::new_sandboxed(); println!("construct: new {:?} sandboxed {:?}", a, t.elapsed());
    }
    if on("2") {
        println!("== item2 budget (100 ms)");
        for (label, src) in [("tail-loop", "(define (lp) (lp)) (lp)"), ("named-let", "(let loop () (loop))"), ("arith-loop", "(define (lp n) (lp (+ n 1))) (lp 0)"), ("alloc-loop", "(define (lp acc) (lp (cons 1 acc))) (lp '())"), ("op-loop", "(define (lp) (point 0 0) (lp)) (lp)")] {
            let mut sess = Session::new(reg());
            let mut l = Lisp::new_sandboxed(reg());
            let mut lat = vec![];
            for _ in 0..5 {
                let t = Instant::now();
                let r = l.eval_budget(&mut sess, Origin::Script, src, Duration::from_millis(100));
                lat.push(t.elapsed().as_secs_f64() * 1e3);
                if lat.len() == 1 { println!("  {label}: err={:?}", r.err().map(|e| e.lines().next().unwrap_or("").chars().take(60).collect::<String>())); }
            }
            println!("  {label}: ms to return (deadline 100): {:?}  commits={}", lat.iter().map(|x| (x * 100.0).round() / 100.0).collect::<Vec<_>>(), sess.undo.len());
            // engine still usable after interrupt?
            let r = l.eval(&mut sess, Origin::Script, "(+ 1 2)");
            println!("  {label}: reusable after interrupt: {:?}", r);
            if label == "op-loop" { println!("  rss {:.0} MB", rss_mb()); }
        }
    }
    if on("3") {
        println!("== item3 collection caps");
        for src in ["(length (make-list 100000000 0))", "(vector-length (make-vector 100000000 0))", "(length (range 0 100000000))", "(string-length (make-string 100000000 #\\a))"] {
            let mut sess = Session::new(reg());
            let mut l = Lisp::new_sandboxed(reg());
            let t = Instant::now();
            let r = l.eval_budget(&mut sess, Origin::Script, src, Duration::from_millis(100));
            println!("  {src}: {:?} in {:.0} ms, peak rss {:.0} MB", r.map_err(|e| e.chars().take(50).collect::<String>()), t.elapsed().as_secs_f64() * 1e3, rss_mb());
        }
    }
    if on("8") {
        println!("== item8 applicable structs");
        let mut e = Engine::new_sandboxed();
        for src in ["(struct Callable (func) #:transparent #:prop:procedure 0) ((Callable (lambda (x) (* x 2))) 21)", "(struct P (a b)) ((P 1 2) 3)"] {
            println!("  {src} -> {:?}", e.compile_and_run_raw_program(src.to_string()).map(|v| v.last().map(|x| x.to_string())).map_err(|e| e.to_string().lines().next().unwrap_or("").to_string()));
        }
    }
    if on("5") || on("9") {
        println!("== item5 5000-node graph");
        let d = big_doc(5000);
        println!("  nodes {}", d.nodes.len());
        let t = Instant::now(); let text = d.print(); let tp = t.elapsed();
        let t = Instant::now(); let back = Document::read(&text).unwrap(); let tr = t.elapsed();
        println!("  print {:?} ({} bytes), read {:?}, exact={}, reprint identical={}", tp, text.len(), tr, back == d, back.print() == text);
        let mut sess = Session::new(reg());
        let mut l = Lisp::new_sandboxed(reg());
        let t = Instant::now();
        let r = l.eval(&mut sess, Origin::Script, &text);
        let te = t.elapsed();
        println!("  steel re-eval {:?} ok={} print-identical={} doc-equal={}", te, r.is_ok(), sess.doc.print() == text, *sess.doc == d);
        if let Err(e) = r { println!("  err {}", e.chars().take(200).collect::<String>()); }
        // reader on fixtures
        println!("== item9 reader on fixtures");
        let mut heads = Default::default(); let mut syms = Default::default(); let mut kinds = Default::default();
        let mut texts = vec![("5000-node".to_string(), text.clone())];
        for (n, src) in [("FOUR_BAR", gradiance_engine::fixtures::FOUR_BAR), ("TWO_PLANE", gradiance_engine::fixtures::TWO_PLANE), ("PENDULUM", gradiance_engine::fixtures::PENDULUM)] {
            let mut s = Session::new(reg());
            gradiance_engine::fixtures::run_forms(&mut s, Origin::User, src).unwrap();
            let _ = s.run(Origin::Agent, |r| { let _ = r.call("g:noop", &[]); Ok(()) });
            texts.push((n.to_string(), s.doc.print()));
        }
        for (n, t) in &texts {
            let d = Document::read(t);
            let ok = d.as_ref().map(|d| d.print() == *t).unwrap_or(false);
            println!("  {n}: read ok={} reprint-identical={}", d.is_ok(), ok);
            walk(&read(t).unwrap(), &mut heads, &mut syms, &mut kinds);
        }
        println!("  lexical kinds: {:?}\n  list heads: {:?}\n  special symbols: {:?}", kinds, heads, syms);
        for x in [f64::NAN, f64::INFINITY, -0.0, 1e20, 1e-7, 0.1 + 0.2] {
            let t = Sexp::Num(x).to_string();
            println!("  num {x:?} prints {t:?} reads {:?}", read(&t).map(|s| format!("{s:?}")));
        }
        let s = Sexp::Str("a\nb\\c\"d é".into()).to_string();
        println!("  string print {s:?} reads back equal={}", read(&s).map(|v| v == Sexp::Str("a\nb\\c\"d é".into())).unwrap_or(false));
    }
    if on("6") {
        println!("== item6 define-node");
        let mut sess = Session::new(reg());
        let mut l = Lisp::new_sandboxed(reg());
        let src = r#"
(define-node crank-rocker (d a b c)
  (let* ((o (point 0 0 #:ground #t #:name "O"))
         (q (point d 0 #:ground #t #:name "Q"))
         (pa (point a 0 #:name "A"))
         (pb (point (- d 0.05) (* 0.8 c) #:name "B"))
         (crank (bar o pa #:name "crank")))
    (bar pa pb #:length b)
    (bar pb q #:length c)
    crank))
(crank-rocker 0.4 0.1 0.35 0.3)
(crank-rocker 0.8 0.12 0.5 0.4)
"#;
        let r = l.eval(&mut sess, Origin::Script, src);
        println!("  eval {:?} undo={}", r.as_ref().map(|s| s.chars().take(30).collect::<String>()), sess.undo.len());
        let text = sess.doc.print();
        for line in text.lines().filter(|l| l.contains(" def ") || l.contains(" instance ") || l.contains("(from")).take(6) { println!("  > {}", line.chars().take(260).collect::<String>()); }
        let back = Document::read(&text).unwrap();
        println!("  data reader exact={}", back == *sess.doc);
        let mut s2 = Session::new(reg());
        let r2 = l.eval(&mut s2, Origin::Script, &text);
        println!("  steel re-eval ok={} identical={}", r2.is_ok(), s2.doc.print() == text);
        let ninst = sess.doc.of_kind("instance").count();
        let nexp = sess.doc.nodes.values().filter(|n| n.get("from").is_some()).count();
        println!("  def nodes {} instances {} expansion nodes tagged {}", sess.doc.of_kind("def").count(), ninst, nexp);
    }
    if on("7") {
        println!("== item7 1000-command batch");
        let mut src = String::from("(define p0 (point 0 0 #:ground #t))\n");
        for i in 1..500 { src.push_str(&format!("(define p{i} (point {} {}))\n(bar p{} p{i})\n", i as f64 * 0.01, (i as f64).sin() * 0.1, i - 1)); }
        src.push_str("(bar p0 p499)\n");
        let n_calls = src.matches("(point").count() + src.matches("(bar").count();
        for (label, mk) in [("Engine::new", false), ("sandboxed", true)] {
            let mut sess = Session::new(reg());
            let mut l = if mk { Lisp::new_sandboxed(reg()) } else { Lisp::new(reg()) };
            let t = Instant::now();
            let r = l.eval(&mut sess, Origin::Script, &src);
            println!("  {label}: {n_calls} calls in {:?} ok={} nodes={} undo={}", t.elapsed(), r.is_ok(), sess.doc.nodes.len(), sess.undo.len());
            if let Err(e) = r { println!("  {}", e.chars().take(200).collect::<String>()); }
        }
        let t = Instant::now(); let _ = Lisp::new_sandboxed(reg()); println!("  Lisp::new_sandboxed construct {:?}", t.elapsed());
    }
}
