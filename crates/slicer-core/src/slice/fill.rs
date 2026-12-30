//! Patrones de relleno y recorte de líneas.

use super::poly::{self, Poly};
use crate::profile::InfillPattern;
use glam::DVec2;
use std::{collections::HashMap, f64::consts::PI};

/// Líneas centrales del relleno disperso. `step` es la separación media entre líneas.
pub fn sparse(area: &[Poly], pattern: InfillPattern, step: f64, angle: f64, layer: usize, z: f64) -> Vec<Vec<Poly>> {
    let straight = |dirs: &[(f64, f64, f64)]| -> Vec<Vec<Poly>> {
        dirs.iter().map(|&(a, s, phase)| scanlines(area, a, s, phase).into_iter().map(|l| l.to_vec()).collect()).collect()
    };
    let turn = if layer % 2 == 0 { 0.0 } else { PI / 2.0 };
    let third = PI / 3.0;
    match pattern {
        InfillPattern::Rectilinear => straight(&[(angle + turn, step, 0.0)]),
        InfillPattern::AlignedRectilinear => straight(&[(angle, step, 0.0)]),
        InfillPattern::Grid => straight(&[(angle, step * 2.0, 0.0), (angle + PI / 2.0, step * 2.0, 0.0)]),
        InfillPattern::Triangles => straight(&[0, 1, 2].map(|k| (angle + k as f64 * third, step * 3.0, 0.0))),
        // Con un haz desplazado media separación las líneas se cruzan de dos en dos.
        InfillPattern::TriHexagon => straight(&[0, 1, 2].map(|k| (angle + k as f64 * third, step * 3.0, if k == 1 { step * 1.5 } else { 0.0 }))),
        // Los tres haces se desplazan con la altura: forman cubos apoyados en un vértice.
        InfillPattern::Cubic => {
            let d = z * 0.5f64.sqrt();
            straight(&[(0, d), (1, -d), (2, d)].map(|(k, d)| (angle + k as f64 * third, step * 3.0, d.rem_euclid(step * 3.0))))
        }
        InfillPattern::Gyroid => vec![clip(gyroid(area, step, z), area)],
        InfillPattern::TpmsD => vec![clip(tpms_d(area, step, z), area)],
        InfillPattern::Honeycomb => vec![clip(honeycomb(area, step), area)],
        InfillPattern::Hilbert => vec![clip(vec![hilbert(area, step)], area)],
        InfillPattern::Concentric => vec![concentric(area, step)],
    }
}

/// Anillos paralelos al contorno, cerrados.
pub fn concentric(area: &[Poly], step: f64) -> Vec<Poly> {
    let mut out: Vec<Poly> = Vec::new();
    let mut ring = poly::offset(area, -step / 2.0);
    while !ring.is_empty() && out.len() < 100_000 {
        let next = poly::offset(&ring, -step);
        out.extend(ring.into_iter().map(|mut p| {
            p.push(p[0]);
            p
        }));
        ring = next;
    }
    out
}

fn bounds(area: &[Poly]) -> (DVec2, DVec2) {
    area.iter().flatten().fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)))
}

/// Líneas paralelas recortadas al polígono, en zigzag.
pub fn scanlines(ps: &[Poly], angle: f64, spacing: f64, phase: f64) -> Vec<[DVec2; 2]> {
    let rot = DVec2::from_angle(-angle);
    let back = DVec2::from_angle(angle);
    let segs: Vec<(DVec2, DVec2)> = poly::edges(ps).map(|(a, b)| (rot.rotate(a), rot.rotate(b))).collect();
    let (lo, hi) = segs.iter().fold((f64::MAX, f64::MIN), |(l, h), (a, _)| (l.min(a.y), h.max(a.y)));
    if lo > hi {
        return vec![];
    }
    // Rejilla global: las líneas de capas sucesivas caen unas sobre otras.
    let first = ((lo - phase) / spacing).ceil() as i64;
    let last = ((hi - phase) / spacing).floor() as i64;
    let mut rows: Vec<Vec<f64>> = vec![vec![]; (last - first + 1).max(0) as usize];
    for (a, b) in segs {
        let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
        if y0 == y1 {
            continue;
        }
        let i0 = (((y0 - phase) / spacing).ceil() as i64).max(first);
        let i1 = (((y1 - phase) / spacing).floor() as i64).min(last);
        for i in i0..=i1 {
            let y = phase + i as f64 * spacing;
            if y >= y0 && y < y1 {
                rows[(i - first) as usize].push(a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y));
            }
        }
    }
    let mut out = Vec::new();
    for (i, xs) in rows.iter_mut().enumerate() {
        let y = phase + (first + i as i64) as f64 * spacing;
        xs.sort_by(f64::total_cmp);
        let mut row: Vec<[DVec2; 2]> = xs
            .chunks_exact(2)
            .filter(|c| c[1] - c[0] > 0.1)
            .map(|c| [back.rotate(DVec2::new(c[0], y)), back.rotate(DVec2::new(c[1], y))])
            .collect();
        if i % 2 == 1 {
            row.reverse();
            row.iter_mut().for_each(|s| s.swap(0, 1));
        }
        out.append(&mut row);
    }
    out
}

