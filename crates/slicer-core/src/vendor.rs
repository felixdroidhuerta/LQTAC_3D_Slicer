//! Perfiles de fabricantes en el formato JSON de otros laminadores (procedencia: NOTICE.md). No se incluyen con la
//! aplicación: se leen de una instalación del ordenador o de la carpeta que elija la persona.

use crate::{
    profile::{Filament, Flavor, Hop, Library, Overrides, Printer, Process, Scope},
    template::{self, Value, Vars},
    threemf, Result,
};
use rayon::prelude::*;
use serde::Serialize;
use serde_json::Value as Json;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
};

/// Colección de la que heredan los filamentos de todos los fabricantes.
const SHARED: &str = "OrcaFilamentLibrary";

type Map = serde_json::Map<String, Json>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Machine,
    Filament,
    Process,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Machine, Kind::Filament, Kind::Process];

    fn list(self) -> &'static str {
        match self {
            Kind::Machine => "machine_list",
            Kind::Filament => "filament_list",
            Kind::Process => "process_list",
        }
    }
}

/// Una impresora con una boquilla concreta.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Preset {
    pub name: String,
    pub model: String,
    pub nozzle: String,
}

/// Instalaciones conocidas en este ordenador.
pub fn sources() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)"] {
            let Some(base) = std::env::var_os(var).map(PathBuf::from) else { continue };
            for vendor in ["Creality", ""] {
                let dir = base.join(vendor);
                for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                    let name = e.file_name().to_string_lossy().to_lowercase();
                    if name.starts_with("orcaslicer") || name.starts_with("orca-slicer") || name.starts_with("creality print") {
                        roots.push(e.path().join("resources").join("profiles"));
                    }
                }
            }
        }
    } else if cfg!(target_os = "macos") {
        for app in ["OrcaSlicer", "Creality Print", "CrealityPrint"] {
            roots.push(format!("/Applications/{app}.app/Contents/Resources/profiles").into());
        }
    } else {
        roots.extend(["/usr/share/OrcaSlicer/profiles", "/opt/OrcaSlicer/resources/profiles", "/usr/share/CrealityPrint/profiles"].map(PathBuf::from));
    }
    roots.sort();
    roots.dedup();
    roots.into_iter().filter(|r| !vendors(r).is_empty()).collect()
}

/// Admite la carpeta de perfiles o la de la instalación que la contiene.
pub fn locate(dir: &Path) -> Result<PathBuf> {
    [dir.to_path_buf(), dir.join("profiles"), dir.join("resources").join("profiles")]
        .into_iter()
        .find(|d| !vendors(d).is_empty())
        .ok_or_else(|| "En esa carpeta no hay perfiles de un laminador compatible.".into())
}

pub fn vendors(dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some(e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")))
        .filter_map(|p| Some(p.file_stem()?.to_str()?.to_string()))
        .filter(|n| n != SHARED && dir.join(n).join("machine").is_dir())
        .collect();
    out.sort_by_key(|n| n.to_lowercase());
    out
}

fn read_json(path: &Path) -> Result<Map> {
    let text = std::fs::read(path).map_err(|e| format!("No se puede leer «{}»: {e}", path.display()))?;
    let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&text);
    serde_json::from_slice(text).map_err(|e| format!("El perfil «{}» está dañado: {e}", path.display()))
}

fn text<'a>(m: &'a Map, key: &str) -> Option<&'a str> {
    let v = m.get(key)?;
    let s = match v {
        Json::Array(l) => l.first()?.as_str()?,
        v => v.as_str()?,
    };
    Some(s).filter(|s| *s != "nil" && !s.is_empty())
}

fn list(m: &Map, key: &str) -> Vec<String> {
    match m.get(key) {
        Some(Json::Array(l)) => l.iter().filter_map(|v| v.as_str()).map(String::from).collect(),
        Some(Json::String(s)) => s.split([';', ',']).map(|s| s.trim().trim_matches('"').to_string()).filter(|s| !s.is_empty()).collect(),
        _ => vec![],
    }
}

fn number(m: &Map, key: &str) -> Option<f64> {
    let t = text(m, key)?.split(',').next()?.trim();
    t.trim_end_matches('%').parse().ok().filter(|v: &f64| v.is_finite())
}

