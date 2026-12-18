use arc_swap::ArcSwap;
use gradiance_kinematics::{mech::trace, solve::*, synth::Rng};
use gradiance_studies::*;
use rayon::prelude::*;
use std::sync::Arc;
use std::time::Instant;

fn pool(n: usize) -> rayon::ThreadPool { rayon::ThreadPoolBuilder::new().num_threads(n).build().unwrap() }

fn part_a() {
    println!("## A");
    let mut rng = Rng::new(7);
    let ps: Vec<Vec<f64>> = (0..1000).map(|_| random_fourbar(&mut rng)).collect();
    let mut res = vec![];
    for th in [1, 2] {
        let pl = pool(th);
        let t = Instant::now();
        let k: Vec<u64> = pl.install(|| ps.par_iter().map(|p| hash_pts(&fourbar_curve(p, 360).unwrap())).collect());
        let tk = t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        let r: Vec<u64> = pl.install(|| ps.par_iter().map(|p| hash_pts(&rapier_rollout(p, 240))).collect());
        let tr = t.elapsed().as_secs_f64() * 1e3;
        println!("threads={th} kin_curves_ms={tk:.1} rapier_rollouts_ms={tr:.0}");
        res.push((k, r));
    }
    println!("kin bit-identical 1v2: {}", res[0].0 == res[1].0);
    println!("rapier bit-identical 1v2: {}", res[0].1 == res[1].1);
    // run-to-run
    let pl = pool(2);
    let r2: Vec<u64> = pl.install(|| ps.par_iter().map(|p| hash_pts(&rapier_rollout(p, 240))).collect());
    println!("rapier 2-thread rerun identical: {}", r2 == res[1].1);
    // sanity: rapier vs kinematic coupler (first sample)
    let p = &ps[0];
    let rr = rapier_rollout(p, 240);
    let kc = fourbar_curve(p, 120).unwrap(); // theta=2pi*k/120 per step => 1 rev/s at 120Hz
    // motor TAU rad/s, step k+1 => theta = TAU*(k+1)/120
    let mut mx = 0.0f64;
    for k in 0..240 { let q = kc[(k + 1) % 120]; mx = mx.max(((rr[k][0] - q[0]).powi(2) + (rr[k][1] - q[1]).powi(2)).sqrt()); }
    println!("rapier vs kinematic max dev (sample 0, coupler pt, ground=1): {mx:.4}");
}

type Col = Arc<Vec<f32>>;
struct World { cols: Vec<Col>, shape: Arc<Vec<u32>> }
const CHUNK: usize = 1024;
struct Chunked { cols: Vec<Arc<Vec<Arc<Vec<f32>>>>> }

