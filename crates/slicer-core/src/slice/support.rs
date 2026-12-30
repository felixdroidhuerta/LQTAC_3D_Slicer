//! Zonas de soporte por capa: columnas normales o árbol.

use super::poly::*;
use crate::profile::{Process, SupportMode};
use glam::DVec2;
use rayon::prelude::*;

#[derive(Clone, Default)]
pub struct SupportLayer {
    /// Columnas con relleno de líneas.
    pub base: Vec<Poly>,
    /// Techo en contacto con la pieza.
    pub interface: Vec<Poly>,
    /// Secciones de las ramas: se imprimen como tubos.
    pub tree: Vec<Poly>,
}

impl SupportLayer {
    pub fn all(&self) -> Vec<Poly> {
        union2(&union2(&self.base, &self.interface), &self.tree)
    }
}

/// Techo de la capa `j`: lo que sostiene a las capas que quedan justo encima del hueco de aire.
fn roof(grown: &[Vec<Poly>], j: usize, gap: usize, layers: usize) -> Vec<Poly> {
    (0..layers).filter_map(|k| grown.get(j + gap + 1 + k)).fold(vec![], |a, o| union2(&a, o))
}

type Grid = [(f64, f64)];

/// Capas de aire sobre cada capa: las que más se acercan a la separación pedida.
fn gaps(q: &Process, grid: &Grid) -> Vec<usize> {
    let mut g = 0usize;
    (0..grid.len())
        .map(|j| {
            g = g.saturating_sub(1);
            let off = |g: usize| grid.get(j + g).map_or(f64::MAX, |l| (l.0 - grid[j].0 - q.support_z_gap).abs() - 1e-9 * g as f64);
            while off(g + 1) < off(g) {
                g += 1;
            }
            g
        })
        .collect()
}

pub fn normal(plate: &[Vec<Poly>], overhang: &[Vec<Poly>], q: &Process, grid: &Grid) -> Vec<SupportLayer> {
    let n = plate.len();
    let (gap, bed_only) = (gaps(q, grid), q.support == SupportMode::BuildPlate);
    let grown: Vec<Vec<Poly>> = overhang.par_iter().map(|o| offset(o, 0.8)).collect();
    let mut shadow: Vec<Vec<Poly>> = Vec::with_capacity(n);
    if bed_only {
        for p in plate {
            let next = shadow.last().map_or_else(|| p.clone(), |s| union2(s, p));
            shadow.push(simplify(&next, 0.02));
        }
    }
    let mut out = vec![SupportLayer::default(); n];
    let mut column: Vec<Poly> = vec![];
    let mut next = n;
    for j in (0..n).rev() {
        // Con capas desiguales puede entrar más de un voladizo a la vez.
        while next > j + gap[j] + 1 {
            next -= 1;
            column = union2(&column, &grown[next]);
        }
        if column.is_empty() {
            continue;
        }
        let block = if bed_only { &shadow[j] } else { &plate[j] };
        column = open(&difference(&column, &offset(block, q.support_xy)), 0.3);
        out[j].interface = intersect(&column, &roof(&grown, j, gap[j], q.support_interface_layers as usize));
        out[j].base = difference(&column, &out[j].interface);
    }
    out
}

#[derive(Clone)]
struct Node {
    p: DVec2,
    r: f64,
}

