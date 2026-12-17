use gradiance_collide::*;
use rapier3d::prelude::*;
use std::time::Instant;

fn pct(v: &mut Vec<f64>, p: f64) -> f64 { v.sort_by(|a, b| a.partial_cmp(b).unwrap()); v[((v.len() as f64 - 1.0) * p) as usize] }
fn ms(t: Instant) -> f64 { t.elapsed().as_secs_f64() * 1e3 }
const TOL: f64 = 0.002;

fn inside(loops: &[Vec<[f64; 2]>], x: f64, y: f64) -> bool {
    let mut c = 0;
    for l in loops { let n = l.len(); let mut j = n - 1;
        for i in 0..n { let (a, b) = (l[i], l[j]);
            if (a[1] > y) != (b[1] > y) && x < (b[0]-a[0])*(y-a[1])/(b[1]-a[1]) + a[0] { c += 1 } j = i; } }
    c % 2 == 1
}

fn main() {
    // --- 1. tolerance vs vertex count
    println!("## tolerance vs flattened vertex count (gear teeth=15, ctrl={})", { let g = gear(15); g.outer.len() + g.holes.iter().map(|h| h.len()).sum::<usize>() });
    for tol in [0.02, 0.01, 0.005, 0.002, 0.001, 0.0005, 0.0001] {
        let t = triangulate(&gear(15), tol);
        println!("tol={tol:<7} flat_verts={} tris={}", t.flat.pts.len(), t.tris.len());
    }
    // --- 2. pieces vs triangles + 4. latency
    println!("## pieces / latency (release), tol={TOL}");
    println!("teeth ctrl flat tris pieces  flatten+tri_ms hm_ms hull_ms insert_ms total_ms");
    let mut w = PhysicsWorld::new();
    let body = w.insert_body(RigidBodyBuilder::dynamic());
    for teeth in [3usize, 15, 62, 254] {
        let pr = gear(teeth);
        let ctrl = pr.outer.len() + pr.holes.iter().map(|h| h.len()).sum::<usize>();
        let mut h = None;
        let (mut a, mut b, mut c, mut d, mut tot) = (vec![], vec![], vec![], vec![], vec![]);
        let (mut flat_n, mut tri_n, mut pc_n) = (0, 0, 0);
        for _ in 0..30 {
            let t0 = Instant::now();
            let tr = triangulate(&pr, TOL); let ta = ms(t0);
            let t1 = Instant::now();
            let pieces = hertel_mehlhorn(&tr.flat.pts, &tr.tris); let tb = ms(t1);
            let t2 = Instant::now();
            let parts: Vec<(Pose, SharedShape)> = pieces.iter().filter_map(|p| prism_hull(&tr.flat.pts, p, 0.0, 0.1)).map(|s| (Pose::IDENTITY, s)).collect();
            let sh = SharedShape::compound(parts); let tc = ms(t2);
            let t3 = Instant::now();
            if let Some(o) = h.take() { w.remove_collider(o); }
            h = Some(w.insert_collider(ColliderBuilder::new(sh).density(0.0), Some(body))); let td = ms(t3);
            a.push(ta); b.push(tb); c.push(tc); d.push(td); tot.push(ta + tb + tc + td);
            flat_n = tr.flat.pts.len(); tri_n = tr.tris.len(); pc_n = pieces.len();
        }
        println!("{teeth:<5} {ctrl:<4} {flat_n:<5} {tri_n:<4} {pc_n:<6} {:.3} {:.3} {:.3} {:.3} {:.3}", pct(&mut a,0.5), pct(&mut b,0.5), pct(&mut c,0.5), pct(&mut d,0.5), pct(&mut tot,0.5));
    }
    // flattened-64 case: tune teeth so flattened ~64
    for teeth in [6usize, 7, 8] {
        let t = triangulate(&gear(teeth), TOL); println!("teeth={teeth} flat={}", t.flat.pts.len());
    }
    // --- drag sim
    println!("## drag: 120 rebuilds, vertex 0 moving");
    for teeth in [3usize, 15, 62, 254] {
        let mut pr = gear(teeth);
        let mut h = None; let mut times = vec![];
        let ctrl = pr.outer.len() + 12;
        for i in 0..120 {
            pr.outer[1].p = [0.8 * 0.95 + 0.05 * (i as f64 * 0.1).sin() - 0.0, 0.25 + 0.05 * (i as f64 * 0.07).cos()];
            let t0 = Instant::now();
            let b = build(&pr, TOL, 0.0, 0.1);
            if let Some(o) = h.take() { w.remove_collider(o); }
            h = Some(w.insert_collider(ColliderBuilder::new(b.shape).density(0.0), Some(body)));
            times.push(ms(t0));
        }
        println!("teeth={teeth} ctrl={ctrl}: p50={:.3} ms p99={:.3} ms max={:.3} ms", pct(&mut times.clone(), 0.5), pct(&mut times.clone(), 0.99), pct(&mut times, 1.0));
    }
    // --- 3. VHACD comparison on the 15-teeth and 3-teeth profile
    println!("## HM vs VHACD (fidelity = IoU over 40k random points in bbox, mid-slab z)");
    for teeth in [3usize, 15] {
        let pr = gear(teeth);
        let t = triangulate(&pr, TOL);
        let loops = loops_of(&pr, TOL);
        let t0 = Instant::now(); let hm = build(&pr, TOL, 0.0, 0.1); let hm_ms = ms(t0);
        // prism trimesh
        let n = t.flat.pts.len();
        let mut vs: Vec<Vector> = vec![]; for z in [-0.1f32, 0.0] { for p in &t.flat.pts { vs.push(Vector::new(p[0] as f32, p[1] as f32, z)); } }
        let mut ix: Vec<[u32; 3]> = vec![];
        for tr in &t.tris { ix.push([tr[0] as u32, tr[1] as u32, tr[2] as u32]); ix.push([(tr[0]+n) as u32, (tr[2]+n) as u32, (tr[1]+n) as u32]); }
        // sides: loops
        let mut off = 0; for l in &loops { let m = l.len(); for i in 0..m { let (a, b) = ((off + i) as u32, (off + (i+1)%m) as u32);
            ix.push([a, b, b + n as u32]); ix.push([a, b + n as u32, a + n as u32]); } off += m; }
        let t1 = Instant::now();
        let vh = SharedShape::convex_decomposition(&vs, &ix); let vh_ms = ms(t1);
        let count = |s: &SharedShape| s.as_compound().map(|c| c.shapes().len()).unwrap_or(1);
        let (mut ih, mut iv, mut u_h, mut u_v, mut truth_n) = (0, 0, 0, 0, 0);
        let mut seed = 12345u64; let mut rnd = || { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as f64 / (1u64 << 31) as f64 };
        for _ in 0..40000 {
            let (x, y) = (rnd() * 2.2 - 1.1, rnd() * 2.2 - 1.1);
            let tr = inside(&loops, x, y); let p = Vector::new(x as f32, y as f32, -0.05);
            let a = hm.shape.contains_local_point(p); let b = vh.contains_local_point(p);
            if tr { truth_n += 1 }
            if a && tr { ih += 1 } if a || tr { u_h += 1 } if b && tr { iv += 1 } if b || tr { u_v += 1 }
        }
        println!("teeth={teeth} flat={n}: HM pieces={} (tris={}) {:.3} ms IoU={:.4} | VHACD pieces={} {:.1} ms IoU={:.4} (truth pts {truth_n})", count(&hm.shape), hm.n_tri, hm_ms, ih as f64 / u_h as f64, count(&vh), vh_ms, iv as f64 / u_v as f64);
    }
    // --- 7. mass
    println!("## mass: exact vs compound (density 1, slab 0.1)");
    for teeth in [3usize, 15] {
        let pr = gear(teeth);
        let loops = loops_of(&pr, TOL);
        let (a, c, ip) = exact_props(&loops);
        let b = build(&pr, TOL, 0.0, 0.1);
        let mp = b.shape.mass_properties(1.0);
        let m = mp.mass() as f64; let com = mp.local_com;
        let it = mp.reconstruct_inertia_matrix();
        let izz = it.z_axis.z as f64;
        println!("teeth={teeth}: exact area={a:.6} centroid=({:.6},{:.6}) Izz(per t)={ip:.6} => mass={:.6} Izz={:.6} (+slab thickness term ignored: Izz = rho*t*Ip)", c[0], c[1], a*0.1, ip*0.1);
        println!("          compound mass={m:.6} com=({:.6},{:.6},{:.4}) Izz={izz:.6}  rel_err mass={:.2e} izz={:.2e}", com.x, com.y, com.z, (m - a*0.1).abs()/(a*0.1), (izz - ip*0.1).abs()/(ip*0.1));
    }
    // --- 5. holes are real
    println!("## physics sanity");
    let pr = gear(15); let b = build(&pr, TOL, 0.0, 0.1);
    let run = |target: [f32; 2]| -> (f32, f32) {
        let mut w = PhysicsWorld::new(); w.gravity = Vector::ZERO;
        let body = w.insert_body(RigidBodyBuilder::fixed());
        w.insert_collider(ColliderBuilder::new(b.shape.clone()), Some(body));
        let ball = w.insert_body(RigidBodyBuilder::dynamic().translation(Vector::new(target[0], target[1], 0.5)).linvel(Vector::new(0.0, 0.0, -3.0)));
        w.insert_collider(ColliderBuilder::ball(0.05), Some(ball));
        for _ in 0..120 { w.step(); }
        let t = w.bodies[ball].translation(); (t.z, t.x)
    };
    let (zh, _) = run([-0.35, 0.0]); let (zs, _) = run([0.5, 0.5]);
    println!("ball through round hole (-0.35,0): final z={zh:.3} (passed={}) ; ball at solid (0.1,0.5): final z={zs:.3} (blocked={})", zh < -0.3, zs > -0.05);
    // drop on floor with locked axes
    let mut w = PhysicsWorld::new(); w.gravity = Vector::new(0.0, -9.81, 0.0);
    w.insert_collider(ColliderBuilder::cuboid(5.0, 0.1, 1.0).translation(Vector::new(0.0, -1.3, -0.05)), None);
    let lock = LockedAxes::TRANSLATION_LOCKED_Z | LockedAxes::ROTATION_LOCKED_X | LockedAxes::ROTATION_LOCKED_Y;
    let bd = w.insert_body(RigidBodyBuilder::dynamic().rotation(Vector::new(0.0, 0.0, 0.3)).locked_axes(lock));
    w.insert_collider(ColliderBuilder::new(b.shape.clone()).density(1.0), Some(bd));
    for _ in 0..600 { w.step(); }
    let t = w.bodies[bd].translation(); let r = w.bodies[bd].rotation();
    println!("drop (locked Z/rotX/rotY): final y={:.4} (floor top -1.2, gear outer r=1 -> rolls on tips), angle z={:.3} rad, still moving={}", t.y, 2.0 * r.z.atan2(r.w), !w.bodies[bd].is_sleeping());
    // --- 6. feature id -> profile edge: cube resting on slot bottom edge of a fixed gear
    let mut w = PhysicsWorld::new(); w.gravity = Vector::new(0.0, -9.81, 0.0);
    let fx = w.insert_body(RigidBodyBuilder::fixed());
    let gh = w.insert_collider(ColliderBuilder::new(b.shape.clone()), Some(fx));
    let cb = w.insert_body(RigidBodyBuilder::dynamic().translation(Vector::new(0.375, -0.05, -0.05)).locked_axes(lock | LockedAxes::ROTATION_LOCKED_Z));
    w.insert_collider(ColliderBuilder::cuboid(0.05, 0.05, 0.05), Some(cb));
    for _ in 0..120 { w.step(); }
    let want_edge = (pr.outer.len() + pr.holes[0].len() + 1) as u32;
    println!("cube y={:.4} (slot floor y=-0.15, cube half 0.05 -> expect -0.10); expected profile edge id {want_edge}", w.bodies[cb].translation().y);
    let comp = w.colliders[gh].shape().as_compound().unwrap();
    for cp in w.contact_pairs() { for m in cp.manifolds() { for p in &m.points {
        let (sub, fid) = if cp.collider1 == gh { (m.subshape1, p.fid1.unpack()) } else { (m.subshape2, p.fid2.unpack()) };
        let (_, piece_shape) = &comp.shapes()[sub as usize];
        let poly = piece_shape.as_convex_polyhedron().unwrap();
        let mut msg = format!("contact: gear piece={sub} fid={fid:?}");
        if let FeatureId::Face(_) = fid {
            let n = poly.feature_normal(fid).unwrap();
            let piece = &b.pieces[sub as usize]; let pts = &b.flat.pts; let k = piece.len();
            for i in 0..k { let (p0, q0) = (pts[piece[i]], pts[piece[(i+1)%k]]);
                let (dx, dy) = (q0[0]-p0[0], q0[1]-p0[1]); let l = (dx*dx+dy*dy).sqrt(); let en = [dy / l, -dx / l];
                if (en[0] as f32 - n.x).abs() < 1e-3 && (en[1] as f32 - n.y).abs() < 1e-3 {
                    msg += &format!(" normal=({:.2},{:.2},{:.2}) -> flat edge {}->{} -> profile edge id {}", n.x, n.y, n.z, piece[i], piece[(i+1)%k], if piece[(i+1)%k] == piece[i] + 1 { b.flat.edge[piece[i]] } else { b.flat.edge[piece[(i+1)%k]] }); } }
        }
        println!("{msg}");
    } } }
}
