//! Operaciones booleanas y de plano sobre mallas cerradas.

use crate::{
    mesh::Mesh,
    slice::poly::{contains, distance_to_edges, offset, Poly},
    Result,
};
use boolmesh::prelude::*;
use glam::{DMat4, DVec2, DVec3};

#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BoolOp {
    Union,
    Difference,
    Intersection,
}

pub fn boolean(a: &Mesh, b: &Mesh, op: BoolOp) -> Result<Mesh> {
    if a.is_empty() || b.is_empty() {
        return Ok(match op {
            BoolOp::Union if a.is_empty() => b.clone(),
            BoolOp::Intersection => Mesh::default(),
            _ => a.clone(),
        });
    }
    let kind = match op {
        BoolOp::Union => OpType::Add,
        BoolOp::Difference => OpType::Subtract,
        BoolOp::Intersection => OpType::Intersect,
    };
    // La librería puede entrar en pánico con entradas patológicas: se traduce a un error normal.
    let res = std::panic::catch_unwind(|| -> std::result::Result<Mesh, String> {
        let (ma, mb) = (to_manifold(a)?, to_manifold(b)?);
        let r = match compute_boolean(&ma, &mb, kind) {
            // La librería trata un resultado vacío como error; aquí es una respuesta legítima.
            Err(e) if e.contains("empty") && op != BoolOp::Union => return Ok(Mesh::default()),
            r => r?,
        };
        let verts = r.ps.iter().map(|p| DVec3::new(p.x, p.y, p.z)).collect();
        let tris = r
            .hs
            .chunks_exact(3)
            .filter(|h| h.iter().all(|h| h.tail < r.ps.len()))
            .map(|h| [h[0].tail as u32, h[1].tail as u32, h[2].tail as u32])
            .collect();
        Ok(Mesh { verts, tris })
    });
    match res {
        Ok(Ok(m)) => Ok(m),
        Ok(Err(e)) => Err(format!("La operación booleana no es posible con esta malla ({e}). Prueba a repararla.")),
        Err(_) => Err("La operación booleana ha fallado con esta geometría. Prueba a reparar la malla.".into()),
    }
}

fn to_manifold(m: &Mesh) -> std::result::Result<Manifold, String> {
    let pos: Vec<f64> = m.verts.iter().flat_map(|v| v.to_array()).collect();
    let idx: Vec<usize> = m.tris.iter().flatten().map(|&i| i as usize).collect();
    Manifold::new(&pos, &idx)
}

/// Corta por un plano. Devuelve (lado de la normal, lado opuesto).
pub fn cut(m: &Mesh, point: DVec3, normal: DVec3) -> Result<(Mesh, Mesh)> {
    let n = normal.normalize_or_zero();
    if n == DVec3::ZERO {
        return Err("El plano de corte no tiene una dirección válida.".into());
    }
    let b = m.bounds().ok_or("La pieza está vacía.")?;
    let (min, max) = (DVec3::from(b.min), DVec3::from(b.max));
    let size = (max - min).length() * 2.0 + point.distance((min + max) / 2.0) + 10.0;
    let half = Mesh::cuboid(DVec3::new(-size, -size, 0.0), DVec3::new(size, size, size));
    let half = half.transformed(&crate::joint::frame(point, n));
    Ok((boolean(m, &half, BoolOp::Intersection)?, boolean(m, &half, BoolOp::Difference)?))
}

