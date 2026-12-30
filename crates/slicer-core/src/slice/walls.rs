//! Paredes. Donde caben dos líneas se trazan bucles; en lo más estrecho se sigue el eje medio
//! con una o dos líneas de ancho variable, y los huecos entre paredes se rellenan igual.

use super::{poly::*, Role, Seg, ToolPath};
use glam::{DVec2, DVec3};
use std::collections::HashMap;

pub struct Walls {
    /// Bucles cerrados (línea central), de fuera adentro.
    pub loops: Vec<(Poly, Role, f64)>,
    /// Líneas de ancho variable.
    pub beads: Vec<ToolPath>,
    /// Lo que queda para el relleno.
    pub region: Vec<Poly>,
}

/// `delta` es la diferencia entre el ancho de un cordón y su separación con el vecino.
pub fn walls(isl: &[Poly], count: u32, outer: f64, inner: f64, delta: f64, variable: bool) -> Walls {
    let mut out = Walls { loops: vec![], beads: vec![], region: vec![] };
    let mut area = isl.to_vec();
    for k in 0..count {
        if area.is_empty() {
            break;
        }
        let (role, width) = if k == 0 { (Role::OuterWall, outer) } else { (Role::InnerWall, inner) };
        // Hueco que ocupa cada línea: la exterior llega justo al borde de la pieza.
        let cell = if k == 0 { width } else { width - delta };
        if variable {
            let core = intersect(&open(&area, cell * 0.999), &area);
            let narrow = narrow_part(&area, &core);
            // Por debajo de un cuarto de línea no se imprime.
            for run in medial(&narrow, width * 0.25, cell * 2.02) {
                beads(&run, role, width, cell, if k == 0 { 0.0 } else { delta }, delta, &mut out.beads);
            }
            area = core;
        }
        out.loops.extend(offset(&area, -cell / 2.0).into_iter().map(|p| (p, role, width)));
        area = offset(&area, -if k == 0 { width - delta / 2.0 } else { cell });
    }
    // El relleno en zigzag no llena bien lo estrecho: también ahí se siguen los bordes.
    if variable && !area.is_empty() {
        let cell = inner - delta;
        let core = intersect(&open(&area, cell * 0.999), &area);
        for run in medial(&narrow_part(&area, &core), inner * 0.25, cell * 2.02) {
            beads(&run, Role::InnerWall, inner, cell, delta, delta, &mut out.beads);
        }
        area = core;
    }
    out.region = area;
    out
}

fn narrow_part(area: &[Poly], core: &[Poly]) -> Vec<Poly> {
    if core.is_empty() {
        return area.to_vec();
    }
    open(&difference(area, &offset(core, 0.01)), 0.03)
}

/// Convierte un tramo del eje medio en una línea o en dos. `extra` se suma al grosor para
/// obtener el ancho: 0 si los bordes son la superficie, `delta` si son otros cordones.
fn beads(run: &Run, role: Role, width: f64, cell: f64, extra: f64, delta: f64, out: &mut Vec<ToolPath>) {
    let two = |t: f64| t > cell * 1.5;
    let n = run.pts.len();
    let mut from = 0;
    while from + 1 < n {
        let pair = two(run.pts[from].z);
        let mut to = from + 1;
        while to + 1 < n && two(run.pts[to].z) == pair {
            to += 1;
        }
        let part = &run.pts[from..=to];
        from = to;
        let closed = run.closed && part.len() == n;
        let length: f64 = part.windows(2).map(|p| p[0].truncate().distance(p[1].truncate())).sum();
        if length + part[0].z < width * 1.2 {
            continue;
        }
        let part = thin_out(part);
        let line = |side: f64, size: &dyn Fn(f64) -> f64, role: Role| {
            let m = part.len();
            let pts: Vec<DVec2> = (0..m)
                .map(|i| {
                    let p = part[i].truncate();
                    if side == 0.0 {
                        return p;
                    }
                    let prev = if i > 0 { part[i - 1] } else if closed { part[m - 2] } else { part[i] };
                    let next = if i + 1 < m { part[i + 1] } else if closed { part[1] } else { part[i] };
                    let dir = (next - prev).truncate().normalize_or_zero();
                    p + dir.perp() * side * (part[i].z / 2.0 - (size(part[i].z) - extra) / 2.0)
                })
                .collect();
            let segs = part.windows(2).map(|p| Seg { width: size((p[0].z + p[1].z) / 2.0), overhang: 0 }).collect();
            ToolPath { segs, ..ToolPath::new(role, pts, width) }
        };
        if pair {
            // Dos cordones que se tocan en el centro.
            let size = |t: f64| if extra > 0.0 { t / 2.0 + delta } else { (t + delta) / 2.0 };
            out.push(line(1.0, &size, role));
            out.push(line(-1.0, &size, role));
        } else if role == Role::OuterWall {
            // Más fino que esto la boquilla no lo deposita bien: se imprime algo más grueso.
            out.push(line(0.0, &|t| t.max(width * 0.6), role));
        } else {
            let role = if part[0].z < cell * 0.7 { Role::GapFill } else { role };
            out.push(line(0.0, &|t| t + extra, role));
        }
    }
}