/// Un número que puede venir como porcentaje de `base`.
fn relative(m: &Map, key: &str, base: f64) -> Option<f64> {
    let v = number(m, key)?;
    Some(if text(m, key)?.contains('%') { base * v / 100.0 } else { v })
}

fn flag(m: &Map, key: &str) -> Option<bool> {
    text(m, key).map(|t| t.starts_with('1') || t == "true")
}

/// Índice de un fabricante. Los perfiles se leen solo cuando hacen falta.
pub struct Vendor {
    pub name: String,
    paths: HashMap<(Kind, String), PathBuf>,
    /// Filamentos de la colección común.
    shared: BTreeSet<String>,
}

impl Vendor {
    pub fn open(dir: &Path, name: &str) -> Result<Vendor> {
        if !vendors(dir).iter().any(|v| v == name) {
            return Err(format!("No hay perfiles de «{name}» en esa carpeta."));
        }
        let (mut paths, mut shared) = (HashMap::new(), BTreeSet::new());
        for v in [SHARED, name] {
            let file = dir.join(format!("{v}.json"));
            if v == SHARED && !file.exists() {
                continue;
            }
            let index = read_json(&file)?;
            for k in Kind::ALL {
                for e in index.get(k.list()).and_then(|l| l.as_array()).into_iter().flatten() {
                    if let (Some(n), Some(p)) = (e["name"].as_str(), e["sub_path"].as_str()) {
                        // Una ruta que sale de la carpeta no es de un perfil.
                        if !p.contains("..") && !Path::new(p).is_absolute() {
                            if v == SHARED { shared.insert(n.to_string()) } else { shared.remove(n) };
                            paths.insert((k, n.to_string()), dir.join(v).join(p));
                        }
                    }
                }
            }
        }
        Ok(Vendor { name: name.into(), paths, shared })
    }

    /// El perfil con todo lo que hereda.
    pub fn resolve(&self, kind: Kind, name: &str) -> Result<Map> {
        let mut chain = Vec::new();
        let mut next = Some(name.to_string());
        while let Some(n) = next {
            let path = self.paths.get(&(kind, n.clone())).ok_or_else(|| format!("Falta el perfil «{n}»."))?;
            let m = read_json(path)?;
            next = text(&m, "inherits").filter(|p| *p != n).map(String::from);
            chain.push(m);
            if chain.len() > 20 {
                return Err(format!("El perfil «{name}» hereda de sí mismo."));
            }
        }
        Ok(merge(chain))
    }

    /// Impresoras que se pueden elegir.
    pub fn printers(&self) -> Vec<Preset> {
        let mut out: Vec<Preset> = self
            .paths
            .par_iter()
            .filter(|(k, _)| k.0 == Kind::Machine)
            .filter_map(|((_, name), path)| {
                let own = read_json(path).ok().filter(|m| text(m, "instantiation") == Some("true"))?;
                let m = if own.contains_key("printer_model") && own.contains_key("printer_variant") { own } else { self.resolve(Kind::Machine, name).ok()? };
                let nozzle = text(&m, "printer_variant").or(text(&m, "nozzle_diameter")).unwrap_or("0.4").to_string();
                Some(Preset { name: name.clone(), model: text(&m, "printer_model").unwrap_or(name).into(), nozzle })
            })
            .collect();
        out.sort_by(|a, b| (a.model.to_lowercase(), &a.nozzle, &a.name).cmp(&(b.model.to_lowercase(), &b.nozzle, &b.name)));
        out
    }

    /// Perfiles elegibles de un tipo que admiten esta impresora.
    fn compatible(&self, kind: Kind, name: &str, machine: &Map) -> Vec<Map> {
        let mut out: Vec<Map> = self
            .paths
            .par_iter()
            .filter(|(k, _)| k.0 == kind)
            .filter_map(|((_, n), path)| {
                read_json(path).ok().filter(|m| text(m, "instantiation") == Some("true"))?;
                let m = self.resolve(kind, n).ok()?;
                let named = list(&m, "compatible_printers");
                let fits = if !named.is_empty() { named.iter().any(|p| p == name) } else { text(&m, "compatible_printers_condition").is_none_or(|c| condition(c, machine)) };
                fits.then_some(m)
            })
            .collect();
        out.sort_by(|a, b| text(a, "name").cmp(&text(b, "name")));
        out
    }

