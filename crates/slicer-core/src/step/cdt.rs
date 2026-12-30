//! Triangulación de Delaunay con aristas obligadas, en coordenadas enteras: las cuentas son exactas.

use std::collections::{HashMap, VecDeque};

const NONE: usize = usize::MAX;
pub type P = [i64; 2];
/// Lado del cuadrado en el que deben caber los puntos.
pub const SIDE: f64 = (1u64 << 27) as f64;

fn orient(a: P, b: P, c: P) -> i128 {
    (b[0] - a[0]) as i128 * (c[1] - a[1]) as i128 - (b[1] - a[1]) as i128 * (c[0] - a[0]) as i128
}

fn in_circle(a: P, b: P, c: P, d: P) -> bool {
    let r = |p: P| { let (x, y) = ((p[0] - d[0]) as i128, (p[1] - d[1]) as i128); (x, y, x * x + y * y) };
    let ((ax, ay, a2), (bx, by, b2), (cx, cy, c2)) = (r(a), r(b), r(c));
    a2 * (bx * cy - by * cx) - b2 * (ax * cy - ay * cx) + c2 * (ax * by - ay * bx) > 0
}

pub struct Cdt {
    pts: Vec<P>,
    tris: Vec<[usize; 3]>,
    /// Vecino opuesto a cada vértice.
    near: Vec<[usize; 3]>,
    /// Un triángulo cualquiera de cada vértice.
    home: Vec<usize>,
    /// Cuántas veces pasa el contorno por cada arista.
    fixed: HashMap<(usize, usize), u32>,
    last: usize,
}

fn key(a: usize, b: usize) -> (usize, usize) {
    (a.min(b), a.max(b))
}

impl Cdt {
    pub fn new() -> Self {
        let far = 1i64 << 29;
        Cdt { pts: vec![[-far, -far], [far, -far], [0, far]], tris: vec![[0, 1, 2]], near: vec![[NONE; 3]], home: vec![0; 3], fixed: HashMap::new(), last: 0 }
    }

