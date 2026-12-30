//! Pintura multimaterial con el formato `paint_color` de 3MF (procedencia: NOTICE.md).
//!
//! Cada triángulo lleva una cadena hexadecimal que codifica un árbol de subdivisión y se lee
//! de derecha a izquierda. Los 2 bits bajos de cada dígito son los lados partidos (0 = hoja);
//! en una hoja, los 2 bits altos son el filamento, y `11` indica que sigue otro dígito (+3).

use crate::{mesh::Mesh, ridge, Result};
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Filamentos (0 = el base de la pieza) de cada hoja del triángulo.
pub fn leaves(code: &str) -> Vec<u8> {
    let mut digits = code.bytes().rev().filter_map(|b| (b as char).to_digit(16));
    let mut out = Vec::new();
    // Nodos por leer; el árbol completo se recorre en profundidad, así que basta contarlos.
    let mut pending = 1usize;
    while pending > 0 {
        let Some(d) = digits.next() else { break };
        pending -= 1;
        let sides = d & 3;
        if sides != 0 {
            pending += sides as usize + 1;
        } else if d & 0b1100 == 0b1100 {
            out.push(digits.next().map_or(0, |n| n as u8 + 3));
        } else {
            out.push((d >> 2) as u8);
        }
    }
    out
}

/// Codifica un triángulo entero de un solo filamento.
pub fn encode_solid(filament: u8) -> String {
    match filament {
        0 => String::new(),
        1 | 2 => format!("{:X}", filament << 2),
        n => format!("{:X}C", (n - 3).min(15)),
    }
}

/// Filamento con más hojas: aproximación para el visor.
pub fn dominant(code: &str) -> u8 {
    let mut count = [0u32; 256];
    leaves(code).iter().for_each(|&s| count[s as usize] += 1);
    (0..=255u8).max_by_key(|&s| (count[s as usize], 255 - s)).unwrap_or(0)
}

/// Qué se pinta. Cada canal es un atributo distinto del 3MF, con la misma codificación.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    /// El estado es el filamento.
    Color,
    /// 1 fuerza y 2 bloquea.
    Support,
    /// 1 atrae la costura y 2 la aleja.
    Seam,
    /// 1 activa la piel rugosa.
    Fuzzy,
    /// Zona que llevará una textura. Es solo una marca de trabajo: no se guarda ni se lamina.
    Texture,
}

impl Channel {
    /// Los canales que forman parte de la pieza.
    pub const ALL: [Channel; 4] = [Channel::Color, Channel::Support, Channel::Seam, Channel::Fuzzy];

    pub fn attribute(self) -> &'static str {
        ["paint_color", "paint_supports", "paint_seam", "paint_fuzzy_skin", "paint_texture"][self as usize]
    }

    fn max(self) -> u8 {
        [16, 2, 2, 1, 1][self as usize]
    }
}

type Tri = [DVec3; 3];

/// Triángulo pintado, quizá dividido.
#[derive(Clone, Debug, PartialEq)]
enum Node {
    Leaf(u8),
    /// Lados partidos, vértice especial e hijos en el orden del formato.
    Split(u8, u8, Vec<Node>),
}

impl Node {
    fn parse(code: &str) -> Node {
        fn read(it: &mut dyn Iterator<Item = u32>, depth: u32) -> Node {
            let Some(d) = it.next() else { return Node::Leaf(0) };
            let sides = d & 3;
            if sides == 0 || depth > 40 {
                return Node::Leaf(if d >> 2 == 3 { it.next().map_or(0, |n| n as u8 + 3) } else { (d >> 2) as u8 });
            }
            // El formato guarda los hijos del último al primero.
            let mut kids: Vec<Node> = (0..=sides).map(|_| read(it, depth + 1)).collect();
            kids.reverse();
            Node::Split(sides as u8, (d >> 2) as u8 % 3, kids)
        }
        read(&mut code.bytes().rev().filter_map(|b| (b as char).to_digit(16)), 0)
    }