/// Qué trozos se conservan al cortar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Keep {
    #[default]
    Both,
    Upper,
    Lower,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectorKind {
    /// Macho en la mitad inferior y hueco en la superior.
    Plug,
    /// Hueco en las dos mitades y un pasador suelto.
    Dowel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectorShape {
    Triangle,
    Square,
    Hexagon,
    Circle,
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Connector {
    pub kind: ConnectorKind,
    pub shape: ConnectorShape,
    pub diameter: f64,
    /// Profundidad en cada mitad.
    pub depth: f64,
    /// Holgura por lado.
    pub clearance: f64,
    /// Se estrecha hacia la punta.
    pub taper: bool,
}

impl Default for Connector {
    fn default() -> Self {
        Connector { kind: ConnectorKind::Plug, shape: ConnectorShape::Circle, diameter: 6.0, depth: 6.0, clearance: 0.15, taper: false }
    }
}

/// Plano de corte en coordenadas de la cama; la mitad superior es la del lado de la normal.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CutSpec {
    pub point: [f64; 3],
    pub normal: [f64; 3],
    pub keep: Keep,
    /// Apoya cada mitad en la cama por el corte.
    pub lay: bool,
    pub connectors: Vec<[f64; 3]>,
    pub connector: Connector,
}

impl Default for CutSpec {
    fn default() -> Self {
        CutSpec { point: [0.0; 3], normal: [0.0, 0.0, 1.0], keep: Keep::Both, lay: false, connectors: vec![], connector: Connector::default() }
    }
}

impl CutSpec {
    pub fn frame(&self) -> Result<DMat4> {
        let (p, n) = (DVec3::from(self.point), DVec3::from(self.normal).normalize_or_zero());
        if n == DVec3::ZERO || !p.is_finite() {
            return Err("El plano de corte no tiene una dirección válida.".into());
        }
        Ok(crate::joint::frame(p, n))
    }
}

/// Mallas de un conector. Cada hueco lleva la versión que se resta y la que debe quedar dentro.
pub struct ConnectorMeshes {
    pub plug: Option<Mesh>,
    pub dowel: Option<Mesh>,
    pub upper: Option<(Mesh, Mesh)>,
    pub lower: Option<(Mesh, Mesh)>,
}

impl Connector {
    pub fn is_plug(&self) -> bool {
        self.kind == ConnectorKind::Plug
    }

    fn sides(&self) -> usize {
        match self.shape {
            ConnectorShape::Triangle => 3,
            ConnectorShape::Square => 4,
            ConnectorShape::Hexagon => 6,
            ConnectorShape::Circle => 64,
        }
    }

    /// Radio del hueco: la holgura se mide en perpendicular a las caras.
    fn socket_radius(&self) -> f64 {
        self.diameter / 2.0 + self.clearance / (std::f64::consts::PI / self.sides() as f64).cos()
    }

    /// Distancia mínima del centro al borde de la sección.
    pub fn reach(&self) -> f64 {
        self.socket_radius() + 0.8
    }

    /// Reparte hasta `count` puntos separados donde el conector cabe con pared alrededor.
    pub fn spots(&self, face: &[Poly], count: usize) -> Vec<DVec2> {
        let area = offset(face, -self.reach());
        let (lo, hi) = area.iter().flatten().fold((DVec2::MAX, DVec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        if area.is_empty() || count == 0 {
            return vec![];
        }
        let step = ((hi - lo).max_element() / 40.0).max(0.1);
        let mut all: Vec<DVec2> = Vec::new();
        for i in 0..=((hi.x - lo.x) / step) as usize {
            for j in 0..=((hi.y - lo.y) / step) as usize {
                let p = lo + DVec2::new(i as f64 + 0.5, j as f64 + 0.5) * step;
                if contains(&area, p) {
                    all.push(p);
                }
            }
        }
        // Una zona muy justa puede quedar entre los puntos de la rejilla.
        if all.is_empty() {
            all.extend(area.iter().map(|p| p.iter().sum::<DVec2>() / p.len() as f64).filter(|p| contains(&area, *p)));
        }
        let Some(center) = all.iter().copied().max_by(|a, b| distance_to_edges(face, *a).total_cmp(&distance_to_edges(face, *b))) else { return vec![] };
        if count == 1 {
            return vec![center];
        }
        let far = |from: &[DVec2]| all.iter().copied().map(|p| (from.iter().map(|q| q.distance(p)).fold(f64::MAX, f64::min), p)).max_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        let mut out = vec![far(&[center]).1];
        while out.len() < count {
            let (d, p) = far(&out);
            if d < 2.0 * self.reach() {
                break;
            }
            out.push(p);
        }
        out
    }

    /// `m` lleva el conector, con el eje en +Z hacia la mitad superior, al objeto.
    pub fn meshes(&self, m: &DMat4) -> Result<ConnectorMeshes> {
        if !(1.0..=100.0).contains(&self.diameter) || !(1.0..=200.0).contains(&self.depth) || !(0.0..=2.0).contains(&self.clearance) {
            return Err("Las medidas del conector no son válidas.".into());
        }
        let (n, r, d) = (self.sides(), self.diameter / 2.0, self.depth);
        let tip = if self.taper { 0.7 } else { 1.0 };
        let edge = (r * 0.15).min(d * 0.2).min(0.8);
        let shrink = move |z: f64| 1.0 - (1.0 - tip) * (z.abs() / d).min(1.0);
        // Punta achaflanada para que entre sin forzar.
        let body = |lo: f64, hi: f64| {
            let mut zs = vec![lo, hi - edge, hi];
            let chamfer = lo <= -1.0;
            if chamfer {
                zs.insert(1, lo + edge);
                zs.insert(2, 0.0);
            } else {
                zs.insert(1, 0.0);
            }
            Mesh::polar(&zs, n, |_, z| r * shrink(z.max(if chamfer { z } else { 0.0 })) - if z == hi || (chamfer && z == lo) { edge } else { 0.0 })
        };
        let gap = self.socket_radius() - r;
        let room = d + self.clearance.max(0.1) + 0.1;
        let socket = |lo: f64, up: bool| {
            let h = Mesh::polar(&[lo, room], n, |_, z| r * shrink(z.max(0.0)) + gap);
            // El hueco de abajo es el reflejo del de arriba: el pasador es simétrico.
            let flip = if up { DMat4::IDENTITY } else { DMat4::from_scale(DVec3::new(1.0, 1.0, -1.0)) };
            h.transformed(&(*m * flip))
        };
        let pair = |up| Some((socket(-0.5, up), socket(0.01, up)));
        let plug = self.is_plug();
        Ok(ConnectorMeshes {
            plug: plug.then(|| body(-0.5, d).transformed(m)),
            dowel: (!plug).then(|| body(-d, d).transformed(m)),
            upper: pair(true),
            lower: if plug { None } else { pair(false) },
        })
    }
}