    /// Añade un punto; si ya existe uno igual, devuelve ese.
    pub fn insert(&mut self, p: P) -> usize {
        let mut t = self.last;
        let mut turn = 0;
        let on = 'walk: loop {
            let mut on = None;
            let v = self.tris[t];
            for k in 0..3 {
                let i = (k + turn) % 3;
                let o = orient(self.pts[v[(i + 1) % 3]], self.pts[v[(i + 2) % 3]], p);
                if o < 0 {
                    t = self.near[t][i];
                    turn += 1;
                    continue 'walk;
                }
                if o == 0 {
                    on = Some(i);
                }
            }
            break on;
        };
        let v = self.tris[t];
        if let Some(i) = v.iter().find(|i| self.pts[**i] == p) {
            return *i;
        }
        let n = self.pts.len();
        self.pts.push(p);
        self.home.push(t);
        let mut todo = Vec::new();
        if let Some(i) = on {
            // Sobre una arista: se parten los dos triángulos que la comparten.
            let u = self.near[t][i];
            let (a, b, c) = (v[i], v[(i + 1) % 3], v[(i + 2) % 3]);
            let (nb, nc) = (self.near[t][(i + 1) % 3], self.near[t][(i + 2) % 3]);
            let j = (0..3).find(|j| self.near[u][*j] == t).unwrap();
            let d = self.tris[u][j];
            let (mc, mb) = (self.near[u][(j + 1) % 3], self.near[u][(j + 2) % 3]);
            // u = [d, c, b]
            let (x, y) = (self.tris.len(), self.tris.len() + 1);
            self.tris.extend([[0; 3]; 2]);
            self.near.extend([[NONE; 3]; 2]);
            self.set(t, [n, a, b], [nc, u, x]);
            self.set(x, [n, c, a], [nb, t, y]);
            self.set(u, [n, b, d], [mc, y, t]);
            self.set(y, [n, d, c], [mb, x, u]);
            todo.extend([t, x, u, y]);
        } else {
            let [a, b, c] = v;
            let [na, nb, nc] = self.near[t];
            let (x, y) = (self.tris.len(), self.tris.len() + 1);
            self.tris.extend([[0; 3]; 2]);
            self.near.extend([[NONE; 3]; 2]);
            self.set(t, [n, a, b], [nc, x, y]);
            self.set(x, [n, b, c], [na, y, t]);
            self.set(y, [n, c, a], [nb, t, x]);
            todo.extend([t, x, y]);
        }
        while let Some(t) = todo.pop() {
            let i = self.tris[t].iter().position(|v| *v == n).unwrap();
            let u = self.near[t][i];
            if u == NONE {
                continue;
            }
            let d = self.tris[u][(0..3).find(|j| self.near[u][*j] == t).unwrap()];
            let [a, b, c] = self.tris[t].map(|v| self.pts[v]);
            if in_circle(a, b, c, self.pts[d]) {
                self.flip(t, i);
                todo.extend([t, u]);
            }
        }
        self.last = self.home[n];
        n
    }

    /// Coloca un triángulo y corrige a sus vecinos.
    fn set(&mut self, t: usize, v: [usize; 3], near: [usize; 3]) {
        self.tris[t] = v;
        self.near[t] = near;
        for i in 0..3 {
            self.home[v[i]] = t;
            let (n, a, b) = (near[i], v[(i + 1) % 3], v[(i + 2) % 3]);
            if n != NONE {
                if let Some(j) = (0..3).find(|j| self.tris[n][(*j + 1) % 3] == b && self.tris[n][(*j + 2) % 3] == a) {
                    self.near[n][j] = t;
                }
            }
        }
    }

    /// Cambia la diagonal opuesta al vértice `i` de `t`.
    fn flip(&mut self, t: usize, i: usize) {
        let u = self.near[t][i];
        let j = (0..3).find(|j| self.near[u][*j] == t).unwrap();
        let (a, b, c, d) = (self.tris[t][i], self.tris[t][(i + 1) % 3], self.tris[t][(i + 2) % 3], self.tris[u][j]);
        let (nb, nc) = (self.near[t][(i + 1) % 3], self.near[t][(i + 2) % 3]);
        let (mc, mb) = (self.near[u][(j + 1) % 3], self.near[u][(j + 2) % 3]);
        self.set(t, [a, b, d], [mc, u, nc]);
        self.set(u, [a, d, c], [mb, nb, t]);
    }

    /// Triángulo y lado de una arista, si existe.
    fn edge(&self, a: usize, b: usize) -> Option<(usize, usize)> {
        self.around(a).find_map(|t| {
            let v = self.tris[t];
            let i = v.iter().position(|x| *x == a)?;
            if v[(i + 1) % 3] == b { Some((t, (i + 2) % 3)) } else if v[(i + 2) % 3] == b { Some((t, (i + 1) % 3)) } else { None }
        })
    }

    /// Triángulos alrededor de un vértice.
    fn around(&self, a: usize) -> impl Iterator<Item = usize> + '_ {
        let start = self.home[a];
        let step = move |t: usize, d: usize| { let i = self.tris[t].iter().position(|x| *x == a).unwrap(); self.near[t][(i + d) % 3] };
        // Los puntos del borde exterior no dan la vuelta completa: se recorre también hacia el otro lado.
        let (mut t, mut back, mut n) = (start, false, 0);
        std::iter::from_fn(move || {
            if t == NONE {
                if back { return None; }
                back = true;
                t = step(start, 2);
                if t == NONE { return None; }
            }
            let out = t;
            n += 1;
            if n > 1 && t == start || n > 100_000 { return None; }
            t = step(t, if back { 2 } else { 1 });
            Some(out)
        })
    }

    /// Obliga a que exista la arista. Falla si cruza otra obligada.
    pub fn enforce(&mut self, a: usize, b: usize) -> bool {
        let mut from = a;
        while from != b {
            let Some(to) = self.enforce_step(from, b) else { return false };
            *self.fixed.entry(key(from, to)).or_default() += 1;
            from = to;
        }
        true
    }

    fn enforce_step(&mut self, a: usize, b: usize) -> Option<usize> {
        let (pa, pb) = (self.pts[a], self.pts[b]);
        // Primer triángulo que atraviesa el segmento.
        let mut start = None;
        for t in self.around(a) {
            let v = self.tris[t];
            let i = v.iter().position(|x| *x == a)?;
            let (p, q) = (v[(i + 1) % 3], v[(i + 2) % 3]);
            let (op, oq) = (orient(pa, pb, self.pts[p]), orient(pa, pb, self.pts[q]));
            let ahead = |x: usize| (self.pts[x][0] - pa[0]) as i128 * (pb[0] - pa[0]) as i128 + (self.pts[x][1] - pa[1]) as i128 * (pb[1] - pa[1]) as i128 > 0;
            if op == 0 && ahead(p) { return Some(p); }
            if oq == 0 && ahead(q) { return Some(q); }
            if op < 0 && oq > 0 { start = Some((t, i)); }
        }
        let (mut t, mut i) = start?;
        let mut crossed = VecDeque::new();
        let end = loop {
            let (p, q) = (self.tris[t][(i + 1) % 3], self.tris[t][(i + 2) % 3]);
            if self.fixed.contains_key(&key(p, q)) {
                return None;
            }
            crossed.push_back((p, q));
            let u = self.near[t][i];
            if u == NONE { return None; }
            let j = (0..3).find(|j| self.near[u][*j] == t)?;
            let d = self.tris[u][j];
            let o = orient(pa, pb, self.pts[d]);
            if o == 0 { break d; }
            // Sigue por el lado que cruza el segmento.
            i = self.tris[u].iter().position(|x| *x == if o > 0 { q } else { p })?;
            t = u;
        };
        let pe = self.pts[end];
        let mut guard = crossed.len() * crossed.len() + 1000;
        while let Some((p, q)) = crossed.pop_front() {
            guard = guard.checked_sub(1)?;
            let (t, i) = self.edge(p, q)?;
            let u = self.near[t][i];
            let c = self.tris[t][i];
            let d = self.tris[u][(0..3).find(|j| self.near[u][*j] == t)?];
            let [pc, pd, pp, pq] = [c, d, p, q].map(|x| self.pts[x]);
            // Solo se puede girar si los cuatro puntos forman un convexo.
            if orient(pc, pd, pp).signum() * orient(pc, pd, pq).signum() >= 0 {
                crossed.push_back((p, q));
                continue;
            }
            self.flip(t, i);
            let crosses = c != a && c != end && d != a && d != end && orient(pa, pe, pc).signum() * orient(pa, pe, pd).signum() < 0;
            if crosses {
                crossed.push_back((c, d));
            }
        }
        Some(end)
    }

    /// Triángulos de dentro del contorno, por paridad de cruces.
    pub fn inside(&self) -> Vec<[usize; 3]> {
        let mut state = vec![0u8; self.tris.len()];
        let start = self.home[0];
        state[start] = 1;
        let mut todo = vec![start];
        let mut out = Vec::new();
        while let Some(t) = todo.pop() {
            let v = self.tris[t];
            if state[t] == 2 {
                out.push(v);
            }
            for i in 0..3 {
                let n = self.near[t][i];
                if n != NONE && state[n] == 0 {
                    let odd = self.fixed.get(&key(v[(i + 1) % 3], v[(i + 2) % 3])).is_some_and(|c| c % 2 == 1);
                    state[n] = if odd { 3 - state[t] } else { state[t] };
                    todo.push(n);
                }
            }
        }
        out
    }
}

