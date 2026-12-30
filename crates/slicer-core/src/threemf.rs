//! 3MF: lectura de proyectos de otros laminadores y 3MF estándar, y escritura compatible.

use crate::{
    mesh::Mesh,
    paint::{self, Channel},
    heights::Profile,
    profile::{Overrides, Process, Scope},
    project::{plate_origin, Object, Part, PartKind, Plate, Scene},
    Result,
};
use glam::{DMat4, DVec3};
use quick_xml::{
    events::{BytesStart, Event},
    Reader,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::{Cursor, Read, Write},
    sync::Arc,
};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

/// Tope de datos descomprimidos: protege de un ZIP malicioso.
const MAX_UNPACKED: u64 = 2 << 30;
const LQTAC_FILE: &str = "Metadata/lqtac_assembly.json";
const ROOT: &str = "3D/3dmodel.model";

#[derive(Default)]
struct RawObject {
    name: String,
    mesh: Mesh,
    /// Pintura por canal; vacío si no hay.
    codes: [Vec<String>; 4],
    components: Vec<(String, u32, DMat4)>,
    color: Option<String>,
}

#[derive(Default)]
struct ModelFile {
    objects: HashMap<u32, RawObject>,
    items: Vec<(String, u32, DMat4)>,
}

/// Datos por objeto y parte de `model_settings.config` o `Slic3r_PE_model.config`.
#[derive(Default, Clone)]
struct PartCfg {
    name: Option<String>,
    filament: Option<u8>,
    subtype: Option<String>,
    range: Option<(usize, usize)>,
    /// Ajustes propios con los nombres del formato.
    options: Vec<(String, String)>,
}

#[derive(Default)]
struct ObjectCfg {
    base: PartCfg,
    parts: HashMap<u32, PartCfg>,
    /// Volúmenes de PrusaSlicer: rangos de triángulos de una sola malla.
    volumes: Vec<PartCfg>,
}

