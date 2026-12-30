//! Pintura por capas, reparto de filamentos y torre de purga.

use super::{poly::*, Layer, Role, ToolPath};
use crate::{gcode::bead_area, profile::Settings, Result};
use glam::{DVec2, DVec3};
use rayon::prelude::*;

pub type Tri = [DVec3; 3];
pub type Line = (DVec2, DVec2);

/// Cortes de unos triángulos a cada altura: estado, segmento y dirección hacia dentro.
pub fn cuts(facets: &[(u8, Tri)], mids: &[f64]) -> Vec<Vec<(u8, Line, DVec2)>> {
    let mut out = vec![vec![]; mids.len()];
    for (state, t) in facets {
        let (lo, hi) = (t[0].z.min(t[1].z).min(t[2].z), t[0].z.max(t[1].z).max(t[2].z));
        let inward = -(t[1] - t[0]).cross(t[2] - t[0]).truncate().normalize_or_zero();
        let from = mids.partition_point(|z| *z < lo);
        for (list, z) in out.iter_mut().zip(mids).skip(from).take_while(|x| *x.1 < hi) {
            let mut p = Vec::with_capacity(2);
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                if (a.z > *z) != (b.z > *z) {
                    p.push(a.lerp(b, (z - a.z) / (b.z - a.z)).truncate());
                }
            }
            if let [a, b] = p[..] {
                if a.distance_squared(b) > 1e-10 {
                    list.push((*state, (a, b), inward));
                }
            }
        }
    }
    out
}

/// Huella en cada capa de la parte de los triángulos entre dos alturas.
fn shadow<'a>(facets: impl Iterator<Item = &'a Tri>, spans: &[(f64, f64)]) -> Vec<Vec<Poly>> {
    let mut out: Vec<Vec<Poly>> = vec![vec![]; spans.len()];
    for t in facets {
        let (lo, hi) = (t[0].z.min(t[1].z).min(t[2].z), t[0].z.max(t[1].z).max(t[2].z));
        let from = spans.partition_point(|s| s.1 < lo);
        for (list, s) in out.iter_mut().zip(spans).skip(from).take_while(|x| x.1.0 <= hi) {
            let mut p: Vec<DVec3> = t.to_vec();
            for (z, up) in [(s.0, true), (s.1, false)] {
                let inside = |v: &DVec3| if up { v.z >= z } else { v.z <= z };
                let mut next = Vec::with_capacity(6);
                for k in 0..p.len() {
                    let (a, b) = (p[k], p[(k + 1) % p.len()]);
                    if inside(&a) {
                        next.push(a);
                    }
                    if inside(&a) != inside(&b) {
                        next.push(a.lerp(b, (z - a.z) / (b.z - a.z)));
                    }
                }
                p = next;
            }
            let mut flat: Poly = p.iter().map(|v| v.truncate()).collect();
            if flat.len() >= 3 && area(&flat).abs() > 1e-6 {
                if area(&flat) < 0.0 {
                    flat.reverse();
                }
                list.push(flat);
            }
        }
    }
    out.par_iter().map(|p| if p.is_empty() { vec![] } else { offset(&union(p), 0.02) }).collect()
}

/// Huella de las caras pintadas para soporte, por capas.
pub fn under(facets: &[(u8, Tri)], state: u8, mids: &[f64]) -> Vec<Vec<Poly>> {
    let spans: Vec<(f64, f64)> = (0..mids.len()).map(|i| (if i == 0 { 0.0 } else { mids[i - 1] }, mids[i])).collect();
    shadow(facets.iter().filter(|f| f.0 == state).map(|f| &f.1).filter(|t| (t[1] - t[0]).cross(t[2] - t[0]).z < 0.0), &spans)
}