/// Corte del giroide sin x·cos y + sin y·cos z + sin z·cos x = 0 a la altura `z`, despejado de
/// forma exacta: ondas a lo largo de X o de Y según la altura.
fn gyroid(area: &[Poly], step: f64, z: f64) -> Vec<Poly> {
    use std::f64::consts::TAU;
    let (lo, hi) = bounds(area);
    // Hay dos ondas por periodo y cada una mide de media un 19 % más que una recta.
    let k = TAU / (2.38 * step);
    let (sz, cz) = (z * k).sin_cos();
    let along_x = cz.abs() >= sz.abs();
    let swap = |p: DVec2| if along_x { p } else { DVec2::new(p.y, p.x) };
    let (lo, hi) = (swap(lo) * k, swap(hi) * k);
    let n = (((hi.x - lo.x) / (TAU / 24.0)).ceil() as usize).max(1);
    let wave = |t: f64, second: bool| {
        let (s, c) = t.sin_cos();
        // R·sin(u + φ) = d
        let (phi, d) = if along_x {
            ((s / cz).atan() + if cz < 0.0 { PI } else { 0.0 }, -sz * c / s.hypot(cz))
        } else {
            (sz.signum() * PI / 2.0 - (c / sz).atan(), -s * cz / c.hypot(sz))
        };
        let a = d.clamp(-1.0, 1.0).asin();
        (if second { PI - a } else { a }) - phi
    };
    let mut out = Vec::new();
    for i in (lo.y / TAU).floor() as i64 - 2..=(hi.y / TAU).ceil() as i64 + 2 {
        for second in [false, true] {
            let line: Poly = (0..=n)
                .map(|j| {
                    let t = lo.x + (hi.x - lo.x) * j as f64 / n as f64;
                    swap(DVec2::new(t, wave(t, second) + i as f64 * TAU) / k)
                })
                .collect();
            out.push(line);
        }
    }
    out
}

/// Corte de la superficie D de Schwarz: tan y = cot z / tan x, despejado con el ángulo continuo.
fn tpms_d(area: &[Poly], step: f64, z: f64) -> Vec<Poly> {
    // Longitud media por unidad de área con período 2π, integrada numéricamente: 0,4843.
    let k = 1.0 / (0.4843 * step);
    let (lo, hi) = bounds(area);
    let (lo, hi) = (lo * k, hi * k);
    let (sz, cz) = (z * k).sin_cos();
    let n = (((hi.x - lo.x) / (PI / 16.0)).ceil() as usize).max(1);
    let mut wave = Vec::with_capacity(n + 1);
    let mut last: Option<f64> = None;
    for j in 0..=n {
        let x = lo.x + (hi.x - lo.x) * j as f64 / n as f64;
        let y = (cz * x.cos()).atan2(sz * x.sin());
        let y = last.map_or(y, |l| l + (y - l + PI).rem_euclid(2.0 * PI) - PI);
        last = Some(y);
        wave.push(DVec2::new(x, y));
    }
    // Las ramas se repiten cada π; el número de la primera no depende de dónde empiece la zona.
    let (min, max) = wave.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
    let range = ((lo.y - max) / PI).floor() as i64..=((hi.y - min) / PI).ceil() as i64;
    range.map(|i| wave.iter().map(|p| DVec2::new(p.x, p.y + i as f64 * PI) / k).collect()).collect()
}

/// Hexágonos: cada línea recorre medio panal y comparte las paredes rectas con la vecina.
fn honeycomb(area: &[Poly], step: f64) -> Vec<Poly> {
    let a = 8.0 * step / (3.0 * 3f64.sqrt());
    let half = a * 3f64.sqrt() / 2.0;
    // Las paredes compartidas se imprimen una al lado de la otra, sin pisarse.
    let shift = (step * 0.08).min(0.2);
    let (lo, hi) = bounds(area);
    let mut out = Vec::new();
    for i in (lo.x / half).floor() as i64 - 1..=(hi.x / half).ceil() as i64 {
        let x = i as f64 * half;
        let mut line = Vec::new();
        for j in (lo.y / (1.5 * a)).floor() as i64 - 1..=(hi.y / (1.5 * a)).ceil() as i64 {
            let y = j as f64 * 1.5 * a;
            let right = (i + j).rem_euclid(2) == 1;
            let x = if right { x + half - shift } else { x + shift };
            line.push(DVec2::new(x, y));
            line.push(DVec2::new(x, y + a));
        }
        out.push(line);
    }
    out
}

