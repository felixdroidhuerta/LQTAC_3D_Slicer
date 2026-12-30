//! Análisis multicolor y separación por volúmenes de color.
//!
//! Sigue la clasificación del analizador C++ del fork: solo los volúmenes discretos se
//! separan automáticamente. La pintura de superficie no define sólidos, así que se informa.

use crate::{
    mesh::{Mesh, MeshReport},
    ops::{boolean, BoolOp},
    paint,
    project::{Object, Part},
    Result,
};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SeparationClass {
    NoModelParts,
    SingleColorChannel,
    DiscreteColorVolumes,
    PaintedSurface,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorAnalysis {
    pub class: SeparationClass,
    pub filaments: Vec<u8>,
    pub parts: usize,
    pub message: String,
}

pub fn part_filaments(p: &Part) -> BTreeSet<u8> {
    let mut set = BTreeSet::new();
    match &p.paint {
        None => {
            set.insert(p.filament);
        }
        Some(codes) => {
            for code in codes.iter() {
                if code.is_empty() {
                    set.insert(p.filament);
                } else {
                    set.extend(paint::leaves(code).iter().map(|&s| if s == 0 { p.filament } else { s }));
                }
            }
        }
    }
    set
}

pub fn analyze(o: &Object) -> ColorAnalysis {
    let filaments: Vec<u8> =
        o.solids().flat_map(part_filaments).collect::<BTreeSet<_>>().into_iter().collect();
    let painted = o.solids().any(|p| part_filaments(p).len() > 1);
    let (class, message) = if o.solids().next().is_none() {
        (SeparationClass::NoModelParts, "No hay volúmenes imprimibles.".to_string())
    } else if painted {
        (
            SeparationClass::PaintedSurface,
            "El color está pintado sobre la superficie. Se puede imprimir en varios colores o convertir lo pintado en piezas para pegar.".into(),
        )
    } else if filaments.len() > 1 {
        (
            SeparationClass::DiscreteColorVolumes,
            format!("{} colores en {} volúmenes: se puede separar.", filaments.len(), o.solids().count()),
        )
    } else {
        (SeparationClass::SingleColorChannel, "Un solo color: no hay nada que separar.".into())
    };
    ColorAnalysis { class, filaments, parts: o.solids().count(), message }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PieceReport {
    pub name: String,
    pub filament: u8,
    pub report: MeshReport,
    /// Volumen compartido con otras piezas que se ha recortado.
    pub trimmed_mm3: f64,
    pub warnings: Vec<String>,
}

/// Une las partes de una pieza en una sola malla. Si no se solapan basta concatenar.
pub fn merge_parts<'a>(parts: impl Iterator<Item = &'a Mesh>) -> Result<Mesh> {
    let mut out = Mesh::default();
    for m in parts {
        if overlaps(&out, m) {
            out = boolean(&out, m, BoolOp::Union)?;
        } else {
            out.append(m);
        }
    }
    Ok(out)
}

fn overlaps(a: &Mesh, b: &Mesh) -> bool {
    match (a.bounds(), b.bounds()) {
        (Some(a), Some(b)) => (0..3).all(|k| a.min[k] <= b.max[k] && b.min[k] <= a.max[k]),
        _ => false,
    }
}

/// Crea un objeto por color, en su posición montada. No modifica el original.
///
/// Con `resolve_overlaps`, donde dos volúmenes de distinto color se solapan gana el último de
/// la lista, como es habitual al laminar; sin ello las piezas impresas no encajarían.
pub fn separate(o: &Object, resolve_overlaps: bool) -> Result<(Vec<Object>, Vec<PieceReport>)> {
    let a = analyze(o);
    if a.class != SeparationClass::DiscreteColorVolumes {
        return Err(a.message);
    }
    let parts: Vec<&Part> = o.solids().collect();
    let mut objects = Vec::new();
    let mut reports = Vec::new();
    for &f in &a.filaments {
        let mut meshes = Vec::new();
        let mut warnings = Vec::new();
        let mut trimmed = 0.0;
        for (i, p) in parts.iter().enumerate().filter(|(_, p)| p.filament == f) {
            let mut m = (*p.mesh).clone();
            if resolve_overlaps {
                for q in parts[i + 1..].iter().filter(|q| q.filament != f) {
                    if !overlaps(&m, &q.mesh) {
                        continue;
                    }
                    let before = m.volume();
                    match boolean(&m, &q.mesh, BoolOp::Difference) {
                        Ok(r) => {
                            let removed = before - r.volume();
                            // Por debajo de esto es ruido numérico de caras en contacto.
                            if removed > 1e-3 {
                                trimmed += removed;
                                m = r;
                            }
                        }
                        Err(e) => warnings.push(format!("No se ha podido comprobar el solape de «{}» con «{}»: {e}", p.name, q.name)),
                    }
                }
            }
            if m.is_empty() {
                warnings.push(format!("«{}» queda completamente dentro de otro color y desaparece.", p.name));
            } else {
                meshes.push(m);
            }
        }
        if meshes.is_empty() {
            return Err(format!("El color {f} queda vacío tras resolver los solapes. No se ha cambiado nada."));
        }
        // Si no se pueden fundir en un solo sólido, la pieza conserva sus volúmenes por separado.
        let meshes = merge_parts(meshes.iter()).map(|m| vec![m]).unwrap_or(meshes);
        let mut all = Mesh::default();
        meshes.iter().for_each(|m| all.append(m));
        let report = all.report();
        if !report.watertight {
            warnings.push(format!(
                "La pieza no es un sólido cerrado ({} aristas abiertas, {} no múltiples, {} con normales invertidas).",
                report.open_edges, report.non_manifold_edges, report.flipped_edges
            ));
        }
        if report.shells > 1 {
            warnings.push(format!("Son {} cuerpos sueltos: se imprimen juntos, pero no están unidos entre sí.", report.shells));
        }
        // Si el color es un solo volumen con nombre propio, ese nombre es el más claro.
        let mut same = parts.iter().filter(|p| p.filament == f);
        let name = match (same.next(), same.next()) {
            (Some(p), None) if p.name != o.name => p.name.clone(),
            _ => format!("Color {f} · {}", o.name),
        };
        let mut piece = Object::new(&name, meshes.into_iter().map(|m| Part::new(&name, m, f)).chain(o.helper_copies()).collect());
        piece.process = o.process.clone();
        piece.matrix = o.matrix;
        piece.assembly = Some(o.assembly.unwrap_or(o.matrix));
        reports.push(PieceReport { name, filament: f, report, trimmed_mm3: trimmed, warnings });
        objects.push(piece);
    }
    Ok((objects, reports))
}
