//! Altura de capa variable: perfiles `[z, altura]` y rejilla de capas.

use crate::mesh::Mesh;

pub type Profile = Vec<[f64; 2]>;

/// Límites de altura para una boquilla.
pub fn limits(nozzle: f64) -> (f64, f64) {
    (nozzle * 0.2, nozzle * 0.75)
}

fn at(p: &[[f64; 2]], z: f64) -> f64 {
    let i = p.partition_point(|q| q[0] <= z);
    if i == 0 {
        return p[0][1];
    }
    if i == p.len() {
        return p[i - 1][1];
    }
    let (a, b) = (p[i - 1], p[i]);
    a[1] + (b[1] - a[1]) * (z - a[0]) / (b[0] - a[0]).max(1e-9)
}

/// Capas `(cara superior, altura)` de una pieza de `top` mm. Vacío si es más fina que media capa.
pub fn grid(top: f64, first: f64, height: f64, profile: &[[f64; 2]]) -> Vec<(f64, f64)> {
    if top <= first / 2.0 {
        return vec![];
    }
    let mut out = vec![(first, first)];
    if profile.is_empty() {
        let n = ((top - first - height / 2.0) / height).ceil().clamp(0.0, 1e6) as usize;
        out.extend((1..=n).map(|i| (first + i as f64 * height, height)));
        return out;
    }
    loop {
        let z = out[out.len() - 1].0;
        // Manda lo más fino que haya en el grosor de la capa.
        let h = at(profile, z).min(at(profile, z + at(profile, z))).max(0.02);
        if z + h / 2.0 >= top {
            return out;
        }
        out.push((z + h, h));
    }
}

/// Perfil según la pendiente: capas finas donde la superficie se tumba y gruesas en lo vertical.
/// `coarse` va de 0 (máximo detalle) a 1 (más rápido).
pub fn adaptive(mesh: &Mesh, nozzle: f64, coarse: f64) -> Profile {
    let Some(b) = mesh.bounds() else { return vec![] };
    let (min, max) = limits(nozzle);
    let (base, top) = (b.min[2], b.max[2] - b.min[2]);
    let n = ((top / 0.1).ceil() as usize).clamp(2, 4000);
    let dz = top / n as f64;
    let cusp = min + (max - min) * coarse.clamp(0.0, 1.0) * 0.8;
    let mut want = vec![max; n + 1];
    for t in &mesh.tris {
        let p = mesh.tri(*t);
        let nz = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero().z.abs();
        // Una cara del todo plana sale igual con cualquier altura.
        if !(1e-3..0.9999).contains(&nz) {
            continue;
        }
        let h = (cusp / nz).clamp(min, max);
        let zs = p.map(|v| (v.z - base) / dz);
        let (lo, hi) = (zs[0].min(zs[1]).min(zs[2]), zs[0].max(zs[1]).max(zs[2]));
        for w in &mut want[lo.floor().max(0.0) as usize..=(hi.ceil() as usize).min(n)] {
            *w = w.min(h);
        }
    }
    // Los cambios bruscos de altura se notan: se reparten en varias capas.
    let rate = dz * 0.25;
    for i in 1..=n {
        want[i] = want[i].min(want[i - 1] + rate);
    }
    for i in (0..n).rev() {
        want[i] = want[i].min(want[i + 1] + rate);
    }
    want.iter().enumerate().map(|(i, h)| [i as f64 * dz, *h]).collect()
}