    /// Una impresora con sus filamentos y procesos. El predeterminado de cada lista va primero.
    pub fn import(&self, preset: &str) -> Result<(Library, Vec<String>)> {
        let m = self.resolve(Kind::Machine, preset)?;
        let mut warnings = Vec::new();
        let mut filaments = self.compatible(Kind::Filament, preset, &m);
        // De la colección común solo los genéricos: el resto son cientos de marcas.
        let usual = list(&m, "default_filament_profile");
        filaments.retain(|f| {
            let name = text(f, "name").unwrap_or("");
            !self.shared.contains(name) || name.starts_with("Generic ") || usual.iter().any(|u| u == name)
        });
        let processes = self.compatible(Kind::Process, preset, &m);
        // Las plantillas de la impresora pueden pedir datos del filamento, y al revés.
        let names = used_names(filaments.iter().chain([&m]));
        let printer = printer(&m, &self.name, &names, &mut warnings)?;
        let mut lib = Library { printers: vec![], filaments: vec![], processes: vec![] };
        let first = |name: Option<&str>, x: &str| name != Some(x);
        for f in &filaments {
            lib.filaments.push(filament(f, &printer, &names));
        }
        for p in &processes {
            lib.processes.push(process(p, &printer)?);
        }
        let mut lost = Vec::new();
        let mut keep = |name: &str, r: Result<()>| match r {
            Ok(()) => true,
            Err(e) => {
                lost.push(format!("«{name}»: {e}"));
                false
            }
        };
        lib.processes.retain(|p| keep(&p.name, check(&printer, &Filament::default(), p)));
        lib.filaments.retain(|f| keep(&f.name, check(&printer, f, &Process::default())));
        if let Some(e) = lost.first() {
            warnings.push(format!("Se han omitido {} perfiles con valores que no se admiten. {e}", lost.len()));
        }
        lib.filaments.sort_by_key(|f| first(text(&m, "default_filament_profile"), &f.name));
        lib.processes.sort_by_key(|p| first(text(&m, "default_print_profile"), &p.name));
        lib.printers.push(printer);
        Ok((lib, warnings))
    }
}

fn check(p: &Printer, f: &Filament, q: &Process) -> Result<()> {
    crate::profile::Settings { printer: p.clone(), filament: f.clone(), process: fit(q, p), ..Default::default() }.validate()
}

/// El proceso predeterminado puede no servir para una boquilla grande: solo se comprueba el resto.
fn fit(q: &Process, p: &Printer) -> Process {
    if *q == Process::default() { Process { line_width: p.nozzle_diameter * 1.1, layer_height: p.nozzle_diameter / 2.0, first_layer_height: p.nozzle_diameter / 2.0, tree_tip_diameter: p.nozzle_diameter.max(0.8), tree_branch_diameter: p.nozzle_diameter.max(0.8) * 3.0, ..q.clone() } } else { q.clone() }
}

/// Del más propio al más general.
fn merge(chain: Vec<Map>) -> Map {
    let mut out = Map::new();
    for m in chain.into_iter().rev() {
        out.extend(m.into_iter().filter(|(_, v)| !matches!(v, Json::Null)));
    }
    out
}

/// `compatible_printers_condition`: usa la misma lengua que las plantillas.
fn condition(c: &str, machine: &Map) -> bool {
    let lookup = |n: &str| machine.get(n).map(value);
    let mut globals = HashMap::new();
    template::expand(&format!("{{{c}}}"), &mut Vars { lookup: &lookup, tool: 0, globals: &mut globals }).is_ok_and(|t| t == "true" || t == "1")
}

fn value(v: &Json) -> Value {
    match v {
        Json::Array(l) => Value::List(l.iter().map(value).collect()),
        Json::String(s) => Value::from_text(s),
        v => Value::from_text(&v.to_string()),
    }
}

const TEMPLATES: [&str; 9] = [
    "machine_start_gcode", "machine_end_gcode", "before_layer_change_gcode", "layer_change_gcode", "change_filament_gcode", "machine_pause_gcode", "template_custom_gcode",
    "filament_start_gcode", "filament_end_gcode",
];

fn used_names<'a>(maps: impl Iterator<Item = &'a Map>) -> BTreeSet<String> {
    let mut all: BTreeSet<String> = maps.flat_map(|m| TEMPLATES.iter().filter_map(|k| text(m, k)).flat_map(template::names)).collect();
    if all.contains("during_print_exhaust_fan_speed_num") {
        all.insert("during_print_exhaust_fan_speed".into());
    }
    all
}

