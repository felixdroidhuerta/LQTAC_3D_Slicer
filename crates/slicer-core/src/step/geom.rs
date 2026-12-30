//! Curvas y superficies de STEP: evaluar un punto y encontrar sus parámetros.

use glam::{DMat4, DVec2, DVec3, DVec4};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub o: DVec3,
    pub x: DVec3,
    pub y: DVec3,
    pub z: DVec3,
}

impl Frame {
    pub fn new(o: DVec3, z: DVec3, x: Option<DVec3>) -> Frame {
        let z = z.try_normalize().unwrap_or(DVec3::Z);
        let x = x.and_then(|x| (x - z * x.dot(z)).try_normalize()).unwrap_or_else(|| z.any_orthonormal_vector());
        Frame { o, x, y: z.cross(x), z }
    }

    fn local(&self, p: DVec3) -> DVec3 {
        let d = p - self.o;
        DVec3::new(d.dot(self.x), d.dot(self.y), d.dot(self.z))
    }

    fn at(&self, x: f64, y: f64, z: f64) -> DVec3 {
        self.o + self.x * x + self.y * y + self.z * z
    }

    pub fn matrix(&self) -> DMat4 {
        DMat4::from_cols(self.x.extend(0.0), self.y.extend(0.0), self.z.extend(0.0), self.o.extend(1.0))
    }
}

/// B-spline en una dirección: grado y nudos.
#[derive(Clone, Debug)]
pub struct Basis {
    pub degree: usize,
    pub knots: Vec<f64>,
}

impl Basis {
    pub fn range(&self) -> (f64, f64) {
        (self.knots[self.degree], self.knots[self.knots.len() - 1 - self.degree])
    }

    /// Primer punto de control que influye y peso de cada uno.
    fn weights(&self, t: f64) -> (usize, Vec<f64>) {
        let (p, k) = (self.degree, &self.knots);
        let (a, b) = self.range();
        let t = t.clamp(a, b);
        let n = k.len() - p - 1;
        let span = (k[p..=n].partition_point(|x| *x <= t) + p - 1).clamp(p, n - 1);
        let mut w = vec![1.0];
        for d in 1..=p {
            let mut next = vec![0.0; d + 1];
            for (i, v) in w.iter().enumerate() {
                let j = span + 1 - d + i;
                let (lo, hi) = (k[j], k[j + d]);
                let f = if hi > lo { (t - lo) / (hi - lo) } else { 0.0 };
                next[i] += v * (1.0 - f);
                next[i + 1] += v * f;
            }
            w = next;
        }
        (span - p, w)
    }

    fn spans(&self) -> Vec<f64> {
        let (a, b) = self.range();
        let mut out: Vec<f64> = self.knots.iter().copied().filter(|k| *k >= a && *k <= b).collect();
        out.dedup_by(|x, y| (*x - *y).abs() < 1e-12 * (b - a).abs());
        out
    }
}

#[derive(Clone, Debug)]
pub enum Curve {
    Line { p: DVec3, d: DVec3 },
    Ellipse { f: Frame, a: f64, b: f64 },
    Hyperbola { f: Frame, a: f64, b: f64 },
    Parabola { f: Frame, focal: f64 },
    Spline { basis: Basis, ctrl: Vec<DVec4>, closed: bool },
    Poly(Vec<DVec3>),
}

impl Curve {
    pub fn at(&self, t: f64) -> DVec3 {
        match self {
            Curve::Line { p, d } => *p + *d * t,
            Curve::Ellipse { f, a, b } => f.at(a * t.cos(), b * t.sin(), 0.0),
            Curve::Hyperbola { f, a, b } => f.at(a * t.cosh(), b * t.sinh(), 0.0),
            Curve::Parabola { f, focal } => f.at(focal * t * t, 2.0 * focal * t, 0.0),
            Curve::Spline { basis, ctrl, closed } => {
                let (lo, hi) = basis.range();
                let t = if *closed && !(lo..=hi).contains(&t) { lo + (t - lo).rem_euclid(hi - lo) } else { t };
                let (i, w) = basis.weights(t);
                let h: DVec4 = w.iter().zip(&ctrl[i..]).map(|(w, c)| *c * *w).sum();
                h.truncate() / h.w
            }
            Curve::Poly(p) => {
                let i = (t.max(0.0) as usize).min(p.len() - 2);
                p[i].lerp(p[i + 1], t - i as f64)
            }
        }
    }

