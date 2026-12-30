//! Convierte el color pintado en piezas que se imprimen aparte y se pegan.
//!
//! El color mayoritario es el cuerpo. Cada zona de otro color recibe grosor hacia dentro, y en el
//! cuerpo queda un hueco con su forma: ese hueco es el anclaje. Todo se construye con los propios
//! triángulos de la pieza, sin booleanas, así que la superficie visible no cambia y un modelo con
//! defectos no lo impide.

use crate::{
    mesh::{Mesh, MeshReport},
    ops::{boolean, BoolOp},
    Result,
};
use glam::DVec3;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
    hash::{BuildHasherDefault, Hasher},
};

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Spec {
    /// Grosor de las piezas de color.
    pub depth: f64,
    /// Hueco para el pegamento, por lado y en el fondo.
    pub clearance: f64,
    /// Lo más estrecho que se puede imprimir y pegar. Lo que no llega se queda en el cuerpo.
    pub min_width: f64,
    /// Añade un pasador bajo las piezas en las que cabe.
    pub pins: bool,
    /// Conserva el objeto original.
    pub keep_original: bool,
}

impl Default for Spec {
    fn default() -> Self {
        Spec { depth: 2.0, clearance: 0.15, min_width: 1.6, pins: true, keep_original: true }
    }
}

impl Spec {
    /// Tamaño de triángulo con el que se trabaja: más detalle no se vería impreso.
    pub fn fine(&self) -> f64 {
        self.min_width / 7.0
    }

    pub fn validate(&self) -> Result<()> {
        if !(0.8..=20.0).contains(&self.depth) || !(0.0..=1.0).contains(&self.clearance) || !(0.4..=50.0).contains(&self.min_width) {
            return Err("El grosor debe estar entre 0,8 y 20 mm, la holgura entre 0 y 1 mm y el ancho mínimo entre 0,4 y 50 mm.".into());
        }
        if self.clearance * 2.0 >= self.min_width * 0.6 {
            return Err("La holgura es demasiado grande para piezas de ese ancho mínimo.".into());
        }
        Ok(())
    }
}

/// Más piezas que estas no se pueden manejar ni colocar.
const MAX_PIECES: usize = 150;
/// Por debajo de este grosor una pieza no se sostiene.
const THIN: f64 = 0.6;

pub struct Piece {
    pub filament: u8,
    pub mesh: Mesh,
    /// Hacia dónde mira; se imprime con este lado hacia arriba.
    pub up: DVec3,
    /// Pasador que no se ha podido fundir con la pieza.
    pub pin: Option<Mesh>,
}

pub struct Output {
    pub base: u8,
    pub body: Mesh,
    /// Huecos de los pasadores.
    pub holes: Vec<Mesh>,
    pub pieces: Vec<Piece>,
    pub report: Report,
}

/// Qué parte de lo pintado se puede separar.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub pieces: usize,
    pub pins: usize,
    pub painted_mm2: f64,
    /// Lo que acaba en piezas aparte.
    pub kept_mm2: f64,
    /// Zonas de color que se quedan en el cuerpo por finas o pequeñas.
    pub left_out: usize,
    /// Por qué escala habría que multiplicar la pieza y qué parte del color saldría entonces.
    pub scales: Vec<[f64; 2]>,
    pub body: MeshReport,
    pub open_pieces: usize,
}

/// Hash rápido para índices y coordenadas: son datos propios y aquí se hacen millones de consultas.
#[derive(Default)]
struct Quick(u64);

impl Hasher for Quick {
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|b| self.write_u64(*b as u64));
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(n as u64);
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95);
        self.0 ^= self.0 >> 32;
    }
    fn write_i32(&mut self, n: i32) {
        self.write_u64(n as u32 as u64);
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }
    fn finish(&self) -> u64 {
        self.0.wrapping_mul(0x9e37_79b9_7f4a_7c15)
    }
}

type HashMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<Quick>>;
type HashSet<K> = std::collections::HashSet<K, BuildHasherDefault<Quick>>;
type Tri = [DVec3; 3];

fn bits(v: DVec3) -> [u64; 3] {
    v.to_array().map(|c| (c + 0.0).to_bits())
}

fn cross(t: &Tri) -> DVec3 {
    (t[1] - t[0]).cross(t[2] - t[0])
}

/// Parte los triángulos hasta que ningún vértice conocido quede en mitad de un lado.
fn conform(tris: Vec<(Tri, u8)>, known: &HashSet<[u64; 3]>) -> Vec<(Tri, u8)> {
    fn split(t: Tri, s: u8, known: &HashSet<[u64; 3]>, out: &mut Vec<(Tri, u8)>, depth: u32) {
        let cut = (0..3).filter(|&k| known.contains(&bits((t[k] + t[(k + 1) % 3]) / 2.0))).max_by(|&a, &b| t[a].distance_squared(t[(a + 1) % 3]).total_cmp(&t[b].distance_squared(t[(b + 1) % 3])));
        match cut {
            Some(k) if depth < 40 => {
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                let m = (a + b) / 2.0;
                split([a, m, c], s, known, out, depth + 1);
                split([m, b, c], s, known, out, depth + 1);
            }
            _ => out.push((t, s)),
        }
    }
    let mut out = Vec::with_capacity(tris.len());
    tris.into_iter().for_each(|(t, s)| split(t, s, known, &mut out, 0));
    out
}