    fn code(&self) -> String {
        fn write(n: &Node, out: &mut Vec<u32>) {
            match n {
                Node::Leaf(s) if *s >= 3 => out.extend([12, *s as u32 - 3]),
                Node::Leaf(s) => out.push((*s as u32) << 2),
                Node::Split(sides, special, kids) => {
                    out.push(*sides as u32 | (*special as u32) << 2);
                    kids.iter().rev().for_each(|k| write(k, out));
                }
            }
        }
        if *self == Node::Leaf(0) {
            return String::new();
        }
        let mut out = Vec::new();
        write(self, &mut out);
        out.iter().rev().filter_map(|d| char::from_digit(*d, 16)).map(|c| c.to_ascii_uppercase()).collect()
    }

    fn each(&self, t: Tri, f: &mut dyn FnMut(Tri, u8)) {
        match self {
            Node::Leaf(s) => f(t, *s),
            Node::Split(sides, special, kids) => kids.iter().zip(children(t, *sides, *special)).for_each(|(k, t)| k.each(t, f)),
        }
    }

    fn replace(&mut self, from: u8, to: u8) {
        match self {
            Node::Leaf(s) if *s == from => *s = to,
            Node::Leaf(_) => {}
            Node::Split(.., kids) => kids.iter_mut().for_each(|k| k.replace(from, to)),
        }
        self.collapse();
    }

    fn has(&self, state: u8) -> bool {
        match self {
            Node::Leaf(s) => *s == state,
            Node::Split(.., kids) => kids.iter().any(|k| k.has(state)),
        }
    }

    /// Un triángulo dividido en partes iguales vuelve a ser uno.
    fn collapse(&mut self) {
        if let Node::Split(.., kids) = self {
            if let Node::Leaf(s) = kids[0] {
                if kids.iter().all(|k| *k == Node::Leaf(s)) {
                    *self = Node::Leaf(s);
                }
            }
        }
    }

    fn brush(&mut self, t: Tri, b: &Brush, state: u8, limit: f64, depth: u32) {
        if *self == Node::Leaf(state) || !b.touches(&t) {
            return;
        }
        if t.iter().all(|v| b.inside(*v)) {
            *self = Node::Leaf(state);
            return;
        }
        if let Node::Leaf(old) = *self {
            // Partir solo los lados largos evita triángulos cada vez más estrechos.
            let len = [0, 1, 2].map(|k| t[k].distance(t[(k + 1) % 3]));
            let max = len[0].max(len[1]).max(len[2]);
            if max <= limit || depth >= 16 {
                if b.inside((t[0] + t[1] + t[2]) / 3.0) {
                    *self = Node::Leaf(state);
                }
                return;
            }
            let cut = len.map(|l| l > limit && l > max * 0.5);
            let sides = cut.iter().filter(|c| **c).count() as u8;
            // Con un lado partido, el especial es el vértice opuesto; con dos, el opuesto al lado entero.
            let special = match sides {
                1 => (cut.iter().position(|c| *c).unwrap_or(0) + 2) % 3,
                2 => (cut.iter().position(|c| !*c).unwrap_or(0) + 2) % 3,
                _ => 0,
            };
            *self = Node::Split(sides, special as u8, vec![Node::Leaf(old); sides as usize + 1]);
        }
        if let Node::Split(sides, special, kids) = self {
            for (k, t) in kids.iter_mut().zip(children(t, *sides, *special)) {
                k.brush(t, b, state, limit, depth + 1);
            }
        }
        self.collapse();
    }
}

/// Pintura de un triángulo, para consultarla punto a punto.
pub struct Painted(Node);

impl Painted {
    pub fn new(code: &str) -> Self {
        Painted(Node::parse(code))
    }

