//! S-8 spike: channel recording, contact relation, M4 pyramid, event localization.
use rapier3d::prelude::*;
use std::collections::HashMap;
use std::sync::Mutex;

pub const NCH: usize = 8; // x y angle vx vy w speed ke
pub const CHUNK: usize = 4096;
pub const TILE: usize = 16;
pub const DT: f32 = 1.0 / 60.0;

// ---------- world ----------
pub struct Scene {
    pub w: PhysicsWorld,
    pub bodies: Vec<RigidBodyHandle>,
    pub mass: f32,
    pub inertia: f32,
}

fn lcg(s: &mut u64) -> f32 {
    *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    ((*s >> 40) as f32 / (1u64 << 24) as f32) - 0.5
}

/// 20x10x10 lattice of unit balls in a box: ~5500 touching pairs.
pub fn build_scene() -> Scene {
    let mut w = PhysicsWorld::new();
    w.integration_parameters.dt = DT;
    let mut bodies = vec![];
    let mut seed = 12345u64;
    let mut idx = 0u128;
    let r = 0.5f32;
    for i in 0..20 {
        for j in 0..10 {
            for k in 0..10 {
                let s = 1.0005;
                let j2 = lcg(&mut seed) * 0.004;
                let p = Vector::new(i as f32 * s + 0.5 + j2, j as f32 * s + 0.5, k as f32 * s + 0.5);
                let b = w.insert_body(RigidBodyBuilder::dynamic().translation(p).can_sleep(false).user_data(idx));
                w.insert_collider(ColliderBuilder::ball(r).active_events(ActiveEvents::COLLISION_EVENTS).user_data(idx), Some(b));
                bodies.push(b);
                idx += 1;
            }
        }
    }
    let mut fixed = |c: Vector, h: Vector, id: u128| {
        w.insert_collider(ColliderBuilder::cuboid(h.x, h.y, h.z).translation(c).active_events(ActiveEvents::COLLISION_EVENTS).user_data(id), None);
    };
    fixed(Vector::new(10.0, -0.5, 5.0), Vector::new(15.0, 0.5, 10.0), 100000);
    fixed(Vector::new(-0.5, 10.0, 5.0), Vector::new(0.5, 15.0, 10.0), 100001);
    fixed(Vector::new(20.6, 10.0, 5.0), Vector::new(0.5, 15.0, 10.0), 100002);
    fixed(Vector::new(10.0, 10.0, -0.5), Vector::new(15.0, 15.0, 0.5), 100003);
    fixed(Vector::new(10.0, 10.0, 10.6), Vector::new(15.0, 15.0, 0.5), 100004);
    let m = 4.0 / 3.0 * std::f32::consts::PI * r * r * r;
    Scene { w, bodies, mass: m, inertia: 0.4 * m * r * r }
}

// ---------- tiny compiled expression: fixed stack, no alloc ----------
#[derive(Clone, Copy)]
pub enum Op { Slot(u8), Const(f32), Mul, Add, Sqrt }
pub struct Expr(pub Vec<Op>);
impl Expr {
    #[inline]
    pub fn eval(&self, slots: &[f32; 8]) -> f32 {
        let mut st = [0f32; 8];
        let mut sp = 0usize;
        for op in &self.0 {
            match *op {
                Op::Slot(i) => { st[sp] = slots[i as usize]; sp += 1 }
                Op::Const(c) => { st[sp] = c; sp += 1 }
                Op::Mul => { sp -= 1; st[sp - 1] *= st[sp] }
                Op::Add => { sp -= 1; st[sp - 1] += st[sp] }
                Op::Sqrt => st[sp - 1] = st[sp - 1].sqrt(),
            }
        }
        st[0]
    }
}
// slots: 0 x 1 y 2 ang 3 vx 4 vy 5 w 6 m 7 I
pub fn expr_speed() -> Expr {
    use Op::*;
    Expr(vec![Slot(3), Slot(3), Mul, Slot(4), Slot(4), Mul, Add, Sqrt])
}
pub fn expr_ke() -> Expr {
    use Op::*;
    Expr(vec![Const(0.5), Slot(6), Mul, Slot(3), Slot(3), Mul, Slot(4), Slot(4), Mul, Add, Mul,
        Const(0.5), Slot(7), Mul, Slot(5), Slot(5), Mul, Mul, Add])
}

