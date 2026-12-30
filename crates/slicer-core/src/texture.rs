//! Texturas con relieve real: refina la malla donde hace falta y desplaza sus vértices.
//!
//! Todo se calcula en milímetros sobre la cama, así que el dibujo no se deforma con la escala.

use crate::{
    mesh::Mesh,
    paint::{self, Painted},
    Result,
};
use glam::{DMat4, DVec2, DVec3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    f64::consts::{PI, TAU},
    hash::{BuildHasherDefault, Hasher},
};

/// Triángulos que se admiten en una pieza con textura.
const MAX_TRIS: f64 = 1.2e6;
/// Triángulos que salen, como poco, por cada mm² al refinar con lados de 1 mm.
const DENSITY: f64 = 3.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Relief {
    /// Sobresale de la pieza.
    #[default]
    Out,
    /// Se hunde en ella.
    In,
    /// Mitad y mitad.
    Both,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Projection {
    /// Desde los seis lados, mezclando en las curvas.
    #[default]
    Box,
    /// Envuelve la pieza alrededor de un eje vertical.
    Cylinder,
    /// Desde un solo lado: el de la zona elegida o, si no hay ninguno claro, desde arriba.
    Flat,
}

/// Imagen en grises, un byte por punto y en base64: el blanco es lo más alto.
#[derive(Clone, Debug, Deserialize)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub data: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Spec {
    /// Clave de `PATTERNS`. Se ignora si hay imagen.
    pub pattern: String,
    pub image: Option<Image>,
    /// La imagen se repite; si no, se pone una vez en el centro.
    pub repeat: bool,
    /// Ancho de una repetición, en mm.
    pub size: f64,
    pub depth: f64,
    /// Giro del dibujo, en grados.
    pub turn: f64,
    pub relief: Relief,
    pub projection: Projection,
    pub invert: bool,
    /// Solo la zona pintada.
    pub painted: bool,
    pub keep_base: bool,
    pub keep_top: bool,
    /// Lado máximo de los triángulos, en mm.
    pub detail: f64,
}

impl Default for Spec {
    fn default() -> Self {
        Spec {
            pattern: "knurl".into(), image: None, repeat: true, size: 5.0, depth: 0.6, turn: 0.0, relief: Relief::Out, projection: Projection::Box,
            invert: false, painted: false, keep_base: true, keep_top: false, detail: 0.3,
        }
    }
}

impl Spec {
    pub fn validate(&self) -> Result<()> {
        for (name, v, lo, hi) in [("El tamaño", self.size, 0.5, 500.0), ("La profundidad", self.depth, 0.05, 5.0), ("El giro", self.turn, -360.0, 360.0), ("El detalle", self.detail, 0.1, 5.0)] {
            if !(lo..=hi).contains(&v) {
                return Err(format!("{name} de la textura debe estar entre {lo} y {hi} (ahora es {v}).").replace("0.", "0,"));
            }
        }
        Ok(())
    }
}

// ───────────── Dibujos ─────────────

type Pattern = (&'static str, &'static str, [f64; 2], fn(f64, f64) -> f64);

/// Clave, nombre, periodo y altura (0 a 1) de cada textura. Una unidad es el tamaño elegido.
pub const PATTERNS: [Pattern; 15] = [
    ("knurl", "Moleteado", [1.0, 1.0], |x, y| wave(x + y).min(wave(x - y))),
    ("pyramids", "Pirámides", [1.0, 1.0], |x, y| wave(x).min(wave(y))),
    ("ribs", "Estrías", [1.0, 1.0], |x, _| (PI * x).sin().abs()),
    ("waves", "Ondas", [1.0, 1.0], |x, y| 0.5 + 0.5 * (TAU * (2.0 * y + 0.35 * (TAU * x).sin())).sin()),
    ("dots", "Puntos", [1.0, 1.0], dots),
    ("hex", "Panal", [1.0, 1.732_050_807_568_877_2], hex),
    ("bricks", "Ladrillo", [1.0, 1.0], bricks),
    ("scales", "Escamas", [1.0, 1.0], scales),
    ("weave", "Trenzado", [1.0, 1.0], weave),
    ("carbon", "Carbono", [1.0, 1.0], carbon),
    ("wood", "Madera", [1.0, 2.0], wood),
    ("leather", "Cuero", [1.0, 1.0], |x, y| { let (a, b) = cells(x, y, 6); step(0.0, 0.3, b - a) }),
    ("hammered", "Martillado", [1.0, 1.0], |x, y| (cells(x, y, 4).0 * 1.3).powi(2).min(1.0)),
    ("rock", "Roca", [1.0, 1.0], |x, y| step(0.2, 0.8, clouds(x, y, 3, 5))),
    ("fabric", "Tela", [1.0, 1.0], |x, y| 0.5 * (PI * 4.0 * x).sin().abs() + 0.5 * (PI * 4.0 * y).sin().abs()),
];