/// Tramo del eje medio: (x, y, grosor). Si es cerrado, el primer punto se repite al final.
pub struct Run {
    pub pts: Vec<DVec3>,
    pub closed: bool,
}

struct Edge {
    a: DVec2,
    dir: DVec2,
    len: f64,
    contour: usize,
    start: f64,
}

/// Eje medio de zonas con grosor entre `lo` y `hi`. Para cada punto del borde se busca la mayor
/// circunferencia tangente que cabe dentro; su centro está en el eje. Como los puntos van en
/// orden, los centros también, y basta con quedarse con uno de los dos lados.
pub fn medial(region: &[Poly], lo: f64, hi: f64) -> Vec<Run> {
    const STEP: f64 = 0.25;
    let mut edges: Vec<Edge> = Vec::new();
    for (contour, p) in region.iter().enumerate() {
        let mut start = 0.0;
        for i in 0..p.len() {
            let d = p[(i + 1) % p.len()] - p[i];
            let len = d.length();
            if len > 1e-6 {
                edges.push(Edge { a: p[i], dir: d / len, len, contour, start });
                start += len;
            }
        }
    }
    let cell = hi * 1.3;
    let key = |p: DVec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, e) in edges.iter().enumerate() {
        let n = (e.len / (cell * 0.25)).ceil() as usize;
        for j in 0..=n {
            let list = grid.entry(key(e.a + e.dir * (e.len * j as f64 / n as f64))).or_default();
            if list.last() != Some(&i) {
                list.push(i);
            }
        }
    }
    // Centro y grosor en un punto del borde, si está en el eje y le toca a este lado.
    let ball = |e: &Edge, s: f64| -> Option<DVec3> {
        let (p, n) = (e.a + e.dir * s, e.dir.perp());
        let mut best = (hi / 2.0 + 1e-9, DVec2::ZERO, (0usize, 0.0));
        let (cx, cy) = key(p);
        for x in cx - 1..=cx + 1 {
            for y in cy - 1..=cy + 1 {
                for &i in grid.get(&(x, y)).into_iter().flatten() {
                    let o = &edges[i];
                    let m = o.dir.perp();
                    let d = m.dot(p - o.a);
                    if d > 1e-9 {
                        let r = d / (1.0 - m.dot(n)).max(1e-12);
                        let t = (p + n * r - m * r - o.a).dot(o.dir);
                        if r < best.0 && (0.0..=o.len).contains(&t) {
                            best = (r, o.a + o.dir * t, (o.contour, o.start + t));
                        }
                    }
                    let v = o.a - p;
                    let den = 2.0 * n.dot(v);
                    if den > 1e-9 && v.length_squared() / den < best.0 {
                        best = (v.length_squared() / den, o.a, (o.contour, o.start));
                    }
                }
            }
        }
        let (r, q, owner) = best;
        let facing = p.distance(q) >= 0.85 * 2.0 * r; // si no, es la punta de una esquina
        (r < hi / 2.0 && 2.0 * r >= lo && facing && (e.contour, e.start + s) < owner).then(|| (p + n * r).extend(2.0 * r))
    };
    let mut runs: Vec<Run> = Vec::new();
    for c in 0..region.len() {
        let mut hits: Vec<Option<DVec3>> = Vec::new();
        for e in edges.iter().filter(|e| e.contour == c) {
            let n = (e.len / STEP).ceil() as usize;
            hits.extend((0..n).map(|j| ball(e, e.len * (j as f64 + 0.5) / n as f64)));
        }
        let near = |a: DVec3, b: DVec3| a.truncate().distance(b.truncate()) <= STEP.max(a.z).max(b.z) * 1.5;
        let n = hits.len();
        let broken = (0..n).find(|&i| match (hits[i], hits[(i + 1) % n]) {
            (Some(a), Some(b)) => !near(a, b),
            _ => true,
        });
        let Some(b) = broken else {
            let mut pts: Vec<DVec3> = hits.into_iter().flatten().collect();
            if pts.len() > 3 {
                pts.push(pts[0]);
                runs.push(Run { pts, closed: true });
            }
            continue;
        };
        hits.rotate_left((b + 1) % n);
        let mut cur: Vec<DVec3> = Vec::new();
        for h in hits.into_iter().chain([None]) {
            if h.is_none() || cur.last().is_some_and(|l| !near(*l, h.unwrap())) {
                if cur.len() > 1 {
                    runs.push(Run { pts: std::mem::take(&mut cur), closed: false });
                }
                cur.clear();
            }
            cur.extend(h);
        }
    }
    join(runs)
}