    /// Tramo en que está definida, si tiene principio y fin.
    pub fn range(&self) -> Option<(f64, f64)> {
        match self {
            Curve::Ellipse { .. } => Some((0.0, TAU)),
            Curve::Spline { basis, .. } => Some(basis.range()),
            Curve::Poly(p) => Some((0.0, (p.len() - 1) as f64)),
            _ => None,
        }
    }

    pub fn period(&self) -> Option<f64> {
        match self {
            Curve::Ellipse { .. } => Some(TAU),
            Curve::Spline { basis, closed: true, .. } => Some(basis.range().1 - basis.range().0),
            Curve::Poly(p) if p.first() == p.last() => Some((p.len() - 1) as f64),
            _ => None,
        }
    }

    /// Parámetros donde conviene partir antes de afinar.
    fn breaks(&self, a: f64, b: f64) -> Vec<f64> {
        let mut out = vec![a];
        let period = self.period().unwrap_or(0.0);
        let mut add = |list: Vec<f64>| {
            let (lo, hi) = (a.min(b), a.max(b));
            let mut l: Vec<f64> = [-1.0, 0.0, 1.0].iter().flat_map(|k| list.iter().map(move |x| x + k * period)).filter(|x| *x > lo + 1e-9 * (hi - lo) && *x < hi - 1e-9 * (hi - lo)).collect();
            l.sort_by(f64::total_cmp);
            l.dedup_by(|x, y| (*x - *y).abs() < 1e-9 * (hi - lo));
            if a > b { l.reverse(); }
            out.extend(l);
        };
        match self {
            Curve::Line { .. } => {}
            Curve::Spline { basis, .. } => add(basis.spans()),
            Curve::Poly(p) => add((0..p.len()).map(|i| i as f64).collect()),
            _ => {
                let n = ((b - a).abs() / (PI / 4.0)).ceil().max(2.0);
                add((1..n as usize).map(|i| a + (b - a) * i as f64 / n).collect());
            }
        }
        out.push(b);
        out
    }

    /// Puntos entre dos parámetros con un error de cuerda máximo, sin los extremos.
    pub fn sample(&self, a: f64, b: f64, tol: f64) -> Vec<DVec3> {
        let mut out = Vec::new();
        let marks = self.breaks(a, b);
        fn split(c: &Curve, a: (f64, DVec3), b: (f64, DVec3), tol: f64, depth: u32, out: &mut Vec<DVec3>) {
            let at = |k: f64| c.at(a.0 + (b.0 - a.0) * k);
            let off = |p: DVec3| {
                let d = b.1 - a.1;
                let l = d.length_squared();
                (p - a.1 - if l > 0.0 { d * ((p - a.1).dot(d) / l).clamp(0.0, 1.0) } else { DVec3::ZERO }).length()
            };
            let mid = (a.0 + (b.0 - a.0) / 2.0, at(0.5));
            if depth < 12 && [at(0.25), mid.1, at(0.75)].into_iter().any(|p| off(p) > tol) {
                split(c, a, mid, tol, depth + 1, out);
                out.push(mid.1);
                split(c, mid, b, tol, depth + 1, out);
            }
        }
        for (i, w) in marks.windows(2).enumerate() {
            if i > 0 && !matches!(self, Curve::Line { .. }) {
                out.push(self.at(w[0]));
            }
            if !matches!(self, Curve::Line { .. } | Curve::Poly(_)) {
                split(self, (w[0], self.at(w[0])), (w[1], self.at(w[1])), tol, 0, &mut out);
            }
        }
        out
    }

    pub fn param(&self, p: DVec3) -> f64 {
        match self {
            Curve::Line { p: o, d } => (p - *o).dot(*d) / d.length_squared().max(1e-300),
            Curve::Ellipse { f, a, b } => { let l = f.local(p); (l.y / b).atan2(l.x / a).rem_euclid(TAU) }
            Curve::Hyperbola { f, b, .. } => (f.local(p).y / b).asinh(),
            Curve::Parabola { f, focal } => f.local(p).y / (2.0 * focal),
            _ => self.nearest(None, |q| q - p),
        }
    }