    /// Estado en un punto del triángulo.
    pub fn at(&self, mut t: Tri, p: DVec3) -> u8 {
        let mut node = &self.0;
        loop {
            match node {
                Node::Leaf(s) => return *s,
                Node::Split(sides, special, kids) => {
                    // El hijo en el que el punto queda más adentro.
                    let depth = |t: &Tri| {
                        let n = (t[1] - t[0]).cross(t[2] - t[0]);
                        (0..3).map(|k| (t[(k + 1) % 3] - t[k]).cross(p - t[k]).dot(n) / n.length_squared().max(1e-30)).fold(f64::MAX, f64::min)
                    };
                    let Some((kid, tri)) = kids.iter().zip(children(t, *sides, *special)).max_by(|a, b| depth(&a.1).total_cmp(&depth(&b.1))) else { return 0 };
                    (node, t) = (kid, tri);
                }
            }
        }
    }
}

/// Hijos de un triángulo con el mismo reparto que `TriangleSelector::perform_split`.
fn children(t: Tri, sides: u8, special: u8) -> Vec<Tri> {
    let [a, b, c] = [0, 1, 2].map(|k| t[(special as usize + k) % 3]);
    let (ab, bc, ca) = ((a + b) / 2.0, (b + c) / 2.0, (c + a) / 2.0);
    match sides {
        1 => vec![[a, b, bc], [bc, c, a]],
        2 => vec![[a, ab, ca], [ab, b, ca], [b, c, ca]],
        _ => vec![[a, ab, ca], [ab, b, bc], [bc, c, ca], [ab, bc, ca]],
    }
}

/// Pincel, en las mismas coordenadas que los triángulos.
#[derive(Clone, Copy, Debug)]
pub enum Brush {
    Sphere { center: DVec3, radius: f64 },
    /// Cilindro en la dirección de la vista: pinta lo que se ve bajo el cursor.
    Circle { center: DVec3, dir: DVec3, radius: f64 },
    Height { from: f64, to: f64 },
}

impl Brush {
    fn flat(&self, v: DVec3) -> DVec3 {
        match self {
            Brush::Circle { center, dir, .. } => v - *dir * (v - *center).dot(*dir),
            _ => v,
        }
    }

    fn inside(&self, v: DVec3) -> bool {
        match self {
            Brush::Sphere { center, radius } | Brush::Circle { center, radius, .. } => self.flat(v).distance(*center) <= *radius,
            Brush::Height { from, to } => (*from..=*to).contains(&v.z),
        }
    }

    fn touches(&self, t: &Tri) -> bool {
        match self {
            Brush::Sphere { center, radius } | Brush::Circle { center, radius, .. } => nearest(*center, t.map(|v| self.flat(v))).distance(*center) <= *radius,
            Brush::Height { from, to } => t.iter().any(|v| v.z >= *from) && t.iter().any(|v| v.z <= *to),
        }
    }
}

/// Punto de un triángulo más cercano a otro dado.
pub(crate) fn nearest(p: DVec3, [a, b, c]: Tri) -> DVec3 {
    let n = (b - a).cross(c - a);
    if n.length_squared() > 1e-18 {
        let inside = [(a, b), (b, c), (c, a)].iter().all(|(u, v)| (*v - *u).cross(p - *u).dot(n) >= 0.0);
        if inside {
            return p - n * ((p - a).dot(n) / n.length_squared());
        }
    }
    [(a, b), (b, c), (c, a)]
        .map(|(u, v)| {
            let d = v - u;
            u + d * ((p - u).dot(d) / d.length_squared().max(1e-18)).clamp(0.0, 1.0)
        })
        .into_iter()
        .min_by(|x, y| x.distance_squared(p).total_cmp(&y.distance_squared(p)))
        .unwrap_or(a)
}

/// Vecino de cada triángulo por cada lado; `u32::MAX` si no hay.
pub fn neighbours(m: &Mesh) -> Vec<[u32; 3]> {
    let mut open: HashMap<(u32, u32), (u32, usize)> = HashMap::with_capacity(m.tris.len() * 2);
    let mut out = vec![[u32::MAX; 3]; m.tris.len()];
    for (i, t) in m.tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            match open.remove(&(b, a)) {
                Some((j, l)) => {
                    out[i][k] = j;
                    out[j as usize][l] = i as u32;
                }
                None => {
                    open.insert((a, b), (i as u32, k));
                }
            }
        }
    }
    out
}