/// Ramas que nacen bajo el techo, bajan inclinadas buscando a sus vecinas para fundirse y
/// esquivan la pieza. Devuelve también cuántas puntas no han encontrado camino.
pub fn tree(plate: &[Vec<Poly>], overhang: &[Vec<Poly>], q: &Process, grid: &Grid) -> (Vec<SupportLayer>, usize) {
    const CLASSES: usize = 4;
    const REACH: f64 = 30.0;
    let n = plate.len();
    let bed_only = q.support == SupportMode::BuildPlate;
    let (gap, roofs) = (gaps(q, grid), q.support_interface_layers as usize);
    let steps: Vec<f64> = grid.iter().map(|l| l.1 * q.tree_branch_angle.to_radians().tan()).collect();
    let widen = q.tree_diameter_angle.to_radians().tan();
    let (tip, max) = (q.tree_tip_diameter / 2.0, (q.tree_branch_diameter / 2.0).max(q.tree_tip_diameter / 2.0));
    let radius = |k: usize| tip + (max - tip) * k as f64 / (CLASSES - 1) as f64;
    let class = |r: f64| (0..CLASSES).find(|&k| radius(k) >= r - 1e-9).unwrap_or(CLASSES - 1);
    let grown: Vec<Vec<Poly>> = overhang.par_iter().map(|o| offset(o, 0.4)).collect();
    // Por grosor de rama: dónde choca y desde dónde ya no puede llegar a la cama.
    let maps: Vec<(Vec<Vec<Poly>>, Vec<Vec<Poly>>)> = (0..CLASSES)
        .into_par_iter()
        .map(|k| {
            let hit: Vec<Vec<Poly>> = plate.par_iter().map(|p| simplify(&offset(p, q.support_xy + radius(k)), 0.03)).collect();
            let mut trapped: Vec<Vec<Poly>> = Vec::with_capacity(n);
            for (c, step) in hit.iter().zip(&steps) {
                let next = trapped.last().map_or_else(|| c.clone(), |t: &Vec<Poly>| simplify(&union2(c, &offset(t, -step)), 0.03));
                trapped.push(next);
            }
            (hit, trapped)
        })
        .collect();
    let free = |p: DVec2, k: usize, j: usize| !contains(&maps[k].1[j], p);
    // Punto libre más cercano, si está al alcance de un paso.
    let escape = |p: DVec2, k: usize, j: usize| -> Option<DVec2> {
        let (d, at) = edges(&maps[k].1[j])
            .map(|(a, b)| {
                let e = b - a;
                let c = a + e * ((p - a).dot(e) / e.length_squared().max(1e-12)).clamp(0.0, 1.0);
                (p.distance(c), c)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        // Los contornos están simplificados: se tolera un poco más que el paso.
        let out = at + (at - p).normalize_or_zero() * 0.02;
        (d <= steps[j] + 0.06 && free(out, k, j)).then_some(out)
    };
    let mut out = vec![SupportLayer::default(); n];
    let mut circles: Vec<Vec<Node>> = vec![vec![]; n];
    let mut nodes: Vec<Node> = Vec::new();
    let mut lost = 0;
    let mut next = n;
    for j in (0..n).rev() {
        let (step, grow) = (steps[j], grid[j].1 * widen);
        // Las ramas existentes bajan una capa.
        let old = nodes.clone();
        let mut moved: Vec<Node> = Vec::with_capacity(old.len());
        for (i, node) in old.iter().enumerate() {
            let near = old
                .iter()
                .enumerate()
                .filter(|(k, _)| *k != i)
                .map(|(_, o)| (o.p.distance(node.p), o.p))
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .filter(|(d, _)| *d < REACH);
            let goal = near.map_or(node.p, |(d, o)| node.p + (o - node.p) / d.max(1e-9) * step.min(d / 2.0));
            let place = |r: f64| {
                let k = class(r);
                [goal, node.p].into_iter().find(|&p| free(p, k, j)).or_else(|| escape(node.p, k, j)).map(|p| Node { p, r })
            };
            let bigger = (node.r + grow).min(max);
            match place(bigger).or_else(|| place(node.r)) {
                Some(m) => moved.push(m),
                // Sin camino a la cama: se apoya en la pieza cuando la encuentre.
                None if !bed_only => {
                    if !contains(&maps[class(node.r)].0[j], node.p) {
                        moved.push(node.clone());
                    }
                }
                None => lost += 1,
            }
        }
        // Las que se encuentran se funden, siempre que la de arriba siga apoyada en la de abajo.
        nodes.clear();
        for m in moved {
            match nodes.iter_mut().find(|o| o.p.distance(m.p) < step + (o.r - m.r).abs()) {
                Some(o) => {
                    let r = o.r.hypot(m.r).min(max);
                    let at = if m.r > o.r { m.p } else { o.p };
                    let r = if free(at, class(r), j) { r } else { o.r.max(m.r) };
                    *o = Node { p: at, r };
                }
                None => nodes.push(m),
            }
        }
        // Puntas nuevas bajo el techo.
        while next > j + gap[j] + 1 + roofs {
            next -= 1;
            let area = difference(&grown[next], &maps[0].0[j]);
            for isl in islands(&area) {
                for p in tips(&isl) {
                    if nodes.iter().any(|o| o.p.distance(p) < TIP_SPACING * 0.8) {
                        continue;
                    }
                    if free(p, 0, j) || !bed_only {
                        nodes.push(Node { p, r: tip });
                    } else {
                        lost += 1;
                    }
                }
            }
        }
        circles[j] = nodes.clone();
    }
    out.par_iter_mut().zip(&circles).enumerate().for_each(|(j, (l, nodes))| {
        let clear = offset(&plate[j], q.support_xy);
        l.interface = open(&difference(&roof(&grown, j, gap[j], roofs), &clear), 0.2);
        // En la cama la rama se ensancha para agarrar.
        let foot = if j == 0 { 2.0 } else { 0.0 };
        let round: Vec<Poly> = nodes
            .iter()
            .map(|n| (0..20).map(|a| n.p + DVec2::from_angle(std::f64::consts::TAU * a as f64 / 20.0) * (n.r + foot)).collect())
            .collect();
        l.tree = difference(&difference(&union(&round), &clear), &l.interface);
    });
    (out, lost)
}

const TIP_SPACING: f64 = 2.6;

/// Puntos de apoyo repartidos por una zona; al menos uno.
fn tips(isl: &[Poly]) -> Vec<DVec2> {
    let (mut lo, mut hi) = (DVec2::MAX, DVec2::MIN);
    isl[0].iter().for_each(|p| (lo, hi) = (lo.min(*p), hi.max(*p)));
    let inner = offset(isl, -0.4);
    let mut out = Vec::new();
    // Rejilla global: las puntas de capas sucesivas coinciden.
    for i in (lo.x / TIP_SPACING).floor() as i64..=(hi.x / TIP_SPACING).ceil() as i64 {
        for j in (lo.y / TIP_SPACING).floor() as i64..=(hi.y / TIP_SPACING).ceil() as i64 {
            let p = DVec2::new(i as f64, j as f64) * TIP_SPACING;
            if contains(&inner, p) {
                out.push(p);
            }
        }
    }
    // El borde también necesita apoyo, sobre todo en las esquinas.
    for p in &inner {
        let mut last: Option<DVec2> = None;
        for (a, b) in edges(std::slice::from_ref(p)) {
            let n = (a.distance(b) / TIP_SPACING).ceil().max(1.0) as usize;
            for k in 0..n {
                let c = a.lerp(b, k as f64 / n as f64);
                if last.is_none_or(|l| l.distance(c) >= TIP_SPACING * 0.8) {
                    out.push(c);
                    last = Some(c);
                }
            }
        }
    }
    if out.is_empty() && area(&isl[0]) > 0.05 {
        let c = isl[0].iter().sum::<DVec2>() / isl[0].len() as f64;
        out.push(if contains(isl, c) { c } else { isl[0][0] });
    }
    out
}