fn part_b() {
    println!("## B");
    for n in [10_000usize, 50_000] {
        let w0 = World { cols: (0..7).map(|c| Arc::new((0..n).map(|i| (i + c) as f32).collect())).collect(), shape: Arc::new(vec![0; n]) };
        let cell = ArcSwap::from_pointee(w0);
        let src: Vec<f32> = (0..n).map(|i| i as f32 * 0.5).collect();
        let held = |hold: bool, pct: f64, cell: &ArcSwap<World>| -> f64 {
            let mut mask = vec![false; n];
            let k = ((n as f64) * pct) as usize;
            let stride = n / k.max(1);
            for i in 0..k { mask[(i * stride).min(n - 1)] = true; }
            let reps = 50;
            let mut tot = 0.0;
            for r in 0..reps {
                let reader = if hold { Some(cell.load_full()) } else { None }; // reader pinning old snapshot
                let t = Instant::now();
                let cur = cell.load_full();
                let mut cols: Vec<Col> = cur.cols.clone();
                drop(cur);
                for c in cols.iter_mut() {
                    if mask.iter().any(|&m| m) {
                        let v = Arc::make_mut(c);
                        for (i, m) in mask.iter().enumerate() { if *m { v[i] = src[i] + r as f32; } }
                    }
                }
                let shape = cell.load().shape.clone();
                cell.store(Arc::new(World { cols, shape }));
                tot += t.elapsed().as_secs_f64();
                drop(reader);
            }
            tot / reps as f64 * 1e3
        };
        for pct in [0.01, 0.10, 1.0] {
            println!("n={n} dirty={:>3.0}% publish_ms: reader-held(COW copy)={:.3} no-reader(in-place)={:.3}", pct * 100.0, held(true, pct, &cell), held(false, pct, &cell));
        }
        // chunked COW
        let mut ch = Chunked { cols: (0..7).map(|_| Arc::new((0..n.div_ceil(CHUNK)).map(|_| Arc::new(vec![0.0f32; CHUNK])).collect())).collect() };
        for pct in [0.01, 0.10, 1.0] {
            let k = ((n as f64) * pct) as usize; let stride = n / k.max(1);
            let rows: Vec<usize> = (0..k).map(|i| (i * stride).min(n - 1)).collect();
            let mut tot = 0.0; let reps = 50;
            for r in 0..reps {
                let pin = ch.cols.clone(); // reader holds previous
                let t = Instant::now();
                for c in ch.cols.iter_mut() {
                    let outer = Arc::make_mut(c);
                    for &i in &rows { let chk = Arc::make_mut(&mut outer[i / CHUNK]); chk[i % CHUNK] = r as f32; }
                }
                tot += t.elapsed().as_secs_f64(); drop(pin);
            }
            println!("n={n} dirty={:>3.0}% chunked({CHUNK}) publish_ms(reader-held, excl. swap)={:.3}", pct * 100.0, tot / reps as f64 * 1e3);
        }
        let t = Instant::now(); let mut s = 0usize;
        for _ in 0..100_000 { s += cell.load().cols.len(); }
        println!("n={n} reader snapshot (arc-swap load) ns={:.1} ({s})", t.elapsed().as_secs_f64() * 1e9 / 100_000.0);
        let t = Instant::now(); for _ in 0..10_000 { s += cell.load_full().cols.len(); }
        println!("n={n} reader load_full (Arc clone) ns={:.1}", t.elapsed().as_secs_f64() * 1e9 / 10_000.0);
    }
}

fn hidden() -> Vec<f64> { vec![0.27, 1.35, 1.1, 0.4, 0.6] }
fn part_c() {
    println!("## C");
    let h = hidden();
    let tc = fourbar_curve(&h, 64).unwrap();
    for (name, phase) in [("phase-known (angle-parametrised)", true), ("phase-free (chamfer)", false)] {
        let cost = |x: &[f64]| -> f64 {
            if x[0] < 0.05 || x[1] < 0.3 || x[2] < 0.3 || x[0] > 1.0 || x[1] > 3.0 || x[2] > 3.0 { return 1e3; }
            match fourbar_curve(x, 64) { Some(c) => if phase { angle_rms(&c, &tc) } else { chamfer(&c, &tc) }, None => 1e3 }
        };
        let mut ok = 0; let mut evs = vec![]; let mut ts = vec![];
        for seed in 0..10u64 {
            let mut rng = Rng::new(100 + seed);
            let x0: Vec<f64> = vec![0.1 + 0.5 * rng.f(), 0.6 + 1.4 * rng.f(), 0.6 + 1.4 * rng.f(), -0.5 + 1.5 * rng.f(), -1.0 + 2.0 * rng.f()];
            let t = Instant::now();
            let r = cmaes(&cost, &x0, 0.3, 20_000, 1e-9, Instant::now() + std::time::Duration::from_secs(60), 1000 + seed);
            let dt = t.elapsed().as_secs_f64() * 1e3;
            let err = (0..5).map(|i| ((r.x[i] - h[i]) / h[i]).abs()).take(3).fold(0.0, f64::max);
            let perr = ((r.x[3] - h[3]).abs() + (r.x[4] - h[4]).abs()) / 2.0;
            let good = err < 0.01 && perr < 0.01;
            // evals to first reach cost 1e-4 (curve ok) 
            println!("  {name} seed={seed} evals={} cost={:.2e} max_len_rel_err={:.2e} pt_abs_err={:.2e} {:.0}ms {}", r.evals, r.f, err, perr, dt, if good { "OK" } else { "MISS" });
            if good { ok += 1; evs.push(r.evals); ts.push(dt); }
        }
        println!("{name}: success {ok}/10, evals(ok runs) median={:?}, mean_ms={:.0}", { let mut e = evs.clone(); e.sort(); e.get(e.len() / 2).copied() }, ts.iter().sum::<f64>() / ts.len().max(1) as f64);
    }
}