#[inline]
pub fn extract_row(w: &PhysicsWorld, bodies: &[RigidBodyHandle], m: f32, i: f32, ex: &[Expr; 2], row: &mut [f32]) {
    for (bi, h) in bodies.iter().enumerate() {
        let b = &w.bodies[*h];
        let p = b.translation();
        let q = b.rotation();
        let v = b.linvel();
        let av = b.angvel();
        let ang = (2.0 * (q.w * q.z + q.x * q.y)).atan2(1.0 - 2.0 * (q.y * q.y + q.z * q.z));
        let slots = [p.x, p.y, ang, v.x, v.y, av.z, m, i];
        let o = &mut row[bi * NCH..bi * NCH + NCH];
        o[0] = p.x; o[1] = p.y; o[2] = ang; o[3] = v.x; o[4] = v.y; o[5] = av.z;
        o[6] = ex[0].eval(&slots);
        o[7] = ex[1].eval(&slots);
    }
}

// ---------- chunked column store (chunk-set layout: [col][CHUNK]) ----------
pub struct Store {
    pub ncols: usize,
    pub chunks: Vec<Vec<f32>>, // each ncols*CHUNK, column-major
    pub len: usize,
    tile: Vec<f32>, // TILE rows × ncols
    tile_n: usize,
}
impl Store {
    pub fn new(ncols: usize) -> Self { Store { ncols, chunks: vec![], len: 0, tile: vec![0.0; TILE * ncols], tile_n: 0 } }
    fn ensure(&mut self) {
        if self.len / CHUNK >= self.chunks.len() { self.chunks.push(vec![0.0; self.ncols * CHUNK]); }
    }
    /// naive: scattered write, one cache line per column per step
    pub fn push_naive(&mut self, row: &[f32]) {
        self.ensure();
        let pos = self.len % CHUNK;
        let c = self.chunks.last_mut().unwrap();
        for (col, v) in row.iter().enumerate() { c[col * CHUNK + pos] = *v; }
        self.len += 1;
    }
    /// tiled: sequential row staging, transposed every TILE steps
    pub fn push_tiled(&mut self, row: &[f32]) {
        self.tile[self.tile_n * self.ncols..(self.tile_n + 1) * self.ncols].copy_from_slice(row);
        self.tile_n += 1;
        if self.tile_n == TILE { self.flush(); }
    }
    pub fn flush(&mut self) {
        if self.tile_n == 0 { return; }
        self.ensure();
        let pos = self.len % CHUNK;
        let n = self.tile_n;
        let nc = self.ncols;
        let c = self.chunks.last_mut().unwrap();
        for col in 0..nc {
            let dst = &mut c[col * CHUNK + pos..col * CHUNK + pos + n];
            for t in 0..n { dst[t] = self.tile[t * nc + col]; }
        }
        self.len += n;
        self.tile_n = 0;
    }
    pub fn get(&self, col: usize, s: usize) -> f32 { self.chunks[s / CHUNK][col * CHUNK + s % CHUNK] }
    pub fn bytes(&self) -> usize { self.chunks.len() * self.ncols * CHUNK * 4 }
}