    /// Minimiza una distancia a lo largo de la curva, desde `hint` si sirve.
    fn nearest(&self, hint: Option<f64>, off: impl Fn(DVec3) -> DVec3) -> f64 {
        let f = |t: f64| off(self.at(t));
        let refine = |mut t: f64, reach: f64| {
            let h = reach * 1e-4;
            for _ in 0..30 {
                let (e, d) = (f(t), (f(t + h) - f(t - h)) / (2.0 * h));
                let s = (-e.dot(d) / d.length_squared().max(1e-300)).clamp(-reach, reach);
                let mut next = t + s;
                if self.period().is_none() {
                    if let Some((a, b)) = self.range() { next = next.clamp(a, b); }
                }
                let stop = (next - t).abs() < 1e-11 * (1.0 + t.abs());
                t = next;
                if stop { break; }
            }
            t
        };
        let Some((a, b)) = self.range() else { return refine(hint.unwrap_or(0.0), 1e9) };
        let span = b - a;
        if let Some(h) = hint {
            let t = refine(h, span / 50.0);
            if f(t).length() < 1e-5 { return t; }
        }
        let n = match self { Curve::Spline { basis, .. } => (basis.spans().len() * basis.degree * 3).clamp(30, 3000), Curve::Poly(p) => p.len() * 8, _ => 64 };
        let mut tries: Vec<(f64, f64)> = (0..=n).map(|i| { let t = a + span * i as f64 / n as f64; (f(t).length_squared(), t) }).collect();
        tries.sort_by(|x, y| x.0.total_cmp(&y.0));
        tries.iter().take(3).map(|x| refine(x.1, span / n as f64)).chain([a, b]).min_by(|x, y| f(*x).length_squared().total_cmp(&f(*y).length_squared())).unwrap_or(a)
    }
}

#[derive(Clone, Debug)]
pub enum Surface {
    Plane(Frame),
    /// Radio en v = 0 y lo que crece por unidad de altura.
    Cone { f: Frame, r: f64, k: f64 },
    Sphere { f: Frame, r: f64 },
    Torus { f: Frame, major: f64, minor: f64 },
    Spline { u: Basis, v: Basis, ctrl: Vec<Vec<DVec4>>, closed: [bool; 2] },
    /// Giro de una curva: u es el ángulo.
    Revolve { c: Curve, f: Frame },
    /// Desplazamiento de una curva: u la recorre.
    Extrude { c: Curve, d: DVec3 },
    Offset { s: Box<Surface>, d: f64 },
}

impl Surface {
    pub fn at(&self, u: f64, v: f64) -> DVec3 {
        match self {
            Surface::Plane(f) => f.at(u, v, 0.0),
            Surface::Cone { f, r, k } => { let r = r + k * v; f.at(r * u.cos(), r * u.sin(), v) }
            Surface::Sphere { f, r } => f.at(r * v.cos() * u.cos(), r * v.cos() * u.sin(), r * v.sin()),
            Surface::Torus { f, major, minor } => { let r = major + minor * v.cos(); f.at(r * u.cos(), r * u.sin(), minor * v.sin()) }
            Surface::Spline { u: bu, v: bv, ctrl, closed } => {
                let wrap = |t: f64, b: &Basis, c: bool| { let (lo, hi) = b.range(); if c && !(lo..=hi).contains(&t) { lo + (t - lo).rem_euclid(hi - lo) } else { t } };
                let ((i, wu), (j, wv)) = (bu.weights(wrap(u, bu, closed[0])), bv.weights(wrap(v, bv, closed[1])));
                let h: DVec4 = wu.iter().zip(&ctrl[i..]).map(|(a, row)| wv.iter().zip(&row[j..]).map(|(b, c)| *c * *b).sum::<DVec4>() * *a).sum();
                h.truncate() / h.w
            }
            Surface::Revolve { c, f } => {
                let l = f.local(c.at(v));
                f.at(l.x * u.cos() - l.y * u.sin(), l.x * u.sin() + l.y * u.cos(), l.z)
            }
            Surface::Extrude { c, d } => c.at(u) + *d * v,
            Surface::Offset { s, d } => s.at(u, v) + s.normal(u, v) * *d,
        }
    }