/// Solo los valores que alguna plantilla nombra.
fn extra(m: &Map, names: &BTreeSet<String>) -> Overrides {
    m.iter().filter(|(k, _)| names.contains(*k) && !TEMPLATES.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()
}

fn points(m: &Map, key: &str) -> Vec<[f64; 2]> {
    let all: Vec<String> = match m.get(key) {
        Some(Json::Array(l)) => l.iter().filter_map(|v| v.as_str()).flat_map(|s| s.split(',')).map(String::from).collect(),
        Some(Json::String(s)) => s.split(',').map(String::from).collect(),
        _ => vec![],
    };
    all.iter().filter_map(|p| { let (x, y) = p.trim().split_once('x')?; Some([x.parse().ok()?, y.parse().ok()?]) }).collect()
}

fn printer(m: &Map, vendor: &str, names: &BTreeSet<String>, warnings: &mut Vec<String>) -> Result<Printer> {
    let d = Printer::default();
    let name = text(m, "name").ok_or("El perfil no tiene nombre.")?.to_string();
    let area = points(m, "printable_area");
    if area.len() < 3 {
        return Err(format!("«{name}» no indica el tamaño de la placa."));
    }
    let range = |i: usize| area.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p[i]), a.1.max(p[i])));
    let ((x0, x1), (y0, y1)) = (range(0), range(1));
    let shift = |v: Vec<[f64; 2]>| -> Vec<[f64; 2]> { v.into_iter().map(|p| [p[0] - x0, p[1] - y0]).collect() };
    let square = area.len() == 4 && area.iter().all(|p| (p[0] == x0 || p[0] == x1) && (p[1] == y0 || p[1] == y1));
    let n = |k: &str, d: f64| number(m, k).unwrap_or(d);
    let t = |k: &str| text(m, k).unwrap_or("").replace("\r\n", "\n");
    let excluded = points(m, "bed_exclude_area");
    let flavor = match text(m, "gcode_flavor").unwrap_or("marlin") {
        "klipper" => Flavor::Klipper,
        "reprapfirmware" | "reprap" => Flavor::Reprap,
        "marlin" | "marlin2" => Flavor::Marlin,
        other => {
            warnings.push(format!("El firmware «{other}» se tratará como Marlin."));
            Flavor::Marlin
        }
    };
    let nozzle = n("nozzle_diameter", 0.4);
    let nozzles = m.get("nozzle_diameter").and_then(|v| v.as_array()).map_or(1, Vec::len);
    let axis = |k: &str| [("x", "y"), ("z", "z"), ("e", "e")].map(|(a, b)| n(&format!("machine_max_{k}_{a}"), 0.0).min(n(&format!("machine_max_{k}_{b}"), 0.0)));
    let mut accel = axis("acceleration");
    let printing = n("machine_max_acceleration_extruding", 0.0);
    if printing > 0.0 && accel[0] > 0.0 {
        accel[0] = accel[0].min(printing);
    }
    let change = t("change_filament_gcode");
    let mut p = Printer {
        name: name.clone(),
        base: name,
        vendor: vendor.into(),
        model: text(m, "printer_model").unwrap_or("").into(),
        flavor,
        bed_x: x1 - x0,
        bed_y: y1 - y0,
        origin_x: x0,
        origin_y: y0,
        bed_shape: if square { vec![] } else { shift(area.clone()) },
        excluded: if excluded.len() > 2 { shift(excluded) } else { vec![] },
        max_z: n("printable_height", d.max_z),
        nozzle_diameter: nozzle,
        min_layer_height: n("min_layer_height", nozzle * 0.2),
        max_layer_height: Some(n("max_layer_height", 0.0)).filter(|v| *v > 0.0).unwrap_or(nozzle * 0.75),
        retraction_length: n("retraction_length", d.retraction_length),
        retraction_speed: n("retraction_speed", d.retraction_speed),
        deretraction_speed: n("deretraction_speed", 0.0),
        retract_extra: n("retract_restart_extra", 0.0),
        min_travel: n("retraction_minimum_travel", d.min_travel),
        retract_on_layer_change: flag(m, "retract_when_changing_layer").unwrap_or(false),
        firmware_retraction: flag(m, "use_firmware_retraction").unwrap_or(false),
        wipe: flag(m, "wipe").unwrap_or(false),
        wipe_distance: n("wipe_distance", 1.0),
        retract_before_wipe: n("retract_before_wipe", 70.0),
        z_hop: n("z_hop", d.z_hop),
        hop_type: match text(m, "z_hop_types") {
            Some("Slope Lift" | "Auto Lift") => Hop::Slope,
            Some("Spiral Lift") => Hop::Spiral,
            _ => Hop::Normal,
        },
        max_speed: axis("speed"),
        max_acceleration: accel,
        jerk: Some(n("machine_max_jerk_x", 0.0)).filter(|v| *v > 0.0).map_or(d.jerk, |v| v.clamp(0.5, 100.0)),
        emit_limits: flag(m, "emit_machine_limits_to_gcode").unwrap_or(false),
        auxiliary_fan: flag(m, "auxiliary_fan").unwrap_or(false),
        chamber_control: flag(m, "support_chamber_temp_control").unwrap_or(false),
        hour_cost: n("time_cost", 0.0),
        thumbnails: points_u(m, "thumbnails"),
        start_gcode: t("machine_start_gcode"),
        end_gcode: t("machine_end_gcode"),
        before_layer_gcode: t("before_layer_change_gcode"),
        layer_gcode: t("layer_change_gcode"),
        pause_gcode: text(m, "machine_pause_gcode").unwrap_or("M0").into(),
        multi_material: nozzles > 1 || !change.trim().is_empty(),
        single_nozzle: nozzles < 2 || flag(m, "single_extruder_multi_material").unwrap_or(false),
        change_gcode: change,
        change_time: n("machine_load_filament_time", 0.0) + n("machine_unload_filament_time", 0.0),
        change_retraction: n("retract_length_toolchange", 0.0),
        ..d
    };
    if let Some(a) = number(m, "machine_max_acceleration_extruding").filter(|a| *a > 0.0) {
        p.acceleration = a;
    }
    p.extra = extra(m, names);
    check(&p, &Filament::default(), &Process::default()).map_err(|e| format!("No se puede usar «{}»: {e}", p.name))?;
    Ok(p)
}