/// Radio del mayor círculo que toca el contorno en `p`, avanza en la dirección `u` y no lo cruza.
/// Es la distancia al eje medio: hasta ahí llega el color de ese punto.
fn reach(p: DVec2, u: DVec2, contour: &[(DVec2, DVec2)], max: f64) -> f64 {
    let mut best = max;
    for &(a, b) in contour {
        let d = b - a;
        let len = d.length();
        if len < 1e-9 {
            continue;
        }
        let (dir, m) = (d / len, d.perp() / len);
        let cos = u.dot(m);
        if cos < 0.95 {
            let t = ((p - a).dot(m) / (1.0 - cos)).max(0.0);
            if t < best {
                let s = (p + (u - m) * t - a).dot(dir);
                if (-1e-3..=len + 1e-3).contains(&s) {
                    best = t;
                }
            }
        }
        let v = a - p;
        let (c, l) = (u.dot(v), v.length());
        // Los vértices pegados al propio segmento son ruido de la simplificación.
        if c > if l < 0.5 { 0.1 * l + 1e-9 } else { 1e-6 } {
            best = best.min(l * l / (2.0 * c));
        }
    }
    best
}

/// Zonas de cada filamento pintado, capa a capa. `shells` son las capas macizas arriba y abajo.
pub fn color_zones(slices: &[Vec<Poly>], facets: &[(u8, Tri)], mids: &[f64], shells: [usize; 2], depth: f64, w: f64) -> Vec<(u8, Vec<Vec<Poly>>)> {
    let mut states: Vec<u8> = facets.iter().map(|f| f.0).collect();
    states.sort_unstable();
    states.dedup();
    let n = slices.len();
    let walls = cuts(facets, mids);
    let max = if depth > 0.0 { depth } else { 1e4 };
    let side: Vec<Vec<(u8, Poly)>> = walls
        .par_iter()
        .zip(slices)
        .map(|(segs, slice)| {
            if segs.is_empty() || slice.is_empty() {
                return vec![];
            }
            let contour: Vec<(DVec2, DVec2)> = edges(slice).collect();
            // En los vértices entrantes el color se abre en abanico.
            let reflex: Vec<DVec2> = slice.iter().flat_map(|p| {
                let n = p.len();
                (0..n).filter(move |&i| (p[i] - p[(i + n - 1) % n]).normalize_or_zero().perp_dot((p[(i + 1) % n] - p[i]).normalize_or_zero()) < -0.15).map(move |i| p[i])
            }).collect();
            let mut out = Vec::new();
            let mut push = |s: u8, mut q: Poly| {
                let a = area(&q);
                if a.abs() > 1e-7 {
                    if a < 0.0 {
                        q.reverse();
                    }
                    out.push((s, q));
                }
            };
            for (s, (a, b), u) in segs {
                if *u == DVec2::ZERO {
                    continue;
                }
                let steps = (a.distance(*b) / 0.4).ceil().max(1.0) as usize;
                let mut last: Option<(DVec2, f64)> = None;
                for k in 0..=steps {
                    let p = a.lerp(*b, k as f64 / steps as f64);
                    let t = reach(p, *u, &contour, max);
                    if let Some((q, r)) = last {
                        push(*s, vec![q, p, p + *u * t, q + *u * r]);
                    }
                    last = Some((p, t));
                }
                for p in [a, b] {
                    if reflex.iter().any(|r| r.distance_squared(*p) < 4e-4) {
                        let rays: Vec<DVec2> = (-4..=4).map(|k| DVec2::from_angle(k as f64 * 0.35).rotate(*u)).map(|d| *p + d * reach(*p, d, &contour, max)).collect();
                        rays.windows(2).for_each(|r| push(*s, vec![*p, r[0], r[1]]));
                    }
                }
            }
            out
        })
        .collect();
    let up_spans: Vec<(f64, f64)> = (0..n).map(|i| (mids[i], mids.get(i + 1).copied().unwrap_or(f64::MAX))).collect();
    let down_spans: Vec<(f64, f64)> = (0..n).map(|i| (if i == 0 { f64::MIN } else { mids[i - 1] }, mids[i])).collect();
    states
        .into_iter()
        .map(|s| {
            let of = |up: bool| facets.iter().filter(move |f| f.0 == s && ((f.1[1] - f.1[0]).cross(f.1[2] - f.1[0]).z > 0.0) == up).map(|f| &f.1);
            let (top, bottom) = (shadow(of(true), &up_spans), shadow(of(false), &down_spans));
            let zones = (0..n)
                .into_par_iter()
                .map(|i| {
                    let mut all: Vec<Poly> = side[i].iter().filter(|q| q.0 == s).map(|q| q.1.clone()).collect();
                    all.extend(top[i..n.min(i + shells[0].max(1))].iter().flatten().cloned());
                    all.extend(bottom[(i + 1).saturating_sub(shells[1].max(1))..=i].iter().flatten().cloned());
                    if all.is_empty() {
                        return vec![];
                    }
                    // Cierra las rendijas entre trozos y descarta lo que no cabe en una línea.
                    let z = offset(&offset(&union(&all), 0.05), -0.05);
                    intersect(&open(&z, w * 0.25), &slices[i])
                })
                .collect();
            (s, zones)
        })
        .collect()
}

