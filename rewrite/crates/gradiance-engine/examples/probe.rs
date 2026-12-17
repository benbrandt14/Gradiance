use gradiance_doc::{Origin, Session, Sexp};
use gradiance_engine::{fixtures, registry};

fn q(s: &Session, op: &str, args: &str) -> serde_json::Value {
    let items = gradiance_doc::sexpr::read_all(args).unwrap();
    s.peek(Origin::Agent, op, &items).unwrap_or_else(|e| serde_json::json!({"error": e.to_string()}))
}
fn short(v: &serde_json::Value) -> String {
    let mut v = v.clone();
    if let Some(r) = v.get_mut("result").and_then(|r| r.as_object_mut()) { r.remove("points"); }
    if let Some(o) = v.as_object_mut() { let n = o.get("assumed").and_then(|a| a.as_array()).map_or(0, |a| a.len()); o.insert("assumed".into(), serde_json::json!(format!("{n} items"))); }
    let s = serde_json::to_string(&v).unwrap();
    s.chars().take(1500).collect()
}
fn main() {
    let mut s = Session::new(registry());
    fixtures::run_forms(&mut s, Origin::Script, fixtures::FOUR_BAR).unwrap();
    println!("FOUR-BAR check: {}\n", short(&q(&s, "check", "")));
    println!("FOUR-BAR trace P: {}\n", short(&q(&s, "trace", "P #:samples 90")));
    let mut t = Session::new(registry());
    fixtures::run_forms(&mut t, Origin::User, fixtures::TWO_PLANE).unwrap();
    println!("TWO-PLANE check: {}\n", short(&q(&t, "check", "")));
    println!("TWO-PLANE rollout: {}\n", short(&q(&t, "rollout", "#:duration 2 #:record (slider) #:expect ((slider z #:max 0.3 #:tol 0.005))")));
    println!("TWO-PLANE verify: {}\n", short(&q(&t, "verify-trace", "slider #:seconds 2")));
    let mut p = Session::new(registry());
    fixtures::run_forms(&mut p, Origin::User, fixtures::PENDULUM).unwrap();
    println!("PENDULUM rollout: {}\n", short(&q(&p, "rollout", "#:duration 10 #:record (bob)")));
    let _ = Sexp::sym("x");
    
}
