//! Polígonos 2D en mm. Exteriores antihorarios y agujeros horarios.

use clipper2::{EndType, FillRule, JoinType, Micro, Path, Paths, Point};
use glam::DVec2;

pub type Poly = Vec<DVec2>;

fn to(ps: &[Poly]) -> Paths<Micro> {
    Paths::new(ps.iter().map(|p| Path::new(p.iter().map(|v| Point::new(v.x, v.y)).collect())).collect())
}

fn from(ps: Paths<Micro>) -> Vec<Poly> {
    ps.iter()
        .map(|p| p.iter().map(|v| DVec2::new(v.x(), v.y())).collect::<Poly>())
        .filter(|p| p.len() >= 3)
        .collect()
}

pub fn union(ps: &[Poly]) -> Vec<Poly> {
    if ps.is_empty() {
        return vec![];
    }
    clipper2::union::<Micro>(to(ps), Paths::new(vec![]), FillRule::NonZero).map(from).unwrap_or_default()
}

pub fn union_even_odd(ps: &[Poly]) -> Vec<Poly> {
    if ps.is_empty() {
        return vec![];
    }
    clipper2::union::<Micro>(to(ps), Paths::new(vec![]), FillRule::EvenOdd).map(from).unwrap_or_default()
}

/// Contorno de una línea de grosor `w`, con extremos y esquinas redondos.
pub fn stroke(p: &Poly, closed: bool, w: f64) -> Vec<Poly> {
    let end = if closed { EndType::Joined } else { EndType::Round };
    from(clipper2::inflate_with_arc_tolerance::<Micro>(to(std::slice::from_ref(p)), w / 2.0, JoinType::Round, end, 2.0, 0.01))
}

pub fn union2(a: &[Poly], b: &[Poly]) -> Vec<Poly> {
    if b.is_empty() {
        return a.to_vec();
    }
    if a.is_empty() {
        return b.to_vec();
    }
    clipper2::union::<Micro>(to(a), to(b), FillRule::NonZero).map(from).unwrap_or_default()
}

pub fn intersect(a: &[Poly], b: &[Poly]) -> Vec<Poly> {
    if a.is_empty() || b.is_empty() {
        return vec![];
    }
    clipper2::intersect::<Micro>(to(a), to(b), FillRule::NonZero).map(from).unwrap_or_default()
}

pub fn difference(a: &[Poly], b: &[Poly]) -> Vec<Poly> {
    if a.is_empty() || b.is_empty() {
        return a.to_vec();
    }
    clipper2::difference::<Micro>(to(a), to(b), FillRule::NonZero).map(from).unwrap_or_default()
}

pub fn offset(ps: &[Poly], d: f64) -> Vec<Poly> {
    if ps.is_empty() || d == 0.0 {
        return ps.to_vec();
    }
    from(clipper2::inflate_with_arc_tolerance::<Micro>(to(ps), d, JoinType::Miter, EndType::Polygon, 2.0, 0.01))
}

/// Elimina zonas más estrechas que `2·d`.
pub fn open(ps: &[Poly], d: f64) -> Vec<Poly> {
    offset(&offset(ps, -d), d)
}

pub fn simplify(ps: &[Poly], eps: f64) -> Vec<Poly> {
    if ps.is_empty() {
        return vec![];
    }
    from(clipper2::simplify::<Micro>(to(ps), eps, false))
}

pub fn area(p: &Poly) -> f64 {
    (0..p.len()).map(|i| p[i].perp_dot(p[(i + 1) % p.len()])).sum::<f64>() / 2.0
}

pub fn total_area(ps: &[Poly]) -> f64 {
    ps.iter().map(area).sum()
}

pub fn edges(ps: &[Poly]) -> impl Iterator<Item = (DVec2, DVec2)> + '_ {
    ps.iter().flat_map(|p| (0..p.len()).map(move |i| (p[i], p[(i + 1) % p.len()])))
}

pub fn contains(ps: &[Poly], q: DVec2) -> bool {
    edges(ps)
        .filter(|(a, b)| (a.y > q.y) != (b.y > q.y) && q.x < (b.x - a.x) * (q.y - a.y) / (b.y - a.y) + a.x)
        .count()
        % 2
        == 1
}

pub fn distance_to_edges(ps: &[Poly], q: DVec2) -> f64 {
    edges(ps)
        .map(|(a, b)| {
            let d = b - a;
            let t = if d.length_squared() > 0.0 { ((q - a).dot(d) / d.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
            q.distance_squared(a + d * t)
        })
        .fold(f64::MAX, f64::min)
        .sqrt()
}

/// Agrupa cada exterior con sus agujeros.
pub fn islands(ps: &[Poly]) -> Vec<Vec<Poly>> {
    let (outer, holes): (Vec<&Poly>, Vec<&Poly>) = ps.iter().partition(|p| area(p) > 0.0);
    let mut out: Vec<(f64, Vec<Poly>)> = outer.into_iter().map(|p| (area(p), vec![p.clone()])).collect();
    for h in holes {
        // El exterior más pequeño que lo contiene (puede haber islas dentro de agujeros).
        if let Some((_, isl)) = out
            .iter_mut()
            .filter(|(a, isl)| *a > -area(h) && contains(&isl[..1], h[0]))
            .min_by(|a, b| a.0.total_cmp(&b.0))
        {
            isl.push(h.clone());
        }
    }
    out.into_iter().map(|(_, i)| i).collect()
}