#[derive(Serialize, Deserialize)]
struct LqtacMeta {
    version: u32,
    /// Paleta completa: el 3MF estándar solo permite recuperar los colores en uso.
    #[serde(default)]
    palette: Vec<String>,
    /// Posición montada de cada objeto del `build`, en el mismo orden.
    assembly: Vec<Option<[f64; 16]>>,
    /// Medidas de la cama con las que se colocaron las piezas de cada una.
    #[serde(default)]
    bed: Option<[f64; 2]>,
    /// Ajustes propios de cada objeto, en el orden de `assembly`.
    #[serde(default)]
    objects: Vec<ObjectMeta>,
    #[serde(default)]
    plates: Vec<Overrides>,
    /// Pausas y prueba de calibración de cada cama.
    #[serde(default)]
    plate_extra: Vec<PlateMeta>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct PlateMeta {
    #[serde(default)]
    events: Vec<crate::profile::Event>,
    #[serde(default)]
    test: Option<crate::calib::Test>,
}

#[derive(Default, Serialize, Deserialize)]
struct ObjectMeta {
    process: Overrides,
    heights: Profile,
    parts: Vec<Overrides>,
}

const HEIGHTS_FILE: &str = "Metadata/layer_heights_profile.txt";

/// Ajustes con equivalente directo en el 3MF: (clave propia, clave del 3MF, factor, sufijo).
const OPTIONS: [(&str, &str, f64, &str); 74] = [
    ("layerHeight", "layer_height", 1.0, ""), ("wallLoops", "wall_loops", 1.0, ""), ("topShellLayers", "top_shell_layers", 1.0, ""), ("bottomShellLayers", "bottom_shell_layers", 1.0, ""),
    ("infillDensity", "sparse_infill_density", 1.0, "%"), ("infillAngle", "infill_direction", 1.0, ""), ("infillOverlap", "infill_wall_overlap", 1.0, "%"),
    ("lineWidth", "line_width", 1.0, ""), ("outerWallLineWidth", "outer_wall_line_width", 1.0, ""), ("innerWallLineWidth", "inner_wall_line_width", 1.0, ""), ("infillLineWidth", "sparse_infill_line_width", 1.0, ""),
    ("solidLineWidth", "internal_solid_infill_line_width", 1.0, ""), ("topLineWidth", "top_surface_line_width", 1.0, ""), ("supportLineWidth", "support_line_width", 1.0, ""), ("firstLayerLineWidth", "initial_layer_line_width", 1.0, ""),
    ("outerWallSpeed", "outer_wall_speed", 1.0, ""), ("innerWallSpeed", "inner_wall_speed", 1.0, ""), ("infillSpeed", "sparse_infill_speed", 1.0, ""), ("solidSpeed", "internal_solid_infill_speed", 1.0, ""),
    ("topSpeed", "top_surface_speed", 1.0, ""), ("gapFillSpeed", "gap_infill_speed", 1.0, ""), ("supportSpeed", "support_speed", 1.0, ""), ("supportInterfaceSpeed", "support_interface_speed", 1.0, ""),
    ("bridgeSpeed", "bridge_speed", 1.0, ""), ("internalBridgeSpeed", "internal_bridge_speed", 1.0, ""), ("firstLayerSpeed", "initial_layer_speed", 1.0, ""),
    ("outerWallAcceleration", "outer_wall_acceleration", 1.0, ""), ("innerWallAcceleration", "inner_wall_acceleration", 1.0, ""), ("infillAcceleration", "sparse_infill_acceleration", 1.0, ""),
    ("topAcceleration", "top_surface_acceleration", 1.0, ""), ("bridgeAcceleration", "bridge_acceleration", 1.0, ""), ("firstLayerAcceleration", "initial_layer_acceleration", 1.0, ""),
    ("brimWidth", "brim_width", 1.0, ""), ("elephantFoot", "elefant_foot_compensation", 1.0, ""), ("raftLayers", "raft_layers", 1.0, ""), ("raftGap", "raft_contact_distance", 1.0, ""), ("raftExpansion", "raft_expansion", 1.0, ""),
    ("supportAngle", "support_threshold_angle", 1.0, ""), ("supportXy", "support_object_xy_distance", 1.0, ""), ("supportZGap", "support_top_z_distance", 1.0, ""), ("supportInterfaceLayers", "support_interface_top_layers", 1.0, ""),
    ("treeBranchAngle", "tree_support_branch_angle", 1.0, ""), ("treeBranchDiameter", "tree_support_branch_diameter", 1.0, ""), ("treeTipDiameter", "tree_support_tip_diameter", 1.0, ""), ("treeDiameterAngle", "tree_support_branch_diameter_angle", 1.0, ""),
    ("ironingFlow", "ironing_flow", 1.0, "%"), ("ironingSpacing", "ironing_spacing", 1.0, ""), ("ironingSpeed", "ironing_speed", 1.0, ""), ("bridgeFlow", "bridge_flow", 0.01, ""), ("thickBridges", "thick_bridges", 1.0, "b"),
    ("slowOverhangs", "enable_overhang_speed", 1.0, "b"), ("infillPattern", "sparse_infill_pattern", 1.0, "e"), ("seam", "seam_position", 1.0, "e"), ("ironing", "ironing_type", 1.0, "e"),
    ("supportStyle", "support_type", 1.0, "e"), ("support", "enable_support", 1.0, "e"), ("variableWalls", "wall_generator", 1.0, "e"), ("outerWallFirst", "wall_sequence", 1.0, "e"),
    ("fuzzySkin", "fuzzy_skin", 1.0, "e"), ("fuzzyThickness", "fuzzy_skin_thickness", 1.0, ""), ("fuzzyPointDistance", "fuzzy_skin_point_distance", 1.0, ""), ("fuzzyFirstLayer", "fuzzy_skin_first_layer", 1.0, "b"),
    ("wallFilament", "outer_wall_filament_id", 1.0, ""), ("infillFilament", "sparse_infill_filament_id", 1.0, ""), ("solidFilament", "internal_solid_filament_id", 1.0, ""), ("supportFilament", "support_filament", 1.0, ""),
    ("supportInterfaceFilament", "support_interface_filament", 1.0, ""), ("colorDepth", "mmu_segmented_region_max_width", 1.0, ""), ("primeTower", "enable_prime_tower", 1.0, "b"), ("primeTowerWidth", "prime_tower_width", 1.0, ""),
    ("primeTowerBrim", "prime_tower_brim_width", 1.0, ""), ("primeVolume", "prime_volume", 1.0, ""), ("flushIntoInfill", "flush_into_infill", 1.0, "b"), ("flow", "print_flow_ratio", 1.0, ""),
];

/// Valores con nombre: (clave propia, valor propio, valor del 3MF). Al leer vale el primero que coincide.
const NAMES: [(&str, &str, &str); 37] = [
    ("infillPattern", "rectilinear", "rectilinear"), ("infillPattern", "rectilinear", "zig-zag"), ("infillPattern", "rectilinear", "line"), ("infillPattern", "alignedRectilinear", "alignedrectilinear"), ("infillPattern", "grid", "grid"),
    ("infillPattern", "triangles", "triangles"), ("infillPattern", "triHexagon", "tri-hexagon"), ("infillPattern", "honeycomb", "honeycomb"), ("infillPattern", "cubic", "cubic"), ("infillPattern", "gyroid", "gyroid"),
    ("infillPattern", "tpmsD", "tpmsd"), ("infillPattern", "hilbert", "hilbertcurve"), ("infillPattern", "concentric", "concentric"),
    ("seam", "nearest", "nearest"), ("seam", "aligned", "aligned"), ("seam", "aligned", "aligned_back"), ("seam", "aligned", "back"), ("seam", "random", "random"),
    ("ironing", "none", "no ironing"), ("ironing", "top", "top"), ("ironing", "topmost", "topmost"),
    ("supportStyle", "normal", "normal(auto)"), ("supportStyle", "tree", "tree(auto)"),
    ("support", "none", "0"), ("support", "everywhere", "1"), ("support", "buildPlate", "1"),
    ("variableWalls", "true", "arachne"), ("variableWalls", "false", "classic"),
    ("outerWallFirst", "true", "outer wall/inner wall"), ("outerWallFirst", "false", "inner wall/outer wall"), ("outerWallFirst", "false", "inner-outer-inner wall"),
    ("ironing", "none", "0"), ("infillPattern", "rectilinear", "zigzag"), ("infillPattern", "rectilinear", "monotonic"),
    ("fuzzySkin", "none", "none"), ("fuzzySkin", "external", "external"), ("fuzzySkin", "all", "all"),
];

/// El 3MF separa lo que aquí es un solo ajuste: el primero manda y los demás lo repiten.
const FOLLOW: [(&str, &str); 3] = [
    ("inner_wall_filament_id", "outer_wall_filament_id"), ("top_surface_filament_id", "internal_solid_filament_id"), ("bottom_surface_filament_id", "internal_solid_filament_id"),
];

/// Nombres antiguos de los filamentos por tipo de línea. En ellos, 1 quería decir «el de la pieza».
const OLD: [(&str, &str); 4] = [
    ("wall_filament", "outer_wall_filament_id"), ("wall_filament_id", "outer_wall_filament_id"),
    ("sparse_infill_filament", "sparse_infill_filament_id"), ("solid_infill_filament", "internal_solid_filament_id"),
];

/// Ajustes propios como metadatos del 3MF.
fn to_meta(o: &Overrides) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    for (k, v) in o {
        let Some((_, name, factor, unit)) = OPTIONS.iter().find(|x| x.0 == k) else { continue };
        let text = match v {
            serde_json::Value::Number(n) => format!("{}{unit}", (n.as_f64().unwrap_or(0.0) * factor * 1e6).round() / 1e6),
            serde_json::Value::Bool(b) if *unit == "b" => (*b as u8).to_string(),
            v => {
                let own = v.as_str().map_or_else(|| v.to_string(), String::from);
                let Some(n) = NAMES.iter().find(|n| n.0 == k && n.1 == own) else { continue };
                n.2.to_string()
            }
        };
        out.extend(FOLLOW.iter().filter(|f| f.1 == *name).map(|f| (f.0, text.clone())));
        out.push((*name, text));
        if *name == "enable_support" {
            out.push(("support_on_build_plate_only", ((v == "buildPlate") as u8).to_string()));
        }
    }
    out
}