    fn steps(&self) -> (f64, f64) {
        let one = |c: &Curve| c.range().map_or(1e-4, |r| (r.1 - r.0) * 1e-6);
        match self {
            Surface::Spline { u, v, .. } => ((u.range().1 - u.range().0) * 1e-6, (v.range().1 - v.range().0) * 1e-6),
            Surface::Revolve { c, .. } => (1e-6, one(c)),
            Surface::Extrude { c, .. } => (one(c), 1e-4),
            Surface::Offset { s, .. } => s.steps(),
            _ => (1e-6, 1e-6),
        }
    }

    pub fn slopes(&self, u: f64, v: f64) -> (DVec3, DVec3) {
        let (hu, hv) = self.steps();
        // En un borde la función se queda quieta: basta con el lado que se mueve.
        ((self.at(u + hu, v) - self.at(u - hu, v)) / (2.0 * hu), (self.at(u, v + hv) - self.at(u, v - hv)) / (2.0 * hv))
    }

    fn normal(&self, u: f64, v: f64) -> DVec3 {
        let (a, b) = self.slopes(u, v);
        a.cross(b).normalize_or_zero()
    }

    pub fn period(&self) -> [Option<f64>; 2] {
        match self {
            Surface::Cone { .. } | Surface::Sphere { .. } => [Some(TAU), None],
            Surface::Torus { major, minor, .. } => [Some(TAU), (major >= minor).then_some(TAU)],
            Surface::Spline { u, v, closed, .. } => [closed[0].then(|| u.range().1 - u.range().0), closed[1].then(|| v.range().1 - v.range().0)],
            Surface::Revolve { c, .. } => [Some(TAU), c.period()],
            Surface::Extrude { c, .. } => [c.period(), None],
            Surface::Offset { s, .. } => s.period(),
            Surface::Plane(_) => [None, None],
        }
    }

    /// Alturas v en las que toda la vuelta se reduce a un punto.
    pub fn poles(&self) -> Vec<f64> {
        match self {
            Surface::Cone { r, k, .. } if k.abs() > 1e-12 => vec![-r / k],
            Surface::Sphere { .. } => vec![-PI / 2.0, PI / 2.0],
            Surface::Torus { major, minor, .. } if major < minor => { let v = (-major / minor).acos(); vec![-v, v, TAU - v] }
            Surface::Revolve { c, f } => c.range().into_iter().flat_map(|r| [r.0, r.1]).filter(|t| { let l = f.local(c.at(*t)); l.x.hypot(l.y) < 1e-6 }).collect(),
            Surface::Spline { u, v, .. } => {
                let (a, b) = u.range();
                [v.range().0, v.range().1].into_iter().filter(|v| (1..=7).all(|i| (self.at(a + (b - a) * i as f64 / 7.0, *v) - self.at(a, *v)).length() < 1e-6)).collect()
            }
            Surface::Offset { s, .. } => s.poles(),
            _ => vec![],
        }
    }

    /// Límites naturales, para caras sin contorno.
    pub fn limits(&self) -> Option<[f64; 4]> {
        match self {
            Surface::Sphere { .. } => Some([0.0, TAU, -PI / 2.0, PI / 2.0]),
            Surface::Torus { major, minor, .. } if major >= minor => Some([0.0, TAU, 0.0, TAU]),
            Surface::Torus { .. } => { let p = self.poles(); Some([0.0, TAU, p[0], p[1]]) }
            Surface::Spline { u, v, .. } => Some([u.range().0, u.range().1, v.range().0, v.range().1]),
            Surface::Revolve { c, .. } => c.range().map(|r| [0.0, TAU, r.0, r.1]),
            _ => None,
        }
    }

