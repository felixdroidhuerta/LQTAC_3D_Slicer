//! Uniones de ensamblaje: rosca indexada y pin.
//!
//! Las dos piezas se tocan en un plano. El macho sale de A y entra en B por +Z local.
//! Ese plano de contacto es el tope mecánico: macho y hembra comparten fase, así que al hacer
//! tope las piezas recuperan la orientación que tenían en el modelo original.

use crate::{
    mesh::Mesh,
    ops::{boolean, BoolOp},
    slice::poly::{self, Poly},
    Result,
};
use glam::{DMat4, DVec2, DVec3, DVec4};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// Base ortonormal a derechas con Z = `axis` y origen en `origin`.
pub fn frame(origin: DVec3, axis: DVec3) -> DMat4 {
    let (x, y) = axis.any_orthonormal_pair();
    // `any_orthonormal_pair` no garantiza la mano: se impone aquí.
    let y = if x.cross(y).dot(axis) < 0.0 { -y } else { y };
    DMat4::from_cols(
        DVec4::from((x, 0.0)),
        DVec4::from((y, 0.0)),
        DVec4::from((axis, 0.0)),
        DVec4::from((origin, 1.0)),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JointKind {
    ThreadIso,
    ThreadAcme,
    ThreadTrapezoidal,
    Pin,
    PinKeyed,
}

impl JointKind {
    pub fn is_thread(self) -> bool {
        !matches!(self, JointKind::Pin | JointKind::PinKeyed)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JointSpec {
    pub kind: JointKind,
    pub diameter_mm: f64,
    /// Longitud del macho dentro de B.
    pub length_mm: f64,
    /// Holgura perpendicular a las superficies. Se aplica entera en la hembra.
    pub clearance_mm: f64,
    pub pitch_mm: f64,
    pub starts: u32,
    pub lead_in_mm: f64,
    /// Pared mínima de B alrededor y al fondo del alojamiento.
    pub min_wall_mm: f64,
}

impl Default for JointSpec {
    fn default() -> Self {
        Self {
            kind: JointKind::ThreadAcme,
            diameter_mm: 16.0,
            length_mm: 10.0,
            clearance_mm: 0.2,
            pitch_mm: 2.5,
            starts: 1,
            lead_in_mm: 1.5,
            min_wall_mm: 1.2,
        }
    }
}

/// Cálculo de rosca indexada (mismas fórmulas que `IndexedThreadConnector` del fork).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexedThread {
    pub lead_mm: f64,
    pub turns: f64,
    pub start_phase_degrees: f64,
}

pub fn indexed_thread(pitch: f64, engagement: f64, target_deg: f64, starts: u32) -> Result<IndexedThread> {
    if !(pitch.is_finite() && pitch > 0.0) {
        return Err("El paso de rosca debe ser positivo.".into());
    }
    if !(engagement.is_finite() && engagement >= 0.0) || !target_deg.is_finite() || starts == 0 {
        return Err("Los datos de la rosca indexada no son válidos.".into());
    }
    let lead_mm = pitch * starts as f64;
    let turns = engagement / lead_mm;
    Ok(IndexedThread { lead_mm, turns, start_phase_degrees: (target_deg - 360.0 * turns).rem_euclid(360.0) })
}

/// Perfil simétrico del diente: ancho de cresta y profundidad nominales, y semiángulo del flanco.
struct Profile {
    crest: f64,
    depth: f64,
    half_angle: f64,
}

impl JointSpec {
    fn profile(&self) -> Profile {
        let p = self.pitch_mm;
        match self.kind {
            JointKind::ThreadIso => Profile { crest: p / 8.0, depth: 0.6134 * p, half_angle: 30f64.to_radians() },
            JointKind::ThreadTrapezoidal => {
                Profile { crest: 0.366 * p, depth: 0.5 * p, half_angle: 15f64.to_radians() }
            }
            _ => Profile { crest: 0.3707 * p, depth: 0.5 * p, half_angle: 14.5f64.to_radians() },
        }
    }

    pub fn validate(&self) -> Result<()> {
        let nums = [self.diameter_mm, self.length_mm, self.clearance_mm, self.pitch_mm, self.lead_in_mm, self.min_wall_mm];
        if nums.iter().any(|v| !v.is_finite()) {
            return Err("Hay un valor de la unión que no es un número válido.".into());
        }
        if !(2.0..=300.0).contains(&self.diameter_mm) {
            return Err("El diámetro de la unión debe estar entre 2 y 300 mm.".into());
        }
        if !(1.0..=300.0).contains(&self.length_mm) {
            return Err("La longitud de la unión debe estar entre 1 y 300 mm.".into());
        }
        if !(0.0..=1.0).contains(&self.clearance_mm) {
            return Err("La holgura debe estar entre 0 y 1 mm.".into());
        }
        if self.lead_in_mm < 0.0 || self.min_wall_mm < 0.0 {
            return Err("El chaflán y la pared mínima no pueden ser negativos.".into());
        }
        if self.kind.is_thread() {
            if !(0.5..=20.0).contains(&self.pitch_mm) || !(1..=8).contains(&self.starts) {
                return Err("El paso debe estar entre 0,5 y 20 mm, con 1 a 8 entradas.".into());
            }
            let p = self.profile();
            if self.diameter_mm / 2.0 - p.depth < 1.0 {
                return Err("El paso es demasiado grande para este diámetro: no queda núcleo.".into());
            }
            // Ancho de la ranura en el diámetro interior: lo que falta hasta el paso es filete.
            let flank = self.clearance_mm / p.half_angle.cos();
            let groove = p.crest + 2.0 * (p.depth - self.clearance_mm) * p.half_angle.tan() + 2.0 * flank;
            if groove > self.pitch_mm * 0.95 {
                return Err("La holgura es demasiado grande para este paso: la rosca hembra se quedaría sin filete.".into());
            }
        }
        Ok(())
    }

    /// Radio del hilo en (θ, z), desplazado `c` en perpendicular hacia fuera y `shift` en Z.
    fn thread_radius(&self, theta: f64, z: f64, c: f64, shift: f64) -> f64 {
        let p = self.profile();
        let pitch = self.pitch_mm;
        let phase = (z - shift - self.starts as f64 * pitch * theta / TAU).rem_euclid(pitch);
        let x = phase.min(pitch - phase); // distancia axial al centro de la cresta
        let crest = self.diameter_mm / 2.0;
        let flank = crest - (x - p.crest / 2.0 - c / p.half_angle.cos()) / p.half_angle.tan();
        flank.clamp(crest - p.depth + c, crest + c)
    }

    /// Juego axial por flanco que introduce la holgura.
    pub fn axial_gap(&self) -> f64 {
        if self.kind.is_thread() { self.clearance_mm / self.profile().half_angle.cos() } else { self.clearance_mm }
    }

    fn segments(&self) -> usize {
        ((self.diameter_mm * 4.0) as usize).clamp(48, 160)
    }

    fn rings(&self, z0: f64, z1: f64) -> Vec<f64> {
        let step = if self.kind.is_thread() { self.pitch_mm / 16.0 } else { 0.5 };
        let n = ((z1 - z0) / step).ceil().max(2.0) as usize;
        (0..=n).map(|i| z0 + (z1 - z0) * i as f64 / n as f64).collect()
    }

    fn body_radius(&self, theta: f64, z: f64, c: f64, shift: f64) -> f64 {
        let r = self.diameter_mm / 2.0;
        match self.kind {
            JointKind::Pin => r + c,
            // Cara plana al 70 % del radio: impide el giro y fija la orientación.
            JointKind::PinKeyed => {
                let cos = theta.cos();
                if cos > 1e-9 { (r + c).min((0.7 * r + c) / cos) } else { r + c }
            }
            _ => self.thread_radius(theta, z, c, shift),
        }
    }

    /// Macho, con raíz de `root` mm por debajo del plano de contacto (z = 0).
    pub fn male(&self, root: f64) -> Mesh {
        let r = self.diameter_mm / 2.0;
        let crest = if self.kind.is_thread() { r - 0.15 * self.profile().depth } else { r };
        let chamfer = self.lead_in_mm.min(self.length_mm / 2.0).min(r * 0.6);
        let len = self.length_mm;
        let mut zs = self.rings(0.0, len);
        if root > 0.0 {
            zs.insert(0, -root);
        }
        Mesh::polar(&zs, self.segments(), |a, z| {
            let tip = crest - (chamfer - (len - z)).max(0.0);
            // La raíz queda dentro de A: cilindro liso para una unión limpia.
            if z < 0.0 { self.body_radius(a, 0.0, 0.0, 0.0).min(crest) } else { self.body_radius(a, z, 0.0, 0.0).min(tip) }
        })
    }

    /// Fondo del alojamiento: deja sitio para que hagan tope las caras, no la punta.
    pub fn socket_depth(&self) -> f64 {
        self.length_mm + (2.0 * self.axial_gap()).max(0.5)
    }

    /// Volumen que se resta de B.
    pub fn socket(&self) -> Mesh {
        let depth = self.socket_depth();
        let mouth = self.diameter_mm / 2.0 + self.clearance_mm;
        let flare = 0.6;
        // Al apretar, el flanco del macho que mira hacia A es el que carga. Desplazar la ranura
        // el juego axial deja ese flanco sin hueco justo al hacer tope: así no se pasa de vueltas.
        let shift = if self.kind.is_thread() { self.axial_gap() } else { 0.0 };
        let mut zs = self.rings(0.0, depth);
        zs.insert(0, -0.5);
        Mesh::polar(&zs, self.segments(), |a, z| {
            // Boca ensanchada: absorbe la «pata de elefante» de la primera capa.
            let r = self.body_radius(a, z.max(0.0), self.clearance_mm, shift);
            r.max(mouth + (flare - z.max(0.0)) * 0.8)
        })
    }

    /// Radio que necesita B alrededor del eje, pared incluida.
    pub fn outer_radius(&self) -> f64 {
        self.diameter_mm / 2.0 + self.clearance_mm + self.min_wall_mm
    }
}

/// Zona plana en la que se tocan dos piezas montadas.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Interface {
    pub center: [f64; 3],
    /// De A hacia B.
    pub normal: [f64; 3],
    pub area_mm2: f64,
    /// Radio del mayor círculo contenido en la zona de contacto.
    pub max_radius_mm: f64,
}

/// Busca la mayor zona plana común entre A y B (caras enfrentadas a menos de `tol`).
pub fn find_interface(a: &Mesh, b: &Mesh, tol: f64) -> Result<Interface> {
    struct Plane {
        n: DVec3,
        d: f64,
        area: f64,
        tris: Vec<usize>,
    }
    let planes = |m: &Mesh| {
        let mut faces: Vec<(usize, DVec3, f64, f64)> = m
            .tris
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let [p, q, r] = m.tri(*t);
                let c = (q - p).cross(r - p);
                let area = c.length() / 2.0;
                (area > 1e-9).then(|| {
                    let n = c / (2.0 * area);
                    (i, n, n.dot((p + q + r) / 3.0), area)
                })
            })
            .collect();
        faces.sort_by(|x, y| y.3.total_cmp(&x.3));
        let mut out: Vec<Plane> = Vec::new();
        for (i, n, d, area) in faces {
            // Los planos nacen de las caras mayores; con esto basta para superficies curvas.
            let room = out.len() < 400;
            match out.iter_mut().find(|p| p.n.dot(n) > 0.9995 && (p.d - d).abs() < tol) {
                Some(p) => {
                    p.area += area;
                    p.tris.push(i);
                }
                None if room => out.push(Plane { n, d, area, tris: vec![i] }),
                None => {}
            }
        }
        out.retain(|p| p.area > 4.0);
        out
    };
    let (pa, pb) = (planes(a), planes(b));
    let mut best: Option<Interface> = None;
    for x in &pa {
        for y in &pb {
            if x.n.dot(y.n) > -0.9995 || (x.d + y.d).abs() > tol {
                continue;
            }
            if best.as_ref().is_some_and(|i| i.area_mm2 >= x.area.min(y.area)) {
                continue;
            }
            let to_world = frame(x.n * x.d, x.n);
            let inv = to_world.inverse();
            let flat = |m: &Mesh, tris: &[usize]| -> Vec<Poly> {
                let polys = tris
                    .iter()
                    .map(|&i| {
                        let mut p: Poly =
                            m.tri(m.tris[i]).iter().map(|v| inv.transform_point3(*v).truncate()).collect();
                        if poly::area(&p) < 0.0 {
                            p.reverse();
                        }
                        p
                    })
                    .collect::<Vec<_>>();
                poly::union(&polys)
            };
            let common = poly::intersect(&flat(a, &x.tris), &flat(b, &y.tris));
            let area = poly::total_area(&common);
            if area < 4.0 || best.as_ref().is_some_and(|i| i.area_mm2 >= area) {
                continue;
            }
            let Some((c, r)) = inscribed_circle(&common) else { continue };
            best = Some(Interface {
                center: to_world.transform_point3(c.extend(0.0)).into(),
                normal: x.n.into(),
                area_mm2: area,
                max_radius_mm: r,
            });
        }
    }
    best.ok_or_else(|| "No hay ninguna zona plana en la que se toquen las dos piezas. Las uniones necesitan una cara plana común.".into())
}