fn points_u(m: &Map, key: &str) -> Vec<[u32; 2]> {
    let all = match m.get(key) {
        Some(Json::Array(l)) => l.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(","),
        Some(Json::String(s)) => s.clone(),
        _ => String::new(),
    };
    all.split([',', ';']).filter_map(|p| { let (x, y) = p.trim().split('/').next()?.split_once('x')?; Some([x.trim().parse().ok()?, y.trim().parse().ok()?]) }).filter(|p: &[u32; 2]| p.iter().all(|v| (16..=1024).contains(v))).take(8).collect()
}

fn filament(m: &Map, p: &Printer, names: &BTreeSet<String>) -> Filament {
    let d = Filament::default();
    let n = |k: &str, d: f64| number(m, k).unwrap_or(d);
    let t = |k: &str| text(m, k).unwrap_or("").replace("\r\n", "\n");
    let temp = n("nozzle_temperature", d.nozzle_temp as f64);
    // La placa caliente lisa es la que traen la mayoría; 0 significa que ese filamento no la admite.
    let bed = |tail: &str| ["hot_plate_temp", "textured_plate_temp", "cool_plate_temp", "eng_plate_temp"].iter().map(|k| n(&format!("{k}{tail}"), 0.0)).find(|v| *v > 0.0).unwrap_or(0.0);
    let (b, b1) = (bed(""), bed("_initial_layer"));
    let material = text(m, "filament_type").unwrap_or("PLA").to_string();
    let hop = number(m, "filament_z_hop").unwrap_or(-1.0);
    let full = n("full_fan_speed_layer", 0.0) as u32;
    Filament {
        name: text(m, "name").unwrap_or("Sin nombre").into(),
        vendor: text(m, "filament_vendor").unwrap_or("").into(),
        compatible: vec![p.base.clone()],
        color: text(m, "default_filament_colour").filter(|c| c.len() == 7 && c.starts_with('#')).unwrap_or("").into(),
        default_clearance: Library::default().filaments.iter().find(|f| f.material == material).map_or(d.default_clearance, |f| f.default_clearance),
        material,
        diameter: n("filament_diameter", d.diameter),
        density: Some(n("filament_density", 0.0)).filter(|v| *v > 0.0).unwrap_or(d.density),
        flow_ratio: n("filament_flow_ratio", 1.0),
        nozzle_temp: temp as u32,
        nozzle_temp_first: n("nozzle_temperature_initial_layer", temp) as u32,
        bed_temp: b as u32,
        bed_temp_first: b1 as u32,
        chamber_temp: if flag(m, "activate_chamber_temp_control").unwrap_or(true) { n("chamber_temperature", n("chamber_temperatures", 0.0)) as u32 } else { 0 },
        max_volumetric_speed: Some(n("filament_max_volumetric_speed", 0.0)).filter(|v| *v > 0.0).unwrap_or(d.max_volumetric_speed),
        fan_percent: n("fan_max_speed", 100.0).min(100.0) as u32,
        fan_min: n("fan_min_speed", 20.0).min(100.0) as u32,
        fan_layer_time: n("fan_cooling_layer_time", 60.0),
        no_fan_layers: n("close_fan_the_first_x_layers", 1.0) as u32,
        full_fan_layer: full,
        bridge_fan_percent: n("overhang_fan_speed", 100.0).min(100.0) as u32,
        interface_fan: n("support_material_interface_fan_speed", -1.0) as i32,
        auxiliary_fan: if p.auxiliary_fan { n("additional_cooling_fan_speed", 0.0).min(100.0) as u32 } else { 0 },
        min_layer_time: if flag(m, "slow_down_for_layer_cooling").unwrap_or(true) { n("slow_down_layer_time", 5.0) } else { 0.0 },
        min_speed: n("slow_down_min_speed", 10.0).max(1.0),
        pressure_advance: if flag(m, "enable_pressure_advance").unwrap_or(false) { n("pressure_advance", 0.0) } else { 0.0 },
        retraction_length: n("filament_retraction_length", -1.0),
        retraction_speed: n("filament_retraction_speed", -1.0),
        z_hop: hop,
        shrink_xy: n("filament_shrink", 100.0),
        shrink_z: n("filament_shrinkage_compensation_z", 100.0),
        cost: n("filament_cost", 0.0),
        start_gcode: t("filament_start_gcode"),
        end_gcode: t("filament_end_gcode"),
        extra: extra(m, names),
    }
}