// ---------- M4 pyramid over one column ----------
pub const MINL: usize = 2; // lowest pyramid level: 4^2 = 16 samples/bucket
pub struct Column {
    pub chunks: Vec<Box<[f32]>>,
    pub len: usize,
    pub lv: Vec<Vec<[f32; 4]>>, // lv[i] = level MINL+i : min,max,first,last
}
impl Column {
    pub fn new() -> Self { Column { chunks: vec![], len: 0, lv: vec![vec![]; 12] } }
    pub fn push(&mut self, v: f32) {
        if self.len % CHUNK == 0 { self.chunks.push(vec![0.0; CHUNK].into_boxed_slice()); }
        self.chunks.last_mut().unwrap()[self.len % CHUNK] = v;
        self.len += 1;
        if self.len % 16 == 0 {
            let s = self.len - 16;
            let (mut mn, mut mx) = (f32::MAX, f32::MIN);
            for k in s..self.len { let x = self.get(k); mn = mn.min(x); mx = mx.max(x); }
            let f0 = self.get(s); self.lv[0].push([mn, mx, f0, v]);
            let mut i = 0;
            while self.lv[i].len() % 4 == 0 && i + 1 < self.lv.len() {
                let n = self.lv[i].len();
                let b = &self.lv[i][n - 4..];
                let nb = [b.iter().map(|x| x[0]).fold(f32::MAX, f32::min), b.iter().map(|x| x[1]).fold(f32::MIN, f32::max), b[0][2], b[3][3]];
                self.lv[i + 1].push(nb);
                i += 1;
            }
        }
    }
    #[inline]
    pub fn get(&self, s: usize) -> f32 { self.chunks[s / CHUNK][s % CHUNK] }
    pub fn bytes(&self) -> (usize, usize) { (self.chunks.len() * CHUNK * 4, self.lv.iter().map(|l| l.len() * 16).sum()) }
    /// M4 polyline for samples [lo,hi) at `px` pixels. Returns (level used, points).
    pub fn view(&self, lo: usize, hi: usize, px: usize, out: &mut Vec<(f32, f32)>) -> usize {
        out.clear();
        let spp = (hi - lo) as f64 / px as f64;
        let mut l = 0usize; // level index: 0 = raw
        while l < 12 && 4f64.powi((MINL + l) as i32) <= spp { l += 1; }
        // l==0 raw; l>=1 -> pyramid lv[l-1] with bucket 4^(MINL+l-1)
        let (w, n) = if l == 0 { (1usize, self.len) } else { (4usize.pow((MINL + l - 1) as u32), self.lv[l - 1].len()) };
        let i0 = lo / w;
        let i1 = ((hi + w - 1) / w).min(n);
        let scale = px as f64 / (hi - lo) as f64;
        let mut cur = usize::MAX;
        let (mut mn, mut mx, mut fi, mut la, mut x0) = (0f32, 0f32, 0f32, 0f32, 0f32);
        let flush = |out: &mut Vec<(f32, f32)>, x: f32, mn: f32, mx: f32, fi: f32, la: f32| {
            out.push((x, fi)); out.push((x, mn)); out.push((x, mx)); out.push((x, la));
        };
        for i in i0..i1 {
            let s = (i * w).max(lo);
            let p = (((s - lo) as f64 * scale) as usize).min(px - 1);
            let b = if l == 0 { let v = self.get(i); [v, v, v, v] } else { self.lv[l - 1][i] };
            if p != cur {
                if cur != usize::MAX { flush(out, x0, mn, mx, fi, la); }
                cur = p; x0 = p as f32; mn = b[0]; mx = b[1]; fi = b[2]; la = b[3];
            } else { mn = mn.min(b[0]); mx = mx.max(b[1]); la = b[3]; }
        }
        if cur != usize::MAX { flush(out, x0, mn, mx, fi, la); }
        l
    }
}

// ---------- contact relation: slot pool + begin/end + interval records ----------
pub struct Collector { pub ev: Mutex<Vec<(bool, u64)>> }
impl Collector { pub fn new() -> Self { Collector { ev: Mutex::new(Vec::with_capacity(65536)) } } }
fn key(a: u128, b: u128) -> u64 { let (a, b) = if a < b { (a, b) } else { (b, a) }; (a as u64) << 32 | b as u64 }
impl EventHandler for Collector {
    fn handle_collision_event(&self, _b: &RigidBodySet, c: &ColliderSet, ev: CollisionEvent, _p: Option<&ContactPair>) {
        let (s, a, b) = match ev { CollisionEvent::Started(a, b, _) => (true, a, b), CollisionEvent::Stopped(a, b, _) => (false, a, b) };
        self.ev.lock().unwrap().push((s, key(c[a].user_data, c[b].user_data)));
    }
    fn handle_contact_force_event(&self, _: Real, _: &RigidBodySet, _: &ColliderSet, _: &ContactPair, _: Real) {}
    fn handle_soft_body_tear_event(&self, _: &SoftBodySet, _: &SoftBodyTearEvent) {}
}

