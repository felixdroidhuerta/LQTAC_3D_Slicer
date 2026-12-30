//! De contornos 2D a sólidos: triangulación por orejas y extrusión.

use crate::{
    mesh::Mesh,
    slice::poly::{islands, Poly},
};
use glam::{DVec2, DVec3};

fn cross(a: DVec2, b: DVec2, c: DVec2) -> f64 {
    (b - a).perp_dot(c - a)
}

/// `p` dentro o en el borde del triángulo antihorario `t`, sin contar sus vértices.
fn covers(t: [DVec2; 3], p: DVec2) -> bool {
    !t.contains(&p) && (0..3).all(|k| cross(t[k], t[(k + 1) % 3], p) >= 0.0)
}

/// Une cada agujero con el exterior mediante un puente y devuelve un solo anillo de índices.
fn bridge(pts: &[DVec2], outer: usize, holes: &[(usize, usize)]) -> Vec<usize> {
    let mut ring: Vec<usize> = (0..outer).collect();
    let right = |h: &(usize, usize)| (h.0..h.1).max_by(|&a, &b| pts[a].x.total_cmp(&pts[b].x)).unwrap();
    let mut todo: Vec<(usize, (usize, usize))> = holes.iter().map(|h| (right(h), *h)).collect();
    todo.sort_by(|a, b| pts[b.0].x.total_cmp(&pts[a.0].x));
    for (m, (from, to)) in todo {
        let p = pts[m];
        // Primera arista a la derecha del punto más saliente del agujero.
        let mut best: Option<(f64, usize)> = None;
        for i in 0..ring.len() {
            let (a, b) = (pts[ring[i]], pts[ring[(i + 1) % ring.len()]]);
            if a.y <= p.y && b.y >= p.y && a.y != b.y {
                let x = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
                if x >= p.x && best.is_none_or(|b| x < b.0) {
                    best = Some((x, if a.x > b.x { i } else { (i + 1) % ring.len() }));
                }
            }
        }
        let Some((x, mut at)) = best else { continue };
        // Si hay vértices entre medias, se ve antes el de menor ángulo.
        let (hit, corner) = (DVec2::new(x, p.y), pts[ring[at]]);
        let tri = if corner.y > p.y { [p, hit, corner] } else { [p, corner, hit] };
        let mut slope = f64::MAX;
        for (i, &r) in ring.iter().enumerate() {
            let q = pts[r];
            let (prev, next) = (pts[ring[(i + ring.len() - 1) % ring.len()]], pts[ring[(i + 1) % ring.len()]]);
            if q.x > p.x && (covers(tri, q) || q == corner) {
                let s = ((q.y - p.y) / (q.x - p.x)).abs();
                // El puente debe salir hacia el interior del polígono.
                let convex = cross(prev, q, next) >= 0.0;
                let (l, r) = (cross(prev, q, p) >= 0.0, cross(q, next, p) >= 0.0);
                let inside = if convex { l && r } else { l || r };
                if inside && s < slope {
                    (slope, at) = (s, i);
                }
            }
        }
        let n = to - from;
        let mut add: Vec<usize> = (0..=n).map(|k| from + (m - from + k) % n).collect();
        add.push(ring[at]);
        ring.splice(at + 1..at + 1, add);
    }
    ring
}

/// Triangula una isla (exterior y agujeros). Los índices recorren sus puntos en orden.
fn triangulate(isl: &[Poly]) -> Vec<[usize; 3]> {
    let pts: Vec<DVec2> = isl.iter().flatten().copied().collect();
    let mut holes = Vec::new();
    let mut at = isl[0].len();
    for h in &isl[1..] {
        holes.push((at, at + h.len()));
        at += h.len();
    }
    let mut ring = bridge(&pts, isl[0].len(), &holes);
    let mut out = Vec::with_capacity(ring.len());
    while ring.len() > 3 {
        let n = ring.len();
        let tri = |i: usize| [ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]];
        let ear = |i: usize| {
            let t = tri(i).map(|k| pts[k]);
            cross(t[0], t[1], t[2]) > 0.0 && !ring.iter().any(|&k| covers(t, pts[k]))
        };
        // Sin orejas limpias (puntos alineados o repetidos) se quita la más plana: la malla sigue cerrada.
        let i = (0..n).find(|&i| ear(i)).unwrap_or_else(|| {
            let flat = |i: usize| { let t = tri(i).map(|k| pts[k]); cross(t[0], t[1], t[2]).abs() };
            (0..n).min_by(|&a, &b| flat(a).total_cmp(&flat(b))).unwrap()
        });
        out.push(tri(i));
        ring.remove(i);
    }
    out.push([ring[0], ring[1], ring[2]]);
    out
}

/// Sólido recto entre `z0` y `z1`.
pub fn extrude(polys: &[Poly], z0: f64, z1: f64) -> Mesh {
    let mut out = Mesh::default();
    for isl in islands(polys) {
        let base = out.verts.len() as u32;
        let n = isl.iter().map(Vec::len).sum::<usize>() as u32;
        for z in [z0, z1] {
            out.verts.extend(isl.iter().flatten().map(|p| p.extend(z)));
        }
        for t in triangulate(&isl) {
            let t = t.map(|i| base + i as u32);
            out.tris.push([t[0], t[2], t[1]]);
            out.tris.push(t.map(|i| i + n));
        }
        let mut at = base;
        for p in &isl {
            let len = p.len() as u32;
            for i in 0..len {
                let (a, b) = (at + i, at + (i + 1) % len);
                out.tris.push([a, b, b + n]);
                out.tris.push([a, b + n, a + n]);
            }
            at += len;
        }
    }
    out
}

/// Centra el dibujo y, si se pide, lo lleva a un ancho.
pub fn fit(polys: &mut [Poly], width: Option<f64>) -> DVec2 {
    let (lo, hi) = polys.iter().flatten().fold((DVec2::MAX, DVec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    let k = width.map_or(1.0, |w| w / (hi.x - lo.x).max(1e-9));
    polys.iter_mut().flatten().for_each(|p| *p = (*p - (lo + hi) / 2.0) * k);
    (hi - lo) * k
}

/// Ejes de un dibujo apoyado en una cara: Z sale de ella y Y mira hacia arriba.
pub fn on_face(point: DVec3, normal: DVec3, turn_deg: f64) -> glam::DMat4 {
    let n = normal.normalize_or(DVec3::Z);
    let up = if n.z.abs() > 0.95 { DVec3::Y } else { DVec3::Z };
    let y = (up - n * up.dot(n)).normalize();
    let (x, r) = (y.cross(n), turn_deg.to_radians());
    let (a, b) = (x * r.cos() + y * r.sin(), y * r.cos() - x * r.sin());
    glam::DMat4::from_cols(a.extend(0.0), b.extend(0.0), n.extend(0.0), point.extend(1.0))
}