fn process(m: &Map, p: &Printer) -> Result<Process> {
    let d = Process::default();
    let nozzle = p.nozzle_diameter;
    let mut m = m.clone();
    let set = |m: &mut Map, k: &str, v: Option<f64>| {
        if let Some(v) = v {
            m.insert(k.into(), Json::String(((v * 1e4).round() / 1e4).to_string()));
        }
    };
    // Los anchos y velocidades relativos se convierten en medidas.
    for k in ["line_width", "outer_wall_line_width", "inner_wall_line_width", "sparse_infill_line_width", "internal_solid_infill_line_width", "top_surface_line_width", "support_line_width", "initial_layer_line_width"] {
        let v = relative(&m, k, nozzle).map(|v| if v > 0.0 { v.clamp(nozzle * 0.75, nozzle * 3.0) } else if k == "line_width" { nozzle * 1.125 } else { 0.0 });
        set(&mut m, k, v);
    }
    let outer = number(&m, "outer_wall_speed").unwrap_or(d.outer_wall_speed);
    let bridge = number(&m, "bridge_speed").unwrap_or(d.bridge_speed);
    for (k, base) in [
        ("internal_bridge_speed", bridge), ("overhang_1_4_speed", outer), ("overhang_2_4_speed", outer), ("overhang_3_4_speed", outer), ("overhang_4_4_speed", outer),
        ("internal_solid_infill_speed", number(&m, "sparse_infill_speed").unwrap_or(d.infill_speed)), ("top_surface_speed", number(&m, "internal_solid_infill_speed").unwrap_or(d.solid_speed)),
    ] {
        let v = relative(&m, k, base);
        set(&mut m, k, v);
    }
    let accel = number(&m, "default_acceleration").unwrap_or(0.0);
    let outer_accel = relative(&m, "outer_wall_acceleration", accel).filter(|a| *a > 0.0).unwrap_or(accel);
    for (k, base) in [("bridge_acceleration", outer_accel), ("sparse_infill_acceleration", accel), ("top_surface_acceleration", accel), ("inner_wall_acceleration", accel), ("outer_wall_acceleration", accel), ("initial_layer_acceleration", accel)] {
        let v = relative(&m, k, base).filter(|v| *v > 0.0).or((accel > 0.0).then_some(base));
        set(&mut m, k, v);
    }
    if text(&m, "brim_type") == Some("no_brim") || text(&m, "brim_type") == Some("auto_brim") {
        // El formato decide el borde automático pieza a pieza; aquí se deja en manos de la persona.
        set(&mut m, "brim_width", Some(0.0));
    }
    // Negativo es «automático».
    let brim = number(&m, "prime_tower_brim_width").map(|v| if v < 0.0 { 3.0 } else { v });
    set(&mut m, "prime_tower_brim_width", brim);
    let pairs: Vec<(String, String)> = m.iter().filter_map(|(k, _)| Some((k.clone(), text(&m, k)?.to_string()))).collect();
    let mut q = d.with(&threemf::from_meta(&pairs, Scope::Plate, &mut 0))?;
    let n = |k: &str, d: f64| number(&m, k).unwrap_or(d);
    q.name = text(&m, "name").unwrap_or("Sin nombre").into();
    q.compatible = vec![p.base.clone()];
    q.first_layer_height = n("initial_layer_print_height", q.first_layer_height);
    q.skirt_loops = n("skirt_loops", 0.0) as u32;
    q.travel_speed = n("travel_speed", q.travel_speed);
    q.travel_acceleration = n("travel_acceleration", accel);
    q.overhang_speeds = ["overhang_1_4_speed", "overhang_2_4_speed", "overhang_3_4_speed", "overhang_4_4_speed"].map(|k| n(k, 0.0));
    q.concentric_surfaces = text(&m, "top_surface_pattern") == Some("concentric");
    // El formato da la separación entre líneas; aquí es una densidad.
    let gap = n("support_base_pattern_spacing", 2.5);
    let w = if q.support_line_width > 0.0 { q.support_line_width } else { q.line_width };
    q.support_density = (100.0 * w / (gap + w)).round().clamp(5.0, 100.0);
    q.support_interface_density = (100.0 * w / (n("support_interface_spacing", 0.0) + w)).round().clamp(10.0, 100.0);
    let tip = q.tree_tip_diameter.max(nozzle);
    q.tree_tip_diameter = tip;
    q.tree_branch_diameter = q.tree_branch_diameter.max(tip);
    Ok(q)
}