/// Malla con un color por cara, sin caras de dos colores y con las zonas pintadas bien divididas.
struct Skin {
    mesh: Mesh,
    color: Vec<u8>,
    area: Vec<f64>,
    base: u8,
}

fn skin(soup: Vec<(Tri, u8)>, fine: f64) -> Result<Skin> {
    let mut total: BTreeMap<u8, f64> = BTreeMap::new();
    soup.iter().for_each(|(t, s)| *total.entry(*s).or_default() += cross(t).length() / 2.0);
    if total.len() < 2 {
        return Err("La pieza es de un solo color: no hay nada que separar.".into());
    }
    let base = *total.iter().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
    let painted: f64 = total.iter().filter(|x| *x.0 != base).map(|x| x.1).sum();
    let mut known: HashSet<[u64; 3]> = soup.iter().flat_map(|x| x.0).map(bits).collect();
    let mut soup = conform(soup, &known);
    let fine = fine.max((painted / 60_000.0).sqrt());
    for _ in 0..16 {
        let mut more = false;
        for (t, _) in soup.iter().filter(|x| x.1 != base) {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                if a.distance(b) > fine * 1.5 {
                    more |= known.insert(bits((a + b) / 2.0));
                }
            }
        }
        if !more {
            break;
        }
        soup = conform(soup, &known);
    }
    let mut mesh = Mesh::default();
    let mut ids: HashMap<[u64; 3], u32> = HashMap::with_capacity_and_hasher(soup.len(), Default::default());
    let mut color = Vec::with_capacity(soup.len());
    for (t, s) in soup {
        let t = t.map(|v| *ids.entry(bits(v)).or_insert_with(|| { mesh.verts.push(v); mesh.verts.len() as u32 - 1 }));
        if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
            mesh.tris.push(t);
            color.push(s);
        }
    }
    let area = mesh.tris.iter().map(|t| cross(&mesh.tri(*t)).length() / 2.0).collect();
    Ok(Skin { mesh, color, area, base })
}

/// Distancia por la superficie desde unos vértices, y de cuál se viene.
fn spread(m: &Mesh, tris: &[usize], from: impl Iterator<Item = u32>, limit: f64) -> HashMap<u32, (f64, u32)> {
    let mut next: HashMap<u32, Vec<u32>> = HashMap::default();
    for t in tris.iter().map(|i| m.tris[*i]) {
        for k in 0..3 {
            next.entry(t[k]).or_default().extend([t[(k + 1) % 3], t[(k + 2) % 3]]);
        }
    }
    let mut out: HashMap<u32, (f64, u32)> = HashMap::default();
    let mut queue = BinaryHeap::new();
    // Distancias en unidades enteras para poder ordenarlas.
    let unit = |d: f64| (d * 1e7) as u64;
    for v in from {
        out.insert(v, (0.0, v));
        queue.push(Reverse((0, v)));
    }
    while let Some(Reverse((d, v))) = queue.pop() {
        let (at, root) = out[&v];
        if d > unit(at) {
            continue;
        }
        for &n in next.get(&v).into_iter().flatten() {
            let far = at + m.verts[v as usize].distance(m.verts[n as usize]);
            if far <= limit && out.get(&n).is_none_or(|o| unit(far) < unit(o.0)) {
                out.insert(n, (far, root));
                queue.push(Reverse((unit(far), n)));
            }
        }
    }
    out
}

/// Lados de unas caras que no comparten entre ellas: el borde de la zona, en su sentido.
fn rim(m: &Mesh, tris: &[usize]) -> Vec<(u32, u32)> {
    let mut count: HashMap<(u32, u32), i32> = HashMap::with_capacity_and_hasher(tris.len() * 3, Default::default());
    let mut order = Vec::with_capacity(tris.len() * 3);
    for t in tris.iter().map(|i| m.tris[*i]) {
        for k in 0..3 {
            let e = (t[k], t[(k + 1) % 3]);
            *count.entry(e).or_default() += 1;
            order.push(e);
        }
    }
    let mut out = Vec::new();
    for e in order {
        let back = count.get(&(e.1, e.0)).copied().unwrap_or(0);
        let own = count.get_mut(&e).unwrap();
        // Cada lado se empareja con uno de vuelta; los que sobran son borde.
        if *own > back {
            *own -= 1;
            out.push(e);
        }
    }
    out
}

