//! Malla triangular indexada, diagnóstico y reparación básica.

use glam::{DMat4, DVec3};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub verts: Vec<DVec3>,
    pub tris: Vec<[u32; 3]>,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Bounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// Resultado del diagnóstico topológico.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshReport {
    pub triangles: usize,
    pub vertices: usize,
    pub volume_mm3: f64,
    pub area_mm2: f64,
    /// Aristas con un solo triángulo: la superficie está abierta.
    pub open_edges: usize,
    /// Aristas compartidas por más de dos triángulos.
    pub non_manifold_edges: usize,
    /// Aristas recorridas dos veces en el mismo sentido: caras con normales incoherentes.
    pub flipped_edges: usize,
    pub shells: usize,
    pub watertight: bool,
}

/// Tapa los bucles abiertos con un abanico y anota de qué cara vecina sale cada tapa.
fn close(m: &mut Mesh, from: &mut Vec<usize>) {
    let owner: HashMap<(u32, u32), usize> = m.tris.iter().zip(&*from).flat_map(|(t, f)| [((t[0], t[1]), *f), ((t[1], t[2]), *f), ((t[2], t[0]), *f)]).collect();
    // Un borde abierto a→b necesita una tapa que lo recorra b→a.
    let mut next: std::collections::BTreeMap<u32, Vec<u32>> = Default::default();
    let mut open: Vec<_> = owner.keys().filter(|(a, b)| !owner.contains_key(&(*b, *a))).collect();
    open.sort_unstable();
    open.into_iter().for_each(|(a, b)| next.entry(*b).or_default().push(*a));
    while let Some(start) = next.iter().find(|x| !x.1.is_empty()).map(|x| *x.0) {
        let mut path = vec![start];
        while let Some(n) = next.get_mut(path.last().unwrap()).and_then(|l| l.pop()) {
            let Some(at) = path.iter().position(|v| *v == n) else { path.push(n); continue };
            // El camino se cierra sobre sí mismo: ese tramo es un agujero completo.
            let ring = path.split_off(at);
            path.push(n);
            if ring.len() < 3 {
                continue;
            }
            let side = |a: u32, b: u32| owner.get(&(b, a)).copied().unwrap_or(0);
            if let [a, b, c] = ring[..] {
                m.tris.push([a, b, c]);
                from.push(side(a, b));
                continue;
            }
            let c = ring.iter().map(|&i| m.verts[i as usize]).sum::<DVec3>() / ring.len() as f64;
            m.verts.push(c);
            for i in 0..ring.len() {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                m.tris.push([a, b, m.verts.len() as u32 - 1]);
                from.push(side(a, b));
            }
        }
        next.remove(&start);
    }
}

/// Malla reparada y de dónde sale cada triángulo.
pub struct Repaired {
    pub mesh: Mesh,
    /// Triángulo de origen, o el vecino en las tapas.
    pub from: Vec<usize>,
    /// A partir de este, los triángulos son tapas nuevas.
    pub caps: usize,
    pub flipped: bool,
}

