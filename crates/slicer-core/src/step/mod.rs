//! Lectura de STEP (ISO 10303-21): sólidos con caras planas, curvas y libres, y ensamblajes.
//!
//! Cada arista se convierte en puntos una sola vez y la comparten sus dos caras, así que la malla
//! sale cerrada. Cada cara se triangula en el plano de sus parámetros.

mod cdt;
mod geom;
mod text;

use crate::{
    mesh::Mesh,
    project::{Object, Part, Scene},
    Result,
};
use cdt::Cdt;
use geom::{Basis, Curve, Frame, Surface};
use glam::{DMat4, DVec2, DVec3, DVec4};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use text::{File, Value};

/// Error máximo de cuerda, en milímetros.
const TOL: f64 = 0.01;

pub fn read(data: &[u8], stem: &str) -> Result<(Scene, Vec<String>)> {
    let file = File::parse(data)?;
    let r = Reader { f: &file };
    let mut solids = r.placed();
    if solids.is_empty() {
        solids = file.of(&["MANIFOLD_SOLID_BREP", "BREP_WITH_VOIDS", "FACETED_BREP", "SHELL_BASED_SURFACE_MODEL"]).into_iter().map(|id| (id, DMat4::IDENTITY, String::new())).collect();
    }
    if solids.is_empty() {
        return Err("El STEP no contiene ningún sólido.".into());
    }
    let scale = r.scale();
    let mut warnings = Vec::new();
    let mut done: HashMap<u32, (Mesh, usize)> = HashMap::new();
    let mut parts = Vec::new();
    let many = solids.len() > 1;
    for (i, (id, at, name)) in solids.iter().enumerate() {
        if !done.contains_key(id) {
            done.insert(*id, r.solid(*id, TOL / scale)?);
        }
        let (m, failed) = &done[id];
        let own = file.get(*id).and_then(|e| e.first()).and_then(|e| e.1.first()).map(|v| v.text()).unwrap_or_default();
        let name = [own.as_str(), name.as_str()].into_iter().map(str::trim).find(|n| !n.is_empty() && !n.eq_ignore_ascii_case("none")).map(String::from)
            .unwrap_or_else(|| if many { format!("{stem} {}", i + 1) } else { stem.into() });
        if *failed > 0 {
            warnings.push(format!("«{name}»: {failed} caras no se han podido convertir. Revisa la pieza y repárala si hace falta."));
        }
        if !m.is_empty() {
            parts.push(Part::new(&name, m.transformed(&(DMat4::from_scale(DVec3::splat(scale)) * *at)), 1));
        }
    }
    if parts.is_empty() {
        return Err("No se ha podido convertir ninguna cara del STEP.".into());
    }
    Ok((Scene { objects: vec![Object::new(stem, parts)], ..Default::default() }, warnings))
}

struct Reader<'a> {
    f: &'a File,
}

/// Punto del contorno en el plano (u, v) y su vértice en la malla.
type Uv = (DVec2, usize);