/// Grupos de caras unidas por un lado que cumplen la condición.
fn connected(m: &Mesh, tris: &[usize], same: impl Fn(usize, usize) -> bool) -> Vec<Vec<usize>> {
    let mut open: HashMap<(u32, u32), Vec<usize>> = HashMap::with_capacity_and_hasher(tris.len() * 3, Default::default());
    for (i, t) in tris.iter().map(|i| (*i, m.tris[*i])) {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            open.entry((a.min(b), a.max(b))).or_default().push(i);
        }
    }
    let mut seen: HashSet<usize> = HashSet::with_capacity_and_hasher(tris.len(), Default::default());
    let mut out = Vec::new();
    for &start in tris {
        if !seen.insert(start) {
            continue;
        }
        let (mut list, mut i) = (vec![start], 0);
        while i < list.len() {
            let t = m.tris[list[i]];
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                for &n in &open[&(a.min(b), a.max(b))] {
                    if !seen.contains(&n) && same(list[i], n) {
                        seen.insert(n);
                        list.push(n);
                    }
                }
            }
            i += 1;
        }
        out.push(list);
    }
    out
}

/// De una zona de color, lo que tiene al menos `width` de ancho.
fn wide(m: &Mesh, tris: &[usize], width: f64) -> Vec<usize> {
    let edge: HashSet<u32> = rim(m, tris).into_iter().flat_map(|e| [e.0, e.1]).collect();
    if edge.is_empty() {
        return tris.to_vec();
    }
    let deep = spread(m, tris, edge.iter().copied(), f64::MAX);
    let core = deep.iter().filter(|x| x.1.0 >= width * 0.5).map(|x| *x.0);
    let near = spread(m, tris, core, width * 0.75);
    tris.iter().copied().filter(|i| m.tris[*i].iter().all(|v| near.contains_key(v))).collect()
}

/// Caras que se pueden convertir en piezas, agrupadas por zona, y cuántas zonas se descartan.
fn zones(s: &Skin, width: f64) -> (Vec<Vec<usize>>, usize) {
    let all: Vec<usize> = (0..s.color.len()).filter(|i| s.color[*i] != s.base).collect();
    let areas = connected(&s.mesh, &all, |a, b| s.color[a] == s.color[b]);
    let total = areas.len();
    let res: Vec<Vec<Vec<usize>>> = areas.par_iter().map(|z| {
        let keep = wide(&s.mesh, z, width);
        connected(&s.mesh, &keep, |_, _| true).into_iter().filter(|z| z.iter().map(|i| s.area[*i]).sum::<f64>() >= width * width * 1.5).collect()
    }).collect();
    let empty = res.iter().filter(|z| z.is_empty()).count();
    let mut out: Vec<Vec<usize>> = res.into_iter().flatten().collect();
    let size = |z: &Vec<usize>| z.iter().map(|i| s.area[*i]).sum::<f64>();
    out.sort_by(|a, b| size(b).total_cmp(&size(a)).then(a[0].cmp(&b[0])));
    (out, empty.min(total))
}

/// Qué parte del color se podría separar si la pieza fuera más grande.
fn scales(s: &Skin, width: f64) -> Vec<[f64; 2]> {
    let total: f64 = (0..s.color.len()).filter(|i| s.color[*i] != s.base).map(|i| s.area[i]).sum();
    [1.0, 1.5, 2.0, 3.0, 4.0, 6.0].par_iter().map(|k| [*k, zones(s, width / k).0.iter().flatten().map(|i| s.area[*i]).sum::<f64>() / total.max(1e-9)]).collect()
}

/// Rejilla de triángulos para saber cuánto material hay detrás de un punto.
struct Solid<'a> {
    m: &'a Mesh,
    cell: f64,
    cells: HashMap<[i32; 3], Vec<u32>>,
}

impl<'a> Solid<'a> {
    fn new(m: &'a Mesh, cell: f64) -> Self {
        let mut cells: HashMap<[i32; 3], Vec<u32>> = HashMap::default();
        for (i, t) in m.tris.iter().enumerate() {
            let t = m.tri(*t);
            let lo = (t[0].min(t[1]).min(t[2]) / cell).floor().as_ivec3();
            let hi = (t[0].max(t[1]).max(t[2]) / cell).floor().as_ivec3();
            let n = cross(&t).normalize_or_zero();
            for x in lo.x..=hi.x {
                for y in lo.y..=hi.y {
                    for z in lo.z..=hi.z {
                        // Un triángulo grande no toca todas las celdas de su caja.
                        let c = (DVec3::new(x as f64, y as f64, z as f64) + 0.5) * cell;
                        if (c - t[0]).dot(n).abs() <= cell * 0.9 {
                            cells.entry([x, y, z]).or_default().push(i as u32);
                        }
                    }
                }
            }
        }
        Solid { m, cell, cells }
    }

