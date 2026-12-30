//! Detección de relieve: encuentra las líneas que sobresalen (o se hunden) en una superficie.
//!
//! Para cada cara se mira un anillo a su alrededor. Es relieve si la superficie queda más baja en
//! dos lados opuestos: así no cuentan ni los cantos de una caja ni el borde de un escalón ancho.

use crate::{mesh::Mesh, Result};
use glam::DVec3;
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Spec {
    /// Ancho de las líneas, en mm. Sin él se deduce del tamaño de la pieza.
    pub width: Option<f64>,
    /// De 0 (solo lo muy marcado) a 100 (todo lo que asome).
    pub sensitivity: f64,
    /// Busca surcos en vez de líneas que sobresalen.
    pub sunken: bool,
}

impl Default for Spec {
    fn default() -> Self {
        Spec { width: None, sensitivity: 50.0, sunken: false }
    }
}

/// Ancho de línea de partida para una pieza de este tamaño.
pub fn auto_width(m: &Mesh) -> f64 {
    m.bounds().map_or(1.0, |b| (DVec3::from(b.max) - DVec3::from(b.min)).max_element() * 0.012).clamp(0.4, 6.0)
}

struct Sample {
    p: DVec3,
    n: DVec3,
}

struct Cloud {
    cell: f64,
    samples: Vec<Sample>,
    cells: HashMap<[i32; 3], (u32, u32)>,
}

fn key(p: DVec3, cell: f64) -> [i32; 3] {
    (p / cell).floor().to_array().map(|v| v as i32)
}

impl Cloud {
    /// Puntos repartidos por igual sobre la superficie, sin importar cómo esté triangulada.
    fn new(m: &Mesh, step: f64, cell: f64) -> Self {
        let mut sum: HashMap<([i32; 3], u8), (DVec3, DVec3, f64)> = HashMap::new();
        for t in &m.tris {
            let [a, b, c] = m.tri(*t);
            let n = (b - a).cross(c - a) / 2.0;
            if n.length_squared() < 1e-24 {
                continue;
            }
            // Las caras de los dos lados de una pared fina no se mezclan.
            let side = { let v = n.abs(); let k = if v.x > v.y && v.x > v.z { 0 } else if v.y > v.z { 1 } else { 2 }; k * 2 + u8::from(n[k as usize] < 0.0) };
            let k = ((a.distance(b).max(b.distance(c)).max(c.distance(a)) / step).ceil() as u32).clamp(1, 2000);
            let part = 1.0 / (k * k) as f64;
            let mut add = |u: f64, v: f64| {
                let p = a + (b - a) * u + (c - a) * v;
                let e = sum.entry((key(p, step), side)).or_default();
                e.0 += p * n.length() * part;
                e.1 += n * part;
                e.2 += n.length() * part;
            };
            for i in 0..k {
                for j in 0..k - i {
                    add((i as f64 + 1.0 / 3.0) / k as f64, (j as f64 + 1.0 / 3.0) / k as f64);
                    if i + j + 1 < k {
                        add((i as f64 + 2.0 / 3.0) / k as f64, (j as f64 + 2.0 / 3.0) / k as f64);
                    }
                }
            }
        }
        let mut list: Vec<([i32; 3], ([i32; 3], u8), Sample)> = sum.into_iter().map(|(id, (p, n, a))| (key(p / a, cell), id, Sample { p: p / a, n: n.normalize_or_zero() })).collect();
        // El orden fijo hace que el resultado sea siempre el mismo.
        list.par_sort_unstable_by_key(|x| (x.0, x.1));
        let mut cells: HashMap<[i32; 3], (u32, u32)> = HashMap::new();
        for (i, (c, ..)) in list.iter().enumerate() {
            cells.entry(*c).or_insert((i as u32, i as u32)).1 = i as u32 + 1;
        }
        Cloud { cell, samples: list.into_iter().map(|x| x.2).collect(), cells }
    }