/// Une tramos cuyos extremos casi coinciden.
fn join(mut runs: Vec<Run>) -> Vec<Run> {
    if runs.len() > 400 {
        return runs;
    }
    let mut i = 0;
    'next: while i < runs.len() {
        if !runs[i].closed {
            for j in i + 1..runs.len() {
                if runs[j].closed {
                    continue;
                }
                let ends = |r: &Run| (r.pts[0], r.pts[r.pts.len() - 1]);
                let ((a0, a1), (b0, b1)) = (ends(&runs[i]), ends(&runs[j]));
                let near = |a: DVec3, b: DVec3| a.truncate().distance(b.truncate()) < 0.3;
                let (flip_a, flip_b) = if near(a1, b0) {
                    (false, false)
                } else if near(a1, b1) {
                    (false, true)
                } else if near(a0, b0) {
                    (true, false)
                } else if near(a0, b1) {
                    (true, true)
                } else {
                    continue;
                };
                let mut b = runs.swap_remove(j).pts;
                if flip_a {
                    runs[i].pts.reverse();
                }
                if flip_b {
                    b.reverse();
                }
                runs[i].pts.extend(b);
                let (s, e) = ends(&runs[i]);
                if near(s, e) && runs[i].pts.len() > 8 {
                    runs[i].pts.push(s);
                    runs[i].closed = true;
                }
                continue 'next;
            }
        }
        i += 1;
    }
    runs
}

/// Douglas-Peucker sobre (x, y, grosor).
fn thin_out(p: &[DVec3]) -> Vec<DVec3> {
    let mut keep = vec![false; p.len()];
    keep[0] = true;
    keep[p.len() - 1] = true;
    let mut stack = vec![(0, p.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let d = p[b] - p[a];
        let far = (a + 1..b)
            .map(|i| {
                let t = if d.length_squared() > 1e-12 { ((p[i] - p[a]).dot(d) / d.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
                (i, p[i].distance(p[a] + d * t))
            })
            .max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, dist)) = far {
            if dist > 0.012 {
                keep[i] = true;
                stack.extend([(a, i), (i, b)]);
            }
        }
    }
    p.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}