impl Mesh {
    pub fn new(verts: Vec<DVec3>, tris: Vec<[u32; 3]>) -> Self {
        Self { verts, tris }
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    pub fn tri(&self, t: [u32; 3]) -> [DVec3; 3] {
        t.map(|i| self.verts[i as usize])
    }

    pub fn bounds(&self) -> Option<Bounds> {
        let first = *self.verts.first()?;
        let (min, max) = self
            .verts
            .iter()
            .fold((first, first), |(a, b), v| (a.min(*v), b.max(*v)));
        Some(Bounds { min: min.into(), max: max.into() })
    }

    pub fn volume(&self) -> f64 {
        // Referir al primer vértice evita perder precisión lejos del origen.
        let o = self.verts.first().copied().unwrap_or_default();
        self.tris
            .iter()
            .map(|t| {
                let [a, b, c] = self.tri(*t);
                (a - o).dot((b - o).cross(c - o)) / 6.0
            })
            .sum()
    }

    pub fn area(&self) -> f64 {
        self.tris
            .iter()
            .map(|t| {
                let [a, b, c] = self.tri(*t);
                (b - a).cross(c - a).length() / 2.0
            })
            .sum()
    }

    /// ¿Está el punto dentro? Suma de ángulos sólidos: vale también con cuerpos solapados.
    pub fn contains(&self, p: DVec3) -> bool {
        let total: f64 = self.tris.iter().map(|t| {
            let [a, b, c] = self.tri(*t).map(|v| v - p);
            let (x, y, z) = (a.length(), b.length(), c.length());
            2.0 * a.dot(b.cross(c)).atan2(x * y * z + a.dot(b) * z + b.dot(c) * x + c.dot(a) * y)
        }).sum();
        total > 2.0 * std::f64::consts::PI
    }

    /// Aplica una matriz; si refleja la pieza, invierte los triángulos para conservar normales.
    pub fn transformed(&self, m: &DMat4) -> Mesh {
        let verts = self.verts.iter().map(|v| m.transform_point3(*v)).collect();
        let mut out = Mesh { verts, tris: self.tris.clone() };
        if m.determinant() < 0.0 {
            out.flip();
        }
        out
    }

    pub fn flip(&mut self) {
        self.tris.iter_mut().for_each(|t| t.swap(1, 2));
    }

    pub fn append(&mut self, other: &Mesh) {
        let base = self.verts.len() as u32;
        self.verts.extend_from_slice(&other.verts);
        self.tris.extend(other.tris.iter().map(|t| t.map(|i| i + base)));
    }

    /// Une vértices idénticos (o dentro de `tol`) y descarta triángulos degenerados.
    /// Devuelve, para cada triángulo resultante, el índice del original.
    pub fn weld(&mut self, tol: f64) -> Vec<usize> {
        let key = |v: &DVec3| -> [i64; 3] {
            if tol > 0.0 {
                [v.x, v.y, v.z].map(|c| (c / tol).round() as i64)
            } else {
                // `+ 0.0` unifica 0 y −0.
                [v.x, v.y, v.z].map(|c| (c + 0.0).to_bits() as i64)
            }
        };
        let mut seen: HashMap<[i64; 3], u32> = HashMap::with_capacity(self.verts.len());
        let mut verts = Vec::with_capacity(self.verts.len());
        let remap: Vec<u32> = self
            .verts
            .iter()
            .map(|v| {
                *seen.entry(key(v)).or_insert_with(|| {
                    verts.push(*v);
                    verts.len() as u32 - 1
                })
            })
            .collect();
        let mut kept = Vec::with_capacity(self.tris.len());
        let mut tris = Vec::with_capacity(self.tris.len());
        for (i, t) in self.tris.iter().enumerate() {
            let t = t.map(|v| remap[v as usize]);
            if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                tris.push(t);
                kept.push(i);
            }
        }
        self.verts = verts;
        self.tris = tris;
        kept
    }

    /// Descarta los vértices que no usa ningún triángulo.
    pub fn drop_unused(&mut self) {
        let mut map = vec![u32::MAX; self.verts.len()];
        let mut verts = Vec::new();
        for i in self.tris.iter_mut().flatten() {
            let m = &mut map[*i as usize];
            if *m == u32::MAX {
                *m = verts.len() as u32;
                verts.push(self.verts[*i as usize]);
            }
            *i = *m;
        }
        self.verts = verts;
    }