/// Recorre desde un triángulo los vecinos que cumplen la condición (desde, hacia).
fn flood(near: &[[u32; 3]], start: usize, mut go: impl FnMut(usize, usize) -> bool) -> Vec<usize> {
    let mut seen = HashSet::from([start]);
    let mut list = vec![start];
    let mut i = 0;
    while i < list.len() {
        let from = list[i];
        i += 1;
        for &n in &near[from] {
            let n = n as usize;
            if n < near.len() && !seen.contains(&n) && go(from, n) {
                seen.insert(n);
                list.push(n);
            }
        }
    }
    list
}

/// Herramienta de pintura. Los puntos van en coordenadas de la cama.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Tool {
    /// `dir` es la dirección de la vista; sin ella el pincel es una esfera.
    Brush { hits: Vec<(usize, [f64; 3])>, radius: f64, dir: Option<[f64; 3]> },
    /// Zona continua sin cambios bruscos de orientación.
    Smart { tri: usize, angle: f64 },
    /// Zona continua del mismo color.
    Bucket { tri: usize },
    Height { from: f64, to: f64 },
    /// Caras con voladizo por debajo de este ángulo respecto a la horizontal.
    Overhang { angle: f64 },
    /// Líneas en relieve.
    Relief { spec: ridge::Spec },
    All,
}

/// Aplica una herramienta. `codes` tiene un elemento por triángulo.
pub fn apply(m: &Mesh, matrix: &DMat4, near: &[[u32; 3]], codes: &mut [String], channel: Channel, tool: &Tool, state: u8) -> Result<()> {
    if state > channel.max() {
        return Err(format!("Solo se admiten {} filamentos al pintar.", channel.max()));
    }
    if codes.len() != m.tris.len() || near.len() != m.tris.len() {
        return Err("La pintura no corresponde a esta malla.".into());
    }
    let mirrored = matrix.determinant() < 0.0;
    let world = |i: usize| m.tri(m.tris[i]).map(|v| matrix.transform_point3(v));
    let normal = |i: usize| {
        let [a, b, c] = world(i);
        let n = (b - a).cross(c - a).normalize_or_zero();
        if mirrored { -n } else { n }
    };
    let check = |i: usize| if i < m.tris.len() { Ok(i) } else { Err("Ese triángulo ya no existe.".to_string()) };
    let solid = encode_solid(state);
    let paint = |codes: &mut [String], i: usize, b: &Brush, limit: f64| {
        let mut n = Node::parse(&codes[i]);
        n.brush(world(i), b, state, limit, 0);
        codes[i] = n.code();
    };
    match tool {
        Tool::Brush { hits, radius, dir } => {
            let radius = radius.clamp(0.05, 100.0);
            let limit = (radius / 8.0).clamp(0.08, 0.6);
            for (tri, at) in hits {
                let center = DVec3::from(*at);
                let brush = match dir.map(|d| DVec3::from(d).normalize_or_zero()).filter(|d| *d != DVec3::ZERO) {
                    Some(dir) => Brush::Circle { center, dir, radius },
                    None => Brush::Sphere { center, radius },
                };
                let list = flood(near, check(*tri)?, |_, n| {
                    // Con el pincel plano no se pinta la cara de atrás.
                    let faces = if let Brush::Circle { dir, .. } = brush { normal(n).dot(dir) < 0.0 } else { true };
                    faces && brush.touches(&world(n))
                });
                list.into_iter().for_each(|i| paint(codes, i, &brush, limit));
            }
        }
        Tool::Smart { tri, angle } => {
            let min = angle.clamp(0.0, 180.0).to_radians().cos() - 1e-9;
            for i in flood(near, check(*tri)?, |a, b| normal(a).dot(normal(b)) >= min) {
                codes[i] = solid.clone();
            }
        }
        Tool::Bucket { tri } => {
            let from = dominant(&codes[check(*tri)?]);
            let list = flood(near, *tri, |_, n| Node::parse(&codes[n]).has(from));
            for i in list {
                let mut n = Node::parse(&codes[i]);
                n.replace(from, state);
                codes[i] = n.code();
            }
        }
        Tool::Height { from, to } => {
            let brush = Brush::Height { from: from.min(*to), to: from.max(*to) };
            (0..m.tris.len()).filter(|i| brush.touches(&world(*i))).collect::<Vec<_>>().into_iter().for_each(|i| paint(codes, i, &brush, 0.2));
        }
        Tool::Overhang { angle } => {
            // Una cara horizontal hacia abajo está a 0°.
            let max = -angle.clamp(0.0, 90.0).to_radians().cos() + 1e-9;
            for i in 0..m.tris.len() {
                if normal(i).z < max && world(i).iter().any(|v| v.z > 0.05) {
                    codes[i] = solid.clone();
                }
            }
        }
        Tool::Relief { spec } => {
            let hits = ridge::detect(&m.transformed(matrix), near, spec)?;
            if !hits.contains(&true) {
                return Err("No he encontrado líneas en relieve. Prueba con más sensibilidad o indica el ancho de las líneas.".into());
            }
            for (i, hit) in hits.into_iter().enumerate() {
                if hit {
                    codes[i] = solid.clone();
                }
            }
        }
        Tool::All => codes.fill(solid),
    }
    Ok(())
}