const SGS: [[f64; 5]; 32] = { let mut o = [[0.0; 5]; 32]; let mut m = 0; while m < 32 { let mut k = 0; while k < 5 { o[m][k] = if (m >> k) & 1 == 1 { -1.0 } else { 1.0 }; k += 1; } m += 1; } o };
fn stats(c: &[P2]) -> (f64, f64, f64) {
    let (xmin, xmax) = c.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p[0]), a.1.max(p[0])));
    let (ymin, ymax) = c.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p[1]), a.1.max(p[1])));
    // flat-bottom fraction: samples with y within 5% of height of the minimum
    let hgt = ymax - ymin;
    let flat = c.iter().filter(|p| p[1] < ymin + 0.05 * hgt).count() as f64 / c.len() as f64;
    (xmax - xmin, hgt, flat)
}
fn part_d() {
    println!("## D");
    let mut best = None;
    for (m, sg) in SGS.iter().enumerate() {
        if let Some(c) = jansen_curve(&JANSEN, 360, *sg) {
            let (w, h, fl) = stats(&c);
            // jump check
            let mut mx = 0.0f64; let mut sum = 0.0;
            for i in 0..360 { let (a, b) = (c[i], c[(i + 1) % 360]); let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt(); mx = mx.max(d); sum += d; }
            println!("  signs={m:05b} width={w:.1} height={h:.1} flat_bottom_frac={fl:.2} max_step/mean_step={:.1}", mx / (sum / 360.0));
            if best.as_ref().is_none_or(|(_, bf, _): &(usize, f64, Vec<P2>)| fl > *bf) && mx / (sum / 360.0) < 4.0 && h > 5.0 { best = Some((m, fl, c)); }
        }
    }
    let Some((m, _, c0)) = best else { println!("no assembling branch found"); return };
    let sg = SGS[m];
    let (w, h, fl) = stats(&c0);
    let ymin = c0.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
    println!("chosen signs={m:05b}: stroke width {w:.1}, lift height {h:.1}, flat-bottom fraction {fl:.2}, foot y_min={ymin:.1}");
    let tgt = jansen_curve(&JANSEN, 64, sg).unwrap();
    let mut results = vec![];
    for seed in 0..5u64 {
        let mut rng = Rng::new(900 + seed);
        let (start, e0) = loop {
            let s: Vec<f64> = JANSEN.iter().map(|x| x * (1.0 + 0.2 * (2.0 * rng.f() - 1.0))).collect();
            if let Some(c) = jansen_curve(&s, 64, sg) { break (s, chamfer(&c, &tgt)); }
        };
        let cost = |x: &[f64]| -> f64 {
            if x.iter().any(|v| *v < 1.0) { return 1e3; }
            match jansen_curve(x, 64, sg) { Some(c) => chamfer(&c, &tgt), None => 1e3 }
        };
        let t = Instant::now();
        let sig = 0.1 * 40.0;
        let r = cmaes(&cost, &start, sig, 50_000_000, e0 * 0.01, Instant::now() + std::time::Duration::from_secs(30), 5000 + seed);
        let dt = t.elapsed().as_secs_f64();
        // time-to-10%
        let t10 = r.trace.iter().find(|(_, f)| *f <= 0.1 * e0).map(|x| x.0);
        println!("  seed={seed} start_err={e0:.3} final_err={:.4} ratio={:.4} evals={} t={dt:.2}s evals_to_10%={:?} {}", r.f, r.f / e0, r.evals, t10, if r.f <= 0.1 * e0 { "PASS" } else { "FAIL" });
        results.push(r.f <= 0.1 * e0);
    }
    println!("D pass {}/5", results.iter().filter(|x| **x).count());
}