/// Volumen de plástico para limpiar la boquilla de un color a otro, según la diferencia entre ambos (procedencia: NOTICE.md).
pub fn flush_volume(from: &str, to: &str) -> f64 {
    let rgb = |s: &str| -> [f64; 3] {
        let h = s.trim_start_matches('#');
        [0, 2, 4].map(|i| h.get(i..i + 2).and_then(|x| u8::from_str_radix(x, 16).ok()).unwrap_or(255) as f64 / 255.0)
    };
    let hsv = |[r, g, b]: [f64; 3]| {
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let d = max - min;
        let h = if d == 0.0 { 0.0 } else if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
        (h * 60f64.to_radians(), if max > 0.0 { d / max } else { 0.0 }, max)
    };
    let light = |[r, g, b]: [f64; 3]| r * 0.3 + g * 0.59 + b * 0.11;
    let (a, b) = (rgb(from), rgb(to));
    let ((h1, s1, v1), (h2, s2, v2)) = (hsv(a), hsv(b));
    let mut hs = (DVec2::from_angle(h1) * s1 * v1).distance(DVec2::from_angle(h2) * s2 * v2).min(1.2);
    let (l1, l2) = (light(a), light(b));
    let lum = if l2 >= l1 {
        (l2 - l1).powf(0.7) * 560.0
    } else {
        hs = hs.min(0.67 * v2 + 0.33 * v1);
        (l1 - l2) * 80.0
    };
    let hs = hs * 230.0;
    // Tercer lado de un triángulo con 120° entre los otros dos.
    (hs * hs + lum * lum + hs * lum).sqrt().max(60.0)
}

fn volume(p: &ToolPath) -> f64 {
    p.pts.windows(2).enumerate().map(|(k, w)| w[0].distance(w[1]) * p.section(k)).sum()
}

