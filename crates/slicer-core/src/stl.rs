//! Lectura y escritura de STL (binario y ASCII).

use crate::{mesh::Mesh, Result};
use glam::DVec3;

pub fn read(data: &[u8]) -> Result<Mesh> {
    // Algunos STL binarios empiezan por «solid»: manda el tamaño, no la cabecera.
    let count = data.get(80..84).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
    let mut m = match count {
        Some(n) if n > 0 && data.len() as u64 >= 84 + n as u64 * 50 => read_binary(&data[84..], n),
        _ if data.trim_ascii_start().starts_with(b"solid") => read_ascii(data)?,
        _ => return Err("El archivo no es un STL válido o está truncado.".into()),
    };
    if m.verts.iter().any(|v| !v.is_finite()) {
        return Err("El STL contiene coordenadas no válidas (NaN o infinito).".into());
    }
    m.weld(0.0);
    if m.is_empty() {
        return Err("El STL no contiene triángulos utilizables.".into());
    }
    Ok(m)
}

fn read_binary(body: &[u8], n: usize) -> Mesh {
    let mut m = Mesh::default();
    for rec in body.chunks_exact(50).take(n) {
        let f = |i: usize| f32::from_le_bytes(rec[i..i + 4].try_into().unwrap()) as f64;
        push(&mut m, [12, 24, 36].map(|o| DVec3::new(f(o), f(o + 4), f(o + 8))));
    }
    m
}

fn read_ascii(data: &[u8]) -> Result<Mesh> {
    let text = String::from_utf8_lossy(data);
    let mut m = Mesh::default();
    let mut pending = Vec::with_capacity(3);
    let mut words = text.split_ascii_whitespace();
    while let Some(w) = words.next() {
        if w != "vertex" {
            continue;
        }
        let mut num = || words.next().and_then(|s| s.parse::<f32>().ok()).map(f64::from);
        match (num(), num(), num()) {
            (Some(x), Some(y), Some(z)) => pending.push(DVec3::new(x, y, z)),
            _ => return Err("El STL ASCII contiene un vértice ilegible.".into()),
        }
        if pending.len() == 3 {
            push(&mut m, [pending[0], pending[1], pending[2]]);
            pending.clear();
        }
    }
    Ok(m)
}

fn push(m: &mut Mesh, v: [DVec3; 3]) {
    let i = m.verts.len() as u32;
    m.verts.extend(v);
    m.tris.push([i, i + 1, i + 2]);
}

pub fn write(m: &Mesh) -> Vec<u8> {
    let mut out = vec![0u8; 80];
    out[..24].copy_from_slice(b"3D Slicer by LQTAC - STL");
    out.extend((m.tris.len() as u32).to_le_bytes());
    for t in &m.tris {
        let [a, b, c] = m.tri(*t);
        let n = (b - a).cross(c - a).normalize_or_zero();
        for v in [n, a, b, c] {
            for x in v.to_array() {
                out.extend((x as f32).to_le_bytes());
            }
        }
        out.extend([0, 0]);
    }
    out
}