    /// Distancia hasta salir de la pieza, o `limit` si no se sale antes.
    fn thickness(&self, p: DVec3, dir: DVec3, limit: f64) -> f64 {
        let mut best = limit;
        let mut last = [i32::MIN; 3];
        let steps = (limit / self.cell * 3.0).ceil() as usize;
        for i in 0..=steps {
            let at = i as f64 * self.cell / 3.0;
            if at > best + self.cell {
                break;
            }
            let c = ((p + dir * at) / self.cell).floor().as_ivec3().to_array();
            if c == last {
                continue;
            }
            last = c;
            for &t in self.cells.get(&c).into_iter().flatten() {
                let [a, b, c] = self.m.tri(self.m.tris[t as usize]);
                let (u, v) = (b - a, c - a);
                let n = u.cross(v);
                let d = n.dot(dir);
                // Solo cuentan las caras por las que se sale.
                if d <= 1e-12 {
                    continue;
                }
                let far = n.dot(a - p) / d;
                if far < 1e-3 || far >= best {
                    continue;
                }
                let q = p + dir * far;
                if [(a, b), (b, c), (c, a)].iter().all(|(s, e)| (*e - *s).cross(q - *s).dot(n) >= -1e-9 * n.length()) {
                    best = far;
                }
            }
        }
        best
    }
}

fn mean_normal(m: &Mesh, tris: &[usize]) -> DVec3 {
    tris.iter().map(|i| cross(&m.tri(m.tris[*i]))).sum::<DVec3>().normalize_or_zero()
}

/// Divide una zona que da la vuelta a la pieza en trozos que se puedan meter en su hueco.
fn insertable(s: &Skin, zone: Vec<usize>, normal: &HashMap<u32, DVec3>, width: f64) -> Vec<Vec<usize>> {
    let m = &s.mesh;
    let face = |i: usize| m.tris[i].iter().map(|v| normal[v]).sum::<DVec3>().normalize_or_zero();
    let mut done = Vec::new();
    let mut todo = vec![(zone, 0)];
    while let Some((z, depth)) = todo.pop() {
        let d = mean_normal(m, &z);
        let total: f64 = z.iter().map(|i| s.area[*i]).sum();
        // Una pared vertical entra bien; lo que mira hacia abajo se engancharía.
        let turned: f64 = z.iter().filter(|i| face(**i).dot(d) < -0.05).map(|i| s.area[*i]).sum();
        if d != DVec3::ZERO && turned <= total * 0.02 || depth > 5 {
            done.push(z);
            continue;
        }
        // Dos grupos según hacia dónde miran, con la posición como desempate para que salgan enteros.
        let far = |from: DVec3| z.iter().map(|i| face(*i)).min_by(|a, b| a.dot(from).total_cmp(&b.dot(from))).unwrap_or(DVec3::Z);
        let mut a = far(if d == DVec3::ZERO { DVec3::Z } else { d });
        let mut b = far(a);
        for _ in 0..12 {
            let (mut x, mut y) = (DVec3::ZERO, DVec3::ZERO);
            for i in &z {
                let n = face(*i);
                if n.dot(a) >= n.dot(b) { x += n * s.area[*i] } else { y += n * s.area[*i] }
            }
            (a, b) = (x.normalize_or(a), y.normalize_or(b));
        }
        let first: HashSet<usize> = z.iter().copied().filter(|i| face(*i).dot(a) >= face(*i).dot(b)).collect();
        let mut parts = connected(m, &z, |p, q| first.contains(&p) == first.contains(&q));
        // Las migas se suman al trozo vecino.
        let size = |p: &Vec<usize>| p.iter().map(|i| s.area[*i]).sum::<f64>();
        parts.sort_by(|a, b| size(b).total_cmp(&size(a)));
        let mut owner: HashMap<(u32, u32), usize> = HashMap::default();
        let mut big: Vec<Vec<usize>> = Vec::new();
        for p in parts {
            let edges = rim(m, &p);
            if size(&p) < width * width * 1.5 {
                let mut votes: BTreeMap<usize, usize> = BTreeMap::new();
                edges.iter().filter_map(|e| owner.get(&(e.1, e.0))).for_each(|k| *votes.entry(*k).or_default() += 1);
                if let Some((k, _)) = votes.into_iter().max_by_key(|v| v.1) {
                    edges.into_iter().for_each(|e| { owner.insert(e, k); });
                    big[k].extend(p);
                    continue;
                }
            }
            edges.into_iter().for_each(|e| { owner.insert(e, big.len()); });
            big.push(p);
        }
        if big.len() < 2 {
            done.extend(big);
        } else {
            todo.extend(big.into_iter().map(|p| (p, depth + 1)));
        }
    }
    done
}