#[derive(Serialize)]
pub struct Info {
    pub id: &'static str,
    pub name: &'static str,
    /// Muestra de `SAMPLE` × `SAMPLE` grises.
    pub sample: Vec<u8>,
}
pub const SAMPLE: usize = 48;

pub fn catalog() -> Vec<Info> {
    PATTERNS.iter().map(|(id, name, _, f)| {
        let k = 2.0 / SAMPLE as f64;
        let sample = (0..SAMPLE * SAMPLE).map(|i| (f((i % SAMPLE) as f64 * k, ((SAMPLE - 1 - i / SAMPLE) as f64) * k).clamp(0.0, 1.0) * 255.0) as u8).collect();
        Info { id, name, sample }
    }).collect()
}

/// Diente de sierra simétrico: 0 en los enteros y 1 en medio.
fn wave(t: f64) -> f64 {
    1.0 - (2.0 * t.rem_euclid(1.0) - 1.0).abs()
}

fn step(a: f64, b: f64, v: f64) -> f64 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Distancia al entero más cercano.
fn off(t: f64) -> f64 {
    t - t.round()
}

fn dots(x: f64, y: f64) -> f64 {
    let d = off(x).hypot(off(y)).min(off(x - 0.5).hypot(off(y - 0.5)));
    (1.0 - (d / 0.3).powi(2)).max(0.0).sqrt()
}

fn hex(x: f64, y: f64) -> f64 {
    let r3 = 3f64.sqrt();
    let edge = |x: f64, y: f64| {
        let (x, y) = (off(x).abs(), (off(y / r3) * r3).abs());
        0.5 - x.max(x / 2.0 + y * r3 / 2.0)
    };
    step(0.03, 0.12, edge(x, y).max(edge(x - 0.5, y - r3 / 2.0)))
}

fn bricks(x: f64, y: f64) -> f64 {
    let row = (y * 2.0).floor();
    let x = x + 0.5 * row.rem_euclid(2.0);
    let edge = off(x).abs().min(off(y * 2.0).abs() / 2.0);
    step(0.02, 0.07, edge)
}

fn scales(x: f64, y: f64) -> f64 {
    const R: f64 = 0.56;
    let mut k = ((y + R) / 0.5).floor();
    // La fila de arriba tapa a la de abajo.
    for _ in 0..4 {
        let dx = off(x - 0.5 * k.rem_euclid(2.0));
        let dy = y - k * 0.5;
        if dx.hypot(dy) <= R {
            return (1.0 - (dy + R) / 0.75).max(0.0);
        }
        k -= 1.0;
    }
    0.0
}

fn weave(x: f64, y: f64) -> f64 {
    let (x, y) = (x * 2.0, y * 2.0);
    let along = (x.floor() + y.floor()).rem_euclid(2.0) < 1.0;
    let (a, b) = if along { (x, y) } else { (y, x) };
    let (a, b) = ((PI * a).sin().abs(), (PI * b).sin().abs());
    b.sqrt() * (0.3 + 0.7 * a)
}

fn carbon(x: f64, y: f64) -> f64 {
    let (x, y) = (x * 4.0, y * 4.0);
    let round = |t: f64| (PI * t).sin().abs().sqrt();
    if (x.floor() - y.floor()).rem_euclid(4.0) < 2.0 { 0.35 + 0.65 * round(x) } else { 0.65 * round(y) }
}

fn wood(x: f64, y: f64) -> f64 {
    let bend = clouds(x, y / 2.0, 2, 2) * 2.2;
    let ring = 0.5 + 0.5 * (TAU * (5.0 * x + bend)).sin();
    0.8 * ring.powf(0.6) + 0.2 * noise(x * 24.0, y * 1.5, 24, 3)
}