impl Reader<'_> {
    fn args(&self, id: u32, names: &[&str]) -> Option<&[Value]> {
        self.f.get(id)?.iter().find(|e| names.contains(&e.0.as_str())).map(|e| &e.1[..])
    }

    fn vec(&self, v: &Value, names: &[&str]) -> Option<DVec3> {
        let l = self.args(v.id()?, names)?.get(1)?.list()?;
        let c = |i: usize| l.get(i).map_or(Some(0.0), Value::num);
        Some(DVec3::new(c(0)?, c(1)?, c(2)?))
    }

    fn point(&self, v: &Value) -> Option<DVec3> {
        self.vec(v, &["CARTESIAN_POINT"]).filter(|p| p.is_finite())
    }

    fn frame(&self, v: &Value) -> Option<Frame> {
        let a = self.args(v.id()?, &["AXIS2_PLACEMENT_3D"])?;
        let dir = |i: usize| a.get(i).and_then(|v| self.vec(v, &["DIRECTION"]));
        Some(Frame::new(self.point(a.get(1)?)?, dir(2).unwrap_or(DVec3::Z), dir(3).or(if dir(2).is_none() { Some(DVec3::X) } else { None })))
    }

    fn basis(&self, degree: usize, count: usize, mults: Option<&Value>, knots: Option<&Value>, kind: &str) -> Option<Basis> {
        let knots = match mults.zip(knots) {
            Some((m, k)) => m.list()?.iter().zip(k.list()?).flat_map(|(m, k)| std::iter::repeat_n(k.num().unwrap_or(0.0), m.num().unwrap_or(0.0).clamp(0.0, 1e6) as usize)).collect(),
            // Sin nudos escritos se deducen del tipo.
            None => {
                let (p, n) = (degree as i64, count as i64);
                (0..n + p + 1).map(|i| match kind {
                    "UNIFORM" => i as f64,
                    "BEZIER" => (((i + p - 1) / p.max(1)) - 1).clamp(0, (n - 1) / p.max(1)) as f64,
                    _ => (i - p).clamp(0, n - p) as f64,
                }).collect::<Vec<f64>>()
            }
        };
        (degree >= 1 && degree <= 40 && count > degree && knots.len() == count + degree + 1 && knots.windows(2).all(|w| w[0] <= w[1]) && knots[degree] < knots[count]).then_some(Basis { degree, knots })
    }

    /// Curva y si se recorre al revés.
    fn curve(&self, id: u32, depth: u32) -> Option<(Curve, bool)> {
        if depth > 8 {
            return None;
        }
        let e = self.f.get(id)?;
        let find = |n: &str| e.iter().find(|x| x.0 == n).map(|x| &x.1[..]);
        // Las entidades compuestas no repiten el nombre en cada parte.
        let skip = usize::from(e.len() == 1);
        for (name, a) in e {
            let conic = || Some((self.frame(a.get(1)?)?, a.get(2)?.num()?, a.get(3).and_then(Value::num)));
            return Some(match name.as_str() {
                "LINE" => {
                    let v = self.args(a.get(2)?.id()?, &["VECTOR"])?;
                    (Curve::Line { p: self.point(a.get(1)?)?, d: self.vec(v.get(1)?, &["DIRECTION"])?.try_normalize()? }, false)
                }
                "CIRCLE" => { let (f, r, _) = conic()?; (Curve::Ellipse { f, a: r, b: r }, false) }
                "ELLIPSE" => { let (f, a, b) = conic()?; (Curve::Ellipse { f, a, b: b? }, false) }
                "HYPERBOLA" => { let (f, a, b) = conic()?; (Curve::Hyperbola { f, a, b: b? }, false) }
                "PARABOLA" => { let (f, focal, _) = conic()?; (Curve::Parabola { f, focal }, false) }
                "POLYLINE" => {
                    let p: Vec<DVec3> = a.get(1)?.list()?.iter().map(|p| self.point(p)).collect::<Option<_>>()?;
                    if p.len() < 2 { return None; }
                    (Curve::Poly(p), false)
                }
                "SURFACE_CURVE" | "SEAM_CURVE" | "INTERSECTION_CURVE" => return self.curve(a.get(1)?.id()?, depth + 1),
                "TRIMMED_CURVE" => {
                    let (c, back) = self.curve(a.get(1)?.id()?, depth + 1)?;
                    (c, back != (a.get(4)?.flag() == Some(false)))
                }
                "B_SPLINE_CURVE" | "B_SPLINE_CURVE_WITH_KNOTS" | "BEZIER_CURVE" | "UNIFORM_CURVE" | "QUASI_UNIFORM_CURVE" => {
                    let head = if skip == 1 { a.get(1..)? } else { find("B_SPLINE_CURVE")? };
                    let degree = head.first()?.num()? as usize;
                    let pts: Vec<DVec3> = head.get(1)?.list()?.iter().map(|p| self.point(p)).collect::<Option<_>>()?;
                    let knots = if skip == 1 { head.get(5..) } else { find("B_SPLINE_CURVE_WITH_KNOTS") };
                    let kind = if e.iter().any(|x| x.0 == "BEZIER_CURVE") { "BEZIER" } else if e.iter().any(|x| x.0 == "UNIFORM_CURVE") { "UNIFORM" } else { "" };
                    let basis = self.basis(degree, pts.len(), knots.and_then(|k| k.first()), knots.and_then(|k| k.get(1)), kind)?;
                    let w = find("RATIONAL_B_SPLINE_CURVE").and_then(|a| a.first()?.list());
                    let ctrl = pts.iter().enumerate().map(|(i, p)| { let w = w.and_then(|w| w.get(i)?.num()).filter(|w| *w > 0.0).unwrap_or(1.0); (*p * w).extend(w) }).collect();
                    let mut c = Curve::Spline { basis, ctrl, closed: false };
                    let (a, b) = c.range()?;
                    let same = (c.at(a) - c.at(b)).length() < 1e-6;
                    if let Curve::Spline { closed, .. } = &mut c { *closed = same; }
                    (c, false)
                }
                _ => continue,
            });
        }
        None
    }

    fn surface(&self, id: u32, depth: u32) -> Option<Surface> {
        if depth > 8 {
            return None;
        }
        let e = self.f.get(id)?;
        let find = |n: &str| e.iter().find(|x| x.0 == n).map(|x| &x.1[..]);
        let skip = usize::from(e.len() == 1);
        for (name, a) in e {
            let f = || self.frame(a.get(1)?);
            let n = |i: usize| a.get(i).and_then(Value::num);
            return Some(match name.as_str() {
                "PLANE" => Surface::Plane(f()?),
                "CYLINDRICAL_SURFACE" => Surface::Cone { f: f()?, r: n(2)?, k: 0.0 },
                "CONICAL_SURFACE" => Surface::Cone { f: f()?, r: n(2)?, k: (n(3)? * self.angle()).tan() },
                "SPHERICAL_SURFACE" => Surface::Sphere { f: f()?, r: n(2)? },
                "TOROIDAL_SURFACE" | "DEGENERATE_TOROIDAL_SURFACE" => Surface::Torus { f: f()?, major: n(2)?, minor: n(3)? },
                "SURFACE_OF_REVOLUTION" => {
                    let ax = self.args(a.get(2)?.id()?, &["AXIS1_PLACEMENT"])?;
                    let z = ax.get(2).and_then(|d| self.vec(d, &["DIRECTION"])).unwrap_or(DVec3::Z);
                    Surface::Revolve { c: self.curve(a.get(1)?.id()?, depth + 1)?.0, f: Frame::new(self.point(ax.get(1)?)?, z, None) }
                }
                "SURFACE_OF_LINEAR_EXTRUSION" => {
                    let v = self.args(a.get(2)?.id()?, &["VECTOR"])?;
                    Surface::Extrude { c: self.curve(a.get(1)?.id()?, depth + 1)?.0, d: self.vec(v.get(1)?, &["DIRECTION"])?.try_normalize()? }
                }
                "OFFSET_SURFACE" => Surface::Offset { s: Box::new(self.surface(a.get(1)?.id()?, depth + 1)?), d: n(2)? },
                "RECTANGULAR_TRIMMED_SURFACE" | "CURVE_BOUNDED_SURFACE" => return self.surface(a.get(1)?.id()?, depth + 1),
                "B_SPLINE_SURFACE" | "B_SPLINE_SURFACE_WITH_KNOTS" | "BEZIER_SURFACE" | "UNIFORM_SURFACE" | "QUASI_UNIFORM_SURFACE" => {
                    let head = if skip == 1 { a.get(1..)? } else { find("B_SPLINE_SURFACE")? };
                    let (du, dv) = (head.first()?.num()? as usize, head.get(1)?.num()? as usize);
                    let w = find("RATIONAL_B_SPLINE_SURFACE").and_then(|a| a.first()?.list());
                    let mut ctrl: Vec<Vec<DVec4>> = head.get(2)?.list()?.iter().enumerate().map(|(i, row)| row.list()?.iter().enumerate().map(|(j, p)| {
                        let w = w.and_then(|w| w.get(i)?.list()?.get(j)?.num()).filter(|w| *w > 0.0).unwrap_or(1.0);
                        Some((self.point(p)? * w).extend(w))
                    }).collect()).collect::<Option<_>>()?;
                    let cols = ctrl.first()?.len();
                    if ctrl.iter().any(|r| r.len() != cols) { return None; }
                    let k = if skip == 1 { head.get(7..) } else { find("B_SPLINE_SURFACE_WITH_KNOTS") };
                    let kind = if e.iter().any(|x| x.0 == "BEZIER_SURFACE") { "BEZIER" } else if e.iter().any(|x| x.0 == "UNIFORM_SURFACE") { "UNIFORM" } else { "" };
                    let k = |i: usize| k.and_then(|k| k.get(i));
                    let (mut u, mut v) = (self.basis(du, ctrl.len(), k(0), k(2), kind)?, self.basis(dv, cols, k(1), k(3), kind)?);
                    let make = |u: &Basis, v: &Basis, ctrl: &Vec<Vec<DVec4>>| Surface::Spline { u: u.clone(), v: v.clone(), ctrl: ctrl.clone(), closed: [false; 2] };
                    let mut s = make(&u, &v, &ctrl);
                    // Los polos se buscan a lo largo de u: si están al revés se gira la superficie,
                    // cambiando el signo de u para que la normal siga igual.
                    let ((a, b), (c, d)) = (u.range(), v.range());
                    if s.poles().is_empty() && [a, b].into_iter().any(|u| (1..=7).all(|i| (s.at(u, c + (d - c) * i as f64 / 7.0) - s.at(u, c)).length() < 1e-6)) {
                        let flipped: Vec<Vec<DVec4>> = (0..cols).rev().map(|j| ctrl.iter().map(|r| r[j]).collect()).collect();
                        let turned = Basis { degree: v.degree, knots: v.knots.iter().rev().map(|k| -k).collect() };
                        (u, v, ctrl) = (turned, u, flipped);
                        s = make(&u, &v, &ctrl);
                    }
                    let ((a, b), (c, d)) = (u.range(), v.range());
                    let same = |f: &dyn Fn(f64) -> (DVec3, DVec3)| (0..=7).all(|i| { let (p, q) = f(i as f64 / 7.0); (p - q).length() < 1e-6 });
                    let closed = [same(&|t| (s.at(a, c + (d - c) * t), s.at(b, c + (d - c) * t))), same(&|t| (s.at(a + (b - a) * t, c), s.at(a + (b - a) * t, d)))];
                    Surface::Spline { u, v, ctrl, closed }
                }
                _ => continue,
            });
        }
        None
    }

    /// Milímetros por unidad del archivo.
    fn scale(&self) -> f64 {
        self.unit("LENGTH_UNIT", 0).filter(|s| *s > 1e-9 && s.is_finite()).unwrap_or(1.0)
    }

    /// Radianes por unidad de ángulo.
    fn angle(&self) -> f64 {
        self.unit("PLANE_ANGLE_UNIT", 0).filter(|s| *s > 0.0).unwrap_or(1.0)
    }

    fn unit(&self, kind: &str, depth: u32) -> Option<f64> {
        let list = self.f.of(&["GLOBAL_UNIT_ASSIGNED_CONTEXT"]).into_iter().find_map(|id| self.args(id, &["GLOBAL_UNIT_ASSIGNED_CONTEXT"])?.first()?.list())?;
        let id = list.iter().filter_map(Value::id).find(|id| self.f.get(*id).is_some_and(|e| e.iter().any(|x| x.0 == kind)))?;
        self.unit_value(id, depth)
    }

    fn unit_value(&self, id: u32, depth: u32) -> Option<f64> {
        if depth > 6 {
            return None;
        }
        if let Some(a) = self.args(id, &["SI_UNIT"]) {
            // En una entidad simple las dimensiones van delante.
            let names: Vec<String> = a.iter().filter_map(|v| if let Value::Enum(s) = v { Some(s.clone()) } else { None }).collect();
            let k = match names.first().map_or("", |s| s.as_str()) { "MILLI" => 1e-3, "CENTI" => 1e-2, "DECI" => 0.1, "KILO" => 1e3, "MICRO" => 1e-6, "NANO" => 1e-9, _ => 1.0 };
            return Some(if names.iter().any(|n| n == "METRE") { k * 1000.0 } else { k });
        }
        let m = self.args(id, &["CONVERSION_BASED_UNIT"])?.get(1)?.id()?;
        let a = self.f.get(m)?.iter().find(|e| e.0.ends_with("MEASURE_WITH_UNIT") && !e.1.is_empty())?;
        let n = match a.1.first()? { Value::Typed(_, v) => v.first()?.num()?, v => v.num()? };
        Some(n * self.unit_value(a.1.get(1)?.id()?, depth + 1)?)
    }

    /// Sólidos colocados según el ensamblaje, con el nombre de su pieza.
    fn placed(&self) -> Vec<(u32, DMat4, String)> {
        let f = self.f;
        let reps: Vec<u32> = f.iter().filter(|(_, e)| e.iter().any(|x| x.0.ends_with("SHAPE_REPRESENTATION") && x.0 != "SHAPE_DEFINITION_REPRESENTATION" && x.0 != "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION")).map(|x| *x.0).collect();
        // Representaciones de la misma pieza.
        let mut same: HashMap<u32, Vec<u32>> = HashMap::new();
        // Hijo → padre, con su colocación.
        let mut kids: HashMap<u32, Vec<(u32, DMat4)>> = HashMap::new();
        let mut child = HashSet::new();
        let place = |v: &Value| self.frame(v).map(|f| f.matrix());
        // Pieza que contiene a otra según la estructura del producto, para saber cuál es cuál.
        let product_rep: HashMap<u32, Vec<u32>> = f.of(&["SHAPE_DEFINITION_REPRESENTATION"]).into_iter().filter_map(|id| {
            let a = self.args(id, &["SHAPE_DEFINITION_REPRESENTATION"])?;
            let pd = self.args(a.first()?.id()?, &["PRODUCT_DEFINITION_SHAPE"])?.get(2)?.id()?;
            Some((pd, a.get(1)?.id()?))
        }).fold(HashMap::new(), |mut m, (k, v)| { m.entry(k).or_insert_with(Vec::new).push(v); m });
        let parent_of: HashMap<u32, u32> = f.of(&["CONTEXT_DEPENDENT_SHAPE_REPRESENTATION"]).into_iter().filter_map(|id| {
            let a = self.args(id, &["CONTEXT_DEPENDENT_SHAPE_REPRESENTATION"])?;
            let use_ = self.args(a.get(1)?.id()?, &["PRODUCT_DEFINITION_SHAPE"])?.get(2)?.id()?;
            Some((a.first()?.id()?, self.args(use_, &["NEXT_ASSEMBLY_USAGE_OCCURRENCE"])?.get(3)?.id()?))
        }).collect();
        for (id, e) in f.iter() {
            let Some(a) = e.iter().find(|x| x.0 == "REPRESENTATION_RELATIONSHIP" || x.0 == "SHAPE_REPRESENTATION_RELATIONSHIP" && !x.1.is_empty()).map(|x| &x.1) else { continue };
            let Some((r1, r2)) = a.get(2).and_then(Value::id).zip(a.get(3).and_then(Value::id)) else { continue };
            let how = e.iter().find(|x| x.0 == "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION").and_then(|x| self.args(x.1.first()?.id()?, &["ITEM_DEFINED_TRANSFORMATION"]));
            if let Some(t) = how {
                let Some((m1, m2)) = t.get(2).and_then(place).zip(t.get(3).and_then(place)) else { continue };
                let swapped = parent_of.get(id).and_then(|p| product_rep.get(p)).is_some_and(|l| l.contains(&r1) && !l.contains(&r2));
                let (c, p, m) = if swapped { (r2, r1, m1 * m2.inverse()) } else { (r1, r2, m2 * m1.inverse()) };
                kids.entry(p).or_default().push((c, m));
                child.insert(c);
            } else {
                same.entry(r1).or_default().push(r2);
                same.entry(r2).or_default().push(r1);
            }
        }
        let names: HashMap<u32, String> = product_rep.iter().filter_map(|(pd, reps)| {
            let form = self.args(*pd, &["PRODUCT_DEFINITION", "PRODUCT_DEFINITION_WITH_ASSOCIATED_DOCUMENTS"])?.get(2)?.id()?;
            let p = self.args(form, &["PRODUCT_DEFINITION_FORMATION", "PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE"])?.get(2)?.id()?;
            let a = self.args(p, &["PRODUCT"])?;
            let n = [a.get(1), a.first()].into_iter().flatten().map(Value::text).find(|n| !n.trim().is_empty())?;
            Some(reps.iter().map(|r| (*r, n.clone())).collect::<Vec<_>>())
        }).flatten().collect();
        let family = |r: u32| {
            let (mut l, mut i) = (vec![r], 0);
            while i < l.len() {
                for n in same.get(&l[i]).into_iter().flatten() {
                    if !l.contains(n) { l.push(*n); }
                }
                i += 1;
            }
            l
        };
        // Un modelo repetido con MAPPED_ITEM tampoco es raíz.
        let maps: HashMap<u32, (u32, DMat4)> = f.of(&["MAPPED_ITEM"]).into_iter().filter_map(|id| {
            let a = self.args(id, &["MAPPED_ITEM"])?;
            let m = self.args(a.get(1)?.id()?, &["REPRESENTATION_MAP"])?;
            Some((id, (m.get(1)?.id()?, place(a.get(2)?)? * place(m.first()?)?.inverse())))
        }).collect();
        child.extend(maps.values().map(|m| m.0));
        let (mut out, mut seen) = (Vec::new(), HashSet::new());
        for r in reps {
            if seen.contains(&r) {
                continue;
            }
            let fam = family(r);
            seen.extend(fam.iter().copied());
            if fam.iter().any(|x| child.contains(x)) {
                continue;
            }
            let mut todo = vec![(fam, DMat4::IDENTITY, String::new(), 0)];
            while let Some((fam, m, up, depth)) = todo.pop() {
                let name = fam.iter().find_map(|x| names.get(x)).cloned().unwrap_or(up);
                for x in &fam {
                    let items = f.get(*x).into_iter().flatten().find_map(|e| e.1.iter().find_map(|v| v.list()));
                    for id in items.into_iter().flatten().filter_map(Value::id) {
                        if self.args(id, &["MANIFOLD_SOLID_BREP", "BREP_WITH_VOIDS", "FACETED_BREP", "SHELL_BASED_SURFACE_MODEL"]).is_some() {
                            out.push((id, m, name.clone()));
                        } else if let Some((r, t)) = maps.get(&id).filter(|_| depth < 32 && todo.len() < 10_000) {
                            todo.push((family(*r), m * *t, name.clone(), depth + 1));
                        }
                    }
                    for (c, t) in kids.get(x).into_iter().flatten().filter(|_| depth < 32) {
                        if todo.len() < 10_000 {
                            todo.push((family(*c), m * *t, name.clone(), depth + 1));
                        }
                    }
                }
                if out.len() > 10_000 {
                    return out;
                }
            }
        }
        out.sort_by_key(|s| s.0);
        out
    }

    /// Malla de un sólido y número de caras que no se pudieron convertir.
    fn solid(&self, id: u32, tol: f64) -> Result<(Mesh, usize)> {
        let mut faces: Vec<(u32, bool)> = Vec::new();
        let mut shells: Vec<(u32, bool)> = Vec::new();
        for (name, a) in self.f.get(id).into_iter().flatten() {
            match name.as_str() {
                "SHELL_BASED_SURFACE_MODEL" => shells.extend(a.get(1).and_then(Value::list).into_iter().flatten().filter_map(Value::id).map(|s| (s, true))),
                _ => {
                    // Las cavidades vienen en la lista que sigue a la cáscara exterior.
                    shells.extend(a.iter().filter_map(Value::id).map(|s| (s, true)));
                    shells.extend(a.iter().filter_map(Value::list).flatten().filter_map(Value::id).map(|s| (s, true)));
                }
            }
        }
        while let Some((s, sense)) = shells.pop() {
            if let Some(a) = self.args(s, &["ORIENTED_CLOSED_SHELL"]) {
                let same = a.iter().rev().find_map(Value::flag) != Some(false);
                shells.extend(a.iter().filter_map(Value::id).next().map(|s| (s, sense == same)));
            } else if let Some(l) = self.args(s, &["CLOSED_SHELL", "OPEN_SHELL"]).and_then(|a| a.get(1)?.list()) {
                faces.extend(l.iter().filter_map(Value::id).map(|f| (f, sense)));
            }
        }
        // Todos los puntos de las aristas, una vez.
        let mut verts: Vec<DVec3> = Vec::new();
        let mut points: HashMap<u32, usize> = HashMap::new();
        let mut edges: HashMap<u32, Vec<usize>> = HashMap::new();
        for (f, _) in &faces {
            for l in self.loops(*f) {
                for (e, _) in l.edges {
                    if !edges.contains_key(&e) {
                        if let Some(p) = self.edge(e, tol, &mut verts, &mut points) {
                            edges.insert(e, p);
                        }
                    }
                }
                for p in l.points {
                    if let Some(at) = self.args(p, &["CARTESIAN_POINT"]).and_then(|_| self.point(&Value::Ref(p))) {
                        points.entry(p).or_insert_with(|| { verts.push(at); verts.len() - 1 });
                    }
                }
            }
        }
        let made: Vec<Option<Mesh>> = faces.par_iter().map(|(f, sense)| self.face(*f, *sense, tol, &verts, &edges, &points)).collect();
        let failed = made.iter().filter(|m| m.is_none()).count();
        let shared = verts.len() as u32;
        let mut out = Mesh { verts, tris: vec![] };
        for m in made.into_iter().flatten() {
            let base = out.verts.len() as u32;
            out.verts.extend(m.verts);
            out.tris.extend(m.tris.iter().map(|t| t.map(|i| if i < shared { i } else { i - shared + base })));
        }
        out.weld(0.0);
        out.drop_unused();
        // Hay programas que no comparten las aristas entre caras: entonces se unen por cercanía.
        if !out.is_empty() && !out.report().watertight {
            let mut joined = out.clone();
            joined.weld(tol / 10.0);
            if joined.report().open_edges < out.report().open_edges {
                out = joined;
            }
        }
        if out.volume() < 0.0 {
            out.flip();
        }
        Ok((out, failed))
    }

    /// Puntos de una arista, de principio a fin.
    fn edge(&self, id: u32, tol: f64, verts: &mut Vec<DVec3>, points: &mut HashMap<u32, usize>) -> Option<Vec<usize>> {
        let a = self.args(id, &["EDGE_CURVE"])?;
        let mut vertex = |v: &Value| -> Option<usize> {
            let p = self.args(v.id()?, &["VERTEX_POINT"])?.get(1)?;
            let at = self.point(p)?;
            Some(*points.entry(v.id()?).or_insert_with(|| { verts.push(at); verts.len() - 1 }))
        };
        let (s, e) = (vertex(a.get(1)?)?, vertex(a.get(2)?)?);
        let (ps, pe) = (verts[s], verts[e]);
        let mut out = vec![s];
        if let Some((c, back)) = a.get(3).and_then(Value::id).and_then(|c| self.curve(c, 0)) {
            let forward = (a.get(4)?.flag() != Some(false)) != back;
            let (mut t0, mut t1) = (c.param(ps), c.param(pe));
            let same = s == e || (ps - pe).length() < 1e-9;
            match (c.period(), c.range()) {
                (Some(p), _) => {
                    // Siempre se avanza en el sentido de la arista, dando la vuelta entera si acaba donde empieza.
                    let d = (if forward { t1 - t0 } else { t0 - t1 }).rem_euclid(p);
                    let d = if same || d < 1e-9 * p { p } else { d };
                    t1 = if forward { t0 + d } else { t0 - d };
                }
                (None, Some((lo, hi))) if (t0 < t1) != forward => {
                    // El archivo no dice la verdad sobre el sentido: mandan los extremos.
                    if (t0 - t1).abs() < 1e-9 * (hi - lo) {
                        (t0, t1) = if forward { (lo, hi) } else { (hi, lo) };
                    }
                }
                _ => {}
            }
            for p in c.sample(t0, t1, tol) {
                if p.is_finite() {
                    out.push(verts.len());
                    verts.push(p);
                }
            }
        }
        out.push(e);
        Some(out)
    }

    fn loops(&self, face: u32) -> Vec<Loop> {
        let bounds = self.args(face, &["ADVANCED_FACE", "FACE_SURFACE", "FACE"]).and_then(|a| a.get(1)?.list()).unwrap_or(&[]);
        bounds.iter().filter_map(|b| {
            let a = self.args(b.id()?, &["FACE_BOUND", "FACE_OUTER_BOUND"])?;
            let same = a.get(2)?.flag() != Some(false);
            let id = a.get(1)?.id()?;
            let mut l = Loop::default();
            if let Some(e) = self.args(id, &["EDGE_LOOP"]) {
                l.edges = e.get(1)?.list()?.iter().filter_map(|o| {
                    let o = self.args(o.id()?, &["ORIENTED_EDGE"])?;
                    Some((o.get(3)?.id()?, (o.get(4)?.flag() != Some(false)) == same))
                }).collect();
                if !same { l.edges.reverse(); }
            } else if let Some(p) = self.args(id, &["POLY_LOOP"]) {
                l.points = p.get(1)?.list()?.iter().filter_map(Value::id).collect();
                if !same { l.points.reverse(); }
            }
            Some(l)
        }).collect()
    }

    /// Triangula una cara. Los índices menores que `verts.len()` son puntos compartidos.
    fn face(&self, id: u32, shell: bool, tol: f64, verts: &[DVec3], edges: &HashMap<u32, Vec<usize>>, points: &HashMap<u32, usize>) -> Option<Mesh> {
        let a = self.args(id, &["ADVANCED_FACE", "FACE_SURFACE", "FACE"])?;
        let sense = a.get(3).and_then(Value::flag) != Some(false);
        let loops = self.loops(id);
        // Contornos como listas de vértices, con la arista de la que sale cada tramo.
        let mut rings: Vec<Vec<(usize, u32)>> = Vec::new();
        for l in &loops {
            let mut r: Vec<(usize, u32)> = Vec::new();
            for (e, forward) in &l.edges {
                let p = edges.get(e)?;
                let n = p.len() - 1;
                r.extend((0..n).map(|i| (if *forward { p[i] } else { p[n - i] }, *e)));
            }
            r.extend(l.points.iter().filter_map(|p| Some((*points.get(p)?, 0))));
            if r.len() > 1 { rings.push(r); }
        }
        let surface = match a.get(2).and_then(Value::id).filter(|_| a.len() > 3) {
            Some(s) => self.surface(s, 0)?,
            None => {
                // Cara de un sólido facetado: el plano sale del contorno.
                let r = rings.first()?;
                let n: DVec3 = (0..r.len()).map(|i| verts[r[i].0].cross(verts[r[(i + 1) % r.len()].0])).sum();
                Surface::Plane(Frame::new(verts[r[0].0], n, None))
            }
        };
        let mut m = mesh_face(&surface, &rings, sense, tol, verts)?;
        if sense != shell { m.flip(); }
        Some(m)
    }
}