/// Lee metadatos del 3MF. Suma en `ignored` los que no tienen equivalente.
pub(crate) fn from_meta(list: &[(String, String)], scope: Scope, ignored: &mut usize) -> Overrides {
    let mut out = Overrides::new();
    for (name, text) in list {
        if name == "support_on_build_plate_only" {
            continue;
        }
        if let Some(f) = FOLLOW.iter().find(|f| f.0 == name) {
            // Solo se pierde algo si no coincide con el que manda.
            let main = list.iter().find(|l| l.0 == f.1).map_or("0", |l| &l.1);
            *ignored += (main != text) as usize;
            continue;
        }
        let old = OLD.iter().find(|o| o.0 == name);
        let name = old.map_or(name.as_str(), |o| o.1);
        let text = if old.is_some() && text == "1" { "0" } else { text.as_str() };
        // El archivo puede dar un valor por extrusor y «nil» donde no cambia: vale el primero que haya.
        let text = text.split(',').find(|t| !matches!(*t, "nil" | "")).unwrap_or(text);
        let found = OPTIONS.iter().find(|x| x.1 == name && Process::allows(x.0, scope)).and_then(|(own, _, factor, unit)| {
            let value = match *unit {
                "b" => serde_json::Value::Bool(text == "1"),
                "e" => {
                    let v = NAMES.iter().find(|n| n.0 == *own && n.2 == text)?.1;
                    if matches!(v, "true" | "false") { serde_json::Value::Bool(v == "true") } else { v.into() }
                }
                // Un porcentaje donde se espera una medida depende de la boquilla: no se traduce.
                u => {
                    let v = if u == "%" { text.trim_end_matches('%') } else { text }.trim().parse::<f64>().ok().filter(|v| v.is_finite())? / factor;
                    if v.fract() == 0.0 && v >= 0.0 { serde_json::Value::from(v as u64) } else { serde_json::Value::from(v) }
                }
            };
            let one = Overrides::from([(own.to_string(), value.clone())]);
            Process::default().with(&one).ok().map(|_| (own.to_string(), value))
        });
        match found {
            Some((k, v)) => { out.insert(k, v); }
            None => *ignored += 1,
        }
    }
    if out.get("support").is_some_and(|v| v == "everywhere") && list.iter().any(|l| l.0 == "support_on_build_plate_only" && l.1 == "1") {
        out.insert("support".into(), "buildPlate".into());
    }
    out
}

/// Valor de un ajuste de proceso por su nombre en el 3MF, para las plantillas.
pub fn meta_value(q: &Process, name: &str) -> Option<crate::template::Value> {
    let own = OPTIONS.iter().find(|x| x.1 == name)?.0;
    let serde_json::Value::Object(m) = serde_json::to_value(q).ok()? else { return None };
    let one = Overrides::from([(own.to_string(), m.get(own)?.clone())]);
    to_meta(&one).into_iter().find(|x| x.0 == name).map(|x| crate::template::Value::from_text(&x.1))
}

/// Archivos de un ZIP cuyo nombre se acepta.
pub(crate) fn entries(data: &[u8], accept: impl Fn(&str) -> bool) -> Result<Vec<(String, Vec<u8>)>> {
    let bad = |e: zip::result::ZipError| format!("El archivo está dañado: {e}");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(bad)?;
    let mut budget: u64 = 64 << 20;
    let mut out = Vec::new();
    for i in 0..zip.len().min(5000) {
        let f = zip.by_index(i).map_err(bad)?;
        let name = f.name().map(|n| n.into_owned()).unwrap_or_default();
        if f.is_dir() || !accept(&name) {
            continue;
        }
        let mut d = Vec::new();
        f.take(budget + 1).read_to_end(&mut d).map_err(|e| format!("El archivo está dañado: {e}"))?;
        budget = budget.checked_sub(d.len() as u64).ok_or("El archivo es demasiado grande.")?;
        out.push((name, d));
    }
    Ok(out)
}

fn kind_of(subtype: &Option<String>) -> PartKind {
    match subtype.as_deref() {
        Some("negative_part" | "NegativeVolume") => PartKind::Negative,
        Some("modifier_part" | "ParameterModifier") => PartKind::Modifier,
        Some("support_enforcer" | "SupportEnforcer") => PartKind::SupportEnforcer,
        Some("support_blocker" | "SupportBlocker") => PartKind::SupportBlocker,
        _ => PartKind::Solid,
    }
}

fn subtype_of(kind: PartKind) -> &'static str {
    match kind {
        PartKind::Solid => "normal_part",
        PartKind::Negative => "negative_part",
        PartKind::Modifier => "modifier_part",
        PartKind::SupportEnforcer => "support_enforcer",
        PartKind::SupportBlocker => "support_blocker",
    }
}

/// Perfiles de altura por número de objeto: `object_id=1|z;alto;z;alto…`.
fn parse_heights(text: &str) -> HashMap<usize, Profile> {
    text.lines()
        .filter_map(|l| {
            let (id, list) = l.strip_prefix("object_id=")?.split_once('|')?;
            let v: Vec<f64> = list.split(';').map(|x| x.trim().parse().ok()).collect::<Option<_>>()?;
            Some((id.parse().ok()?, v.chunks_exact(2).map(|c| [c[0], c[1]]).collect()))
        })
        .collect()
}