/// Agrupa cada capa por filamento con los menos cambios posibles y añade la torre de purga.
pub fn arrange(layers: &mut [Layer], s: &Settings, warnings: &mut Vec<String>) -> Result<()> {
    if !s.printer.multi_material {
        layers.iter_mut().flat_map(|l| &mut l.paths).for_each(|p| p.tool = 1);
        return Ok(());
    }
    let q = &s.process;
    let purge = |a: u8, b: u8| s.purge_volume(a, b);
    let mut now = layers.iter().flat_map(|l| &l.paths).map(|p| p.tool).find(|t| *t > 0).unwrap_or(1);
    let mut changes: Vec<Vec<(u8, f64)>> = Vec::with_capacity(layers.len());
    let mut starts = Vec::with_capacity(layers.len());
    for i in 0..layers.len() {
        // Acabar con un filamento que siga en la capa siguiente ahorra un cambio.
        let next: Vec<u8> = layers.get(i + 1).map(|l| l.paths.iter().map(|p| p.tool).collect()).unwrap_or_default();
        let l = &mut layers[i];
        let mut left: Vec<u8> = l.paths.iter().map(|p| p.tool).filter(|t| *t > 0).collect();
        left.sort_unstable();
        left.dedup();
        let mut order = Vec::new();
        let mut cur = now;
        while !left.is_empty() {
            let i = left.iter().position(|t| *t == cur).unwrap_or_else(|| {
                let key = |k: &usize| (next.contains(&left[*k]), purge(cur, left[*k]));
                (0..left.len()).min_by(|a, b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(0)
            });
            cur = left.swap_remove(i);
            order.push(cur);
        }
        if order.is_empty() {
            order.push(now);
        }
        let mut paths = std::mem::take(&mut l.paths);
        // Lo que admite cualquier filamento usa el primero de la capa.
        paths.iter_mut().filter(|p| p.tool == 0).for_each(|p| p.tool = order[0]);
        let mut list = Vec::new();
        let mut prev = now;
        for (k, &t) in order.iter().enumerate() {
            if t != prev {
                let mut need = purge(prev, t);
                if q.flush_into_infill && k > 0 {
                    // El relleno de otros filamentos absorbe parte de la purga. La torre conserva un mínimo.
                    let later = &order[k + 1..];
                    for p in paths.iter_mut().filter(|p| p.role == Role::Sparse && later.contains(&p.tool)) {
                        if need <= 15.0 {
                            break;
                        }
                        need -= volume(p).min(need - 15.0);
                        (p.tool, p.flush) = (t, true);
                    }
                }
                list.push((t, need));
            }
            prev = t;
        }
        let mut done = Vec::with_capacity(paths.len());
        for &t in &order {
            for flush in [true, false] {
                let (mine, rest): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| p.tool == t && p.flush == flush);
                done.extend(mine);
                paths = rest;
            }
        }
        l.paths = done;
        now = prev;
        starts.push(order[0]);
        changes.push(list);
    }
    let Some(last) = changes.iter().rposition(|c| !c.is_empty()) else { return Ok(()) };
    if !q.prime_tower {
        if s.printer.single_nozzle {
            warnings.push("Hay cambios de filamento sin torre de purga: los colores se mezclarán si la impresora no purga por su cuenta.".into());
        }
        return Ok(());
    }
    tower(layers, &changes[..=last], &starts, s)
}