fn cylinder(from: DVec3, axis: DVec3, radius: f64, length: f64) -> Mesh {
    let tip = (radius * 0.2).min(length * 0.2);
    Mesh::polar(&[0.0, length - tip, length], 32, |_, z| if z == length { radius - tip } else { radius }).transformed(&crate::joint::frame(from, axis))
}

/// `soup`: caras de la pieza, en mm reales, con su color. Con `check` solo se calcula qué se puede separar.
pub fn build(soup: Vec<(Tri, u8)>, spec: &Spec, check: bool) -> Result<Output> {
    spec.validate()?;
    let mut s = skin(soup, spec.fine())?;
    let painted: Vec<usize> = (0..s.color.len()).filter(|i| s.color[*i] != s.base).collect();
    let mut report = Report { painted_mm2: painted.iter().map(|i| s.area[*i]).sum(), scales: scales(&s, spec.min_width), ..Default::default() };
    let (zones, mut left) = zones(&s, spec.min_width);
    let kept: HashSet<usize> = zones.iter().flatten().copied().collect();
    painted.iter().filter(|i| !kept.contains(i)).for_each(|i| s.color[*i] = s.base);

    // Hacia dónde mira la superficie, suavizado a la escala del grosor.
    let faces: Vec<usize> = zones.iter().flatten().copied().collect();
    let mut normal: HashMap<u32, DVec3> = HashMap::default();
    let mut links: HashMap<u32, Vec<u32>> = HashMap::default();
    for t in faces.iter().map(|i| s.mesh.tris[*i]) {
        let n = cross(&s.mesh.tri(t));
        for k in 0..3 {
            *normal.entry(t[k]).or_default() += n;
            links.entry(t[k]).or_default().extend([t[(k + 1) % 3], t[(k + 2) % 3]]);
        }
    }
    normal.values_mut().for_each(|n| *n = n.normalize_or(DVec3::Z));
    links.values_mut().for_each(|l| { l.sort_unstable(); l.dedup(); });
    let verts: Vec<u32> = { let mut v: Vec<u32> = links.keys().copied().collect(); v.sort_unstable(); v };
    let length = { let (n, sum) = links.iter().take(5000).flat_map(|(v, l)| l.iter().map(move |n| (*v, *n))).fold((0usize, 0.0), |(k, d), (a, b)| (k + 1, d + s.mesh.verts[a as usize].distance(s.mesh.verts[b as usize]))); sum / n.max(1) as f64 };
    let rounds = ((spec.depth / length.max(1e-6)).powi(2) * 0.8).ceil().clamp(4.0, 80.0) as usize;
    // Los suavizados dan muchas vueltas: se hacen sobre listas y no sobre tablas.
    let place: HashMap<u32, usize> = verts.iter().enumerate().map(|(i, v)| (*v, i)).collect();
    let near: Vec<Vec<usize>> = verts.iter().map(|v| links[v].iter().map(|n| place[n]).collect()).collect();
    let smooth = |from: HashMap<u32, DVec3>, fixed: &HashSet<u32>, rounds: usize| -> HashMap<u32, DVec3> {
        let still: Vec<bool> = verts.iter().map(|v| fixed.contains(v)).collect();
        let now = (0..rounds).fold(verts.iter().map(|v| from[v]).collect::<Vec<_>>(), |now, _| (0..now.len()).into_par_iter().map(|i| {
            if still[i] { return now[i] }
            (now[i] + near[i].iter().map(|n| now[*n]).sum::<DVec3>()).normalize_or(now[i])
        }).collect());
        verts.iter().copied().zip(now).collect()
    };
    let normal = smooth(normal, &HashSet::default(), rounds);

    let mut pieces: Vec<(u8, Vec<usize>)> = zones.into_iter().flat_map(|z| { let c = s.color[z[0]]; insertable(&s, z, &normal, spec.min_width).into_iter().map(move |p| (c, p)) }).collect();

    // Dirección hacia dentro de cada punto. En una zona hundida se corrige para que la pieza pueda entrar.
    let mut inward = normal;
    let mut fixed = HashSet::default();
    let ups: Vec<DVec3> = pieces.iter().map(|p| mean_normal(&s.mesh, &p.1).normalize_or(DVec3::Z)).collect();
    let all: HashSet<(u32, u32)> = rim(&s.mesh, &faces).into_iter().collect();
    for ((_, p), up) in pieces.iter().zip(&ups) {
        let mut out: HashMap<u32, DVec3> = HashMap::default();
        for (a, b) in rim(&s.mesh, p).into_iter().filter(|e| all.contains(e)) {
            let side = (s.mesh.verts[b as usize] - s.mesh.verts[a as usize]).cross(inward[&a] + inward[&b]);
            *out.entry(a).or_default() += side;
            *out.entry(b).or_default() += side;
        }
        for (v, side) in out {
            let side = side.normalize_or_zero();
            let n = inward.get_mut(&v).unwrap();
            let lack = up.dot(side) - n.dot(side);
            if lack > 0.0 {
                *n = (*n + side * lack).normalize_or(*n);
            }
            fixed.insert(v);
        }
    }
    let inward = smooth(inward, &fixed, rounds.min(30));

    // Grosor disponible: como mucho algo menos de la mitad, para que dos huecos opuestos no se junten.
    let gap = spec.clearance.max(0.05);
    let mut deep: Vec<f64> = {
        let solid = Solid::new(&s.mesh, (spec.depth * 0.5).max(length * 2.0));
        let reach = spec.depth * 2.5 + 2.0;
        verts.par_iter().map(|v| {
            let far = solid.thickness(s.mesh.verts[*v as usize], -inward[v], reach);
            if far >= reach { spec.depth } else { (far * 0.45 - gap).clamp(0.05, spec.depth) }
        }).collect()
    };
    for _ in 0..rounds.min(30) {
        deep = (0..deep.len()).into_par_iter().map(|i| {
            deep[i].min((deep[i] + near[i].iter().map(|n| deep[*n]).sum::<f64>()) / (near[i].len() + 1) as f64)
        }).collect();
    }
    let deep: HashMap<u32, f64> = verts.iter().copied().zip(deep).collect();

    // Fuera las que quedarían como una lámina y, si aún son demasiadas, las más pequeñas.
    let size = |p: &[usize]| p.iter().map(|i| s.area[*i]).sum::<f64>();
    let before = pieces.len();
    let mut ups: Vec<(DVec3, bool)> = ups.into_iter().map(|u| (u, true)).collect();
    for ((_, p), up) in pieces.iter().zip(&mut ups) {
        let mean = p.iter().map(|i| s.area[*i] * s.mesh.tris[*i].iter().map(|v| deep[v]).sum::<f64>() / 3.0).sum::<f64>() / size(p).max(1e-9);
        up.1 = mean >= THIN;
    }
    let mut order: Vec<usize> = (0..pieces.len()).filter(|k| ups[*k].1).collect();
    order.sort_by(|a, b| size(&pieces[*b].1).total_cmp(&size(&pieces[*a].1)));
    order.truncate(MAX_PIECES);
    let chosen: HashSet<usize> = order.iter().copied().collect();
    left += before - chosen.len();
    for (_, (_, p)) in pieces.iter().enumerate().filter(|x| !chosen.contains(&x.0)) {
        p.iter().for_each(|i| s.color[*i] = s.base);
    }
    let mut list: Vec<(u8, Vec<usize>, DVec3)> = order.iter().map(|k| (pieces[*k].0, std::mem::take(&mut pieces[*k].1), ups[*k].0)).collect();
    list.sort_by_key(|p| p.0);
    report.left_out = left;
    report.pieces = list.len();
    report.kept_mm2 = list.iter().map(|p| size(&p.1)).sum();
    if check || list.is_empty() {
        return Ok(Output { base: s.base, body: Mesh::default(), holes: vec![], pieces: vec![], report });
    }

    // Cuerpo: lo que no se separa, más el fondo y las paredes de cada hueco.
    let inside: Vec<usize> = list.iter().flat_map(|p| p.1.iter().copied()).collect();
    let taken: HashSet<usize> = inside.iter().copied().collect();
    let mut body = Mesh { verts: s.mesh.verts.clone(), tris: (0..s.color.len()).filter(|i| !taken.contains(i)).map(|i| s.mesh.tris[i]).collect() };
    let mut floor: HashMap<u32, u32> = HashMap::default();
    let mut low = |v: u32, body: &mut Mesh| *floor.entry(v).or_insert_with(|| {
        body.verts.push(s.mesh.verts[v as usize] - inward[&v] * (deep[&v] + gap));
        body.verts.len() as u32 - 1
    });
    for i in &inside {
        let t = s.mesh.tris[*i].map(|v| low(v, &mut body));
        body.tris.push(t);
    }
    for (a, b) in rim(&s.mesh, &inside) {
        let (c, d) = (low(a, &mut body), low(b, &mut body));
        body.tris.extend([[a, b, d], [a, d, c]]);
    }
    body.drop_unused();

    let solid = Solid::new(&s.mesh, (spec.depth * 0.5).max(length * 2.0));
    let made: Vec<(Piece, Option<Mesh>)> = list.par_iter().map(|(color, tris, up)| {
        let edges = rim(&s.mesh, tris);
        // La pieza se encoge por el borde lo que mide la holgura, y se reparte hacia dentro.
        let mut side: HashMap<u32, DVec3> = HashMap::default();
        for (a, b) in &edges {
            let n = (s.mesh.verts[*b as usize] - s.mesh.verts[*a as usize]).cross(inward[a] + inward[b]);
            *side.entry(*a).or_default() += n;
            *side.entry(*b).or_default() += n;
        }
        let far = spread(&s.mesh, tris, side.keys().copied(), f64::MAX);
        let mut mesh = Mesh::default();
        let mut ids: HashMap<u32, u32> = HashMap::default();
        let used: Vec<u32> = { let mut v: Vec<u32> = tris.iter().flat_map(|i| s.mesh.tris[*i]).collect(); v.sort_unstable(); v.dedup(); v };
        for v in &used {
            ids.insert(*v, mesh.verts.len() as u32);
            let mut p = s.mesh.verts[*v as usize];
            if let Some((d, root)) = far.get(v) {
                p -= side[root].normalize_or_zero() * spec.clearance * (1.0 - d / (3.0 * spec.clearance).max(1e-9)).max(0.0);
            }
            mesh.verts.extend([p, p - inward[v] * deep[v]]);
        }
        for t in tris.iter().map(|i| s.mesh.tris[*i].map(|v| ids[&v])) {
            mesh.tris.extend([t, [t[1] + 1, t[0] + 1, t[2] + 1]]);
        }
        for (a, b) in edges {
            let (a, b) = (ids[&a], ids[&b]);
            mesh.tris.extend([[b, a, a + 1], [b, a + 1, b + 1]]);
        }
        let mut piece = Piece { filament: *color, mesh, up: *up, pin: None };
        // Pasador en el punto más interior, si hay sitio a los lados y por debajo.
        let center = used.iter().filter_map(|v| far.get(v).map(|d| (d.0, *v))).max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        let Some((room, v)) = center.filter(|c| spec.pins && c.0 >= 3.5) else { return (piece, None) };
        let radius = (room * 0.35).clamp(1.5, 3.0);
        let bottom = s.mesh.verts[v as usize] - inward[&v] * deep[&v];
        let turn = up.any_orthonormal_vector();
        let around = [DVec3::ZERO, turn, -turn, up.cross(turn), -up.cross(turn)];
        let free = around.iter().map(|d| solid.thickness(bottom + *d * (radius + 1.0), -*up, 12.0)).fold(f64::MAX, f64::min);
        let length = (free - 1.5 - gap).min(radius * 2.0);
        if length < 2.5 {
            return (piece, None);
        }
        let start = bottom + *up * (deep[&v] * 0.5);
        let pin = cylinder(start, -*up, radius, length + deep[&v] * 0.5);
        let hole = cylinder(start, -*up, radius + spec.clearance, length + deep[&v] * 0.5 + gap);
        match boolean(&piece.mesh, &pin, BoolOp::Union) {
            Ok(m) if m.report().watertight => piece.mesh = m,
            _ => piece.pin = Some(pin),
        }
        (piece, Some(hole))
    }).collect();
    let (pieces, holes): (Vec<Piece>, Vec<Option<Mesh>>) = made.into_iter().unzip();
    let holes: Vec<Mesh> = holes.into_iter().flatten().collect();
    report.pins = holes.len();
    report.body = body.report();
    report.open_pieces = pieces.iter().filter(|p| !p.mesh.report().watertight).count();
    Ok(Output { base: s.base, body, holes, pieces, report })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::{self, Channel, Tool};
    use glam::DMat4;

    fn painted(m: &Mesh, tools: &[Tool]) -> Vec<(Tri, u8)> {
        let near = paint::neighbours(m);
        let mut codes = vec![String::new(); m.tris.len()];
        tools.iter().for_each(|t| paint::apply(m, &DMat4::IDENTITY, &near, &mut codes, Channel::Color, t, 2).unwrap());
        m.tris.iter().zip(&codes).flat_map(|(t, c)| paint::leaf_facets(m.tri(*t), c)).map(|(s, t)| (t, s.max(1))).collect()
    }

    fn overlap(a: &Mesh, b: &Mesh) -> f64 {
        boolean(a, b, BoolOp::Intersection).unwrap().volume()
    }

    #[test]
    fn un_circulo_pintado_encaja_en_su_hueco() {
        let cube = Mesh::cuboid(DVec3::ZERO, DVec3::new(40.0, 40.0, 20.0));
        let top = (0..12).find(|i| cube.tri(cube.tris[*i]).iter().all(|v| v.z == 20.0)).unwrap();
        let soup = painted(&cube, &[Tool::Brush { hits: vec![(top, [20.0, 20.0, 20.0])], radius: 8.0, dir: None }]);
        for pins in [false, true] {
            let spec = Spec { pins, ..Default::default() };
            let o = build(soup.clone(), &spec, false).unwrap();
            assert_eq!((o.base, o.pieces.len(), o.holes.len()), (1, 1, usize::from(pins)));
            assert!(o.report.body.watertight && o.report.open_pieces == 0, "{:?}", o.report);
            let disc = |r: f64, h: f64| std::f64::consts::PI * r * r * h;
            assert!((o.body.volume() - (32000.0 - disc(8.0, 2.15))).abs() < 25.0, "{}", o.body.volume());
            let p = &o.pieces[0];
            assert!(p.up.z > 0.999 && p.mesh.bounds().unwrap().max[2] == 20.0);
            if pins {
                assert!(p.mesh.volume() > disc(7.85, 2.0) + 40.0 && p.pin.is_none());
            } else {
                assert!((p.mesh.volume() - disc(7.85, 2.0)).abs() < 12.0, "{}", p.mesh.volume());
            }
            let body = o.holes.iter().fold(o.body.clone(), |b, h| boolean(&b, h, BoolOp::Difference).unwrap());
            assert!(overlap(&body, &p.mesh) < 1e-3, "la pieza choca con su hueco");
            // Entra recta: tampoco choca a medio camino.
            let half = p.mesh.transformed(&DMat4::from_translation(p.up));
            assert!(overlap(&body, &half) < 1e-3);
        }
    }

    #[test]
    fn un_anillo_se_parte_para_poder_meterlo() {
        let m = Mesh::polar(&(0..=40).map(|i| i as f64).collect::<Vec<_>>(), 90, |_, _| 12.0);
        let o = build(painted(&m, &[Tool::Height { from: 15.0, to: 21.0 }]), &Spec { pins: false, ..Default::default() }, false).unwrap();
        assert!((2..=5).contains(&o.pieces.len()), "{}", o.pieces.len());
        assert!(o.report.body.watertight && o.report.open_pieces == 0);
        for p in &o.pieces {
            assert!(overlap(&o.body, &p.mesh) < 0.05, "{}", overlap(&o.body, &p.mesh));
            let out = p.mesh.transformed(&DMat4::from_translation(p.up * 1.0));
            assert!(overlap(&o.body, &out) < 0.5, "no puede salir: {}", overlap(&o.body, &out));
        }
    }

    #[test]
    fn lo_fino_se_queda_y_dice_cuanto_agrandar() {
        let m = Mesh::cuboid(DVec3::ZERO, DVec3::new(40.0, 40.0, 20.0));
        let o = build(painted(&m, &[Tool::Height { from: 10.0, to: 10.8 }]), &Spec::default(), true).unwrap();
        assert_eq!(o.report.pieces, 0);
        assert!(o.report.left_out == 1 && o.report.scales[0][1] == 0.0);
        assert!(o.report.scales.iter().find(|s| s[0] == 3.0).unwrap()[1] > 0.9, "{:?}", o.report.scales);
        // Una pared fina no admite huecos.
        let thin = Mesh::cuboid(DVec3::ZERO, DVec3::new(40.0, 1.0, 20.0));
        let side = (0..12).find(|i| thin.tri(thin.tris[*i]).iter().all(|v| v.y == 0.0)).unwrap();
        let soup = painted(&thin, &[Tool::Brush { hits: vec![(side, [20.0, 0.0, 10.0])], radius: 6.0, dir: Some([0.0, 1.0, 0.0]) }]);
        assert_eq!(build(soup, &Spec::default(), true).unwrap().report.pieces, 0);
        let one: Vec<(Tri, u8)> = m.tris.iter().map(|t| (m.tri(*t), 1)).collect();
        assert!(build(one, &Spec::default(), false).is_err());
    }

    #[test]
    fn una_linea_en_relieve_sale_entera() {
        let rib = Mesh::cuboid(DVec3::new(12.0, 3.0, 6.0), DVec3::new(18.0, 17.0, 9.5));
        let m = boolean(&Mesh::cuboid(DVec3::ZERO, DVec3::new(30.0, 20.0, 8.0)), &rib, BoolOp::Union).unwrap();
        // Pintadas la cara de arriba y las paredes del nervio.
        let soup = m.tris.iter().map(|t| m.tri(*t)).map(|t| {
            let c = (t[0] + t[1] + t[2]) / 3.0;
            (t, if c.z > 8.01 && (11.9..18.1).contains(&c.x) { 2 } else { 1 })
        }).collect();
        let out = build(soup, &Spec { pins: false, ..Default::default() }, false).unwrap();
        assert_eq!(out.pieces.len(), 1, "{:?}", out.pieces.iter().map(|p| (p.up, p.mesh.report().volume_mm3, p.mesh.bounds())).collect::<Vec<_>>());
        assert!(out.body.report().watertight && out.pieces[0].mesh.report().watertight);
        assert!(out.pieces[0].up.z > 0.99);
        // Entra y sale en línea recta sin tocar el cuerpo.
        for up in [0.0, 0.7, 1.5] {
            let moved = out.pieces[0].mesh.transformed(&glam::DMat4::from_translation(DVec3::Z * up));
            let hit = boolean(&moved, &out.body, BoolOp::Intersection).map_or(0.0, |m| m.report().volume_mm3);
            assert!(hit < 0.5, "a {up} mm choca {hit} mm³");
        }
    }
}
