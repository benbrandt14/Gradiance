use gradiance_series::*;
use rapier3d::prelude::*;
use std::time::{Duration, Instant};

fn ms(d: Duration) -> f64 { d.as_secs_f64() * 1e3 }

fn one(w: &PhysicsWorld, h: RigidBodyHandle, m: f32, i: f32, ex: &[Expr; 2]) -> [f32; 8] {
    let mut r = [0f32; NCH];
    extract_row(w, &[h], m, i, ex, &mut r);
    r
}
fn hash(w: &PhysicsWorld, bodies: &[RigidBodyHandle]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in bodies {
        let b = &w.bodies[*b];
        for f in [b.translation().x, b.translation().y, b.translation().z, b.rotation().x, b.rotation().w, b.linvel().x, b.linvel().y, b.linvel().z] {
            h = (h ^ f.to_bits() as u64).wrapping_mul(0x100000001b3);
        }
    }
    h
}
type Log = Vec<(u32, usize, [f32; 3])>;
enum Input<'a> { None, Live(&'a mut Log), Replay(&'a Log) }
/// probes: (body index, channel). `all_xy`: also record x,y of every body (channel set A).
fn run(steps: u32, probes: &[(usize, usize)], all_xy: bool, mut input: Input) -> (Vec<u8>, u64, Duration) {
    let mut sc = build_scene();
    let ex = [expr_speed(), expr_ke()];
    let mut bytes = Vec::new();
    let t0 = Instant::now();
    for s in 0..steps {
        match &mut input {
            Input::Live(log) if (100..=200).contains(&s) => {
                let v = [5.0 * (0.1 * s as f32).sin(), 3.0, 1.0];
                log.push((s, 77, v));
                sc.w.bodies[sc.bodies[77]].set_linvel(Vector::new(v[0], v[1], v[2]), true);
            }
            Input::Replay(log) => for (ls, b, v) in log.iter() { if *ls == s { sc.w.bodies[sc.bodies[*b]].set_linvel(Vector::new(v[0], v[1], v[2]), true); } },
            _ => {}
        }
        sc.w.step();
        if all_xy { for h in &sc.bodies { let p = sc.w.bodies[*h].translation(); bytes.extend_from_slice(&p.x.to_le_bytes()); bytes.extend_from_slice(&p.y.to_le_bytes()); } }
        for (b, c) in probes { let r = one(&sc.w, sc.bodies[*b], sc.mass, sc.inertia, &ex); bytes.extend_from_slice(&r[*c].to_le_bytes()); }
    }
    (bytes, hash(&sc.w, &sc.bodies), t0.elapsed())
}

fn main() {
    let steps: u32 = std::env::var("STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(3600);
    let bench_steps: u32 = 600;
    let mut rows: Vec<(String, String, String)> = vec![];

    // ---------- 1+2: recording and contacts ----------
    {
        let mut sc = build_scene();
        let ex = [expr_speed(), expr_ke()];
        let mut row = vec![0f32; 2000 * NCH];
        let mut st_naive = Store::new(2000 * NCH);
        let mut st_tiled = Store::new(2000 * NCH);
        let col = Collector::new();
        let mut ct = Contacts::new(16384);
        let (mut t_step, mut t_ext, mut t_naive, mut t_tiled, mut t_ct, mut t_orc) = (Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO);
        let mut oracle = vec![];
        let (mut maxlive, mut events, mut skip) = (0usize, 0usize, 0u32);
        for s in 0..bench_steps {
            let t = Instant::now();
            sc.w.step_with_events(&(), &col);
            t_step += t.elapsed();
            events += col.ev.lock().unwrap().len();
            let t = Instant::now();
            ct.apply(&col, s);
            t_ct += t.elapsed();
            let t = Instant::now();
            extract_row(&sc.w, &sc.bodies, sc.mass, sc.inertia, &ex, &mut row);
            t_ext += t.elapsed();
            let t = Instant::now();
            st_tiled.push_tiled(&row);
            t_tiled += t.elapsed();
            let t = Instant::now();
            st_naive.push_naive(&row);
            t_naive += t.elapsed();
            let t = Instant::now();
            oracle_pairs(&sc.w, &mut oracle);
            t_orc += t.elapsed();
            let live = ct.live_keys();
            if live != oracle {
                skip += 1;
                if skip < 4 { eprintln!("MISMATCH step {s}: tracker {} oracle {}", live.len(), oracle.len()); }
            }
            maxlive = maxlive.max(oracle.len());
        }
        st_tiled.flush();
        let n = bench_steps as f64;
        // verify tiled == naive
        let mut same = true;
        for c in (0..2000 * NCH).step_by(97) { for k in 0..bench_steps as usize { if st_naive.get(c, k).to_bits() != st_tiled.get(c, k).to_bits() { same = false; } } }
        println!("bench {bench_steps} steps: physics+events {:.2} ms/step", ms(t_step) / n);
        println!("extract(8ch x2000, incl 2 exprs) {:.3} ms | naive col write {:.3} | tiled write {:.3} | tiled==naive {same}", ms(t_ext) / n, ms(t_naive) / n, ms(t_tiled) / n);
        println!("contacts apply {:.4} ms | oracle scan (iterate narrow phase+sort) {:.3} ms | peak live pairs {maxlive} | events {events} | intervals {} | mismatches {skip}", ms(t_ct) / n, ms(t_orc) / n, ct.log.len());
        rows.push(("2000 bodies x 8 ch record (extract + tiled write)".into(), format!("{:.3} ms/step (extract {:.3} + tiled {:.3}); naive write {:.3}", (ms(t_ext) + ms(t_tiled)) / n, ms(t_ext) / n, ms(t_tiled) / n, (ms(t_ext)+ms(t_naive)) / n), "<=0.5".into()));
        rows.push((format!("contacts ({maxlive} live pairs peak), slot pool apply"), format!("{:.4} ms/step; equals narrow phase every step: {}", ms(t_ct) / n, skip == 0), "<=0.3".into()));
    }

    // ---------- 3: demand-driven replay ----------
    let probe_b = [(1234usize, 2usize), (1234, 6), (1234, 7)];
    let (a_bytes, a_hash, a_time) = run(steps, &[], true, Input::None);
    let (ref_bytes, ref_hash, _) = run(steps, &probe_b, true, Input::None);
    let a_len = 2000 * 2 * 4;
    // reference: per step [A row (a_len)] [B 3*4]; extract B stream and A stream
    let stride = a_len + 12;
    let (mut ref_a, mut ref_b) = (vec![], vec![]);
    for s in 0..steps as usize { ref_a.extend_from_slice(&ref_bytes[s * stride..s * stride + a_len]); ref_b.extend_from_slice(&ref_bytes[s * stride + a_len..(s + 1) * stride]); }
    let (rb, rh, rt) = run(steps, &probe_b, false, Input::None);
    let a_same = ref_a == a_bytes && ref_hash == a_hash;
    let b_same = rb == ref_b && rh == a_hash;
    println!("A run {:.2}s; replay-probe B {:.2}s ratio {:.2}; A reproducible {a_same}; B byte-identical {b_same} ({} bytes)", a_time.as_secs_f64(), rt.as_secs_f64(), rt.as_secs_f64() / a_time.as_secs_f64(), rb.len());
    rows.push((format!("replay backfill of channel set B ({steps} steps)"), format!("byte-identical={b_same}; replay {:.2}s vs run-A {:.2}s = {:.2}x", rt.as_secs_f64(), a_time.as_secs_f64(), rt.as_secs_f64() / a_time.as_secs_f64()), "identical; <=2x".into()));
    // drag
    let dprobe = [(77usize, 0usize), (77, 1), (77, 3), (78, 0), (78, 1)];
    let mut log: Log = vec![];
    let (d_live, d_lh, _) = run(steps, &dprobe, false, Input::Live(&mut log));
    let (d_rep, d_rh, d_rt) = run(steps, &dprobe, false, Input::Replay(&log));
    let (d_no, d_nh, _) = run(steps, &dprobe, false, Input::None);
    println!("drag log {} entries; replay-with-log identical {} hash {}; replay-without-log differs {}", log.len(), d_live == d_rep, d_lh == d_rh, d_no != d_live && d_nh != d_lh);
    let _ = d_rt;
    rows.push(("replay with input log (drag steps 100-200)".into(), format!("byte-identical={} (state hash {}); without log differs={}", d_live == d_rep, d_lh == d_rh, d_no != d_live), "identical".into()));

    // ---------- 4: pyramid ----------
    {
        let n = 10_000_000usize;
        let mut c = Column::new();
        let t = Instant::now();
        let mut s = 1u64;
        for i in 0..n {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1);
            c.push((i as f32 * 0.001).sin() * 10.0 + ((s >> 40) as f32 / 16777216.0 - 0.5));
        }
        let build = t.elapsed();
        let (raw, pyr) = c.bytes();
        let mut out = Vec::with_capacity(8192 * 4);
        let mut res = vec![];
        for (lo, hi) in [(0usize, n), (n / 4, n / 4 + 1_000_000), (n / 2, n / 2 + 20_000), (0, 3000)] {
            let mut ts = vec![];
            let mut lvl = 0;
            for _ in 0..200 { let t = Instant::now(); lvl = c.view(lo, hi, 2000, &mut out); ts.push(t.elapsed()); }
            ts.sort();
            res.push(format!("[{}..{}) level {} pts {} median {:.1} us p99 {:.1} us", lo, hi, lvl, out.len(), ts[100].as_secs_f64() * 1e6, ts[197].as_secs_f64() * 1e6));
        }
        println!("pyramid: 1e7 push+incremental pyramid {:.1} ms ({:.1} ns/sample); raw {:.1} MB pyramid {:.1} MB", ms(build), build.as_secs_f64() * 1e9 / n as f64, raw as f64 / 1e6, pyr as f64 / 1e6);
        for r in &res { println!("  view {r}"); }
        rows.push(("1e7-sample view redraw @2000px (M4)".into(), res[0].clone(), "<=2 ms".into()));
        rows.push(("pyramid memory".into(), format!("raw {:.1} MB + pyramid {:.1} MB (+{:.0}%)", raw as f64 / 1e6, pyr as f64 / 1e6, pyr as f64 / raw as f64 * 100.0), "-".into()));
    }

    // ---------- 5: event localization ----------
    {
        // projectile apex
        let mut w = PhysicsWorld::new();
        w.integration_parameters.dt = DT;
        for v0 in [1.0f32, 3.0, 10.0] {
        let mut w = PhysicsWorld::new();
        w.integration_parameters.dt = DT;
        let b = w.insert_body(RigidBodyBuilder::dynamic().linvel(Vector::new(0.0, v0, 0.0)));
        w.insert_collider(ColliderBuilder::ball(0.1).sensor(true), Some(b));
        let g = 9.81f32 as f64;
        let truth = v0 as f64 / g;
        let mut samp = vec![(0.0f64, w.bodies[b].translation().y as f64, w.bodies[b].linvel().y as f64)];
        for k in 1..=120 { w.step(); samp.push((k as f64 * DT as f64, w.bodies[b].translation().y as f64, w.bodies[b].linvel().y as f64)); }
        let mut res = (0.0, 0.0);
        for k in 0..samp.len() - 1 {
            let (a, c) = (samp[k], samp[k + 1]);
            if a.2 > 0.0 && c.2 <= 0.0 {
                let h = c.0 - a.0;
                let t_h = a.0 + brent(&|t| hermite(a.1, c.1, a.2, c.2, h, t).1, 0.0, h, 1e-14);
                let t_l = a.0 + brent(&|t| a.2 + (c.2 - a.2) * t / h, 0.0, h, 1e-14);
                res = ((t_h - truth).abs(), (t_l - truth).abs());
                println!("v0={v0} apex truth {truth:.9} hermite(y,vy) {t_h:.9} err {:.3e} | linear-vy {t_l:.9} err {:.3e}", res.0, res.1);
            }
        }
        rows.push((format!("projectile apex @60Hz v0={v0} (Brent on Hermite(y,vy)')"), format!("err {:.2e} s; linear-vy root err {:.2e} s", res.0, res.1), "<=1e-6 s".into()));
        }
        // circular motion zero crossings (kinematic spin; analytic crossings)
        let mut w = PhysicsWorld::new();
        w.integration_parameters.dt = DT;
        let om = 2.0f32;
        let b = w.insert_body(RigidBodyBuilder::kinematic_velocity_based().angvel(Vector::new(0.0, 0.0, om)));
        w.insert_collider(ColliderBuilder::ball(0.1).sensor(true), Some(b));
        let pt = |w: &PhysicsWorld| { let q = w.bodies[b].rotation(); let (x, y, z, ww) = (q.x as f64, q.y as f64, q.z as f64, q.w as f64); (1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y + ww * z)) };
        let mut sm = vec![]; // (t, x, dx/dt)
        for k in 0..=1200 { if k > 0 { w.step(); } let (px, py) = pt(&w); sm.push((k as f64 * DT as f64, px, -(om as f64) * py)); }
        // Rapier's angular integrator is not exact: measure the effective rate from the data (theta at t=1s)
        let th60 = { let q = (sm[60].1, sm[60].2 / -(om as f64)); q.1.atan2(q.0) };
        let om_eff = th60 / sm[60].0;
        println!("nominal omega 2, effective {om_eff:.9} (rel err {:.2e})", (om_eff - 2.0) / 2.0);
        let (mut maxe, mut cnt, mut maxn) = (0f64, 0, 0f64);
        for s in sm.iter_mut() { s.2 = s.2 / om as f64 * om_eff; }
        for k in 0..sm.len() - 1 {
            let (a, c) = (sm[k], sm[k + 1]);
            if (a.1 > 0.0) != (c.1 > 0.0) {
                let h = c.0 - a.0;
                let t = a.0 + brent(&|t| hermite(a.1, c.1, a.2, c.2, h, t).0, 0.0, h, 1e-14);
                let kk = ((t * om as f64 - std::f64::consts::FRAC_PI_2) / std::f64::consts::PI).round();
                let truth = (std::f64::consts::FRAC_PI_2 + kk * std::f64::consts::PI) / om_eff;
                let truth_nom = (std::f64::consts::FRAC_PI_2 + kk * std::f64::consts::PI) / om as f64;
                maxe = maxe.max((t - truth).abs()); maxn = maxn.max((t - truth_nom).abs()); cnt += 1;
            }
        }
        println!("circular x(t)=cos(wt): {cnt} zero crossings in 20 s, max err vs effective-rate truth {maxe:.3e} s, vs nominal analytic {maxn:.3e} s");
        rows.push((format!("zero crossings of rotating point ({cnt} crossings, 20 s)"), format!("max err {maxe:.2e} s vs measured-rate truth; {maxn:.2e} s vs nominal-omega analytic (Rapier angular integrator drift)"), "<=1e-6 s".into()));
    }

    println!("\n| criterion | measured | target |\n|---|---|---|");
    for (a, b, c) in rows { println!("| {a} | {b} | {c} |"); }
}
