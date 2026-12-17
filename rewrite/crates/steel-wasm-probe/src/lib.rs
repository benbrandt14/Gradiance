pub fn run() -> usize { let mut e = steel::steel_vm::engine::Engine::new_sandboxed(); e.compile_and_run_raw_program("(+ 1 2)".to_string()).map(|v| v.len()).unwrap_or(0) }
