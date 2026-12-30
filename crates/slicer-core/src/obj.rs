//! Lectura de OBJ: vértices y caras de cualquier número de lados. Los materiales se ignoran.

use crate::{mesh::Mesh, Result};
use glam::DVec3;

pub fn read(data: &[u8]) -> Result<Mesh> {
    let text = String::from_utf8_lossy(data).replace("\\\r\n", " ").replace("\\\n", " ");
    let mut m = Mesh::default();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let bad = || format!("La línea {} del OBJ no se entiende.", n + 1);
        let mut w = line.split_whitespace();
        match w.next() {
            Some("v") => {
                let c: Vec<f64> = w.take(3).map(|x| x.parse::<f64>().ok().filter(|x| x.is_finite())).collect::<Option<_>>().filter(|c: &Vec<f64>| c.len() == 3).ok_or_else(bad)?;
                m.verts.push(DVec3::from_slice(&c));
            }
            Some("f") => {
                // Los índices negativos cuentan desde el último vértice leído.
                let f: Vec<u32> = w.map(|x| {
                    let i: i64 = x.split('/').next()?.parse().ok()?;
                    let i = if i < 0 { m.verts.len() as i64 + i } else { i - 1 };
                    u32::try_from(i).ok()
                }).collect::<Option<_>>().ok_or_else(bad)?;
                faces.push(f);
            }
            _ => {}
        }
    }
    let n = m.verts.len() as u32;
    if faces.iter().flatten().any(|i| *i >= n) {
        return Err("El OBJ tiene caras con vértices que no existen.".into());
    }
    for f in &faces {
        triangulate(&mut m, f);
    }
    m.weld(0.0);
    m.drop_unused();
    if m.is_empty() { Err("El OBJ no contiene caras utilizables.".into()) } else { Ok(m) }
}

/// Corta orejas en el plano de la cara, para que valgan las caras cóncavas.
fn triangulate(m: &mut Mesh, f: &[u32]) {
    let mut f = f.to_vec();
    let at = |i: u32| m.verts[i as usize];
    let normal: DVec3 = (0..f.len()).map(|i| at(f[i]).cross(at(f[(i + 1) % f.len()]))).sum();
    let mut out = Vec::new();
    while f.len() > 3 {
        let n = f.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (at(f[(i + n - 1) % n]), at(f[i]), at(f[(i + 1) % n]));
            let side = |p: DVec3, q: DVec3, r: DVec3| (q - p).cross(r - p).dot(normal);
            side(a, b, c) > 0.0 && !(0..n).filter(|&k| k != i && k != (i + n - 1) % n && k != (i + 1) % n).any(|k| {
                let p = at(f[k]);
                p != a && p != b && p != c && side(a, b, p) >= 0.0 && side(b, c, p) >= 0.0 && side(c, a, p) >= 0.0
            })
        }).unwrap_or(0);
        out.push([f[(ear + n - 1) % n], f[ear], f[(ear + 1) % n]]);
        f.remove(ear);
    }
    if f.len() == 3 {
        out.push([f[0], f[1], f[2]]);
    }
    m.tris.extend(out);
}