#[test]
fn triangula_con_agujeros_y_aristas_obligadas() {
    let mut c = Cdt::new();
    let (a, b) = (c.insert([2000, -600]), c.insert([2000, 100]));
    // Los puntos van todos antes que las aristas.
    let hole: [P; 4] = [[1000, -400], [1000, -200], [30_000, -200], [30_000, -400]];
    let mut add = |pts: &[P]| pts.iter().map(|p| c.insert(*p)).collect::<Vec<usize>>();
    // Peine muy estrecho con puntos alineados, y un agujero.
    let mut comb: Vec<P> = vec![[0, -500], [40_000, -500]];
    for i in (0..200).rev() {
        comb.extend([[i * 200 + 100, 30_000], [i * 200, 0]]);
    }
    for ids in [add(&comb), add(&hole)] {
        (0..ids.len()).for_each(|i| assert!(c.enforce(ids[i], ids[(i + 1) % ids.len()])));
    }
    let t = c.inside();
    let area: i128 = t.iter().map(|t| orient(c.pts[t[0]], c.pts[t[1]], c.pts[t[2]])).sum();
    let ring2 = |p: &[P]| (0..p.len()).map(|i| { let (a, b) = (p[i], p[(i + 1) % p.len()]); (a[0] * b[1] - a[1] * b[0]) as i128 }).sum::<i128>();
    assert_eq!(area, ring2(&comb) - 2 * 29_000 * 200);
    let used: std::collections::HashSet<_> = t.iter().flatten().collect();
    assert_eq!(used.len(), comb.len() + 4);
    // Un punto repetido no se duplica, y dos obligadas no se pueden cruzar.
    let n = c.pts.len();
    assert!(c.insert([0, -500]) < n && c.pts.len() == n);
    assert!(!c.enforce(a, b));
}