    fn near(&self, p: DVec3, mut f: impl FnMut(&Sample)) {
        let c = key(p, self.cell);
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    if let Some(&(a, b)) = self.cells.get(&[c[0] + x, c[1] + y, c[2] + z]) {
                        self.samples[a as usize..b as usize].iter().filter(|s| s.p.distance_squared(p) <= self.cell * self.cell).for_each(&mut f);
                    }
                }
            }
        }
    }

    /// Cuánto sobresale un punto respecto a lo que lo rodea.
    fn height(&self, p: DVec3, face: DVec3, width: f64, sign: f64) -> f64 {
        let mut n = DVec3::ZERO;
        self.near(p, |s| if s.n.dot(face) > -0.2 { n += s.n });
        let n = n.normalize_or_zero();
        if n == DVec3::ZERO {
            return 0.0;
        }
        let u = n.any_orthonormal_vector();
        let v = n.cross(u);
        let mut sector = [(0.0f64, 0u32); 8];
        self.near(p, |s| {
            let d = p - s.p;
            let (x, y) = (d.dot(u), d.dot(v));
            let (r, tilt) = (x.hypot(y), s.n.dot(n));
            if r < 0.8 * width || tilt < 0.5 {
                return;
            }
            // Distancia al plano de esa muestra, corregida por la curvatura suave de la pieza.
            let angle = tilt.min(1.0).acos();
            let bend = (s.n - n * tilt).dot(u * -x + v * -y).signum() * angle * r / 2.0 * ((0.6 - angle) / 0.25).clamp(0.0, 1.0);
            let k = ((y.atan2(x) / std::f64::consts::TAU + 1.0) * 8.0).round() as usize % 8;
            // Junto a una rampa, su plano prolongado engaña: tiene que estar más baja de verdad.
            let drop = if sign > 0.0 { (d.dot(s.n) + bend).min(d.dot(n)) } else { (d.dot(s.n) + bend).max(d.dot(n)) };
            sector[k].0 += drop;
            sector[k].1 += 1;
        });
        let mean = |k: usize| if sector[k].1 >= 2 { sign * sector[k].0 / sector[k].1 as f64 } else { f64::MIN };
        (0..4).map(|k| mean(k).min(mean(k + 4))).fold(f64::MIN, f64::max).max(0.0)
    }
}

/// Altura del relieve en cada cara, en mm; 0 donde no lo hay.
pub fn heights(m: &Mesh, width: f64, sunken: bool) -> Vec<f64> {
    let step = (width / 3.0).max((m.area() / 3e6).sqrt());
    let cloud = Cloud::new(m, step, width * 2.0);
    let sign = if sunken { -1.0 } else { 1.0 };
    m.tris.par_iter().map(|t| {
        let [a, b, c] = m.tri(*t);
        let n = (b - a).cross(c - a).normalize_or_zero();
        if n == DVec3::ZERO {
            return 0.0;
        }
        let g = (a + b + c) / 3.0;
        // En una cara grande se mira en varios sitios.
        if a.distance(b).max(b.distance(c)).max(c.distance(a)) < width {
            return cloud.height(g, n, width, sign);
        }
        [g, (g + a) / 2.0, (g + b) / 2.0, (g + c) / 2.0].iter().map(|p| cloud.height(*p, n, width, sign)).sum::<f64>() / 4.0
    }).collect()
}

/// Caras que forman parte del relieve. `near` son los vecinos de cada cara.
pub fn detect(m: &Mesh, near: &[[u32; 3]], s: &Spec) -> Result<Vec<bool>> {
    if s.width.is_none() {
        // Sin ancho indicado se empieza por líneas finas y, si no hay, se buscan más anchas.
        let fine = auto_width(m);
        let mut out = vec![];
        for k in [1.0, 2.0, 4.0, 8.0] {
            out = select(m, near, &heights(m, fine * k, s.sunken), fine * k, s.sensitivity);
            if out.contains(&true) {
                break;
            }
        }
        return Ok(out);
    }
    let width = s.width.unwrap_or_default();
    if !(0.1..=50.0).contains(&width) {
        return Err("El ancho de línea debe estar entre 0,1 y 50 mm.".into());
    }
    Ok(select(m, near, &heights(m, width, s.sunken), width, s.sensitivity))
}