/// Un perfil suelto. `find` localiza el perfil del que hereda.
pub fn convert(own: Map, find: &dyn Fn(Kind, &str) -> Option<Map>, base: &Printer) -> Result<(Library, Vec<String>)> {
    let name = text(&own, "name").or(text(&own, "printer_settings_id")).unwrap_or("Importado").to_string();
    let kind = match text(&own, "type") {
        Some("machine") => Kind::Machine,
        Some("filament") => Kind::Filament,
        Some("process") => Kind::Process,
        // Los perfiles exportados no siempre llevan el tipo.
        _ if own.contains_key("printer_settings_id") || own.contains_key("printable_area") => Kind::Machine,
        _ if own.contains_key("filament_settings_id") || own.contains_key("filament_type") => Kind::Filament,
        _ if own.contains_key("print_settings_id") || own.contains_key("layer_height") => Kind::Process,
        _ => return Err(format!("«{name}» no es un perfil de impresora, filamento ni proceso.")),
    };
    let mut warnings = Vec::new();
    let mut chain = vec![own];
    if let Some(parent) = text(&chain[0], "inherits").map(String::from) {
        match find(kind, &parent) {
            Some(m) => chain.push(m),
            None => warnings.push(format!("«{name}» parte de «{parent}», que no está en este ordenador: lo que no indica se ha dejado con los valores habituales.")),
        }
    }
    let mut m = merge(chain);
    m.insert("name".into(), Json::String(name));
    let names = used_names([&m].into_iter());
    let mut lib = Library { printers: vec![], filaments: vec![], processes: vec![] };
    let compatible = list(&m, "compatible_printers");
    match kind {
        Kind::Machine => {
            let mut p = printer(&m, "", &names, &mut warnings)?;
            if let Some(parent) = text(&m, "inherits") {
                p.base = parent.into();
            }
            lib.printers.push(p);
        }
        Kind::Filament => lib.filaments.push(Filament { compatible, ..filament(&m, base, &names) }),
        Kind::Process => lib.processes.push(Process { compatible, ..process(&m, base)? }),
    }
    for f in &lib.filaments {
        check(base, f, &Process::default())?;
    }
    for q in &lib.processes {
        let own = Printer { nozzle_diameter: q.line_width / 1.1, ..base.clone() };
        check(base, &Filament::default(), q).or_else(|_| check(&own, &Filament::default(), q))?;
    }
    Ok((lib, warnings))
}