    pub fn param(&self, p: DVec3, hint: Option<DVec2>) -> DVec2 {
        match self {
            Surface::Plane(f) => f.local(p).truncate(),
            Surface::Cone { f, .. } => { let l = f.local(p); DVec2::new(l.y.atan2(l.x), l.z) }
            Surface::Sphere { f, r } => { let l = f.local(p); DVec2::new(l.y.atan2(l.x), (l.z / r).clamp(-1.0, 1.0).asin()) }
            Surface::Torus { f, major, minor } => {
                let l = f.local(p);
                let rho = l.x.hypot(l.y);
                let off = |r: f64| ((r - major).hypot(l.z) - minor).abs();
                // Con el tubo mayor que el anillo hay además una parte interior, al otro lado del eje.
                if major < minor && off(-rho) < off(rho) {
                    return DVec2::new((-l.y).atan2(-l.x), l.z.atan2(-rho - major).rem_euclid(TAU));
                }
                DVec2::new(l.y.atan2(l.x), l.z.atan2(rho - major))
            }
            Surface::Revolve { c, f } => {
                let l = f.local(p);
                let rho = l.x.hypot(l.y);
                let v = c.nearest(hint.map(|h| h.y), |q| { let q = f.local(q); DVec3::new(q.x.hypot(q.y) - rho, q.z - l.z, 0.0) });
                let q = f.local(c.at(v));
                DVec2::new(l.y.atan2(l.x) - q.y.atan2(q.x), v)
            }
            Surface::Extrude { c, d } => {
                let n = d.normalize_or_zero();
                let u = c.nearest(hint.map(|h| h.x), |q| { let e = q - p; e - n * e.dot(n) });
                DVec2::new(u, (p - c.at(u)).dot(*d) / d.length_squared().max(1e-300))
            }
            Surface::Offset { s, .. } => {
                // La base da un punto de partida muy cercano.
                let h = s.param(p, hint);
                self.newton(p, h, 1e9)
            }
            Surface::Spline { u, v, .. } => {
                let (ru, rv) = (u.range(), v.range());
                if let Some(h) = hint {
                    let q = self.newton(p, h, 0.05);
                    if (self.at(q.x, q.y) - p).length() < 1e-5 { return q; }
                }
                let count = |b: &Basis| (b.spans().len() * 4).clamp(12, 80);
                let (nu, nv) = (count(u), count(v));
                let mut tries = Vec::with_capacity((nu + 1) * (nv + 1));
                for i in 0..=nu {
                    for j in 0..=nv {
                        let q = DVec2::new(ru.0 + (ru.1 - ru.0) * i as f64 / nu as f64, rv.0 + (rv.1 - rv.0) * j as f64 / nv as f64);
                        tries.push(((self.at(q.x, q.y) - p).length_squared(), q));
                    }
                }
                tries.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut best = (f64::MAX, tries[0].1);
                for t in tries.iter().take(6) {
                    let q = self.newton(p, t.1, 0.1);
                    let e = (self.at(q.x, q.y) - p).length();
                    if e < best.0 { best = (e, q); }
                    if e < 1e-6 { break; }
                }
                best.1
            }
        }
    }

    /// Acerca (u, v) al punto. `reach` limita cada paso, como fracción del rango.
    fn newton(&self, p: DVec3, mut q: DVec2, reach: f64) -> DVec2 {
        let limits = self.limits();
        let period = self.period();
        let max = limits.map_or(DVec2::splat(1e9), |l| DVec2::new(l[1] - l[0], l[3] - l[2]) * reach);
        for _ in 0..25 {
            let e = p - self.at(q.x, q.y);
            let (a, b) = self.slopes(q.x, q.y);
            let (aa, ab, bb) = (a.dot(a), a.dot(b), b.dot(b));
            let det = aa * bb - ab * ab;
            let (ea, eb) = (e.dot(a), e.dot(b));
            let s = if det.abs() > 1e-14 * aa * bb { DVec2::new(bb * ea - ab * eb, aa * eb - ab * ea) / det } else { DVec2::new(if aa > 0.0 { ea / aa } else { 0.0 }, 0.0) };
            let mut n = q + s.clamp(-max, max);
            if let Some(l) = limits {
                if period[0].is_none() { n.x = n.x.clamp(l[0], l[1]); }
                if period[1].is_none() { n.y = n.y.clamp(l[2], l[3]); }
            }
            let moved = ((n - q) / max.min(DVec2::ONE)).abs().max_element();
            q = n;
            if moved < 1e-10 { break; }
        }
        q
    }
}
