//! Steel Lisp as the graph's text form and authoring language (DR-10).
//!
//! One run = one undo step: `%op` calls go to a staged document; on success
//! the staged document commits through `Session::commit`. Verbs are generated
//! from the registry (`(define (bar . args) (%op "bar" args))`), so a new op is
//! a new verb with no edit here.
//!
//! The canonical save is *also* valid Steel: `gradiance` and `node` are
//! macros that quote their bodies and hand the data to Rust. So the same text
//! is read by the data-only reader (DR-13) and evaluated by Steel.

use gradiance_doc::model::{Document, Origin, library_name};
use gradiance_doc::ops::{Registry, Run, Session};
use gradiance_doc::sexpr::{Sexp, read, read_all};
use serde_json::Value as Json;
use std::sync::{Arc, Mutex};
use steel::rvals::SteelVal;
use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;

struct Staged {
    doc: Document,
    journal: Vec<Sexp>,
    origin: Origin,
    origins: Vec<Origin>,
}

pub struct Lisp {
    engine: Engine,
    staged: Arc<Mutex<Option<Staged>>>,
    reg: Arc<Registry>,
}

pub fn steel_to_sexp(v: &SteelVal) -> Sexp {
    match v {
        SteelVal::NumV(n) => Sexp::Num(*n),
        SteelVal::IntV(i) => Sexp::Num(*i as f64),
        SteelVal::BoolV(b) => Sexp::sym(if *b { "true" } else { "false" }),
        SteelVal::StringV(s) => Sexp::Str(s.to_string()),
        SteelVal::SymbolV(s) => Sexp::sym(s.as_ref()),
        SteelVal::ListV(l) => Sexp::List(l.iter().map(steel_to_sexp).collect()),
        SteelVal::VectorV(l) => Sexp::List(l.iter().map(steel_to_sexp).collect()),
        other => {
            // Rationals and anything else: fall back on the printed form.
            let s = other.to_string();
            s.parse::<f64>().map(Sexp::Num).unwrap_or_else(|_| {
                if let Some((a, b)) = s.split_once('/')
                    && let (Ok(a), Ok(b)) = (a.parse::<f64>(), b.parse::<f64>())
                {
                    return Sexp::Num(a / b);
                }
                Sexp::Str(s)
            })
        }
    }
}

pub fn json_to_steel(v: &Json) -> SteelVal {
    match v {
        Json::Null => SteelVal::Void,
        Json::Bool(b) => SteelVal::BoolV(*b),
        Json::Number(n) => n.as_i64().map(|i| SteelVal::IntV(i as isize)).unwrap_or_else(|| SteelVal::NumV(n.as_f64().unwrap_or(f64::NAN))),
        Json::String(s) => SteelVal::StringV(s.as_str().into()),
        Json::Array(a) => SteelVal::ListV(a.iter().map(json_to_steel).collect()),
        // Objects become association lists: ((key value) ...).
        Json::Object(o) => SteelVal::ListV(o.iter().map(|(k, v)| SteelVal::ListV(vec![SteelVal::SymbolV(k.as_str().into()), json_to_steel(v)].into())).collect()),
    }
}

/// Verbs whose names Steel already uses; they get a `g:` prefix instead of
/// shadowing (FINDING: the vocabulary collides with Scheme's — `delete`,
/// `set`, `trace`, `range` — so "Lisp verbs = op names" is not free).
const RESERVED: &[&str] = &["delete", "set", "trace", "range", "check", "param"];

pub fn verb_name(op: &str) -> String {
    if RESERVED.contains(&op) { format!("g:{op}") } else { op.to_owned() }
}