    /// Cada arista con las veces que se recorre de menor a mayor vértice y al revés.
    fn edges(&self) -> HashMap<(u32, u32), (u32, u32)> {
        let mut edges: HashMap<(u32, u32), (u32, u32)> = HashMap::with_capacity(self.tris.len() * 2);
        for t in &self.tris {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let e = edges.entry((a.min(b), a.max(b))).or_default();
                if a < b { e.0 += 1 } else { e.1 += 1 }
            }
        }
        edges
    }

    /// Extremos de las aristas defectuosas, para señalarlas en la pieza.
    pub fn defects(&self) -> Vec<[DVec3; 2]> {
        let mut list: Vec<_> = self.edges().into_iter().filter(|(_, e)| e.0 != e.1).map(|x| x.0).collect();
        list.sort_unstable();
        list.into_iter().map(|(a, b)| [self.verts[a as usize], self.verts[b as usize]]).collect()
    }

    pub fn report(&self) -> MeshReport {
        // (veces en sentido min→max, veces en sentido contrario)
        let mut edges: HashMap<(u32, u32), (u32, u32)> = HashMap::with_capacity(self.tris.len() * 2);
        let mut parent: Vec<u32> = (0..self.verts.len() as u32).collect();
        fn root(p: &mut [u32], mut i: u32) -> u32 {
            while p[i as usize] != i {
                p[i as usize] = p[p[i as usize] as usize];
                i = p[i as usize];
            }
            i
        }
        for t in &self.tris {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let e = edges.entry((a.min(b), a.max(b))).or_default();
                if a < b { e.0 += 1 } else { e.1 += 1 }
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                parent[ra as usize] = rb;
            }
        }
        let mut r = MeshReport {
            triangles: self.tris.len(),
            vertices: self.verts.len(),
            volume_mm3: self.volume(),
            area_mm2: self.area(),
            ..Default::default()
        };
        for (f, b) in edges.values() {
            match f + b {
                1 => r.open_edges += 1,
                2 if f != b => r.flipped_edges += 1,
                2 => {}
                // Dos cáscaras que se tocan en una arista (2+2) siguen siendo sólidos cerrados.
                _ if f == b => {}
                _ => r.non_manifold_edges += 1,
            }
        }
        let mut roots: Vec<u32> =
            self.tris.iter().map(|t| root(&mut parent, t[0])).collect();
        roots.sort_unstable();
        roots.dedup();
        r.shells = roots.len();
        r.watertight = !self.is_empty()
            && r.open_edges + r.non_manifold_edges + r.flipped_edges == 0
            && r.volume_mm3 > 0.0;
        r
    }

    /// Reparación conservadora: suelda, elimina degenerados y duplicados, tapa agujeros, rehace los
    /// puntos donde se cruzan caras de más e invierte la malla si está del revés. No reconstruye superficies.
    pub fn repaired(&self) -> Mesh {
        self.repaired_from().mesh
    }

    pub fn repaired_from(&self) -> Repaired {
        let mut m = self.clone();
        let mut from = m.weld(1e-4);
        let mut seen = std::collections::HashSet::new();
        let fresh: Vec<bool> = m.tris.iter().map(|t| {
            let k = (0..3).min_by_key(|&k| t[k]).unwrap();
            seen.insert([t[k], t[(k + 1) % 3], t[(k + 2) % 3]])
        }).collect();
        let mut keep = fresh.iter();
        m.tris.retain(|_| *keep.next().unwrap());
        let mut keep = fresh.iter();
        from.retain(|_| *keep.next().unwrap());
        // Aletas: caras con un lado suelto y otro pegado donde ya hay dos.
        for _ in 0..8 {
            let edges = m.edges();
            let count = |t: &[u32; 3], f: fn(u32) -> bool| (0..3).any(|k| { let e = edges[&(t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]))]; f(e.0 + e.1) });
            let keep: Vec<bool> = m.tris.iter().map(|t| !(count(t, |n| n == 1) && count(t, |n| n > 2))).collect();
            if keep.iter().all(|k| *k) {
                break;
            }
            let mut it = keep.iter();
            m.tris.retain(|_| *it.next().unwrap());
            let mut it = keep.iter();
            from.retain(|_| *it.next().unwrap());
        }
        let mut caps = m.tris.len();
        close(&mut m, &mut from);
        // Donde se cruzan más de dos caras se quitan esas caras y se vuelve a tapar, si así queda mejor.
        for _ in 0..6 {
            let now = m.report();
            let bad = |r: &MeshReport| r.open_edges + r.non_manifold_edges + r.flipped_edges;
            if bad(&now) == 0 {
                break;
            }
            let mut edges = m.edges();
            edges.retain(|_, e| e.0 != e.1);
            let (mut next, mut origin, mut own) = (m.clone(), from.clone(), 0);
            let keep: Vec<bool> = m.tris.iter().map(|t| !(0..3).any(|k| edges.contains_key(&(t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]))))).collect();
            let mut it = keep.iter();
            next.tris.retain(|_| *it.next().unwrap());
            let mut it = keep.iter();
            origin.retain(|_| *it.next().unwrap());
            own += keep[..caps].iter().filter(|k| **k).count();
            close(&mut next, &mut origin);
            if next.is_empty() || bad(&next.report()) >= bad(&now) || (next.area() - now.area_mm2).abs() > now.area_mm2 * 0.01 {
                break;
            }
            (m, from, caps) = (next, origin, own);
        }
        let flipped = m.volume() < 0.0;
        if flipped {
            m.flip();
        }
        Repaired { mesh: m, from, caps, flipped }
    }

    /// Caja alineada con los ejes.
    pub fn cuboid(min: DVec3, max: DVec3) -> Mesh {
        let verts = (0..8)
            .map(|i| {
                DVec3::new(
                    if i & 1 == 0 { min.x } else { max.x },
                    if i & 2 == 0 { min.y } else { max.y },
                    if i & 4 == 0 { min.z } else { max.z },
                )
            })
            .collect();
        let tris = vec![
            [0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4],
            [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5],
        ];
        Mesh { verts, tris }
    }

    /// Sólido de revolución generalizado: `r(θ, z)` sobre anillos situados en `zs`.
    /// Cerrado por construcción siempre que los radios sean positivos.
    pub fn polar(zs: &[f64], segments: usize, r: impl Fn(f64, f64) -> f64) -> Mesh {
        let n = segments as u32;
        let mut verts = Vec::with_capacity(zs.len() * segments + 2);
        for &z in zs {
            for s in 0..segments {
                let a = std::f64::consts::TAU * s as f64 / segments as f64;
                let rad = r(a, z);
                verts.push(DVec3::new(rad * a.cos(), rad * a.sin(), z));
            }
        }
        let rings = zs.len() as u32;
        let mut tris = Vec::with_capacity(zs.len() * segments * 2);
        for i in 0..rings - 1 {
            for s in 0..n {
                let s2 = (s + 1) % n;
                let (a, b, c, d) = (i * n + s, i * n + s2, (i + 1) * n + s, (i + 1) * n + s2);
                tris.push([a, b, d]);
                tris.push([a, d, c]);
            }
        }
        let (bottom, top) = (verts.len() as u32, verts.len() as u32 + 1);
        verts.push(DVec3::new(0.0, 0.0, zs[0]));
        verts.push(DVec3::new(0.0, 0.0, zs[zs.len() - 1]));
        for s in 0..n {
            let s2 = (s + 1) % n;
            tris.push([bottom, s2, s]);
            tris.push([top, (rings - 1) * n + s, (rings - 1) * n + s2]);
        }
        Mesh { verts, tris }
    }

    pub fn cylinder(radius: f64, z0: f64, z1: f64, segments: usize) -> Mesh {
        Mesh::polar(&[z0, z1], segments, |_, _| radius)
    }

    /// Sólido de revolución. El perfil `(radio, z)` se recorre con el material a la izquierda;
    /// un radio 0 es un punto del eje. `ring` cierra el perfil sobre sí mismo (toros).
    pub fn lathe(profile: &[(f64, f64)], ring: bool, segments: usize) -> Mesh {
        let mut m = Mesh::default();
        let n = segments as u32;
        let mut rings = Vec::new();
        for &(r, z) in profile {
            let start = m.verts.len() as u32;
            let count = if r < 1e-9 { 1 } else { n };
            for k in 0..count {
                let a = std::f64::consts::TAU * k as f64 / segments as f64;
                m.verts.push(DVec3::new(r * a.cos(), r * a.sin(), z));
            }
            rings.push((start, count));
        }
        let pairs = if ring { rings.len() } else { rings.len() - 1 };
        for i in 0..pairs {
            let (a, b) = (rings[i], rings[(i + 1) % rings.len()]);
            let at = |r: (u32, u32), k: u32| r.0 + k % r.1;
            for k in 0..n {
                if a.1 > 1 {
                    m.tris.push([at(a, k), at(a, k + 1), at(b, k + 1)]);
                }
                if b.1 > 1 {
                    m.tris.push([at(a, k), at(b, k + 1), at(b, k)]);
                }
            }
        }
        m
    }

    /// Cuerpos sin vértices en común.
    pub fn split(&self) -> Vec<Mesh> {
        let mut m = self.clone();
        m.weld(0.0);
        let mut root: Vec<u32> = (0..m.verts.len() as u32).collect();
        fn find(r: &mut [u32], mut i: u32) -> u32 {
            while r[i as usize] != i {
                r[i as usize] = r[r[i as usize] as usize];
                i = r[i as usize];
            }
            i
        }
        for t in &m.tris {
            let a = find(&mut root, t[0]);
            for &v in &t[1..] {
                let b = find(&mut root, v);
                root[b as usize] = a;
            }
        }
        let mut slot = std::collections::HashMap::new();
        let mut groups: Vec<Vec<[u32; 3]>> = Vec::new();
        for t in &m.tris {
            let i = *slot.entry(find(&mut root, t[0])).or_insert_with(|| {
                groups.push(vec![]);
                groups.len() - 1
            });
            groups[i].push(*t);
        }
        groups
            .into_iter()
            .map(|tris| {
                let mut p = Mesh { verts: m.verts.clone(), tris };
                p.drop_unused();
                p
            })
            .collect()
    }
}