/// Camas de `model_settings.config`: nombre y pares (objeto, instancia).
fn parse_plates(xml: &[u8]) -> Vec<(String, Vec<(u32, u32)>)> {
    let mut out: Vec<(String, Vec<(u32, u32)>)> = Vec::new();
    let mut rd = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut inside = false;
    loop {
        buf.clear();
        match rd.read_event_into(&mut buf) {
            Ok(Event::Start(e)) if e.local_name().as_ref() == "plate" => {
                inside = true;
                out.push(Default::default());
            }
            Ok(Event::End(e)) if e.local_name().as_ref() == "plate" => inside = false,
            Ok(Event::Start(e)) if inside && e.local_name().as_ref() == "model_instance" => {
                if let Some(p) = out.last_mut() {
                    p.1.push((0, 0));
                }
            }
            Ok(Event::Start(e) | Event::Empty(e)) if inside && e.local_name().as_ref() == "metadata" => {
                let a = attrs(&e);
                let (Some(p), Some(value)) = (out.last_mut(), a.get("value")) else { continue };
                match a.get("key").map(String::as_str) {
                    Some("plater_name") => p.0 = value.clone(),
                    Some("object_id") => p.1.last_mut().into_iter().for_each(|i| i.0 = value.parse().unwrap_or(0)),
                    Some("instance_id") => p.1.last_mut().into_iter().for_each(|i| i.1 = value.parse().unwrap_or(0)),
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out.truncate(crate::project::MAX_PLATES);
    out
}

/// Medidas de una cama rectangular descrita como lista de esquinas «XxY».
fn bed_size(v: &serde_json::Value) -> Option<[f64; 2]> {
    let mut size = [0.0f64; 2];
    for c in v.get("printable_area")?.as_array()? {
        let (x, y) = c.as_str()?.split_once('x')?;
        size = [size[0].max(x.parse().ok()?), size[1].max(y.parse().ok()?)];
    }
    size.iter().all(|d| d.is_finite() && *d > 1.0).then_some(size)
}

pub(crate) fn attrs(e: &BytesStart) -> HashMap<String, String> {
    e.attributes()
        .flatten()
        .map(|a| {
            let key = a.key.as_ref().to_string();
            let raw = a.value.to_string();
            let val = quick_xml::escape::unescape(&raw).map(|v| v.into_owned()).unwrap_or(raw);
            (key, val)
        })
        .collect()
}

/// Busca un atributo sin crear un mapa: vértices y triángulos se cuentan por millones.
fn num<T: std::str::FromStr>(e: &BytesStart, key: &str) -> Option<T> {
    let a = e.attributes().with_checks(false).flatten().find(|a| a.key.as_ref() == key)?;
    a.value.trim().parse().ok()
}

fn matrix(s: Option<&String>) -> Result<DMat4> {
    let Some(s) = s else { return Ok(DMat4::IDENTITY) };
    let v: Vec<f64> = s.split_whitespace().filter_map(|x| x.parse().ok()).filter(|x: &f64| x.is_finite()).collect();
    if v.len() != 12 {
        return Err("El 3MF contiene una transformación no válida.".into());
    }
    Ok(DMat4::from_cols_array(&[
        v[0], v[1], v[2], 0.0, v[3], v[4], v[5], 0.0, v[6], v[7], v[8], 0.0, v[9], v[10], v[11], 1.0,
    ]))
}

fn norm(path: &str) -> String {
    path.trim_start_matches('/').to_string()
}

fn hex(c: &str) -> String {
    let c = c.trim();
    if c.is_ascii() && c.len() >= 7 && c.starts_with('#') { c[..7].to_uppercase() } else { "#808080".into() }
}

fn parse_model(xml: &[u8], path: &str, palette: &mut Vec<String>) -> Result<ModelFile> {
    let bad = |e: &dyn std::fmt::Display| format!("El 3MF está dañado ({path}): {e}");
    let mut out = ModelFile::default();
    let mut rd = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut groups: HashMap<u32, Vec<String>> = HashMap::new();
    let mut cur: Option<(u32, RawObject, Option<(u32, usize)>)> = None;
    let mut group = 0u32;
    let mut scale = 1.0;
    // Asigna un filamento a cada color del estándar 3MF, reutilizando los iguales.
    let mut slot = |c: &str| -> u8 {
        let i = palette.iter().position(|p| p == c).unwrap_or_else(|| {
            palette.push(c.to_string());
            palette.len() - 1
        });
        (i + 1).min(18) as u8
    };
    loop {
        buf.clear();
        let ev = rd.read_event_into(&mut buf).map_err(|e| bad(&e))?;
        match &ev {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                "vertex" => {
                    if let Some((_, o, _)) = &mut cur {
                        let (x, y, z) = (num::<f64>(e, "x"), num::<f64>(e, "y"), num::<f64>(e, "z"));
                        let (Some(x), Some(y), Some(z)) = (x, y, z) else { return Err(bad(&"vértice ilegible")) };
                        let v = DVec3::new(x, y, z) * scale;
                        if !v.is_finite() {
                            return Err(bad(&"vértice no finito"));
                        }
                        o.mesh.verts.push(v);
                    }
                }
                "triangle" => {
                    if let Some((_, o, base)) = &mut cur {
                        let t = [num::<u32>(e, "v1"), num::<u32>(e, "v2"), num::<u32>(e, "v3")];
                        let [Some(a), Some(b), Some(c)] = t else { return Err(bad(&"triángulo ilegible")) };
                        o.mesh.tris.push([a, b, c]);
                        let mut code = e
                            .attributes()
                            .with_checks(false)
                            .flatten()
                            .find(|a| matches!(a.key.local_name().as_ref(), "paint_color" | "mmu_segmentation"))
                            .map(|a| a.value.to_string())
                            .unwrap_or_default();
                        // Color por triángulo del estándar: se traduce al mismo formato de pintura.
                        let pid = num::<u32>(e, "pid").or(base.map(|b| b.0));
                        let p1 = num::<usize>(e, "p1");
                        if code.is_empty() && (p1.is_some() || num::<u32>(e, "pid").is_some()) {
                            let idx = p1.or(base.map(|b| b.1)).unwrap_or(0);
                            if let Some(c) = pid.and_then(|g| groups.get(&g)).and_then(|g| g.get(idx)) {
                                code = paint::encode_solid(slot(c));
                            }
                        }
                        let at = o.mesh.tris.len();
                        let mut put = |c: usize, code: String| if !code.is_empty() {
                            o.codes[c].resize(at - 1, String::new());
                            o.codes[c].push(code);
                        };
                        put(0, code);
                        for a in e.attributes().with_checks(false).flatten() {
                            match a.key.local_name().as_ref() {
                                "paint_supports" | "custom_supports" => put(1, a.value.to_string()),
                                "paint_seam" | "custom_seam" => put(2, a.value.to_string()),
                                "paint_fuzzy_skin" | "custom_fuzzy_skin" => put(3, a.value.to_string()),
                                _ => {}
                            }
                        }
                    }
                }
                "model" => {
                    let a = attrs(e);
                    scale = match a.get("unit").map(String::as_str) {
                        None | Some("millimeter") => 1.0,
                        Some("micron") => 0.001,
                        Some("centimeter") => 10.0,
                        Some("inch") => 25.4,
                        Some("foot") => 304.8,
                        Some("meter") => 1000.0,
                        Some(u) => return Err(bad(&format!("unidad desconocida «{u}»"))),
                    };
                }
                "colorgroup" | "basematerials" => {
                    group = num(e, "id").unwrap_or(0);
                    groups.insert(group, vec![]);
                }
                "color" | "base" => {
                    let a = attrs(e);
                    if let Some(c) = a.get("color").or(a.get("displaycolor")) {
                        groups.entry(group).or_default().push(hex(c));
                    }
                }
                "object" => {
                    let a = attrs(e);
                    let id = num(e, "id").ok_or_else(|| bad(&"objeto sin id"))?;
                    let base = num::<u32>(e, "pid").map(|g| (g, num(e, "pindex").unwrap_or(0)));
                    let color = base.and_then(|(g, i)| groups.get(&g)?.get(i).cloned());
                    let o = RawObject { name: a.get("name").cloned().unwrap_or_default(), color, ..Default::default() };
                    if matches!(ev, Event::Empty(_)) { out.objects.insert(id, o); } else { cur = Some((id, o, base)); }
                }
                "component" => {
                    if let Some((_, o, _)) = &mut cur {
                        let a = attrs(e);
                        let mut m = matrix(a.get("transform"))?;
                        m.w_axis = (m.w_axis.truncate() * scale).extend(1.0);
                        let p = a.get("p:path").or(a.get("path")).map_or(path.to_string(), |p| norm(p));
                        o.components.push((p, num(e, "objectid").ok_or_else(|| bad(&"componente sin objeto"))?, m));
                    }
                }
                "item" => {
                    let a = attrs(e);
                    let mut m = matrix(a.get("transform"))?;
                    m.w_axis = (m.w_axis.truncate() * scale).extend(1.0);
                    let p = a.get("p:path").or(a.get("path")).map_or(path.to_string(), |p| norm(p));
                    out.items.push((p, num(e, "objectid").ok_or_else(|| bad(&"elemento sin objeto"))?, m));
                }
                _ => {}
            },
            Event::End(e) if e.local_name().as_ref() == "object" => {
                if let Some((id, o, _)) = cur.take() {
                    let n = o.mesh.verts.len() as u32;
                    if o.mesh.tris.iter().flatten().any(|&i| i >= n) {
                        return Err(bad(&"un triángulo apunta a un vértice inexistente"));
                    }
                    out.objects.insert(id, o);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

fn parse_config(xml: &[u8]) -> HashMap<u32, ObjectCfg> {
    let mut out: HashMap<u32, ObjectCfg> = HashMap::new();
    let mut rd = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut object = None;
    enum Scope { Object, Part(u32), Volume }
    let mut scope = Scope::Object;
    loop {
        buf.clear();
        let Ok(ev) = rd.read_event_into(&mut buf) else { break };
        match &ev {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                "object" => {
                    object = num::<u32>(e, "id");
                    scope = Scope::Object;
                    if let Some(id) = object {
                        out.entry(id).or_default();
                    }
                }
                "part" => {
                    if let (Some(o), Some(id)) = (object.and_then(|o| out.get_mut(&o)), num::<u32>(e, "id")) {
                        o.parts.entry(id).or_default().subtype = attrs(e).get("subtype").cloned();
                        scope = Scope::Part(id);
                    }
                }
                "volume" => {
                    if let Some(o) = object.and_then(|o| out.get_mut(&o)) {
                        o.volumes.push(PartCfg { range: num(e, "firstid").zip(num(e, "lastid")), ..Default::default() });
                        scope = Scope::Volume;
                    }
                }
                "metadata" => {
                    let a = attrs(e);
                    let Some(o) = object.and_then(|o| out.get_mut(&o)) else { continue };
                    let cfg = match scope {
                        Scope::Object => &mut o.base,
                        Scope::Part(id) => o.parts.entry(id).or_default(),
                        Scope::Volume => o.volumes.last_mut().expect("volumen abierto"),
                    };
                    let value = a.get("value").cloned();
                    match a.get("key").map(String::as_str) {
                        Some("name") => cfg.name = value,
                        // 0 significa «el del objeto».
                        Some("extruder") => cfg.filament = value.and_then(|v| v.parse().ok()).filter(|&f| f > 0),
                        Some("volume_type") => cfg.subtype = value,
                        Some("matrix" | "source_file" | "source_object_id" | "source_volume_id" | "source_offset_x" | "source_offset_y" | "source_offset_z" | "source_in_inches" | "source_in_meters" | "source_is_builtin_volume" | "modifier" | "thumbnail_file" | "module" | "from_converted" | "from_inches" | "from_meters" | "text_info" | "text_configuration") => {}
                        Some(k) => cfg.options.extend(value.map(|v| (k.to_string(), v))),
                        None => {}
                    }
                }
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                "object" => object = None,
                "part" | "volume" => scope = Scope::Object,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

/// Lee un 3MF. Devuelve la escena y avisos sobre lo que no se ha podido conservar.
pub fn read(data: &[u8]) -> Result<(Scene, Vec<String>)> {
    let mut zip = ZipArchive::new(Cursor::new(data)).map_err(|_| "El archivo no es un 3MF válido (no es un ZIP).".to_string())?;
    let mut budget = MAX_UNPACKED;
    let names: Vec<String> = zip.file_names().flatten().map(|n| n.into_owned()).collect();
    let mut load = |name: &str| -> Result<Option<Vec<u8>>> {
        let Some(real) = names.iter().find(|n| norm(n).eq_ignore_ascii_case(name)) else { return Ok(None) };
        let f = zip.by_name(real).map_err(|e| format!("No se puede leer «{name}» del 3MF: {e}"))?;
        let mut out = Vec::new();
        f.take(budget + 1).read_to_end(&mut out).map_err(|e| format!("El 3MF está dañado ({name}): {e}"))?;
        if out.len() as u64 > budget {
            return Err("El 3MF ocupa más de 2 GB descomprimido y no se abrirá.".into());
        }
        budget -= out.len() as u64;
        Ok(Some(out))
    };

    let mut palette: Vec<String> = Vec::new();
    let mut bed = None;
    if let Some(cfg) = load("Metadata/project_settings.config")? {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&cfg) {
            bed = bed_size(&v);
            if let Some(list) = v.get("filament_colour").and_then(|c| c.as_array()) {
                palette.extend(list.iter().filter_map(|c| c.as_str()).map(hex));
            }
        }
    }
    let mut config = HashMap::new();
    let mut plates = Vec::new();
    for f in ["Metadata/Slic3r_PE_model.config", "Metadata/model_settings.config"] {
        if let Some(x) = load(f)? {
            config.extend(parse_config(&x));
            plates.extend(parse_plates(&x));
        }
    }
    let lqtac: Option<LqtacMeta> = load(LQTAC_FILE)?.and_then(|x| serde_json::from_slice(&x).ok());
    if let Some(l) = lqtac.as_ref().filter(|l| !l.palette.is_empty()) {
        palette = l.palette.iter().map(|c| hex(c)).collect();
    }

    let root_name = names.iter().map(|n| norm(n)).find(|n| n.eq_ignore_ascii_case(ROOT))
        .or_else(|| names.iter().map(|n| norm(n)).find(|n| n.ends_with(".model")))
        .ok_or("El 3MF no contiene ningún modelo.")?;
    let mut files = HashMap::new();
    let root = parse_model(&load(&root_name)?.unwrap_or_default(), &root_name, &mut palette)?;
    let mut wanted: Vec<String> = root.items.iter().map(|i| i.0.clone())
        .chain(root.objects.values().flat_map(|o| o.components.iter().map(|c| c.0.clone()))).collect();
    files.insert(root_name.clone(), root);
    while let Some(p) = wanted.pop() {
        if !files.contains_key(&p) {
            let xml = load(&p)?.ok_or_else(|| format!("Al 3MF le falta el archivo «{p}»."))?;
            let f = parse_model(&xml, &p, &mut palette)?;
            wanted.extend(f.objects.values().flat_map(|o| o.components.iter().map(|c| c.0.clone())));
            files.insert(p, f);
        }
    }

    let bed = lqtac.as_ref().and_then(|l| l.bed).or(bed);
    let mut scene = Scene { plates: plates.iter().enumerate().map(|(i, p)| {
        let x = lqtac.as_ref().and_then(|l| l.plate_extra.get(i).cloned()).unwrap_or_default();
        Plate { name: p.0.clone(), process: lqtac.as_ref().and_then(|l| l.plates.get(i).cloned()).unwrap_or_default(), events: x.events, test: x.test }
    }).collect(), ..Default::default() };
    let mut seen: HashMap<u32, u32> = HashMap::new();
    let mut warnings = Vec::new();
    let mut ignored = 0;
    // Dos instancias del mismo objeto comparten mallas.
    let mut built: HashMap<(String, u32), Object> = HashMap::new();
    let heights = load(HEIGHTS_FILE)?.map(|x| parse_heights(&String::from_utf8_lossy(&x))).unwrap_or_default();
    for (n, (path, id, m)) in files[&root_name].items.iter().enumerate() {
        let key = (path.clone(), *id);
        let times = seen.entry(*id).or_default();
        let instance = (*id, *times);
        *times += 1;
        if !built.contains_key(&key) {
            let mut o = build_object(&files, path, *id, config.get(id), &mut palette, &mut ignored)?;
            o.heights = heights.get(&(built.len() + 1)).cloned().unwrap_or_default();
            built.insert(key.clone(), o);
        }
        let mut o = built[&key].instance();
        if o.parts.is_empty() {
            continue;
        }
        o.matrix = *m;
        o.plate = plates.iter().position(|p| p.1.contains(&instance)).unwrap_or(0);
        if let (Some(b), true) = (bed, o.plate > 0) {
            o.matrix = DMat4::from_translation(-plate_origin(o.plate, plates.len(), b)) * o.matrix;
        }
        o.assembly = lqtac.as_ref().and_then(|l| l.assembly.get(n).copied().flatten()).map(|a| DMat4::from_cols_array(&a)).filter(|m| m.is_finite());
        // Nuestros datos son completos; los metadatos comunes solo cubren lo que ambos comparten.
        if let Some(own) = lqtac.as_ref().and_then(|l| l.objects.get(n)).filter(|x| x.parts.len() == o.parts.len()) {
            (o.process, o.heights) = (own.process.clone(), own.heights.clone());
            o.parts.iter_mut().zip(&own.parts).for_each(|(p, x)| p.process = x.clone());
        }
        scene.objects.push(o);
    }
    if scene.objects.is_empty() {
        return Err("El 3MF no contiene geometría imprimible.".into());
    }
    if ignored > 0 {
        warnings.push(format!("{ignored} ajustes propios de objetos o partes no tienen equivalente en esta versión y se han omitido."));
    }
    let used = scene.objects.iter().flat_map(|o| &o.parts).flat_map(crate::color::part_filaments).max().unwrap_or(1);
    scene.palette = palette;
    scene.fill_palette(used as usize);
    Ok((scene, warnings))
}

fn build_object(
    files: &HashMap<String, ModelFile>,
    path: &str,
    id: u32,
    cfg: Option<&ObjectCfg>,
    palette: &mut Vec<String>,
    ignored: &mut usize,
) -> Result<Object> {
    let get = |p: &str, i: u32| files.get(p).and_then(|f| f.objects.get(&i)).ok_or_else(|| format!("El 3MF hace referencia al objeto {i}, que no existe."));
    let raw = get(path, id)?;
    // Aplanar el árbol de componentes: (objeto, transformación, id de la parte en la configuración).
    let mut flat: Vec<(&RawObject, DMat4, u32)> = Vec::new();
    let mut stack = vec![(path.to_string(), id, DMat4::IDENTITY, id, 0)];
    while let Some((p, i, m, part, depth)) = stack.pop() {
        if depth > 16 || flat.len() > 100_000 {
            return Err("El 3MF tiene componentes anidados sin fin.".into());
        }
        let o = get(&p, i)?;
        if !o.mesh.is_empty() {
            flat.push((o, m, part));
        }
        for (cp, ci, cm) in o.components.iter().rev() {
            stack.push((cp.clone(), *ci, m * *cm, if depth == 0 { *ci } else { part }, depth + 1));
        }
    }
    let base = cfg.map(|c| c.base.clone()).unwrap_or_default();
    let name = base.name.clone().filter(|n| !n.is_empty()).or(Some(raw.name.clone()).filter(|n| !n.is_empty())).unwrap_or_else(|| format!("Objeto {id}"));
    let mut slot = |c: &String| -> u8 {
        let i = palette.iter().position(|p| p == c).unwrap_or_else(|| { palette.push(c.clone()); palette.len() - 1 });
        (i + 1).min(18) as u8
    };
    let mut parts = Vec::new();
    for (o, m, part) in flat {
        let volumes: Vec<PartCfg> = cfg.map(|c| c.volumes.clone()).filter(|v| !v.is_empty())
            .unwrap_or_else(|| vec![cfg.and_then(|c| c.parts.get(&part).cloned()).unwrap_or_default()]);
        for v in volumes {
            let (from, to) = v.range.unwrap_or((0, usize::MAX));
            let to = to.saturating_add(1).min(o.mesh.tris.len());
            if from >= to {
                continue;
            }
            let mut mesh = Mesh { verts: o.mesh.verts.clone(), tris: o.mesh.tris[from..to].to_vec() }.transformed(&m);
            let kept = mesh.weld(0.0);
            mesh.drop_unused();
            if mesh.is_empty() {
                continue;
            }
            let filament = v.filament.or(base.filament).unwrap_or_else(|| o.color.as_ref().map_or(1, &mut slot));
            let pname = v.name.filter(|n| !n.is_empty()).or(Some(o.name.clone()).filter(|n| !n.is_empty())).unwrap_or_else(|| name.clone());
            let kind = kind_of(&v.subtype);
            let mut p = Part { kind, ..Part::new(&pname, mesh, filament) };
            if matches!(kind, PartKind::Solid | PartKind::Modifier) {
                p.process = from_meta(&v.options, Scope::Part, ignored);
            }
            if kind == PartKind::Solid {
                let of = |c: usize| {
                    let list: Vec<String> = kept.iter().map(|&i| o.codes[c].get(from + i).cloned().unwrap_or_default()).collect();
                    list.iter().any(|x| !x.is_empty()).then(|| Arc::new(list))
                };
                p.paint = of(0);
                p.marks = [of(1), of(2), of(3), None];
            }
            parts.push(p);
        }
    }
    let process = from_meta(&base.options, Scope::Object, ignored);
    Ok(Object { process, ..Object::new(&name, parts) })
}

fn esc(s: &str) -> String {
    let clean: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    quick_xml::escape::escape(clean.as_str()).into_owned()
}

fn mat_attr(m: &DMat4) -> String {
    let c = m.to_cols_array();
    [0, 1, 2, 4, 5, 6, 8, 9, 10, 12, 13, 14].map(|i| c[i].to_string()).join(" ")
}

/// Escribe un 3MF estándar con nombres y filamentos en los metadatos habituales. Lo específico de
/// LQTAC va en un archivo aparte que otros programas ignoran.
pub fn write(scene: &Scene, bed: [f64; 2]) -> Result<Vec<u8>> {
    use std::fmt::Write as _;
    let mut model = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"millimeter\" xml:lang=\"es\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\" xmlns:m=\"http://schemas.microsoft.com/3dmanufacturing/material/2015/02\">\n",
    );
    let _ = writeln!(model, " <metadata name=\"Application\">3D Slicer by LQTAC {}</metadata>\n <resources>\n  <m:colorgroup id=\"1\">", env!("CARGO_PKG_VERSION"));
    for c in &scene.palette {
        let _ = writeln!(model, "   <m:color color=\"{}\"/>", esc(c));
    }
    model.push_str("  </m:colorgroup>\n");
    let mut cfg = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<config>\n");
    let mut build = String::new();
    let mut next = 2u32;
    let mut plates = vec![String::new(); scene.plate_count()];
    let meta = |o: &Overrides| to_meta(o).iter().map(|(k, v)| format!("   <metadata key=\"{k}\" value=\"{}\"/>\n", esc(v))).collect::<String>();
    for o in &scene.objects {
        let mut comps = String::new();
        let mut parts = String::new();
        for p in &o.parts {
            let id = next;
            next += 1;
            let _ = writeln!(model, "  <object id=\"{id}\" type=\"model\" name=\"{}\" pid=\"1\" pindex=\"{}\">\n   <mesh>\n    <vertices>", esc(&p.name), p.filament.max(1) - 1);
            for v in &p.mesh.verts {
                let _ = writeln!(model, "     <vertex x=\"{}\" y=\"{}\" z=\"{}\"/>", v.x, v.y, v.z);
            }
            model.push_str("    </vertices>\n    <triangles>\n");
            for (i, t) in p.mesh.tris.iter().enumerate() {
                let _ = write!(model, "     <triangle v1=\"{}\" v2=\"{}\" v3=\"{}\"", t[0], t[1], t[2]);
                for ch in Channel::ALL {
                    if let Some(c) = p.codes(ch).map(|c| &c[i]).filter(|c| !c.is_empty()) {
                        let _ = write!(model, " {}=\"{}\"", ch.attribute(), esc(c));
                    }
                }
                model.push_str("/>\n");
            }
            model.push_str("    </triangles>\n   </mesh>\n  </object>\n");
            let _ = writeln!(comps, "    <component objectid=\"{id}\"/>");
            let _ = writeln!(parts, "  <part id=\"{id}\" subtype=\"{}\">\n   <metadata key=\"name\" value=\"{}\"/>\n   <metadata key=\"extruder\" value=\"{}\"/>\n{}  </part>", subtype_of(p.kind), esc(&p.name), p.filament, meta(&p.process));
        }
        let id = next;
        next += 1;
        let _ = writeln!(model, "  <object id=\"{id}\" type=\"model\" name=\"{}\">\n   <components>\n{comps}   </components>\n  </object>", esc(&o.name));
        let _ = writeln!(cfg, " <object id=\"{id}\">\n  <metadata key=\"name\" value=\"{}\"/>\n  <metadata key=\"extruder\" value=\"{}\"/>\n{}{parts} </object>", esc(&o.name), o.solids().next().map_or(1, |p| p.filament), meta(&o.process));
        let _ = writeln!(build, "  <item objectid=\"{id}\" transform=\"{}\"/>", mat_attr(&(DMat4::from_translation(plate_origin(o.plate, plates.len(), bed)) * o.matrix)));
        let _ = writeln!(plates[o.plate], "  <model_instance>\n   <metadata key=\"object_id\" value=\"{id}\"/>\n   <metadata key=\"instance_id\" value=\"0\"/>\n  </model_instance>");
    }
    for (i, body) in plates.iter().enumerate() {
        let name = scene.plates.get(i).map(|p| esc(&p.name)).unwrap_or_default();
        let _ = writeln!(cfg, " <plate>\n  <metadata key=\"plater_id\" value=\"{}\"/>\n  <metadata key=\"plater_name\" value=\"{name}\"/>\n{body} </plate>", i + 1);
    }
    let _ = write!(model, " </resources>\n <build>\n{build} </build>\n</model>\n");
    cfg.push_str("</config>\n");
    let meta = LqtacMeta { version: 1, bed: Some(bed), palette: scene.palette.clone(), assembly: scene.objects.iter().map(|o| o.assembly.map(|m| m.to_cols_array())).collect(),
        objects: scene.objects.iter().map(|o| ObjectMeta { process: o.process.clone(), heights: o.heights.clone(), parts: o.parts.iter().map(|p| p.process.clone()).collect() }).collect(),
        plates: scene.plates.iter().map(|p| p.process.clone()).collect(),
        plate_extra: scene.plates.iter().map(|p| PlateMeta { events: p.events.clone(), test: p.test.clone() }).collect() };
    let heights: String = scene.objects.iter().enumerate().filter(|(_, o)| o.heights.len() > 1).map(|(i, o)| {
        let list: Vec<String> = o.heights.iter().flatten().map(|v| format!("{v:.6}")).collect();
        format!("object_id={}|{}\n", i + 1, list.join(";"))
    }).collect();
    let meta = serde_json::to_string(&meta).map_err(|e| e.to_string())?;
    let types = r#"<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="model" ContentType="application/vnd.ms-package.3dmanufacturing-3dmodel+xml"/><Default Extension="config" ContentType="text/xml"/><Default Extension="txt" ContentType="text/plain"/><Default Extension="json" ContentType="application/json"/></Types>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Target="/3D/3dmodel.model" Id="rel-1" Type="http://schemas.microsoft.com/3dmanufacturing/2013/01/3dmodel"/></Relationships>"#;

    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let fail = |e: &dyn std::fmt::Display| format!("No se ha podido crear el 3MF: {e}");
    for (name, body) in [("[Content_Types].xml", types), ("_rels/.rels", rels), (ROOT, &model), ("Metadata/model_settings.config", &cfg), (LQTAC_FILE, &meta), (HEIGHTS_FILE, &heights)] {
        if body.is_empty() {
            continue;
        }
        zip.start_file(name, SimpleFileOptions::default()).map_err(|e| fail(&e))?;
        zip.write_all(body.as_bytes()).map_err(|e| fail(&e))?;
    }
    Ok(zip.finish().map_err(|e| fail(&e))?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filamentos_por_tipo_de_linea() {
        let own = Overrides::from([("wallFilament".to_string(), 1.into()), ("solidFilament".to_string(), 2.into())]);
        let list: Vec<(String, String)> = to_meta(&own).into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        assert_eq!(list.len(), 5);
        let mut lost = 0;
        assert_eq!(from_meta(&list, Scope::Object, &mut lost), own);
        assert_eq!(lost, 0);
        let old = |n: &str, v: &str, lost: &mut usize| from_meta(&[(n.into(), v.into())], Scope::Object, lost);
        assert_eq!(old("wall_filament", "1", &mut lost), Overrides::from([("wallFilament".to_string(), 0.into())]));
        assert_eq!(old("sparse_infill_filament", "3", &mut lost), Overrides::from([("infillFilament".to_string(), 3.into())]));
        assert_eq!(lost, 0);
        old("inner_wall_filament_id", "2", &mut lost);
        assert_eq!(lost, 1);
    }
}