const PRELUDE: &str = r#"
(define true #t)
(define false #f)
(define (v . xs) (cons 'v xs))
(define (box w h) (list 'box w h))
(define (circle r) (list 'circle r))
(define (capsule l r) (list 'capsule l r))
(define (qty n u) (list 'qty n u))
(define (deg x) (list 'deg x))
(define (interval lo hi nominal) (list 'range lo hi nominal))
(define (get key alist) (let ((hit (assoc key alist))) (if hit (cadr hit) #f)))
(define-syntax node (syntax-rules () [(_ rest ...) (%node (quote (rest ...)))]))
(define-syntax gradiance (syntax-rules () [(_ ver forms ...) (begin (%clear) forms ...)]))
(define (next n) (%next n))
(define-syntax library (syntax-rules () [(_ f ...) (begin (%library (quote (f ...))) f ...)]))
"#;

impl Lisp {
    pub fn new(reg: Arc<Registry>) -> Lisp {
        Self::with_engine(reg, Engine::new())
    }

    /// Sandboxed engine (S-6): no file/process/net modules.
    pub fn new_sandboxed(reg: Arc<Registry>) -> Lisp {
        let mut l = Self::with_engine(reg, Engine::new_sandboxed());
        // new_sandboxed leaves process spawning, stdin and sleep reachable; shadow them.
        let _ = l.engine.compile_and_run_raw_program(r#"(define (command . x) (error! "denied")) (define (spawn-process . x) (error! "denied")) (define (time/sleep-ms . x) (error! "denied")) (define (read-line . x) (error! "denied")) (define (load . x) (error! "denied"))"#.to_string());
        l
    }

    pub fn engine_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }

    /// Like `eval`, with a wall-clock budget enforced by a watchdog thread
    /// calling the VM's ThreadStateController::interrupt (checked every instruction).
    pub fn eval_budget(&mut self, session: &mut Session, origin: Origin, src: &str, budget: std::time::Duration) -> Result<String, String> {
        let ctl = self.engine.get_thread_state_controller();
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let d2 = done.clone();
        let c2 = ctl.clone();
        let h = std::thread::spawn(move || {
            let t0 = std::time::Instant::now();
            while t0.elapsed() < budget {
                if d2.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
            if !d2.load(std::sync::atomic::Ordering::Relaxed) {
                c2.interrupt();
            }
        });
        let r = self.eval(session, origin, src);
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = h.join();
        ctl.resume();
        r
    }

    pub fn with_engine(reg: Arc<Registry>, mut engine: Engine) -> Lisp {
        let staged: Arc<Mutex<Option<Staged>>> = Arc::new(Mutex::new(None));
        {
            let st = staged.clone();
            let reg2 = reg.clone();
            let call = move |args: &[SteelVal]| -> steel::rvals::Result<SteelVal> {
                let err = |m: String| steel::rerrs::SteelErr::new(steel::rerrs::ErrorKind::Generic, m);
                let op = match args.first() {
                    Some(SteelVal::StringV(s)) => s.to_string(),
                    _ => return Err(err("%op: op name".into())),
                };
                let items: Vec<Sexp> = match args.get(1) {
                    Some(SteelVal::ListV(l)) => l.iter().map(steel_to_sexp).collect(),
                    _ => vec![],
                };
                let mut guard = st.lock().map_err(|_| err("poisoned".into()))?;
                let s = guard.as_mut().ok_or_else(|| err("no run".into()))?;
                let mut run = Run { staged: std::mem::take(&mut s.doc), origin: s.origin.clone(), reg: &reg2, journal: std::mem::take(&mut s.journal) };
                let out = run.call(&op, &items);
                s.doc = run.staged;
                s.journal = run.journal;
                out.map(|j| json_to_steel(&j)).map_err(|e| err(e.to_string()))
            };
            engine.register_value("%op", SteelVal::anonymous_boxed_function(Arc::new(call)));
        }
        {
            let st = staged.clone();
            engine.register_fn("%node", move |data: SteelVal| -> Result<f64, String> {
                let s = steel_to_sexp(&data);
                let mut items = vec![Sexp::sym("node")];
                items.extend(s.as_list().unwrap_or(&[]).iter().cloned());
                let text = format!("(gradiance 1 {})", Sexp::List(items));
                let one = Document::read(&text).map_err(|e| e.to_string())?;
                let mut g = st.lock().map_err(|_| "poisoned".to_string())?;
                let s = g.as_mut().ok_or("no run")?;
                for (id, n) in one.nodes {
                    s.doc.next_id = s.doc.next_id.max(id + 1);
                    s.doc.nodes.insert(id, n);
                }
                Ok(0.0)
            });
        }
        {
            let st = staged.clone();
            engine.register_fn("%library", move |data: SteelVal| -> Result<f64, String> {
                let forms = steel_to_sexp(&data);
                let mut g = st.lock().map_err(|_| "poisoned".to_string())?;
                let s = g.as_mut().ok_or("no run")?;
                for f in forms.as_list().unwrap_or(&[]) {
                    s.doc.library_put(f.clone());
                }
                Ok(0.0)
            });
        }
        {
            let st = staged.clone();
            engine.register_fn("%origin-push", move |name: String| -> Result<f64, String> {
                let mut g = st.lock().map_err(|_| "poisoned".to_string())?;
                let s = g.as_mut().ok_or("no run")?;
                let prev = std::mem::replace(&mut s.origin, Origin::Macro(name));
                s.origins.push(prev);
                Ok(0.0)
            });
            let st = staged.clone();
            engine.register_fn("%origin-pop", move || -> Result<f64, String> {
                let mut g = st.lock().map_err(|_| "poisoned".to_string())?;
                let s = g.as_mut().ok_or("no run")?;
                if let Some(o) = s.origins.pop() {
                    s.origin = o;
                }
                Ok(0.0)
            });
        }
        {
            let st = staged.clone();
            engine.register_fn("%clear", move || -> Result<f64, String> {
                let mut g = st.lock().map_err(|_| "poisoned".to_string())?;
                let s = g.as_mut().ok_or("no run")?;
                s.doc.nodes.clear();
                s.doc.library.clear();
                Ok(0.0)
            });
        }
        {
            let st = staged.clone();
            engine.register_fn("%next", move |n: SteelVal| -> Result<f64, String> {
                let n = steel_to_sexp(&n).as_num().ok_or("next: number")?;
                let mut g = st.lock().map_err(|_| "poisoned".to_string())?;
                let s = g.as_mut().ok_or("no run")?;
                s.doc.next_id = s.doc.next_id.max(n as u64);
                Ok(n)
            });
        }
        {
            let st = staged.clone();
            engine.register_fn("print-doc", move || -> Result<String, String> {
                let g = st.lock().map_err(|_| "poisoned".to_string())?;
                Ok(g.as_ref().map(|s| s.doc.print()).unwrap_or_default())
            });
        }
        let _ = engine.compile_and_run_raw_program(PRELUDE.to_string());
        let mut verbs = String::new();
        for name in reg.ops.keys() {
            verbs.push_str(&format!("(define ({} . args) (%op \"{}\" args))\n", verb_name(name), name));
        }
        let _ = engine.compile_and_run_raw_program(verbs);
        Lisp { engine, staged, reg }
    }

    /// Evaluate `src` as one run: commits as one undo step, or not at all.
    pub fn eval(&mut self, session: &mut Session, origin: Origin, src: &str) -> Result<String, String> {
        if let Ok(mut g) = self.staged.lock() {
            *g = Some(Staged { doc: (*session.doc).clone(), journal: vec![], origin, origins: vec![] });
        }
        let mut lib_forms: Vec<Sexp> = vec![];
        let out = match read_all(src) {
            Ok(forms) if forms.iter().any(|f| library_name(f).is_some()) => {
                let mut last = Ok(vec![]);
                for f in &forms {
                    last = self.eval_form(f);
                    if last.is_err() {
                        break;
                    }
                    if library_name(f).is_some() {
                        lib_forms.push(f.clone());
                    }
                }
                last
            }
            _ => self.engine.compile_and_run_raw_program(src.to_string()),
        };
        let staged = self.staged.lock().ok().and_then(|mut g| g.take());
        match out {
            Ok(vals) => {
                if let Some(mut s) = staged {
                    for f in lib_forms {
                        s.doc.library_put(f);
                    }
                    session.commit(s.doc, s.journal);
                }
                Ok(vals.last().filter(|v| !matches!(v, SteelVal::Void)).map(|v| v.to_string()).unwrap_or_default())
            }
            Err(e) => Err(e.to_string()),
        }
    }

    /// Evaluate one form; a function `define` is then wrapped so objects made
    /// by calling it carry `Origin::Macro(name)`.
    fn eval_form(&mut self, f: &Sexp) -> Result<Vec<SteelVal>, steel::rerrs::SteelErr> {
        let out = self.engine.compile_and_run_raw_program(f.to_string())?;
        if f.head() == Some("define")
            && let Some(name) = library_name(f)
            && matches!(f.as_list().and_then(|l| l.get(1)), Some(Sexp::List(_)))
        {
            self.engine.compile_and_run_raw_program(format!(
                "(set! {name} (let ((orig {name})) (lambda args (%origin-push \"{name}\") (let ((r (apply orig args))) (%origin-pop) r))))"
            ))?;
        }
        Ok(out)
    }

    /// Opening a document: evaluate its library (definitions only). Objects
    /// are NOT regenerated; they are already nodes in the document.
    pub fn load_library(&mut self, doc: &Document) -> Result<(), String> {
        for f in &doc.library {
            self.eval_form(f).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn registry(&self) -> &Registry {
        &self.reg
    }
}

/// Is a form data-only (readable by the non-Steel reader)?
pub fn data_only(src: &str) -> bool {
    read(src).is_ok()
}
