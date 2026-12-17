use steel::steel_vm::engine::Engine;
fn run(e: &mut Engine, p: &str) {
    println!("  {p} -> {:?}", e.compile_and_run_raw_program(p.to_string()).map(|v| v.last().map(|x| x.to_string())).map_err(|e| e.to_string().lines().next().unwrap_or("").chars().take(90).collect::<String>()));
}
fn main() {
    println!("new_raw:");
    let mut e = Engine::new_raw();
    for p in ["(+ 1 2)", "(list 1 2)", "(define-syntax m (syntax-rules () [(_ x) x])) (m 3)", "(command \"echo\" '())"] { run(&mut e, p); }
    println!("sandboxed + shadowing:");
    let mut e = Engine::new_sandboxed();
    for p in ["(define (command . x) (error! \"no\")) (define (spawn-process . x) (error! \"no\")) (define (time/sleep-ms . x) (error! \"no\")) (define (read-line . x) (error! \"no\"))", "(spawn-process 1)", "(command \"echo\" '())", "(+ 1 2)"] { run(&mut e, p); }
}