#[derive(Default)]
struct Loop {
    edges: Vec<(u32, bool)>,
    points: Vec<u32>,
}

fn area(p: &[Uv]) -> f64 {
    (0..p.len()).map(|i| p[i].0.perp_dot(p[(i + 1) % p.len()].0)).sum::<f64>() / 2.0
}

fn within(p: &[Uv], q: DVec2) -> bool {
    (0..p.len()).filter(|&i| {
        let (a, b) = (p[i].0, p[(i + 1) % p.len()].0);
        (a.y > q.y) != (b.y > q.y) && q.x < a.x + (q.y - a.y) / (b.y - a.y) * (b.x - a.x)
    }).count() % 2 == 1
}

fn mesh_face(s: &Surface, rings: &[Vec<(usize, u32)>], sense: bool, tol: f64, verts: &[DVec3]) -> Option<Mesh> {
    let mut extra: Vec<DVec3> = Vec::new();
    let period = s.period();
    let poles: Vec<(f64, DVec3)> = s.poles().into_iter().map(|v| (v, s.at(0.1, v))).collect();
    let step = period[0].map_or(1.0, |p| p / 48.0);
    let mut closed: Vec<Vec<Uv>> = Vec::new();
    // Contornos que dan la vuelta entera y no se cierran en (u, v).
    let mut open: Vec<(Vec<Uv>, usize)> = Vec::new();
    for ring in rings {
        let poles_at = |i: usize| poles.iter().filter(move |p| (p.1 - verts[ring[i % ring.len()].0]).length() < 1e-5).map(|p| p.0);
        let pole = |i: usize| poles_at(i).next();
        let n = ring.len();
        // Se empieza en un punto que no sea un polo: allí u no significa nada.
        let first = (0..n).find(|&i| pole(i).is_none())?;
        let mut line: Vec<Uv> = Vec::with_capacity(n + 1);
        // Posición de cada salto de polo y si la arista vuelve por donde vino.
        let mut jumps: Vec<(usize, bool)> = Vec::new();
        let near = |a: f64, b: f64, p: Option<f64>| p.map_or(a, |p| a + ((b - a) / p).round() * p);
        let mut hint: Option<DVec2> = None;
        for k in 0..=n {
            let i = (first + k) % n;
            let (id, _) = ring[i];
            if pole(i).is_some() {
                let (u, at) = line.last()?.0.into();
                let v = poles_at(i).min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))?;
                line.push((DVec2::new(u, v), id));
                jumps.push((line.len(), ring[(i + n - 1) % n].1 == ring[i].1 && ring[i].1 != 0));
                hint = None;
                continue;
            }
            let mut q = s.param(verts[id], hint);
            if !q.is_finite() { return None; }
            if let Some(l) = line.last() {
                q = DVec2::new(near(q.x, l.0.x, period[0]), near(q.y, l.0.y, period[1]));
            }
            hint = Some(q);
            line.push((q, id));
        }
        // Tras un polo no se sabe en qué vuelta se sigue: la da el cierre del contorno.
        for (j, (at, seam)) in jumps.iter().enumerate() {
            let shift = if j + 1 == jumps.len() { line[0].0.x - line[line.len() - 1].0.x } else if *seam && j == 0 { period[0]? } else { 0.0 };
            line[*at..].iter_mut().for_each(|p| p.0.x += shift);
        }
        for (at, _) in jumps.iter().rev() {
            // El polo se recorre entero, siempre con el mismo vértice.
            let (a, b) = (line[at - 1], line[*at].0.x);
            let n = ((b - a.0.x).abs() / step).ceil().max(1.0) as usize;
            line.splice(*at..*at, (1..=n).map(|i| (DVec2::new(a.0.x + (b - a.0.x) * i as f64 / n as f64, a.0.y), a.1)));
        }
        let turn = line[line.len() - 1].0 - line[0].0;
        let winds = [0, 1].map(|k| period[k].is_some_and(|p| turn[k].abs() > p / 2.0));
        if winds == [false, false] {
            line.pop();
            closed.push(line);
        } else if winds[0] != winds[1] {
            open.push((line, if winds[0] { 0 } else { 1 }));
        } else {
            return None;
        }
    }
    if rings.is_empty() || closed.is_empty() && open.is_empty() {
        let l = s.limits()?;
        // Cara completa: un rectángulo cuyos lados opuestos son la misma costura.
        let mut id = |p: DVec3| { extra.push(p); verts.len() + extra.len() - 1 };
        let n = 32;
        let at = |i: usize, a: f64, b: f64| a + (b - a) * i as f64 / n as f64;
        let side: Vec<usize> = (0..=n).map(|i| id(s.at(l[0], at(i, l[2], l[3])))).collect();
        let wrap_v = period[1].is_some();
        let row = |v: f64, end: usize, id: &mut dyn FnMut(DVec3) -> usize| -> Vec<usize> {
            let pole = poles.iter().any(|p| (p.0 - v).abs() < 1e-9);
            (0..=n).map(|i| if i == 0 || i == n || pole { end } else { id(s.at(at(i, l[0], l[1]), v)) }).collect()
        };
        if wrap_v || period[0].is_some() {
            let bottom = row(l[2], side[0], &mut id);
            let mut side = side;
            if wrap_v { side[n] = side[0]; }
            let top = if wrap_v { bottom.clone() } else { row(l[3], side[n], &mut id) };
            let mut r: Vec<Uv> = (0..n).map(|i| (DVec2::new(at(i, l[0], l[1]), l[2]), bottom[i])).collect();
            r.extend((0..n).map(|i| (DVec2::new(l[1], at(i, l[2], l[3])), side[i])));
            r.extend((1..=n).rev().map(|i| (DVec2::new(at(i, l[0], l[1]), l[3]), top[i])));
            r.extend((1..=n).rev().map(|i| (DVec2::new(l[0], at(i, l[2], l[3])), side[i])));
            closed.push(r);
        } else {
            return None;
        }
    }
    // Si las vueltas son en v, se intercambian los ejes.
    let swap = open.first().is_some_and(|o| o.1 == 1);
    if open.iter().any(|o| (o.1 == 1) != swap) {
        return None;
    }
    let turn = |q: DVec2| if swap { DVec2::new(q.y, -q.x) } else { q };
    let back = |q: DVec2| if swap { DVec2::new(-q.y, q.x) } else { q };
    let period = if swap { [period[1], period[0]] } else { period };
    let poles = if swap { vec![] } else { poles };
    closed.iter_mut().flatten().chain(open.iter_mut().flat_map(|o| &mut o.0)).for_each(|p| p.0 = turn(p.0));
    let at = |q: DVec2| { let q = back(q); s.at(q.x, q.y) };
    if !open.is_empty() {
        let p = period[0]?;
        let mut open: Vec<Vec<Uv>> = open.into_iter().map(|o| o.0).collect();
        let height = |l: &Vec<Uv>| l.iter().map(|q| q.0.y).sum::<f64>() / l.len() as f64;
        // Con la cara a la izquierda del contorno, avanzar en +u deja el interior por encima.
        let up = |l: &Vec<Uv>| (l[l.len() - 1].0.x > l[0].0.x) == sense;
        open.sort_by(|a, b| height(a).total_cmp(&height(b)));
        if open.len() % 2 == 1 {
            // Un solo borde: la cara llega hasta el polo.
            let l = if up(&open[0]) || open.len() > 1 { open.pop()? } else { open.remove(0) };
            let h = height(&l);
            let side = |v: f64| if up(&l) { v > h } else { v < h };
            let v = poles.iter().map(|p| p.0).filter(|v| side(*v)).min_by(|a, b| (a - h).abs().total_cmp(&(b - h).abs())).or_else(|| poles.first().map(|p| p.0))?;
            let (a, b) = (l[0], l[l.len() - 1]);
            extra.push(at(DVec2::new(a.0.x, v)));
            let id = verts.len() + extra.len() - 1;
            let mut r = l;
            r.extend((0..=48).map(|i| (DVec2::new(b.0.x + (a.0.x - b.0.x) * i as f64 / 48.0, v), id)));
            closed.push(r);
        }
        if let (Some(q), 2) = (period[1], open.len()) {
            // En un toro hay dos bandas posibles entre dos vueltas: la buena queda por encima de la primera.
            if !up(&open[0]) && up(&open[1]) {
                open[0].iter_mut().for_each(|p| p.0.y += q);
                open.swap(0, 1);
            }
        }
        let blocked: Vec<(f64, f64)> = closed.iter().map(|c| c.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.0.x), a.1.max(p.0.x)))).collect();
        let free = |u: f64| !blocked.iter().any(|b| { let d = (u - b.0).rem_euclid(p); d < b.1 - b.0 + 1e-9 });
        while open.len() >= 2 {
            let (mut a, mut b) = (open.remove(0), open.remove(0));
            for l in [&mut a, &mut b] {
                if l[l.len() - 1].0.x < l[0].0.x { l.reverse(); }
                l.pop();
            }
            // La costura une dos puntos con la misma u, lejos de los agujeros.
            let mut best = (f64::MAX, 0, 0);
            for (i, x) in a.iter().enumerate() {
                for (j, y) in b.iter().enumerate().step_by(1 + b.len() / 400) {
                    let d = (x.0.x - y.0.x).rem_euclid(p);
                    let d = d.min(p - d) + if free(x.0.x) && free(y.0.x) { 0.0 } else { 100.0 * p };
                    if d < best.0 { best = (d, i, j); }
                }
            }
            let spin = |l: &[Uv], i: usize| -> Vec<Uv> { l[i..].iter().copied().chain(l[..=i].iter().map(|q| (q.0 + DVec2::new(p, 0.0), q.1))).collect() };
            let (a, mut b) = (spin(&a, best.1), spin(&b, best.2));
            let shift = ((a[0].0.x - b[0].0.x) / p).round() * p;
            b.iter_mut().for_each(|q| q.0.x += shift);
            // Puntos intermedios de la costura, los mismos a los dos lados.
            let (from, to) = (a[0].0, b[0].0);
            let n = cells(&|t| at(from.lerp(to, t)), tol);
            let mid: Vec<Uv> = (1..n).map(|i| { let q = from.lerp(to, i as f64 / n as f64); extra.push(at(q)); (q, verts.len() + extra.len() - 1) }).collect();
            let mut r = a;
            r.extend(mid.iter().map(|q| (q.0 + DVec2::new(p, 0.0), q.1)));
            r.extend(b.into_iter().rev());
            r.extend(mid.into_iter().rev());
            closed.push(r);
        }
    }
    // Los agujeros se llevan a la misma vuelta que el contorno exterior.
    closed.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
    let (outer, holes) = closed.split_first_mut()?;
    for h in holes.iter_mut() {
        let tries = [0.0, 1.0, -1.0, 2.0, -2.0];
        let ks = |p: Option<f64>| if p.is_some() { &tries[..] } else { &tries[..1] };
        let found = ks(period[0]).iter().flat_map(|a| ks(period[1]).iter().map(move |b| DVec2::new(a * period[0].unwrap_or(0.0), b * period[1].unwrap_or(0.0))))
            .find(|d| h.iter().take(3).filter(|q| within(outer, q.0 + *d)).count() >= 2.min(h.len()));
        if let Some(d) = found { h.iter_mut().for_each(|q| q.0 += d); }
    }
    let (lo, hi) = closed.iter().flatten().fold((DVec2::MAX, DVec2::MIN), |a, p| (a.0.min(p.0), a.1.max(p.0)));
    let size = (hi - lo).max(DVec2::splat(1e-12));
    // Celdas que hacen falta en cada dirección para seguir la curvatura.
    let lines = [0.07, 0.29, 0.5, 0.71, 0.93];
    let (nu, nv) = if matches!(s, Surface::Plane(_)) { (1, 1) } else {
        (lines.iter().map(|k| cells(&|t| at(lo + size * DVec2::new(t, *k)), tol)).max()?, lines.iter().map(|k| cells(&|t| at(lo + size * DVec2::new(*k, t)), tol)).max()?)
    };
    // En un plano se conserva la proporción; en lo demás, la celda es la unidad.
    let cell = if nu == 1 && nv == 1 && matches!(s, Surface::Plane(_)) { DVec2::splat(size.max_element()) } else { DVec2::new(size.x / nu as f64, size.y / nv as f64) };
    let grid = (cdt::SIDE - 2.0) / (size / cell).max_element();
    let snap = |q: DVec2| { let g = (q - lo) / cell * grid; [g.x.round() as i64, g.y.round() as i64] };
    let mut c = Cdt::new();
    // Vértice de la malla de cada punto de la triangulación (los tres primeros son auxiliares).
    let mut ids: Vec<usize> = vec![usize::MAX; 3];
    let mut chains = Vec::new();
    for r in &closed {
        chains.push(r.iter().map(|(q, id)| {
            let k = c.insert(snap(*q));
            if k == ids.len() { ids.push(*id); }
            k
        }).collect::<Vec<_>>());
    }
    if nu > 1 || nv > 1 {
        let flat: Vec<(DVec2, DVec2)> = closed.iter().flat_map(|r| (0..r.len()).map(|i| ((r[i].0 - lo) / cell, (r[(i + 1) % r.len()].0 - lo) / cell))).collect();
        for j in 1..nv {
            let y = j as f64;
            // Cortes del contorno con esta fila: el interior queda entre pares.
            let mut cuts: Vec<f64> = flat.iter().filter(|(a, b)| (a.y > y) != (b.y > y)).map(|(a, b)| a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x)).collect();
            cuts.sort_by(f64::total_cmp);
            let close: Vec<&(DVec2, DVec2)> = flat.iter().filter(|(a, b)| a.y.min(b.y) < y + 0.35 && a.y.max(b.y) > y - 0.35).collect();
            for w in cuts.chunks_exact(2) {
                for i in (w[0] + 0.35).ceil() as i64..=(w[1] - 0.35).floor() as i64 {
                    let q = DVec2::new(i as f64, y);
                    // Demasiado cerca del borde saldrían triángulos muy finos.
                    let clear = close.iter().all(|(a, b)| {
                        let d = *b - *a;
                        let t = ((q - *a).dot(d) / d.length_squared().max(1e-300)).clamp(0.0, 1.0);
                        (*a + d * t - q).length_squared() > 0.1
                    });
                    if clear {
                        let q = lo + q * cell;
                        let k = c.insert(snap(q));
                        if k == ids.len() {
                            extra.push(at(q));
                            ids.push(verts.len() + extra.len() - 1);
                        }
                    }
                }
            }
        }
    }
    for r in &chains {
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            if a != b && !c.enforce(a, b) {
                return None;
            }
        }
    }
    let tris: Vec<[u32; 3]> = c.inside().into_iter().map(|t| t.map(|i| ids[i])).filter(|t| t[0] != t[1] && t[1] != t[2] && t[2] != t[0] && t.iter().all(|i| *i != usize::MAX)).map(|t| t.map(|i| i as u32)).collect();
    Some(Mesh { verts: extra, tris })
}

/// Cuántos tramos rectos hacen falta para seguir una curva de 0 a 1.
fn cells(f: &dyn Fn(f64) -> DVec3, tol: f64) -> usize {
    let mut n = 1;
    while n < 256 {
        let ok = (0..n).all(|i| {
            let (a, b) = (i as f64 / n as f64, (i + 1) as f64 / n as f64);
            let (p, q) = (f(a), f(b));
            // Con un solo tramo se miran más puntos: una onda completa pasaría por recta.
            [0.25, 0.5, 0.75].iter().all(|k| (f(a + (b - a) * k) - p.lerp(q, *k)).length() < tol * 1.5)
        });
        if ok { break; }
        n *= 2;
    }
    n
}