fn hash(x: i64, y: i64, k: u64) -> f64 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ k.wrapping_mul(0x1656_67B1_9E37_79F9);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((h ^ (h >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Ruido suave que se repite cada `nx` × `ny`.
fn noise(x: f64, y: f64, nx: i64, ny: i64) -> f64 {
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (step(0.0, 1.0, x - i), step(0.0, 1.0, y - j));
    let at = |a: i64, b: i64| hash((i as i64 + a).rem_euclid(nx), (j as i64 + b).rem_euclid(ny), 7);
    (at(0, 0) * (1.0 - u) + at(1, 0) * u) * (1.0 - v) + (at(0, 1) * (1.0 - u) + at(1, 1) * u) * v
}

fn clouds(x: f64, y: f64, n: i64, octaves: u32) -> f64 {
    let (mut sum, mut total) = (0.0, 0.0);
    for o in 0..octaves {
        let (m, w) = (n << o, 0.5f64.powi(o as i32));
        sum += w * noise(x * m as f64, y * m as f64, m, m);
        total += w;
    }
    sum / total
}

/// Distancias a los dos centros más cercanos de una retícula irregular de `n` × `n`.
fn cells(x: f64, y: f64, n: i64) -> (f64, f64) {
    let (x, y) = (x * n as f64, y * n as f64);
    let (i, j) = (x.floor() as i64, y.floor() as i64);
    let (mut a, mut b) = (f64::MAX, f64::MAX);
    for dx in -2..=2 {
        for dy in -2..=2 {
            let (c, r) = ((i + dx).rem_euclid(n), (j + dy).rem_euclid(n));
            let p = ((i + dx) as f64 + 0.15 + 0.7 * hash(c, r, 1), (j + dy) as f64 + 0.15 + 0.7 * hash(c, r, 2));
            let d = (x - p.0).hypot(y - p.1);
            if d < a {
                (a, b) = (d, a);
            } else if d < b {
                b = d;
            }
        }
    }
    (a, b)
}

/// Dibujo listo para medir su altura en cualquier punto.
enum Height {
    Pattern(fn(f64, f64) -> f64),
    Image { w: usize, h: usize, px: Vec<f32>, repeat: bool },
}

impl Height {
    fn new(s: &Spec, detail: f64) -> Result<(Self, [f64; 2])> {
        let Some(i) = &s.image else {
            let p = PATTERNS.iter().find(|p| p.0 == s.pattern).ok_or("Esa textura no existe.")?;
            return Ok((Height::Pattern(p.3), p.2));
        };
        let (w, h) = (i.width, i.height);
        let bytes = decode(&i.data).filter(|d| d.len() == w * h && (2..=2048).contains(&w) && (2..=2048).contains(&h)).ok_or("La imagen de la textura no es válida.")?;
        let mut px: Vec<f32> = bytes.iter().map(|b| *b as f32 / 255.0).collect();
        // Lo más fino que la malla daría dientes al azar: se suaviza antes.
        let r = (detail * 0.5 * w as f64 / s.size).round() as usize;
        if r > 0 {
            for _ in 0..2 {
                blur(&mut px, w, h, r.min(w / 2 - 1), true, s.repeat);
                blur(&mut px, w, h, r.min(h / 2 - 1), false, s.repeat);
            }
        }
        Ok((Height::Image { w, h, px, repeat: s.repeat }, [1.0, h as f64 / w as f64]))
    }

    fn at(&self, x: f64, y: f64) -> f64 {
        match self {
            Height::Pattern(f) => f(x, y).clamp(0.0, 1.0),
            Height::Image { w, h, px, repeat } => {
                // El centro de la imagen cae en el origen; las filas van de arriba abajo.
                let (u, v) = (x * *w as f64 + *w as f64 / 2.0 - 0.5, *h as f64 / 2.0 - 0.5 - y * *w as f64);
                let (i, j) = (u.floor(), v.floor());
                let get = |a: f64, b: f64| -> f64 {
                    let (a, b) = (a as i64, b as i64);
                    if !repeat && !(0..*w as i64).contains(&a) || !repeat && !(0..*h as i64).contains(&b) {
                        return 0.0;
                    }
                    px[b.rem_euclid(*h as i64) as usize * w + a.rem_euclid(*w as i64) as usize] as f64
                };
                let (p, q) = (u - i, v - j);
                (get(i, j) * (1.0 - p) + get(i + 1.0, j) * p) * (1.0 - q) + (get(i, j + 1.0) * (1.0 - p) + get(i + 1.0, j + 1.0) * p) * q
            }
        }
    }
}

/// Media móvil por filas o por columnas.
fn blur(px: &mut [f32], w: usize, h: usize, r: usize, rows: bool, wrap: bool) {
    let (lines, len, stride, skip) = if rows { (h, w, 1, w) } else { (w, h, w, 1) };
    let r = r as i64;
    for l in 0..lines {
        let line: Vec<f64> = (0..len).map(|i| px[l * skip + i * stride] as f64).collect();
        let at = |i: i64| if wrap { line[i.rem_euclid(len as i64) as usize] } else if (0..len as i64).contains(&i) { line[i as usize] } else { 0.0 };
        let mut sum: f64 = (-r..=r).map(at).sum();
        for i in 0..len {
            px[l * skip + i * stride] = (sum / (2 * r + 1) as f64) as f32;
            sum += at(i as i64 + r + 1) - at(i as i64 - r);
        }
    }
}

fn decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let v = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' => 62, b'/' => 63, _ => return None };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

// ───────────── Contacto con otras piezas ─────────────

/// Triángulos ajenos ordenados en un árbol de cajas, para saber qué caras los tocan.
pub struct Contact {
    tris: Vec<[DVec3; 3]>,
    nodes: Vec<(DVec3, DVec3, u32, u32)>,
    reach: f64,
    /// Hasta dónde se mira de frente: una cara tapada por otra pieza tampoco lleva textura.
    ahead: f64,
}

impl Contact {
    /// `reach`: distancia a la que dos caras enfrentadas se consideran en contacto. Con 0 solo se
    /// miran de frente las caras paralelas: sirve para las ranuras estrechas de la propia pieza.
    pub fn new(mut tris: Vec<[DVec3; 3]>, reach: f64, ahead: f64) -> Self {
        fn build(tris: &mut [[DVec3; 3]], base: usize, nodes: &mut Vec<(DVec3, DVec3, u32, u32)>) {
            let all = || tris.iter().flatten();
            let lo = all().fold(DVec3::MAX, |a, v| a.min(*v));
            let hi = all().fold(DVec3::MIN, |a, v| a.max(*v));
            let me = nodes.len();
            nodes.push((lo, hi, base as u32, tris.len() as u32));
            if tris.len() > 4 {
                let d = hi - lo;
                let k = if d.x >= d.y && d.x >= d.z { 0 } else if d.y >= d.z { 1 } else { 2 };
                let mid = tris.len() / 2;
                tris.select_nth_unstable_by(mid, |a, b| (a[0][k] + a[1][k] + a[2][k]).total_cmp(&(b[0][k] + b[1][k] + b[2][k])));
                let (a, b) = tris.split_at_mut(mid);
                build(a, base, nodes);
                // Un nodo interior guarda dónde empieza su segundo hijo.
                nodes[me].2 = nodes.len() as u32;
                nodes[me].3 = 0;
                build(b, base + mid, nodes);
            }
        }
        let mut nodes = Vec::new();
        if !tris.is_empty() {
            build(&mut tris, 0, &mut nodes);
        }
        Contact { tris, nodes, reach, ahead }
    }

    /// ¿Hay una cara enfrentada a menos de `reach`, o delante, mirando de frente y algo hacia los lados?
    fn touches(&self, p: DVec3, n: DVec3) -> bool {
        // Solo cuentan las caras enfrentadas: una copia de la pieza en el mismo sitio no la tapa.
        let near = |t: &[DVec3; 3], m: DVec3| m.dot(n) < -0.2 && paint::nearest(p, *t).distance(p) <= self.reach;
        if self.search(|lo, hi| p.distance_squared(p.clamp(lo, hi)) <= self.reach * self.reach, near) {
            return true;
        }
        if self.ahead <= 0.0 {
            return false;
        }
        let (u, v) = n.any_orthonormal_pair();
        let sides = [DVec3::ZERO, u, -u, v, -v];
        // Contra la propia pieza basta con mirar de frente.
        sides[..if self.reach > 0.0 { 5 } else { 1 }].iter().any(|side| {
            let ray = (n + *side).normalize() + DVec3::splat(1e-12);
            self.search(
                |lo, hi| {
                    let (a, b) = ((lo - p) / ray, (hi - p) / ray);
                    a.min(b).max_element().max(0.0) <= a.max(b).min_element().min(self.ahead) + 1e-9
                },
                |t, m| {
                    let slope = ray.dot(m);
                    let d = (t[0] - p).dot(m) / slope;
                    let q = p + ray * d;
                    slope < -1e-6 && (self.reach > 0.0 || m.dot(n) < -0.5) && (0.0..=self.ahead).contains(&d) && (0..3).all(|k| (t[(k + 1) % 3] - t[k]).cross(q - t[k]).dot(m) >= -1e-12)
                },
            )
        })
    }

    /// ¿La pared es más fina que `limit` en este punto?
    fn thin(&self, p: DVec3, n: DVec3, limit: f64) -> bool {
        let ray = DVec3::splat(1e-12) - n;
        self.search(
            |lo, hi| {
                let (a, b) = ((lo - p) / ray, (hi - p) / ray);
                a.min(b).max_element().max(0.0) <= a.max(b).min_element().min(limit) + 1e-9
            },
            |t, m| {
                let d = (t[0] - p).dot(m) / ray.dot(m);
                let q = p + ray * d;
                m.dot(n) < -0.5 && (0.0..=limit).contains(&d) && (0..3).all(|k| (t[(k + 1) % 3] - t[k]).cross(q - t[k]).dot(m) >= -1e-12)
            },
        )
    }

    /// Busca un triángulo (con su normal) que cumpla `hit` en las cajas que cumplan `cross`.
    fn search(&self, cross: impl Fn(DVec3, DVec3) -> bool, hit: impl Fn(&[DVec3; 3], DVec3) -> bool) -> bool {
        // El árbol se parte por la mitad: con 64 huecos sobra para cualquier malla.
        let (mut stack, mut len) = ([0usize; 64], usize::from(!self.nodes.is_empty()));
        while len > 0 {
            len -= 1;
            let i = stack[len];
            let (lo, hi, at, count) = self.nodes[i];
            if !cross(lo, hi) {
                continue;
            }
            if count == 0 {
                (stack[len], stack[len + 1]) = (i + 1, at as usize);
                len += 2;
            } else if self.tris[at as usize..(at + count) as usize].iter().any(|t| hit(t, (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero())) {
                return true;
            }
        }
        false
    }
}

// ───────────── Refinado ─────────────

#[derive(Default)]
struct Mix(u64);
impl Hasher for Mix {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {
        unreachable!("solo se usan claves u64")
    }
    fn write_u64(&mut self, v: u64) {
        let h = v.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ (h >> 32);
    }
}
type Edges = HashMap<u64, u32, BuildHasherDefault<Mix>>;

fn edge(a: u32, b: u32) -> u64 {
    (a.min(b) as u64) << 32 | a.max(b) as u64
}

/// Zona con textura dentro de un triángulo original.
enum Zone {
    None,
    Full,
    /// Cajas de los trozos pintados.
    Part(Vec<(DVec3, DVec3)>),
}

/// Parte los lados más largos que `limit` de los triángulos de la zona. Un lado se parte siempre
/// para sus dos triángulos, así que la malla sigue cerrada. `false` si salen más de `max`.
fn refine(m: &mut Mesh, src: &mut Vec<u32>, zones: &[Zone], limit: f64, max: usize) -> bool {
    let wants = |verts: &[DVec3], t: &[u32; 3], s: u32| match &zones[s as usize] {
        Zone::None => false,
        Zone::Full => true,
        Zone::Part(list) => {
            let p = t.map(|i| verts[i as usize]);
            let (lo, hi) = (p[0].min(p[1]).min(p[2]) - limit, p[0].max(p[1]).max(p[2]) + limit);
            list.iter().any(|(a, b)| a.cmple(hi).all() && b.cmpge(lo).all())
        }
    };
    let mut hot: Vec<bool> = m.tris.iter().zip(src.iter()).map(|(t, s)| wants(&m.verts, t, *s)).collect();
    for _ in 0..30 {
        let mut mid = Edges::default();
        for (t, _) in m.tris.iter().zip(&hot).filter(|x| *x.1) {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let (p, q) = (m.verts[a as usize], m.verts[b as usize]);
                if p.distance_squared(q) > limit * limit {
                    mid.entry(edge(a, b)).or_insert_with(|| {
                        m.verts.push((p + q) / 2.0);
                        m.verts.len() as u32 - 1
                    });
                }
            }
        }
        if mid.is_empty() {
            return true;
        }
        let (mut tris, mut from, mut warm) = (Vec::with_capacity(m.tris.len() * 2), Vec::with_capacity(m.tris.len() * 2), Vec::with_capacity(m.tris.len() * 2));
        for ((t, s), h) in m.tris.iter().zip(src.iter()).zip(&hot) {
            let cut = [0, 1, 2].map(|k| mid.get(&edge(t[k], t[(k + 1) % 3])).copied());
            let far = |a: u32, b: u32| m.verts[a as usize].distance_squared(m.verts[b as usize]);
            let first = tris.len();
            match cut.iter().flatten().count() {
                0 => tris.push(*t),
                1 => {
                    let k = cut.iter().position(|c| c.is_some()).unwrap_or(0);
                    let (a, b, c, p) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3], cut[k].unwrap_or(0));
                    tris.extend([[a, p, c], [p, b, c]]);
                }
                2 => {
                    let k = cut.iter().position(|c| c.is_none()).unwrap_or(0);
                    let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                    let (p, q) = (cut[(k + 1) % 3].unwrap_or(0), cut[(k + 2) % 3].unwrap_or(0));
                    tris.push([q, p, c]);
                    tris.extend(if far(a, p) < far(b, q) { [[a, b, p], [a, p, q]] } else { [[a, b, q], [b, p, q]] });
                }
                _ => {
                    let [p, q, r] = cut.map(|c| c.unwrap_or(0));
                    tris.extend([[t[0], p, r], [p, t[1], q], [r, q, t[2]], [p, q, r]]);
                }
            }
            for n in &tris[first..] {
                from.push(*s);
                warm.push(*h && wants(&m.verts, n, *s));
            }
        }
        (m.tris, *src, hot) = (tris, from, warm);
        if m.tris.len() > max {
            return false;
        }
    }
    true
}

// ───────────── Textura ─────────────

/// Una pieza sólida y lo que la rodea.
pub struct Input<'a> {
    pub mesh: &'a Mesh,
    /// De la pieza a la cama.
    pub matrix: DMat4,
    pub mask: Option<&'a [String]>,
    /// Pintura que hay que conservar.
    pub codes: Vec<&'a [String]>,
    pub contacts: &'a [Contact],
    /// La propia pieza, para no cerrar ranuras ni atravesar paredes.
    pub own: Contact,
    /// Caja del objeto entero sobre la cama.
    pub bounds: (DVec3, DVec3),
}