/// Trozos pintados de una malla, con su estado.
pub fn facets(m: &Mesh, codes: &[String]) -> Vec<(u8, Tri)> {
    let mut out = Vec::new();
    for (t, code) in m.tris.iter().zip(codes).filter(|x| !x.1.is_empty()) {
        Node::parse(code).each(m.tri(*t), &mut |t, s| if s > 0 { out.push((s, t)) });
    }
    out
}

/// Lo mismo con el filamento de base incluido, para dibujar triángulos divididos.
pub fn leaf_facets(tri: Tri, code: &str) -> Vec<(u8, Tri)> {
    let mut out = Vec::new();
    Node::parse(code).each(tri, &mut |t, s| out.push((s, t)));
    out
}

/// Como `leaf_facets`, pero sin bajar de triángulos de lado `min`: ahí queda el color que más ocupa.
pub fn coarse_facets(tri: Tri, code: &str, min: f64) -> Vec<(u8, Tri)> {
    fn walk(n: &Node, t: Tri, min: f64, out: &mut Vec<(u8, Tri)>) {
        match n {
            Node::Leaf(s) => out.push((*s, t)),
            Node::Split(sides, special, kids) if t[0].distance(t[1]).max(t[1].distance(t[2])).max(t[2].distance(t[0])) > min => {
                kids.iter().zip(children(t, *sides, *special)).for_each(|(k, t)| walk(k, t, min, out));
            }
            _ => {
                let mut area = [0.0f64; 256];
                n.each(t, &mut |t, s| area[s as usize] += (t[1] - t[0]).cross(t[2] - t[0]).length());
                out.push(((0..=255u8).max_by(|a, b| area[*a as usize].total_cmp(&area[*b as usize]).then(b.cmp(a))).unwrap_or(0), t));
            }
        }
    }
    let mut out = Vec::new();
    walk(&Node::parse(code), tri, min, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codigos_de_filamento() {
        // Tabla de códigos del formato: "", 4, 8, 0C, 1C, 2C…
        for (n, s) in [(0, ""), (1, "4"), (2, "8"), (3, "0C"), (4, "1C"), (5, "2C")] {
            assert_eq!(encode_solid(n), s);
            if n > 0 {
                assert_eq!(leaves(s), vec![n]);
            }
        }
        // Raíz partida en 2 (1 lado): hojas 1 y 2.
        assert_eq!(leaves("841"), vec![1, 2]);
        assert_eq!(dominant("8841"), 1);
        assert_eq!(dominant("8842"), 2);
    }

    #[test]
    fn arbol_ida_y_vuelta() {
        for c in ["", "4", "8", "0C", "841", "8842", "0C8443", "48411"] {
            assert_eq!(Node::parse(c).code(), c, "{c}");
        }
        // El orden de los hijos es el del formato: el primero leído es el último.
        assert_eq!(Node::parse("841"), Node::Split(1, 0, vec![Node::Leaf(2), Node::Leaf(1)]));
        // Los hijos cubren el triángulo exactamente, sin cambiar la orientación.
        let t = [DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0), DVec3::new(1.0, 3.0, 0.0)];
        let area = |t: Tri| (t[1] - t[0]).cross(t[2] - t[0]).z / 2.0;
        for sides in 1..=3 {
            for special in 0..3 {
                let kids = children(t, sides, special);
                assert!(kids.iter().all(|k| area(*k) > 0.0));
                assert!((kids.iter().map(|k| area(*k)).sum::<f64>() - 6.0).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn pincel_y_rellenos() {
        let m = Mesh::cuboid(DVec3::ZERO, DVec3::splat(20.0));
        let near = neighbours(&m);
        assert!(near.iter().flatten().all(|n| *n != u32::MAX));
        let mut codes = vec![String::new(); 12];
        let top = (0..12).find(|i| m.tri(m.tris[*i]).iter().all(|v| v.z == 20.0)).unwrap();
        let area = |codes: &[String], s: u8| facets(&m, codes).iter().filter(|f| f.0 == s).map(|(_, t)| (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0).sum::<f64>();
        let brush = |at: [f64; 3], dir| Tool::Brush { hits: vec![(top, at)], radius: 4.0, dir };
        apply(&m, &DMat4::IDENTITY, &near, &mut codes, Channel::Color, &brush([10.0, 10.0, 20.0], None), 3).unwrap();
        assert!((area(&codes, 3) / (16.0 * std::f64::consts::PI) - 1.0).abs() < 0.03, "{}", area(&codes, 3));
        // Borrar lo deja limpio.
        apply(&m, &DMat4::IDENTITY, &near, &mut codes, Channel::Color, &Tool::Brush { hits: vec![(top, [10.0, 10.0, 20.0])], radius: 5.0, dir: None }, 0).unwrap();
        assert_eq!(area(&codes, 3), 0.0);
        // En una esquina la esfera pinta tres caras; visto desde arriba, solo una.
        apply(&m, &DMat4::IDENTITY, &near, &mut codes, Channel::Color, &brush([20.0, 20.0, 20.0], Some([0.0, 0.0, -1.0])), 1).unwrap();
        assert!(facets(&m, &codes).iter().all(|(_, t)| t.iter().all(|v| v.z == 20.0)));
        let one = area(&codes, 1);
        apply(&m, &DMat4::IDENTITY, &near, &mut codes, Channel::Color, &brush([20.0, 20.0, 20.0], None), 1).unwrap();
        assert!((area(&codes, 1) / one - 3.0).abs() < 0.05);
        apply(&m, &DMat4::IDENTITY, &near, &mut codes, Channel::Color, &Tool::Smart { tri: top, angle: 30.0 }, 2).unwrap();
        assert!((area(&codes, 2) - 400.0).abs() < 1e-9);
        apply(&m, &DMat4::IDENTITY, &near, &mut codes, Channel::Color, &Tool::Bucket { tri: top }, 5).unwrap();
        assert!((area(&codes, 5) - 400.0).abs() < 1e-9 && area(&codes, 2) == 0.0);
        codes.fill(String::new());
        apply(&m, &DMat4::IDENTITY, &near, &mut codes, Channel::Color, &Tool::Height { from: 5.0, to: 9.0 }, 1).unwrap();
        assert!((area(&codes, 1) / 320.0 - 1.0).abs() < 0.04, "{}", area(&codes, 1));
        assert!(apply(&m, &DMat4::IDENTITY, &near, &mut codes, Channel::Seam, &Tool::All, 3).is_err());
    }
}