/// Busca un perfil por nombre en todos los fabricantes de una carpeta.
pub fn find(dir: &Path, kind: Kind, name: &str) -> Option<Map> {
    let mark = format!("\"{name}\"");
    let mut all = vendors(dir);
    all.push(SHARED.into());
    let hit = all.into_par_iter().find_any(|v| {
        std::fs::read_to_string(dir.join(format!("{v}.json"))).is_ok_and(|t| t.contains(&mark))
    })?;
    let owner = if hit == SHARED { vendors(dir).into_iter().next()? } else { hit };
    Vendor::open(dir, &owner).ok()?.resolve(kind, name).ok()
}

/// Archivo propio de perfiles.
#[derive(Serialize, serde::Deserialize)]
struct Export {
    lqtac_profiles: u32,
    library: Library,
}

pub fn export(library: &Library) -> Result<String> {
    serde_json::to_string_pretty(&Export { lqtac_profiles: 1, library: library.clone() }).map_err(|e| e.to_string())
}

/// Lee perfiles propios, un JSON suelto o un paquete (`.orca_printer`, `.orca_filament`, `.bbscfg`, `.zip`).
pub fn read(name: &str, data: &[u8], dirs: &[PathBuf], base: &Printer) -> Result<(Library, Vec<String>)> {
    let find = |k: Kind, n: &str| dirs.iter().find_map(|d| find(d, k, n));
    let mut out = Library { printers: vec![], filaments: vec![], processes: vec![] };
    let mut warnings = Vec::new();
    let one = |out: &mut Library, warnings: &mut Vec<String>, data: &[u8]| -> Result<()> {
        let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
        let m: Map = serde_json::from_slice(data).map_err(|_| format!("«{name}» no es un archivo de perfiles."))?;
        let (lib, w) = if m.contains_key("lqtac_profiles") {
            let e: Export = serde_json::from_value(Json::Object(m)).map_err(|e| format!("«{name}» tiene un perfil no válido: {e}"))?;
            for p in &e.library.printers {
                check(p, &Filament::default(), &Process::default())?;
            }
            for f in &e.library.filaments {
                check(base, f, &Process::default())?;
            }
            (e.library, vec![])
        } else {
            convert(m, &find, out.printers.first().unwrap_or(base))?
        };
        out.merge(lib);
        warnings.extend(w);
        Ok(())
    };
    if data.starts_with(b"PK") {
        let zip = threemf::entries(data, |n| n.to_lowercase().ends_with(".json") && !n.ends_with("bundle_structure.json"))?;
        // Primero las impresoras: los demás se convierten para ellas.
        let mut files: Vec<_> = zip.into_iter().collect();
        files.sort_by_key(|f| (!f.0.contains("printer") && !f.0.contains("machine"), f.0.clone()));
        for (n, d) in files {
            if let Err(e) = one(&mut out, &mut warnings, &d) {
                warnings.push(format!("{n}: {e}"));
            }
        }
    } else {
        one(&mut out, &mut warnings, data)?;
    }
    if out.printers.is_empty() && out.filaments.is_empty() && out.processes.is_empty() {
        return Err(warnings.first().cloned().unwrap_or_else(|| format!("«{name}» no contiene perfiles.")));
    }
    Ok((out, warnings))
}

/// Diferencias entre dos perfiles: clave, valor del primero y del segundo.
pub fn compare(a: &Json, b: &Json) -> BTreeMap<String, (Json, Json)> {
    let empty = Map::new();
    let (a, b) = (a.as_object().unwrap_or(&empty), b.as_object().unwrap_or(&empty));
    a.keys().chain(b.keys()).filter(|k| !matches!(k.as_str(), "name" | "compatible" | "extra" | "base")).filter(|k| a.get(*k) != b.get(*k))
        .map(|k| (k.clone(), (a.get(k).cloned().unwrap_or_default(), b.get(k).cloned().unwrap_or_default()))).collect()
}