/// Torre rectangular: cada cambio llena unas filas; el resto lleva un relleno ligero.
fn tower(layers: &mut [Layer], changes: &[Vec<(u8, f64)>], starts: &[u8], s: &Settings) -> Result<()> {
    let q = &s.process;
    let (width, bead) = (q.prime_tower_width, q.line_width);
    let row = width - 2.0 * bead;
    let mut z = 0.0;
    // Altura, separación entre filas y número de filas de cada cambio.
    let mut plan: Vec<(f64, f64, Vec<(u8, usize)>)> = Vec::new();
    for (l, list) in layers.iter().zip(changes) {
        let h = l.z - z;
        z = l.z;
        if h < 0.04 - 1e-6 || h > s.printer.nozzle_diameter + 1e-6 {
            return Err("La torre de purga necesita que todos los objetos de la cama tengan las mismas alturas de capa. Iguálalas o desactiva la torre.".into());
        }
        let step = bead - h * (1.0 - std::f64::consts::FRAC_PI_4);
        plan.push((h, step, list.iter().map(|(t, v)| (*t, (v / bead_area(bead, h) / row).ceil().max(1.0) as usize)).collect()));
    }
    let depth = plan.iter().map(|(_, step, l)| l.iter().map(|x| x.1).sum::<usize>() as f64 * step).fold(8.0, f64::max) + 2.0 * bead;
    let margin = q.prime_tower_brim + 1.0;
    let size = DVec2::new(width, depth);
    let bed = DVec2::new(s.printer.bed_x, s.printer.bed_y);
    let at = place(layers, size, margin, bed, (q.prime_tower_x >= 0.0 && q.prime_tower_y >= 0.0).then(|| DVec2::new(q.prime_tower_x, q.prime_tower_y)))?;
    let path = |role, pts: Vec<DVec2>, h: f64, tool| ToolPath { height: h, tool, ..ToolPath::new(role, pts, bead) };
    for (i, ((l, (h, step, blocks)), &first)) in layers.iter_mut().zip(&plan).zip(starts).enumerate() {
        let rect = |d: f64| -> Poly {
            let (a, b) = (at - d, at + size + d);
            vec![a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y), a]
        };
        let line = |x0: f64, x1: f64, y0: f64, y1: f64| vec![at + DVec2::new(x0, y0), at + DVec2::new(x1, y1)];
        // Si el primer filamento es nuevo en esta capa, la torre empieza con él ya purgando.
        let mut own: Vec<ToolPath> = Vec::new();
        if i == 0 {
            let loops = (q.prime_tower_brim / step).round() as usize;
            own.extend((1..=loops).rev().map(|k| path(Role::PrimeTower, rect(k as f64 * step - bead / 2.0), *h, first)));
        }
        own.push(path(Role::PrimeTower, rect(-bead / 2.0), *h, first));
        let mut y = bead + step / 2.0;
        let mut purges: Vec<(u8, Vec<ToolPath>)> = Vec::new();
        for (tool, rows) in blocks {
            let mut pts = Vec::with_capacity(rows * 2);
            for k in 0..*rows {
                let (a, b) = if k % 2 == 0 { (bead, width - bead) } else { (width - bead, bead) };
                pts.extend(line(a, b, y, y));
                y += step;
            }
            purges.push((*tool, vec![path(Role::PrimeTower, pts, *h, *tool)]));
        }
        // El resto: macizo en la primera capa y ligero después, en perpendicular a las filas.
        let (from, to) = (y, depth - bead);
        if to - from > step * 0.5 {
            let gap = if i == 0 { *step } else { 3.0 };
            let n = ((width - 2.0 * bead) / gap).floor().max(1.0) as usize;
            let mut pts = Vec::with_capacity(n * 2 + 2);
            for k in 0..=n {
                let x = bead + (width - 2.0 * bead) * k as f64 / n as f64;
                let (a, b) = if k % 2 == 0 { (from, to) } else { (to, from) };
                pts.extend(line(x, x, a, b));
            }
            own.push(path(Role::PrimeTower, pts, *h, first));
        }
        let mut out = Vec::with_capacity(l.paths.len() + own.len() + purges.len());
        let mut purges = purges.into_iter().peekable();
        let mut own = Some(own);
        let mut tool = 0;
        for p in std::mem::take(&mut l.paths) {
            if p.tool != tool {
                tool = p.tool;
                if let Some((_, list)) = purges.next_if(|x| x.0 == tool) {
                    out.extend(list);
                }
                out.extend(own.take().into_iter().flatten());
            }
            out.push(p);
        }
        out.extend(own.take().into_iter().flatten());
        l.paths = out;
    }
    Ok(())
}