#[derive(Clone, Copy, Default)]
pub struct Slot { pub key: u64, pub begin: u32, pub live: bool }
pub struct Interval { pub key: u64, pub begin: u32, pub end: u32 }
pub struct Contacts {
    pub slots: Vec<Slot>,
    free: Vec<u32>,
    map: HashMap<u64, u32>,
    pub log: Vec<Interval>,
    pub live: usize,
    pub spare: Vec<(bool, u64)>,
}
impl Contacts {
    pub fn new(cap: usize) -> Self {
        Contacts { slots: vec![Slot::default(); cap], free: (0..cap as u32).rev().collect(), map: HashMap::with_capacity(cap * 2), log: Vec::with_capacity(1 << 20), live: 0, spare: Vec::with_capacity(65536) }
    }
    pub fn apply(&mut self, col: &Collector, step: u32) {
        std::mem::swap(&mut *col.ev.lock().unwrap(), &mut self.spare);
        for k in 0..self.spare.len() {
            let (start, key) = self.spare[k];
            if start {
                if let Some(si) = self.free.pop() {
                    self.slots[si as usize] = Slot { key, begin: step, live: true };
                    self.map.insert(key, si);
                    self.live += 1;
                } else { panic!("slot pool exhausted") }
            } else if let Some(si) = self.map.remove(&key) {
                let s = &mut self.slots[si as usize];
                s.live = false;
                self.log.push(Interval { key, begin: s.begin, end: step });
                self.free.push(si);
                self.live -= 1;
            }
        }
        self.spare.clear();
    }
    pub fn live_keys(&self) -> Vec<u64> { let mut v: Vec<u64> = self.slots.iter().filter(|s| s.live).map(|s| s.key).collect(); v.sort_unstable(); v }
}
pub fn oracle_pairs(w: &PhysicsWorld, out: &mut Vec<u64>) {
    out.clear();
    for p in w.narrow_phase.contact_pairs() {
        if p.has_any_active_contact() {
            out.push(key(w.colliders[p.collider1].user_data, w.colliders[p.collider2].user_data));
        }
    }
    out.sort_unstable();
}

// ---------- event localization ----------
pub fn brent(f: &dyn Fn(f64) -> f64, mut a: f64, mut b: f64, tol: f64) -> f64 {
    let (mut fa, mut fb) = (f(a), f(b));
    if fa == 0.0 { return a } if fb == 0.0 { return b }
    let (mut c, mut fc, mut d, mut e) = (a, fa, b - a, b - a);
    for _ in 0..100 {
        if (fb > 0.0) == (fc > 0.0) { c = a; fc = fa; d = b - a; e = d; }
        if fc.abs() < fb.abs() { a = b; b = c; c = a; fa = fb; fb = fc; fc = fa; }
        let tol1 = 2.0 * f64::EPSILON * b.abs() + 0.5 * tol;
        let xm = 0.5 * (c - b);
        if xm.abs() <= tol1 || fb == 0.0 { return b }
        if e.abs() >= tol1 && fa.abs() > fb.abs() {
            let s = fb / fa;
            let (mut p, mut q);
            if a == c { p = 2.0 * xm * s; q = 1.0 - s; } else {
                let (qq, r) = (fa / fc, fb / fc);
                p = s * (2.0 * xm * qq * (qq - r) - (b - a) * (r - 1.0));
                q = (qq - 1.0) * (r - 1.0) * (s - 1.0);
            }
            if p > 0.0 { q = -q } p = p.abs();
            if 2.0 * p < (3.0 * xm * q - (tol1 * q).abs()).min((e * q).abs()) { e = d; d = p / q; } else { d = xm; e = d; }
        } else { d = xm; e = d; }
        a = b; fa = fb;
        b += if d.abs() > tol1 { d } else if xm > 0.0 { tol1 } else { -tol1 };
        fb = f(b);
    }
    b
}
/// cubic Hermite on [0,h]: value and derivative at t
pub fn hermite(y0: f64, y1: f64, m0: f64, m1: f64, h: f64, t: f64) -> (f64, f64) {
    let s = t / h;
    let (s2, s3) = (s * s, s * s * s);
    let v = (2.0 * s3 - 3.0 * s2 + 1.0) * y0 + (s3 - 2.0 * s2 + s) * h * m0 + (-2.0 * s3 + 3.0 * s2) * y1 + (s3 - s2) * h * m1;
    let d = ((6.0 * s2 - 6.0 * s) * y0 + (3.0 * s2 - 4.0 * s + 1.0) * h * m0 + (-6.0 * s2 + 6.0 * s) * y1 + (3.0 * s2 - 2.0 * s) * h * m1) / h;
    (v, d)
}