fn four_bar(l: [f64; 4], th: f64) -> Option<(System, usize)> {
    // ground (0,0),(g,0); crank l1, coupler l2, rocker l3; start pose at th.
    let z = [0.0, 0.0, 1.0];
    let g = l[0];
    let a = [l[1] * th.cos(), l[1] * th.sin()];
    let b = dyad(a, l[2], [g, 0.0], l[3], 1.0)?;
    let mut s = System::default();
    let tag = |w| Tag { node: 0, what: w };
    s.pts = vec![[0.0; 3], [g, 0.0, 0.0], [a[0], a[1], 0.0], [b[0], b[1], 0.0]];
    s.fixed = vec![true, true, false, false];
    for p in 2..4 { s.cons.push((Con::OnPlane { p, o: [0.0; 3], n: z }, tag("planar"))); }
    s.cons.push((Con::Dist { a: 0, b: 2, len: l[1] }, tag("bar")));
    s.cons.push((Con::Dist { a: 2, b: 3, len: l[2] }, tag("bar")));
    s.cons.push((Con::Dist { a: 3, b: 1, len: l[3] }, tag("bar")));
    s.cons.push((Con::Crank { c: 0, t: 2, n: z, u: [1.0, 0.0, 0.0], theta: th }, tag("driver")));
    s.solve(50, 1e-12);
    Some((s, 3))
}
static SAMPLES_CELL: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
#[allow(non_snake_case)] fn SAMPLES_f() -> usize { *SAMPLES_CELL.get_or_init(|| std::env::var("E_SAMPLES").ok().and_then(|v| v.parse().ok()).unwrap_or(180)) }
fn part_e() {
    let samples_env: usize = std::env::var("E_SAMPLES").ok().and_then(|v| v.parse().ok()).unwrap_or(SAMPLES_f()); let _ = samples_env;
    println!("## E  (ground 4, coupler 3.5, rocker 3; sweep crank length; Grashof limit crank<=2.5)");
    println!("crank | grashof? | full_cycle dead jumps | independent dyad: assemble-all/branch-flips | verdict");
    let mut silent = 0; let mut caught = 0; let mut reported = 0; let mut falsepos = 0;
    let mut r = 2.30;
    while r < 2.70 {
        let grash = r + 4.0 <= 3.5 + 3.0 + 1e-12;
        let mut line = String::new();
        // trace from start angle 0 (or smallest assemblable)
        let st = four_bar([4.0, r, 3.5, 3.0], 0.0).or_else(|| four_bar([4.0, r, 3.5, 3.0], 1.0));
        let (tr_ok, nd, nj, fc, nbf) = match &st { Some((s, p)) => { let t = trace(s, *p, SAMPLES_f()); (true, t.dead.len(), t.jumps.len(), t.full_cycle, t.branch_flips.len()) } None => (false, 0, 0, false, 0) };
        // independent ground truth over 720 samples with sign +1 branch: sign of cross(coupler, rocker) and assemblability
        let mut asm = 0; let mut flips = 0;
        for k in 0..720 {
            let th = std::f64::consts::TAU * k as f64 / 720.0;
            let a = [r * th.cos(), r * th.sin()];
            if let Some(_b) = dyad(a, 3.5, [4.0, 0.0], 3.0, 1.0) { asm += 1; }
        }
        // branch flip detection: trace's own frames; recompute sign of (B-A)x(G2-B) per frame
        let mut signs = std::collections::BTreeSet::new();
        if let Some((s, p)) = &st { let t = trace(s, *p, SAMPLES_f()); for f in &t.frames { let (a, b, g2) = (f[2], f[3], f[1]); let cr = (b[0] - a[0]) * (g2[1] - b[1]) - (b[1] - a[1]) * (g2[0] - b[0]); signs.insert(cr >= 0.0); } if signs.len() > 1 { flips = 1; } }
        let miss = tr_ok && flips == 1 && nj == 0 && nd == 0 && nbf == 0;
        if miss { silent += 1; } 
        if tr_ok && (nd > 0 || nj > 0 || nbf > 0 || !fc) { caught += 1; }
        if tr_ok && flips == 1 && nbf > 0 { reported += 1; }
        if tr_ok && flips == 0 && nbf > 0 { falsepos += 1; }
        line += &format!("{r:.3} | {} | {fc} {nd} {nj} bf={nbf} | asm {asm}/720 flip_in_frames={flips} | {}", if grash { "yes" } else { "no" }, if miss { "SILENT FLIP" } else if nbf > 0 { "FLIP REPORTED" } else if grash == fc && flips == 0 { "ok" } else if !grash && !fc { "caught (dead/!full)" } else { "MISMATCH" });
        if (r - 2.5).abs() < 0.0051 || (r * 100.0).round() as i64 % 5 == 0 { println!("{line}"); }
        r += 0.005;
    }
    println!("trace flagged (dead/jumps/branch_flips/!full_cycle): {caught}; silent flips: {silent}; flips reported: {reported}; false positives: {falsepos}");
}

fn main() {
    let a = std::env::args().nth(1).unwrap_or_default();
    match a.as_str() { "A" => part_a(), "B" => part_b(), "C" => part_c(), "D" => part_d(), "E" => part_e(), _ => { part_a(); part_b(); part_c(); part_d(); part_e(); } }
}