/// Esquina de la torre: la pedida, si está libre, o el hueco libre más cercano al fondo derecho.
fn place(layers: &[Layer], size: DVec2, margin: f64, bed: DVec2, wanted: Option<DVec2>) -> Result<DVec2> {
    const CELL: f64 = 2.0;
    let (nx, ny) = ((bed.x / CELL).ceil() as usize + 1, (bed.y / CELL).ceil() as usize + 1);
    let mut used = vec![0u32; (nx + 1) * (ny + 1)];
    for w in layers.iter().flat_map(|l| &l.paths).filter(|p| p.role != Role::Skirt).flat_map(|p| p.pts.windows(2)) {
        let n = (w[0].distance(w[1]) / CELL).ceil().max(1.0) as usize;
        for k in 0..=n {
            let p = w[0].lerp(w[1], k as f64 / n as f64) / CELL;
            used[(p.y.max(0.0) as usize).min(ny - 1) * (nx + 1) + (p.x.max(0.0) as usize).min(nx - 1)] = 1;
        }
    }
    // Tabla de áreas sumadas: consultar un rectángulo cuesta lo mismo sea cual sea su tamaño.
    let mut sum = vec![0u32; (nx + 1) * (ny + 1)];
    for y in 0..ny {
        for x in 0..nx {
            sum[(y + 1) * (nx + 1) + x + 1] = used[y * (nx + 1) + x] + sum[y * (nx + 1) + x + 1] + sum[(y + 1) * (nx + 1) + x] - sum[y * (nx + 1) + x];
        }
    }
    let free = |p: DVec2| {
        let (a, b) = (p - margin, p + size + margin);
        if a.min_element() < 0.0 || b.x > bed.x || b.y > bed.y {
            return false;
        }
        let (x0, y0) = ((a.x / CELL) as usize, (a.y / CELL) as usize);
        let (x1, y1) = (((b.x / CELL) as usize + 1).min(nx), ((b.y / CELL) as usize + 1).min(ny));
        let at = |x: usize, y: usize| sum[y * (nx + 1) + x] as i64;
        at(x1, y1) - at(x0, y1) - at(x1, y0) + at(x0, y0) == 0
    };
    if let Some(p) = wanted {
        return if free(p) { Ok(p) } else { Err("La torre de purga no cabe donde la has puesto: choca con una pieza o se sale de la cama.".into()) };
    }
    let corner = bed - size - margin;
    let mut best: Option<(f64, DVec2)> = None;
    let steps = |v: f64| (0..=(v.max(0.0) / CELL) as usize).map(|k| k as f64 * CELL);
    for y in steps(corner.y - margin) {
        for x in steps(corner.x - margin) {
            let p = corner - DVec2::new(x, y);
            let d = DVec2::new(x, y).length();
            if best.is_none_or(|b| d < b.0) && free(p) {
                best = Some((d, p));
            }
        }
    }
    best.map(|b| b.1).ok_or_else(|| format!("No queda sitio en la cama para la torre de purga ({:.0} × {:.0} mm). Mueve piezas a otra cama, cambia su ancho o desactívala.", size.x, size.y))
}

/// Contorno rugoso: puntos a distancias irregulares, desplazados al azar pero siempre igual.
/// `on` limita el efecto a una zona.
pub fn roughen(pts: &[DVec2], thickness: f64, step: f64, seed: u64, on: impl Fn(DVec2) -> bool) -> Vec<DVec2> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let closed = pts.len() > 2 && pts[0] == pts[pts.len() - 1];
    let mut out: Vec<DVec2> = Vec::new();
    let mut left = step * random();
    for w in pts.windows(2) {
        let len = w[0].distance(w[1]);
        if len < 1e-9 {
            continue;
        }
        let (dir, side) = ((w[1] - w[0]) / len, (w[1] - w[0]).perp() / len);
        if !on(w[0]) || out.is_empty() {
            out.push(w[0]);
        }
        let mut at = left;
        while at < len {
            let p = w[0] + dir * at;
            if on(p) {
                out.push(p + side * (random() * 2.0 - 1.0) * thickness);
            }
            at += step * (0.75 + random() * 0.5);
        }
        left = at - len;
    }
    match out.first() {
        Some(first) if closed => out.push(*first),
        _ => out.push(pts[pts.len() - 1]),
    }
    if out.len() < 4 && closed { pts.to_vec() } else { out }
}

/// ¿Está el punto a menos de `d` de alguna línea?
pub fn near(lines: &[Line], p: DVec2, d: f64) -> bool {
    lines.iter().any(|(a, b)| {
        let v = *b - *a;
        let t = ((p - *a).dot(v) / v.length_squared().max(1e-18)).clamp(0.0, 1.0);
        p.distance_squared(*a + v * t) < d * d
    })
}