/// Une lo marcado con su prolongación más suave y descarta las motas.
pub fn select(m: &Mesh, near: &[[u32; 3]], h: &[f64], width: f64, sensitivity: f64) -> Vec<bool> {
    let strong = width * 0.3 * (0.05f64).powf(sensitivity.clamp(0.0, 100.0) / 100.0);
    let area = |i: usize| { let [a, b, c] = m.tri(m.tris[i]); (b - a).cross(c - a).length() / 2.0 };
    let mut out = vec![false; h.len()];
    let mut seen = vec![false; h.len()];
    for start in 0..h.len() {
        if seen[start] || h[start] < strong {
            continue;
        }
        seen[start] = true;
        let (mut list, mut i) = (vec![start], 0);
        while i < list.len() {
            for &n in &near[list[i]] {
                let n = n as usize;
                if n < h.len() && !seen[n] && h[n] >= strong * 0.5 {
                    seen[n] = true;
                    list.push(n);
                }
            }
            i += 1;
        }
        if list.iter().map(|i| area(*i)).sum::<f64>() >= width * width {
            list.into_iter().for_each(|i| out[i] = true);
        }
    }
    // Una cara suelta rodeada de relieve también lo es.
    for _ in 0..2 {
        let fill: Vec<usize> = (0..h.len()).filter(|i| !out[*i] && near[*i].iter().filter(|n| out.get(**n as usize) == Some(&true)).count() >= 2).collect();
        fill.into_iter().for_each(|i| out[i] = true);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ops::{boolean, BoolOp}, paint::neighbours};

    fn found(m: &Mesh, s: Spec) -> Vec<[DVec3; 3]> {
        let hit = detect(m, &neighbours(m), &s).unwrap();
        m.tris.iter().zip(hit).filter(|x| x.1).map(|(t, _)| m.tri(*t)).collect()
    }

    #[test]
    fn linea_sobre_una_caja() {
        let plate = Mesh::cuboid(DVec3::ZERO, DVec3::new(60.0, 40.0, 10.0));
        let one = |a: f64, b: f64| Mesh::cuboid(DVec3::new(5.0, 20.0, a), DVec3::new(55.0, 21.5, b));
        let spec = Spec { width: Some(2.0), ..Default::default() };
        // Una caja lisa no tiene relieve, aunque tenga cantos.
        assert!(found(&plate, spec).is_empty());
        let raised = boolean(&plate, &one(8.0, 10.8), BoolOp::Union).unwrap();
        let hit = found(&raised, spec);
        let top: f64 = hit.iter().filter(|t| t.iter().all(|v| (v.z - 10.8).abs() < 1e-6)).map(|t| (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0).sum();
        assert!((top - 75.0).abs() < 1.0, "{top}");
        assert!(hit.iter().all(|t| t.iter().all(|v| v.z > 9.99)), "se ha pintado la caja");
        assert!(found(&raised, Spec { sunken: true, ..spec }).iter().all(|t| t.iter().any(|v| v.z > 9.99)));
        // Un surco se encuentra solo si se busca.
        let groove = boolean(&plate, &one(9.2, 12.0), BoolOp::Difference).unwrap();
        assert!(found(&groove, spec).is_empty());
        assert!(found(&groove, Spec { sunken: true, ..spec }).iter().any(|t| t.iter().all(|v| (v.z - 9.2).abs() < 1e-6)));
    }

    #[test]
    fn sin_ancho_busca_lineas_mas_anchas() {
        let plate = Mesh::cuboid(DVec3::ZERO, DVec3::new(60.0, 60.0, 8.0));
        assert!(found(&plate, Spec::default()).is_empty());
        let rib = |x: f64| Mesh::cuboid(DVec3::new(x, 0.0, 6.0), DVec3::new(x + 6.0, 60.0, 9.5));
        let m = boolean(&boolean(&plate, &rib(17.0), BoolOp::Union).unwrap(), &rib(37.0), BoolOp::Union).unwrap();
        let top: f64 = found(&m, Spec::default()).iter().filter(|t| t.iter().all(|v| (v.z - 9.5).abs() < 1e-6)).map(|t| (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0).sum();
        assert!((top - 720.0).abs() < 1.0, "{top}");
    }

    #[test]
    fn anillo_en_un_cilindro() {
        let zs: Vec<f64> = (0..=80).map(|i| i as f64 * 0.5).collect();
        let r = |_: f64, z: f64| 10.0 + if (z - 20.0).abs() < 0.8 { 0.5 } else { 0.0 };
        let spec = Spec { width: Some(2.0), ..Default::default() };
        assert!(found(&Mesh::polar(&zs, 180, |_, _| 10.0), spec).is_empty(), "un cilindro liso no tiene relieve");
        let hit = found(&Mesh::polar(&zs, 180, r), spec);
        assert!(hit.len() >= 360 && hit.iter().all(|t| t.iter().all(|v| (18.4..21.6).contains(&v.z))), "{}", hit.len());
    }
}