/// Curva de Hilbert desde el origen de la placa, para que no cambie de una capa a otra.
fn hilbert(area: &[Poly], step: f64) -> Poly {
    let (_, hi) = bounds(area);
    let side = ((hi.max_element() / step).ceil().max(1.0) as u32 + 1).next_power_of_two().min(1024);
    (0..side * side)
        .map(|d| {
            let (mut x, mut y, mut t, mut s) = (0u32, 0u32, d, 1u32);
            while s < side {
                let rx = 1 & (t / 2);
                let ry = 1 & (t ^ rx);
                if ry == 0 {
                    if rx == 1 {
                        (x, y) = (s - 1 - x, s - 1 - y);
                    }
                    (x, y) = (y, x);
                }
                x += s * rx;
                y += s * ry;
                t /= 4;
                s *= 2;
            }
            DVec2::new(x as f64, y as f64) * step
        })
        .collect()
}

/// Aristas ordenadas por franjas horizontales, para cortar líneas y situar puntos deprisa.
pub struct Edges(HashMap<i64, Vec<(DVec2, DVec2)>>);

impl Edges {
    fn row(y: f64) -> i64 {
        (y / 2.0).floor() as i64
    }

    pub fn new(area: &[Poly]) -> Self {
        let mut rows: HashMap<i64, Vec<(DVec2, DVec2)>> = HashMap::new();
        for (a, b) in poly::edges(area) {
            for r in Self::row(a.y.min(b.y))..=Self::row(a.y.max(b.y)) {
                rows.entry(r).or_default().push((a, b));
            }
        }
        Edges(rows)
    }

    pub fn contains(&self, q: DVec2) -> bool {
        let mut inside = false;
        for (a, b) in self.0.get(&Self::row(q.y)).into_iter().flatten() {
            if (a.y > q.y) != (b.y > q.y) && q.x < (b.x - a.x) * (q.y - a.y) / (b.y - a.y) + a.x {
                inside = !inside;
            }
        }
        inside
    }

    /// Posiciones (0 a 1) en las que el segmento cruza el contorno.
    pub fn hits(&self, a: DVec2, b: DVec2, out: &mut Vec<f64>) {
        let d = b - a;
        for r in Self::row(a.y.min(b.y))..=Self::row(a.y.max(b.y)) {
            for (p, q) in self.0.get(&r).into_iter().flatten() {
                let e = *q - *p;
                let den = d.perp_dot(e);
                if den == 0.0 {
                    continue;
                }
                let (t, u) = ((*p - a).perp_dot(e) / den, (*p - a).perp_dot(d) / den);
                // Cada cruce se cuenta solo en su franja: una arista puede estar en varias.
                if (0.0..1.0).contains(&t) && (0.0..1.0).contains(&u) && Self::row(a.y + d.y * t) == r {
                    out.push(t);
                }
            }
        }
    }
}

/// Recorta líneas abiertas al polígono.
pub fn clip(lines: Vec<Poly>, area: &[Poly]) -> Vec<Poly> {
    let edges = Edges::new(area);
    let mut out = Vec::new();
    let mut hits = Vec::new();
    for l in lines {
        let mut cur: Poly = vec![];
        let mut inside = false;
        for (k, w) in l.windows(2).enumerate() {
            hits.clear();
            edges.hits(w[0], w[1], &mut hits);
            // Tras cada cruce se comprueba el punto medio: contar cruces falla si una línea
            // empieza justo en el borde o pasa por un vértice.
            let check = k == 0 || !hits.is_empty();
            hits.push(1.0);
            hits.sort_by(f64::total_cmp);
            let mut from = 0.0;
            for &t in &hits {
                if check && t > from {
                    inside = edges.contains(w[0].lerp(w[1], (from + t) / 2.0));
                }
                if inside && t > from {
                    if cur.is_empty() {
                        cur.push(w[0].lerp(w[1], from));
                    }
                    cur.push(if t == 1.0 { w[1] } else { w[0].lerp(w[1], t) });
                } else if !inside && !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                from = t;
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    out.retain(|p| p.len() > 1 && p.windows(2).map(|w| w[0].distance(w[1])).sum::<f64>() > 0.3);
    out
}

/// Dirección en la que más líneas del puente se apoyan por los dos extremos; a igualdad, la de
/// vanos más cortos. `area` ya incluye el solape con la capa inferior.
pub fn bridge_angle(area: &[Poly], lower: &[Poly]) -> f64 {
    let ground = Edges::new(lower);
    let score = |angle: f64| {
        let along = DVec2::from_angle(angle) * 0.3;
        let (mut held, mut total, mut longest) = (0.0, 0.0, 0.0f64);
        for l in scanlines(area, angle, 0.8, 0.4) {
            let len = l[0].distance(l[1]);
            let inward = along * (l[1] - l[0]).dot(along).signum();
            total += len;
            longest = longest.max(len);
            if ground.contains(l[0] + inward) && ground.contains(l[1] - inward) {
                held += len;
            }
        }
        if total > 0.0 { held / total - longest * 1e-3 } else { f64::MIN }
    };
    (0..36).map(|k| k as f64 * PI / 36.0).map(|a| (a, score(a))).max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.total_cmp(&a.0))).unwrap().0
}
