//! Reducción de triángulos por colapso de aristas con métrica de error cuadrático.

use crate::mesh::Mesh;
use glam::{DMat3, DVec3};
use std::{cmp::Reverse, collections::BinaryHeap};

/// Suma de cuadrados de la distancia a varios planos.
#[derive(Clone, Copy)]
struct Quadric {
    a: DMat3,
    b: DVec3,
    c: f64,
}

impl Quadric {
    const ZERO: Self = Quadric { a: DMat3::ZERO, b: DVec3::ZERO, c: 0.0 };

    fn plane(n: DVec3, d: f64, w: f64) -> Self {
        Quadric { a: DMat3::from_cols(n * n.x, n * n.y, n * n.z) * w, b: n * d * w, c: d * d * w }
    }
    fn add(self, o: Self) -> Self {
        Quadric { a: self.a + o.a, b: self.b + o.b, c: self.c + o.c }
    }
    fn error(&self, p: DVec3) -> f64 {
        (p.dot(self.a * p) + 2.0 * self.b.dot(p) + self.c).max(0.0)
    }
    fn best(&self) -> Option<DVec3> {
        let scale = self.a.x_axis.x + self.a.y_axis.y + self.a.z_axis.z;
        (self.a.determinant() > 1e-6 * scale.powi(3)).then(|| -(self.a.inverse() * self.b))
    }
}

#[derive(PartialEq)]
struct Cost(f64);
impl Eq for Cost {}
impl PartialOrd for Cost {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Cost {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0)
    }
}

/// Reduce hasta `target` triángulos sin alejarse más de `max_error` mm de los planos originales.
/// No abre ni cruza la malla: descarta los colapsos que cambiarían su topología.
pub fn simplify(mesh: &Mesh, target: usize, max_error: f64) -> Mesh {
    let mut m = mesh.clone();
    m.weld(0.0);
    let n = m.verts.len();
    let mut quad = vec![Quadric::ZERO; n];
    let mut of: Vec<Vec<u32>> = vec![vec![]; n];
    let mut area = vec![0.0; n];
    for (i, t) in m.tris.iter().enumerate() {
        let [a, b, c] = m.tri(*t);
        let cross = (b - a).cross(c - a);
        let normal = cross.normalize_or_zero();
        let w = cross.length();
        for &v in t {
            quad[v as usize] = quad[v as usize].add(Quadric::plane(normal, -normal.dot(a), w));
            area[v as usize] += w;
            of[v as usize].push(i as u32);
        }
    }
    let mut dead = vec![false; m.tris.len()];
    let mut stamp = vec![0u32; n];
    let mut alive = m.tris.len();
    let place = |quad: &[Quadric], verts: &[DVec3], a: u32, b: u32| {
        let q = quad[a as usize].add(quad[b as usize]);
        let (pa, pb) = (verts[a as usize], verts[b as usize]);
        // El óptimo puede quedar lejos si los planos son casi paralelos.
        let near = |p: &DVec3| p.distance((pa + pb) / 2.0) <= pa.distance(pb);
        let list = [q.best().filter(near), Some((pa + pb) / 2.0), Some(pa), Some(pb)];
        let mut list: Vec<(f64, DVec3)> = list.into_iter().flatten().map(|p| (q.error(p), p)).collect();
        list.sort_by(|x, y| x.0.total_cmp(&y.0));
        list
    };
    let mut heap = BinaryHeap::new();
    let push = |heap: &mut BinaryHeap<_>, quad: &[Quadric], verts: &[DVec3], stamp: &[u32], a: u32, b: u32| {
        let e = place(quad, verts, a, b)[0].0;
        // Un poco de longitud desempata en zonas planas y evita triángulos muy alargados.
        let key = e + 1e-9 * verts[a as usize].distance_squared(verts[b as usize]);
        heap.push((Reverse(Cost(key)), a, b, stamp[a as usize], stamp[b as usize]));
    };
    for t in &m.tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if a < b {
                push(&mut heap, &quad, &m.verts, &stamp, a, b);
            }
        }
    }
    let ring = |tris: &[[u32; 3]], of: &[Vec<u32>], v: u32| {
        let mut r: Vec<u32> = of[v as usize].iter().flat_map(|&t| tris[t as usize]).filter(|&x| x != v).collect();
        r.sort_unstable();
        r.dedup();
        r
    };
    while alive > target {
        let Some((_, a, b, sa, sb)) = heap.pop() else { break };
        if stamp[a as usize] != sa || stamp[b as usize] != sb {
            continue;
        }
        let shared: Vec<u32> = of[a as usize].iter().copied().filter(|t| of[b as usize].contains(t)).collect();
        let (ra, rb) = (ring(&m.tris, &of, a), ring(&m.tris, &of, b));
        // En una superficie cerrada los extremos solo comparten los dos vértices de enfrente.
        if shared.len() != 2 || ra.iter().filter(|v| rb.contains(v)).count() != 2 || alive <= 4 {
            continue;
        }
        let limit = max_error * max_error * (area[a as usize] + area[b as usize]);
        let flips = |p: DVec3| [a, b].iter().any(|&v| {
            of[v as usize].iter().filter(|t| !shared.contains(t)).any(|&t| {
                let tri = m.tris[t as usize];
                let normal = |q: [DVec3; 3]| (q[1] - q[0]).cross(q[2] - q[0]).normalize_or_zero();
                let old = m.tri(tri);
                let new = std::array::from_fn(|k| if tri[k] == v { p } else { old[k] });
                normal(old).dot(normal(new)) < 0.2
            })
        });
        // El mejor sitio que no doble la superficie.
        let Some((_, p)) = place(&quad, &m.verts, a, b).into_iter().find(|&(e, p)| e <= limit && !flips(p)) else { continue };
        for &t in &shared {
            dead[t as usize] = true;
            alive -= 1;
            for v in m.tris[t as usize] {
                of[v as usize].retain(|&x| x != t);
            }
        }
        for t in std::mem::take(&mut of[b as usize]) {
            m.tris[t as usize].iter_mut().filter(|v| **v == b).for_each(|v| *v = a);
            of[a as usize].push(t);
        }
        m.verts[a as usize] = p;
        quad[a as usize] = quad[a as usize].add(quad[b as usize]);
        area[a as usize] += area[b as usize];
        stamp[a as usize] += 1;
        stamp[b as usize] = u32::MAX;
        for v in ring(&m.tris, &of, a) {
            push(&mut heap, &quad, &m.verts, &stamp, a, v);
        }
    }
    let mut i = 0;
    m.tris.retain(|_| {
        i += 1;
        !dead[i - 1]
    });
    m.drop_unused();
    m
}