/// Punto más alejado del borde: rejilla y refinado. Prefiere el centroide si es igual de bueno.
fn inscribed_circle(ps: &[Poly]) -> Option<(DVec2, f64)> {
    let pts = ps.iter().flatten();
    let (min, max) = pts.fold((DVec2::MAX, DVec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
    if min.x > max.x {
        return None;
    }
    let score = |p: DVec2| if poly::contains(ps, p) { poly::distance_to_edges(ps, p) } else { -1.0 };
    let mut best = ((min + max) / 2.0, score((min + max) / 2.0));
    let mut step = (max - min) / 24.0;
    let mut origin = min;
    let mut n = 24;
    for _ in 0..6 {
        for i in 0..=n {
            for j in 0..=n {
                let p = origin + step * DVec2::new(i as f64, j as f64);
                let s = score(p);
                if s > best.1 + 1e-6 {
                    best = (p, s);
                }
            }
        }
        origin = best.0 - step;
        n = 8;
        step /= 4.0;
    }
    (best.1 > 0.0).then_some(best)
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JointReport {
    pub indexed: Option<IndexedThread>,
    pub warnings: Vec<String>,
}

/// Une el macho a A y resta el alojamiento de B. Las mallas llegan en posición montada.
pub fn apply(a: &Mesh, b: &Mesh, at: &Interface, spec: &JointSpec, layer_height: f64) -> Result<(Mesh, Mesh, JointReport)> {
    spec.validate()?;
    let normal = DVec3::from(at.normal).normalize_or_zero();
    let center = DVec3::from(at.center);
    if normal == DVec3::ZERO || !center.is_finite() {
        return Err("La posición de la unión no es válida.".into());
    }
    if spec.outer_radius() > at.max_radius_mm + 1e-6 {
        return Err(format!(
            "No cabe: con la holgura y la pared mínima la unión necesita {:.1} mm de diámetro y la zona de contacto admite {:.1} mm.",
            spec.outer_radius() * 2.0,
            at.max_radius_mm * 2.0
        ));
    }
    let place = frame(center, normal);

    // B tiene que contener el alojamiento con su pared, también en el fondo.
    let depth = spec.socket_depth();
    let envelope = Mesh::cylinder(spec.outer_radius(), 0.01, depth + spec.min_wall_mm, 48).transformed(&place);
    let inside = boolean(b, &envelope, BoolOp::Intersection)?.volume() / envelope.volume();
    if inside < 0.995 {
        return Err(format!(
            "El alojamiento no cabe dentro de la pieza hembra (solo el {:.0} % queda en material macizo). Reduce el diámetro o la longitud.",
            inside * 100.0
        ));
    }
    let root = 1.0;
    let anchor = Mesh::cylinder(spec.diameter_mm / 2.0, -root, -0.01, 48).transformed(&place);
    if boolean(a, &anchor, BoolOp::Intersection)?.volume() / anchor.volume() < 0.98 {
        return Err("La pieza macho no tiene material suficiente bajo la unión para sujetarla.".into());
    }
    let male = spec.male(root).transformed(&place);
    let above = Mesh::cylinder(spec.diameter_mm / 2.0, 0.05, spec.length_mm, 48).transformed(&place);
    if boolean(a, &above, BoolOp::Intersection)?.volume() > 1.0 {
        return Err("El macho chocaría con otra zona de su propia pieza.".into());
    }

    let new_a = boolean(a, &male, BoolOp::Union)?;
    let new_b = boolean(b, &spec.socket().transformed(&place), BoolOp::Difference)?;
    for (m, which) in [(&new_a, "macho"), (&new_b, "hembra")] {
        if !m.report().watertight {
            return Err(format!("La pieza {which} no ha quedado como un sólido cerrado. No se ha cambiado nada."));
        }
    }

    let mut warnings = Vec::new();
    let mut indexed = None;
    if spec.kind.is_thread() {
        indexed = Some(indexed_thread(spec.pitch_mm, spec.length_mm, 0.0, spec.starts)?);
        if layer_height > spec.pitch_mm / 4.0 {
            warnings.push(format!(
                "La altura de capa ({layer_height:.2} mm) es mayor que un cuarto del paso ({:.2} mm): la rosca saldrá escalonada.",
                spec.pitch_mm / 4.0
            ));
        }
        if spec.clearance_mm < 0.1 {
            warnings.push("Con menos de 0,1 mm de holgura es probable que la rosca se agarrote.".into());
        }
    } else if spec.kind == JointKind::Pin {
        warnings.push("Un pin redondo no fija el giro. Usa el pin con llave si importa la orientación.".into());
    }
    Ok((new_a, new_b, JointReport { indexed, warnings }))
}

/// Tornillo patrón y tres tuercas con holgura creciente, marcadas con 1, 2 y 3 muescas.
pub fn calibration_kit(clearances: [f64; 3]) -> Result<Vec<(String, Mesh)>> {
    let spec = JointSpec { length_mm: 14.0, ..Default::default() };
    spec.validate()?;
    let head = Mesh::cylinder(12.0, 0.0, 5.0, 6);
    let thread = spec.male(1.0).transformed(&DMat4::from_translation(DVec3::Z * 5.0));
    let mut out = vec![("Tornillo patrón M16".to_string(), boolean(&head, &thread, BoolOp::Union)?)];
    for (i, c) in clearances.into_iter().enumerate() {
        // Alojamiento pasante: más largo que la tuerca.
        let cutter = JointSpec { clearance_mm: c, length_mm: 14.0, ..Default::default() };
        cutter.validate()?;
        let mut nut = boolean(&Mesh::cylinder(13.0, 0.0, 9.0, 6), &cutter.socket(), BoolOp::Difference)?;
        for k in 0..=i {
            // Muescas verticales en la cara plana superior (y = apotema).
            let x = (k as f64 - i as f64 / 2.0) * 3.0;
            let apothem = 13.0 * 30f64.to_radians().cos();
            let notch = Mesh::cuboid(DVec3::new(x - 0.6, apothem - 0.8, 2.0), DVec3::new(x + 0.6, apothem + 1.0, 10.0));
            nut = boolean(&nut, &notch, BoolOp::Difference)?;
        }
        out.push((format!("Tuerca {} · holgura {c:.2} mm", i + 1), nut));
    }
    Ok(out)
}