pub struct Output {
    pub mesh: Mesh,
    pub codes: Vec<Vec<String>>,
    pub warnings: Vec<String>,
}

pub fn apply(input: &Input, s: &Spec) -> Result<Output> {
    s.validate()?;
    if input.matrix.determinant().abs() < 1e-12 {
        return Err("La escala de la pieza no es válida.".into());
    }
    let mut warnings = Vec::new();
    let mut m = Mesh { verts: input.mesh.verts.iter().map(|v| input.matrix.transform_point3(*v)).collect(), tris: input.mesh.tris.clone() };
    let mut src: Vec<u32> = m.weld(0.0).into_iter().map(|i| i as u32).collect();
    let sign = input.matrix.determinant().signum();
    let normal = |t: [DVec3; 3]| (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero() * sign;
    let (lo, hi) = input.bounds;
    let origin: Vec<[DVec3; 3]> = input.mesh.tris.iter().map(|t| input.mesh.tri(*t).map(|v| input.matrix.transform_point3(v))).collect();
    let flat = |i: usize, up: f64, z: f64| normal(origin[i]).z * up > 0.999 && origin[i].iter().all(|v| (v.z - z).abs() < 0.02);
    let fixed = |i: usize| s.keep_base && flat(i, -1.0, lo.z) || s.keep_top && flat(i, 1.0, hi.z);

    // Dirección de la proyección plana.
    let painted = |i: usize| input.mask.is_some_and(|c| !c[i].is_empty());
    let sum: DVec3 = (0..origin.len()).filter(|i| !s.painted || painted(*i)).map(|i| (origin[i][1] - origin[i][0]).cross(origin[i][2] - origin[i][0]) * sign).sum();
    let total: f64 = (0..origin.len()).filter(|i| !s.painted || painted(*i)).map(|i| (origin[i][1] - origin[i][0]).cross(origin[i][2] - origin[i][0]).length()).sum();
    let view = if sum.length() > total * 0.2 { sum.normalize() } else { DVec3::Z };
    let away = |i: usize| s.projection == Projection::Flat && normal(origin[i]).dot(view) < 0.35;

    // Qué parte de cada triángulo lleva textura.
    let mut area = 0.0;
    let mut trees: HashMap<u32, Painted> = HashMap::new();
    let zones: Vec<Zone> = (0..origin.len()).map(|i| {
        if fixed(i) || away(i) || s.painted && !painted(i) {
            return Zone::None;
        }
        let full = (origin[i][1] - origin[i][0]).cross(origin[i][2] - origin[i][0]).length() / 2.0;
        if s.painted {
            let code = &input.mask.expect("hay zona pintada")[i];
            if paint::leaves(code).iter().any(|l| *l == 0) {
                let list: Vec<_> = paint::leaf_facets(origin[i], code).into_iter().filter(|f| f.0 > 0).map(|(_, t)| {
                    area += (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0;
                    (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]))
                }).collect();
                trees.insert(i as u32, Painted::new(code));
                return if list.is_empty() { Zone::None } else { Zone::Part(list) };
            }
        }
        area += full;
        Zone::Full
    }).collect();
    if area < 1e-6 {
        return Err(if s.painted { "Pinta antes la zona que llevará la textura." } else { "No hay ninguna cara a la que aplicar la textura." }.into());
    }
    let room = (MAX_TRIS - input.mesh.tris.len() as f64).max(MAX_TRIS / 4.0);
    let mut limit = s.detail.max((area * DENSITY / room).sqrt());
    let coarse = (m.clone(), src.clone());
    while !refine(&mut m, &mut src, &zones, limit, input.mesh.tris.len() + room as usize) {
        limit *= 1.3;
        (m, src) = coarse.clone();
    }
    if limit > s.detail * 1.05 {
        let mm = format!("{limit:.2}").replace('.', ",");
        warnings.push(format!("La zona es grande: el detalle baja a {mm} mm para no crear demasiados triángulos."));
    }

    // Un triángulo se mueve si está en la zona, no toca otra pieza y tiene pared detrás.
    let sink = s.depth * match s.relief { Relief::Out => 0.0, Relief::In => 1.0, Relief::Both => 0.5 };
    let state: Vec<u8> = m.tris.par_iter().zip(&src).map(|(t, i)| {
        let p = m.tri(*t);
        let c = (p[0] + p[1] + p[2]) / 3.0;
        let inside = match &zones[*i as usize] {
            Zone::None => false,
            Zone::Full => true,
            Zone::Part(_) => trees[i].at(origin[*i as usize], c) > 0,
        };
        let n = normal(p);
        if !inside || input.own.touches(c, n) || input.contacts.iter().any(|k| k.touches(c, n)) { 0 }
        else if sink > 0.0 && input.own.thin(c, n, 2.0 * sink + 0.4) { 1 }
        else { 2 }
    }).collect();
    let live: Vec<bool> = state.iter().map(|s| *s == 2).collect();
    if state.contains(&1) {
        if !live.contains(&true) {
            return Err("La pared es demasiado fina para hundir la textura tanto: baja la profundidad o ponla hacia fuera.".into());
        }
        warnings.push("Las paredes más finas se han quedado lisas para no atravesarlas.".into());
    }
    if !live.contains(&true) {
        return Err("Toda la zona elegida toca otra pieza: no se puede texturizar sin estropear el encaje.".into());
    }
    let mut sums = vec![DVec3::ZERO; m.verts.len()];
    let mut held = vec![false; m.verts.len()];
    for (t, on) in m.tris.iter().zip(&live) {
        let p = m.tri(*t);
        let n = normal(p);
        for k in 0..3 {
            let v = t[k] as usize;
            if *on {
                let angle = (p[(k + 1) % 3] - p[k]).normalize_or_zero().dot((p[(k + 2) % 3] - p[k]).normalize_or_zero()).clamp(-1.0, 1.0).acos();
                sums[v] += n * angle;
            } else {
                held[v] = true;
            }
        }
    }
    // Las facetas de una curva cambian de dirección de golpe: se reparte entre los vecinos para que
    // dos vértices casi juntos no se crucen. Las aristas vivas se respetan.
    sums.par_iter_mut().for_each(|n| *n = n.normalize_or_zero());
    for _ in 0..4 {
        let mut next = sums.clone();
        for (t, _) in m.tris.iter().zip(&live).filter(|x| *x.1) {
            for k in 0..3 {
                let (a, b) = (t[k] as usize, t[(k + 1) % 3] as usize);
                if sums[a].dot(sums[b]) > 0.9 {
                    next[a] += sums[b];
                    next[b] += sums[a];
                }
            }
        }
        next.par_iter_mut().for_each(|n| *n = n.normalize_or_zero());
        sums = next;
    }
    // En una arista viva el vértice avanza algo más, para que las dos caras suban lo mismo.
    let mut miter = vec![1.0f64; m.verts.len()];
    for (t, _) in m.tris.iter().zip(&live).filter(|x| *x.1) {
        let n = normal(m.tri(*t));
        for v in t.map(|v| v as usize) {
            miter[v] = miter[v].max((1.0 / sums[v].normalize_or_zero().dot(n).max(0.1)).min(1.42));
        }
    }

    // Junto a una arista viva, lo que se hunde (o lo que sobresale en un rincón) no puede pasar de
    // la distancia que queda: las dos caras se cruzarían.
    let (mut sides, mut crest, mut corner) = (Edges::default(), vec![f64::MAX; m.verts.len()], vec![f64::MAX; m.verts.len()]);
    for (i, t) in m.tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let Some(j) = sides.insert(edge(a, b), i as u32) else { continue };
            let other = m.tris[j as usize];
            let n = normal(m.tri(*t));
            if n.dot(normal(m.tri(other))) < 0.7 {
                let tip = other.into_iter().find(|v| *v != a && *v != b).unwrap_or(a);
                let list = if (m.verts[tip as usize] - m.verts[a as usize]).dot(n) < 0.0 { &mut crest } else { &mut corner };
                (list[a as usize], list[b as usize]) = (0.0, 0.0);
            }
        }
    }
    for list in [&mut crest, &mut corner] {
        let mut again = list.contains(&0.0);
        while again {
            again = false;
            for t in &m.tris {
                for k in 0..3 {
                    let (a, b) = (t[k] as usize, t[(k + 1) % 3] as usize);
                    // Más allá del doble de la profundidad ya no influye.
                    let near = list[a].min(list[b]);
                    if near < s.depth * 2.0 {
                        let d = near + m.verts[a].distance(m.verts[b]);
                        if d < list[a].max(list[b]) - 1e-9 {
                            let far = if list[a] > list[b] { a } else { b };
                            list[far] = d;
                            again = true;
                        }
                    }
                }
            }
        }
    }

    let (height, period) = Height::new(s, limit)?;
    if s.image.is_none() && limit > s.size / 8.0 {
        warnings.push("El dibujo es muy pequeño para este detalle: sube el tamaño o el detalle.".into());
    }
    let mid = DVec3::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0, (lo.z + hi.z) / 2.0);
    let around = s.projection == Projection::Cylinder;
    // Girar en un cilindro rompería la costura: solo se admiten cuartos de vuelta.
    let turn = if around { (s.turn / 90.0).round() * 90.0 } else { s.turn }.to_radians();
    let spin = DVec2::new(turn.cos(), -turn.sin());
    let sample = |u: f64, v: f64| {
        let p = spin.rotate(DVec2::new(u, v));
        height.at(p.x, p.y)
    };
    // Repeticiones enteras en una vuelta.
    let (mut far, mut weight) = (0.0, 0.0);
    if around {
        for (t, _) in m.tris.iter().zip(&live).filter(|x| *x.1) {
            let p = m.tri(*t);
            let (c, a) = ((p[0] + p[1] + p[2]) / 3.0 - mid, (p[1] - p[0]).cross(p[2] - p[0]).length() * (1.0 - normal(p).z.abs()));
            far += c.x.hypot(c.y) * a;
            weight += a;
        }
    }
    let quarter = (turn / (PI / 2.0)).round() as i64 % 2 != 0;
    let pitch = if quarter { period[1] } else { period[0] };
    let laps = ((TAU * far / f64::max(weight, 1e-9)) / (s.size * pitch)).round().max(1.0) * pitch;
    let (right, up) = {
        let up = if view.z.abs() > 0.9 { DVec3::Y } else { DVec3::Z };
        let right = up.cross(view).normalize();
        (right, view.cross(right))
    };
    let moves: Vec<DVec3> = (0..m.verts.len()).into_par_iter().map(|i| {
        let n = sums[i].normalize_or_zero();
        if held[i] || n == DVec3::ZERO {
            return DVec3::ZERO;
        }
        let p = (m.verts[i] - mid) / s.size;
        let top = |k: DVec3| sample(p.x * k.z.signum(), p.y);
        let mut h = match s.projection {
            Projection::Flat => sample(p.dot(right), p.dot(up)),
            Projection::Cylinder => {
                let w = step(0.6, 0.8, n.z.abs());
                let side = if w < 1.0 { sample(p.y.atan2(p.x) / TAU * laps, p.z) } else { 0.0 };
                side * (1.0 - w) + if w > 0.0 { top(n) * w } else { 0.0 }
            }
            Projection::Box => {
                let w = n.abs().powf(6.0);
                let w = w / (w.x + w.y + w.z);
                let mut h = 0.0;
                if w.x > 0.01 { h += w.x * sample(p.y * n.x.signum(), p.z) }
                if w.y > 0.01 { h += w.y * sample(-p.x * n.y.signum(), p.z) }
                if w.z > 0.01 { h += w.z * top(n) }
                h
            }
        };
        if s.invert {
            h = 1.0 - h;
        }
        let d = s.depth * match s.relief { Relief::Out => h, Relief::In => h - 1.0, Relief::Both => h - 0.5 };
        n * (d * miter[i]).clamp(-0.65 * crest[i], 0.65 * corner[i])
    }).collect();
    let before: Vec<DVec3> = m.tris.par_iter().map(|t| normal(m.tri(*t))).collect();
    m.verts.iter_mut().zip(&moves).for_each(|(v, d)| *v += *d);
    // Se mide cuánto se solapa visto de frente: las astillas de unas micras que se dan la vuelta ni se notan.
    let folded: f64 = m.tris.par_iter().zip(&before).map(|(t, n)| {
        let p = m.tri(*t);
        (-(p[1] - p[0]).cross(p[2] - p[0]).dot(*n) * sign / 2.0).max(0.0)
    }).sum();
    if folded > area * 0.004 {
        warnings.push("En las curvas más cerradas el relieve se pisa a sí mismo: baja la profundidad.".into());
    }

    // La pintura pasa a los trozos nuevos.
    let mut pieces = vec![0u32; origin.len()];
    src.iter().for_each(|i| pieces[*i as usize] += 1);
    let inverse = input.matrix.inverse();
    let codes = input.codes.iter().map(|codes| {
        let trees: HashMap<u32, Painted> = (0..codes.len()).filter(|i| pieces[*i] > 1 && codes[*i].len() > 2).map(|i| (i as u32, Painted::new(&codes[i]))).collect();
        m.tris.iter().zip(&src).map(|(t, i)| match trees.get(i) {
            // Los centros se miden sobre la cara original, antes de desplazarla.
            Some(tree) => {
                let c = t.map(|v| m.verts[v as usize] - moves[v as usize]);
                paint::encode_solid(tree.at(origin[*i as usize], (c[0] + c[1] + c[2]) / 3.0))
            }
            None => codes[*i as usize].clone(),
        }).collect()
    }).collect();
    m.verts.par_iter_mut().for_each(|v| *v = inverse.transform_point3(*v));
    Ok(Output { mesh: m, codes, warnings })
}
