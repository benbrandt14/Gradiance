//! The kinematic evaluator K (DR-15): position-level constraint solving with
//! least motion from the previous configuration (branch following).
//!
//! SPIKE DECISION (exposed): maximal coordinates. Every point is 3D; a planar
//! point carries an explicit `OnPlane` row. Planes are thus *coordinate
//! choices made visible as constraints* — the same solver handles a planar
//! four-bar and a crank on one plane driving a slider on a perpendicular one.
//! The price: a planar linkage solves 1.5x the unknowns it needs.

pub type V3 = [f64; 3];

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn unit(a: V3) -> V3 {
    let n = norm(a);
    if n > 0.0 { scale(a, 1.0 / n) } else { a }
}
/// Any two unit vectors perpendicular to `d` and each other.
pub fn perp_basis(d: V3) -> (V3, V3) {
    let d = unit(d);
    let t = if d[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let e1 = unit(cross(d, t));
    (e1, cross(d, e1))
}

#[derive(Clone, Debug)]
pub enum Con {
    Dist { a: usize, b: usize, len: f64 },
    OnPlane { p: usize, o: V3, n: V3 },
    OnLine { p: usize, o: V3, d: V3 },
    /// Crank: (t - c) points along angle `theta` in the plane (n, u).
    Crank { c: usize, t: usize, n: V3, u: V3, theta: f64 },
    /// Soft pull toward a target (drag). Weighted, least-squares only.
    Pull { p: usize, to: V3 },
}

/// Which premise a constraint row came from (DR-14): the doc node id and a tag.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub node: u64,
    pub what: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct System {
    pub pts: Vec<V3>,
    pub fixed: Vec<bool>,
    pub cons: Vec<(Con, Tag)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Solved {
    pub converged: bool,
    pub residual: f64,
    pub iters: usize,
}

struct Row {
    r: f64,
    g: Vec<(usize, V3)>, // gradient wrt point (index into pts)
    w: f64,
}

impl System {
    fn rows(&self, pull_w: f64) -> Vec<Row> {
        let mut out = Vec::new();
        let p = &self.pts;
        for (c, _) in &self.cons {
            match *c {
                Con::Dist { a, b, len } => {
                    let d = sub(p[a], p[b]);
                    let n = norm(d).max(1e-12);
                    let u = scale(d, 1.0 / n);
                    out.push(Row { r: n - len, g: vec![(a, u), (b, scale(u, -1.0))], w: 1.0 });
                }
                Con::OnPlane { p: i, o, n } => out.push(Row { r: dot(sub(p[i], o), n), g: vec![(i, n)], w: 1.0 }),
                Con::OnLine { p: i, o, d } => {
                    let (e1, e2) = perp_basis(d);
                    out.push(Row { r: dot(sub(p[i], o), e1), g: vec![(i, e1)], w: 1.0 });
                    out.push(Row { r: dot(sub(p[i], o), e2), g: vec![(i, e2)], w: 1.0 });
                }
                Con::Crank { c, t, n, u, theta } => {
                    let w = cross(n, u);
                    let side = add(scale(u, -theta.sin()), scale(w, theta.cos()));
                    let d = sub(p[t], p[c]);
                    out.push(Row { r: dot(d, n), g: vec![(t, n), (c, scale(n, -1.0))], w: 1.0 });
                    out.push(Row { r: dot(d, side), g: vec![(t, side), (c, scale(side, -1.0))], w: 1.0 });
                }
                Con::Pull { p: i, to } => {
                    for k in 0..3 {
                        let mut e = [0.0; 3];
                        e[k] = 1.0;
                        out.push(Row { r: p[i][k] - to[k], g: vec![(i, e)], w: pull_w });
                    }
                }
            }
        }
        out
    }

    fn unknown_index(&self) -> (Vec<Option<usize>>, usize) {
        let mut idx = vec![None; self.pts.len()];
        let mut n = 0;
        for (i, f) in self.fixed.iter().enumerate() {
            if !f {
                idx[i] = Some(n);
                n += 3;
            }
        }
        (idx, n)
    }

    fn jacobian(&self, rows: &[Row], idx: &[Option<usize>], n: usize) -> Vec<Vec<f64>> {
        rows.iter()
            .map(|row| {
                let mut j = vec![0.0; n];
                for (pi, g) in &row.g {
                    if let Some(c) = idx[*pi] {
                        for k in 0..3 {
                            j[c + k] += g[k] * row.w;
                        }
                    }
                }
                j
            })
            .collect()
    }

    pub fn residual(&self) -> f64 {
        self.rows(0.0).iter().filter(|r| r.w > 0.0).map(|r| r.r * r.r).sum::<f64>().sqrt()
    }

    /// Minimum-norm Gauss–Newton on the hard rows (least motion), with any
    /// `Pull` rows weighted in as a least-squares objective.
    pub fn solve(&mut self, max_iter: usize, tol: f64) -> Solved {
        let has_pull = self.cons.iter().any(|(c, _)| matches!(c, Con::Pull { .. }));
        let (idx, n) = self.unknown_index();
        if n == 0 {
            let r = self.residual();
            return Solved { converged: r < tol, residual: r, iters: 0 };
        }
        let mut iters = 0;
        for it in 0..max_iter {
            iters = it + 1;
            let rows = self.rows(if has_pull { 0.05 } else { 0.0 });
            let rhs: Vec<f64> = rows.iter().map(|r| r.r * r.w).collect();
            let hard_res = rows.iter().filter(|r| r.w == 1.0).map(|r| r.r * r.r).sum::<f64>().sqrt();
            let pull_res: f64 = rows.iter().filter(|r| r.w != 1.0).map(|r| (r.r * r.w).powi(2)).sum::<f64>().sqrt();
            if hard_res < tol && pull_res < tol {
                break;
            }
            let j = self.jacobian(&rows, &idx, n);
            let dx = if has_pull {
                // (JᵀJ + λI) dx = -Jᵀr  (damped least squares: the drag)
                let mut a = vec![vec![0.0; n]; n];
                let mut b = vec![0.0; n];
                for (row, r) in j.iter().zip(&rhs) {
                    for p in 0..n {
                        if row[p] == 0.0 {
                            continue;
                        }
                        b[p] -= row[p] * r;
                        for q in 0..n {
                            a[p][q] += row[p] * row[q];
                        }
                    }
                }
                for (p, ap) in a.iter_mut().enumerate() {
                    ap[p] += 1e-6;
                }
                gauss(a, b).unwrap_or_else(|| vec![0.0; n])
            } else {
                // dx = -Jᵀ (JJᵀ + λI)⁻¹ r  (minimum norm: least motion)
                let m = j.len();
                let mut a = vec![vec![0.0; m]; m];
                for p in 0..m {
                    for q in p..m {
                        let v: f64 = j[p].iter().zip(&j[q]).map(|(x, y)| x * y).sum();
                        a[p][q] = v;
                        a[q][p] = v;
                    }
                    a[p][p] += 1e-10;
                }
                let y = gauss(a, rhs.clone()).unwrap_or_else(|| vec![0.0; m]);
                (0..n).map(|c| -(0..m).map(|r| j[r][c] * y[r]).sum::<f64>()).collect()
            };
            for (i, ix) in idx.iter().enumerate() {
                if let Some(c) = ix {
                    for k in 0..3 {
                        self.pts[i][k] += dx[c + k];
                    }
                }
            }
            if !has_pull && hard_res < tol {
                break;
            }
            if has_pull && dx.iter().map(|v| v * v).sum::<f64>().sqrt() < tol * 1e-2 {
                break;
            }
        }
        let residual = self.residual();
        Solved { converged: residual < tol.max(1e-7), residual, iters }
    }


    /// Smallest non-trivial singular value of the hard-row Jacobian: the
    /// `nullity`-th smallest sqrt-eigenvalue of JᵀJ, plus the current nullity
    /// (eigenvalues < 1e-12). A drop toward 0 is a bifurcation (S-12 item 1).
    /// Dense Jacobi eigen-solve: only called at suspected branch events.
    pub fn sigma_min(&self, nullity: usize) -> (f64, usize) {
        let (idx, n) = self.unknown_index();
        let rows: Vec<Row> = self.rows(0.0).into_iter().filter(|r| r.w == 1.0).collect();
        let j = self.jacobian(&rows, &idx, n);
        let mut a = vec![vec![0.0; n]; n];
        for row in &j {
            for p in 0..n {
                if row[p] != 0.0 {
                    for q in 0..n {
                        a[p][q] += row[p] * row[q];
                    }
                }
            }
        }
        let mut ev = jacobi_eigs(a);
        ev.sort_by(f64::total_cmp);
        let null = ev.iter().filter(|e| **e < 1e-12).count();
        (ev.get(nullity).copied().unwrap_or(0.0).max(0.0).sqrt(), null)
    }

    /// Instantaneous mobility: unknowns − rank(J) over the hard rows, and the
    /// redundant row count (rows − rank).
    pub fn mobility(&self) -> Mobility {
        let (idx, n) = self.unknown_index();
        let rows: Vec<Row> = self.rows(0.0).into_iter().filter(|r| r.w == 1.0).collect();
        let j = self.jacobian(&rows, &idx, n);
        let rank = rank(&j, 1e-8);
        Mobility { unknowns: n, rows: rows.len(), rank, dof: n as i64 - rank as i64, redundant: rows.len() - rank }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Mobility {
    pub unknowns: usize,
    pub rows: usize,
    pub rank: usize,
    pub dof: i64,
    pub redundant: usize,
}

pub fn gauss(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n).max_by(|&x, &y| a[x][c].abs().total_cmp(&a[y][c].abs()))?;
        if a[p][c].abs() < 1e-300 {
            return None;
        }
        a.swap(c, p);
        b.swap(c, p);
        for r in c + 1..n {
            let f = a[r][c] / a[c][c];
            if f == 0.0 {
                continue;
            }
            for k in c..n {
                a[r][k] -= f * a[c][k];
            }
            b[r] -= f * b[c];
        }
    }
    let mut x = vec![0.0; n];
    for c in (0..n).rev() {
        let s: f64 = (c + 1..n).map(|k| a[c][k] * x[k]).sum();
        x[c] = (b[c] - s) / a[c][c];
    }
    Some(x)
}

pub fn rank(m: &[Vec<f64>], tol: f64) -> usize {
    let mut a: Vec<Vec<f64>> = m.to_vec();
    let rows = a.len();
    let cols = a.first().map_or(0, Vec::len);
    let mut r = 0;
    for c in 0..cols {
        if r == rows {
            break;
        }
        let Some(p) = (r..rows).max_by(|&x, &y| a[x][c].abs().total_cmp(&a[y][c].abs())) else { break };
        if a[p][c].abs() < tol {
            continue;
        }
        a.swap(r, p);
        for k in r + 1..rows {
            let f = a[k][c] / a[r][c];
            for q in c..cols {
                a[k][q] -= f * a[r][q];
            }
        }
        r += 1;
    }
    r
}

/// Eigenvalues of a symmetric matrix by cyclic Jacobi sweeps.
pub fn jacobi_eigs(mut a: Vec<Vec<f64>>) -> Vec<f64> {
    let n = a.len();
    for _ in 0..60 {
        let off: f64 = (0..n).flat_map(|p| (p + 1..n).map(move |q| (p, q))).map(|(p, q)| a[p][q] * a[p][q]).sum();
        if off < 1e-26 {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                if a[p][q].abs() < 1e-300 {
                    continue;
                }
                let th = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
                let t = th.signum() / (th.abs() + (th * th + 1.0).sqrt());
                let t = if th == 0.0 { 1.0 } else { t };
                let c = 1.0 / (t * t + 1.0).sqrt();
                let sn = t * c;
                for k in 0..n {
                    let (akp, akq) = (a[k][p], a[k][q]);
                    a[k][p] = c * akp - sn * akq;
                    a[k][q] = sn * akp + c * akq;
                }
                for k in 0..n {
                    let (apk, aqk) = (a[p][k], a[q][k]);
                    a[p][k] = c * apk - sn * aqk;
                    a[q][k] = sn * apk + c * aqk;
                }
            }
        }
    }
    (0..n).map(|i| a[i][i]).collect()
}
