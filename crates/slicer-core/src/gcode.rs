//! Generación de G-code (extrusión relativa) con estimación de tiempo y material.

use crate::{
    profile::{EventKind, Filament, Flavor, Hop, Printer, Process, Settings},
    slice::{Role, Sliced, ToolPath},
    template::{self, Value, Vars},
    Result,
};
use glam::DVec2;
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap},
    f64::consts::PI,
    fmt::Write,
};

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    pub layers: usize,
    /// Aproximado: aceleración uniforme y sin calentamiento.
    pub time_s: f64,
    pub filament_mm: f64,
    pub filament_g: f64,
    pub volume_mm3: f64,
    pub by_role_mm3: BTreeMap<String, f64>,
    /// Gramos de cada filamento, purga incluida.
    pub by_filament_g: BTreeMap<u8, f64>,
    pub changes: usize,
    /// Gramos en la torre de purga.
    pub purged_g: f64,
    /// Material y horas de máquina, en la moneda de los perfiles.
    pub cost: f64,
}

/// Sección de un cordón: rectángulo con los lados redondeados.
pub fn bead_area(width: f64, height: f64) -> f64 {
    (width - height) * height + PI * height * height / 4.0
}

/// Tiempo de un tramo que empieza a `v0` y acaba a `v1`, sin pasar de `v`.
fn move_time(len: f64, v: f64, v0: f64, v1: f64, a: f64) -> f64 {
    let ends = (v0 * v0 + v1 * v1) / 2.0;
    let top = (ends + a * len).sqrt().min(v).max(v0).max(v1);
    (2.0 * top - v0 - v1) / a + (len - (top * top - ends) / a).max(0.0) / top
}

/// Tiempo de una trayectoria: en cada vértice se frena según el ángulo, así que una curva de
/// tramos cortos se recorre casi a velocidad constante.
pub fn path_time(pts: &[DVec2], v: f64, a: f64, jerk: f64) -> f64 {
    let steps: Vec<DVec2> = pts.windows(2).map(|w| w[1] - w[0]).filter(|d| d.length() > 1e-4).collect();
    if steps.is_empty() {
        return 0.0;
    }
    let edge = jerk.min(v);
    let mut speed = vec![edge; steps.len() + 1];
    for i in 1..steps.len() {
        let turn = (steps[i].normalize() - steps[i - 1].normalize()).length();
        speed[i] = if turn * v <= jerk { v } else { jerk / turn };
    }
    // Cada vértice debe poder alcanzarse, acelerando y frenando, desde sus vecinos.
    for i in 1..speed.len() {
        speed[i] = speed[i].min((speed[i - 1].powi(2) + 2.0 * a * steps[i - 1].length()).sqrt());
    }
    for i in (0..steps.len()).rev() {
        speed[i] = speed[i].min((speed[i + 1].powi(2) + 2.0 * a * steps[i].length()).sqrt());
    }
    steps.iter().enumerate().map(|(i, d)| move_time(d.length(), v, speed[i], speed[i + 1], a)).sum()
}

/// Primera y última esquina de lo que se imprime en la primera capa.
type Area = (DVec2, DVec2);

/// Valores de las plantillas. Los nombres son los habituales en los perfiles de fabricantes.
fn variable(name: &str, s: &Settings, tool: u8, area: Area, sliced: &Sliced) -> Option<Value> {
    let (p, q) = (&s.printer, &s.process);
    let n = 1 + s.more_filaments.len().max(s.colors.len().saturating_sub(1)) as u8;
    let each = |f: &dyn Fn(&Filament) -> Value| Value::List((1..=n).map(|i| f(s.fil(i))).collect());
    let bed_first = |f: &Filament| if f.bed_temp_first > 0 { f.bed_temp_first } else { f.bed_temp } as f64;
    let list = |a: DVec2| Value::from(vec![a.x + p.origin_x, a.y + p.origin_y]);
    let f = s.fil(tool);
    let used = |t: u8| sliced.layers.iter().flat_map(|l| &l.paths).any(|p| p.tool.max(1) == t);
    let first = sliced.layers.iter().flat_map(|l| &l.paths).map(|p| p.tool.max(1)).next().unwrap_or(1) as f64 - 1.0;
    let top = sliced.layers.last().map_or(0.0, |l| l.z);
    Some(match name {
        // Nombres propios, más cortos.
        "tool" => (tool.max(1) as f64 - 1.0).into(),
        "bed_temp" => bed_first(f).into(),
        "bed_x" => p.bed_x.into(),
        "bed_y" => p.bed_y.into(),
        "max_z" | "printable_height" | "max_print_height" => p.max_z.into(),
        "nozzle_temp" => (f.nozzle_temp_first as f64).into(),
        "nozzle_temperature" | "temperature" => each(&|f| (f.nozzle_temp as f64).into()),
        "nozzle_temperature_initial_layer" | "first_layer_temperature" => each(&|f| (f.nozzle_temp_first as f64).into()),
        "bed_temperature" | "hot_plate_temp" | "textured_plate_temp" | "cool_plate_temp" | "eng_plate_temp" => each(&|f| (f.bed_temp as f64).into()),
        "bed_temperature_initial_layer" | "first_layer_bed_temperature" | "hot_plate_temp_initial_layer" | "textured_plate_temp_initial_layer" => each(&|f| bed_first(f).into()),
        "bed_temperature_initial_layer_single" | "bed_temperature_initial_layer_vector" => (1..=n).map(|i| bed_first(s.fil(i))).fold(0.0, f64::max).into(),
        "chamber_temperature" => each(&|f| (f.chamber_temp as f64).into()),
        "overall_chamber_temperature" => (1..=n).map(|i| s.fil(i).chamber_temp as f64).fold(0.0, f64::max).into(),
        "filament_type" => each(&|f| f.material.as_str().into()),
        "filament_preset" | "filament_settings_id" => each(&|f| f.name.as_str().into()),
        "filament_vendor" => each(&|f| f.vendor.as_str().into()),
        "filament_diameter" => each(&|f| f.diameter.into()),
        "filament_density" => each(&|f| f.density.into()),
        "filament_flow_ratio" => each(&|f| f.flow_ratio.into()),
        "filament_max_volumetric_speed" | "flush_volumetric_speeds" => each(&|f| f.max_volumetric_speed.into()),
        "flush_temperatures" => each(&|f| (f.nozzle_temp as f64).into()),
        "fan_max_speed" => each(&|f| (f.fan_percent as f64).into()),
        "fan_min_speed" => each(&|f| (f.fan_min as f64).into()),
        "additional_cooling_fan_speed" => each(&|f| (f.auxiliary_fan as f64).into()),
        "filament_colour" | "extruder_colour" => Value::List(s.colors.iter().map(|c| c.as_str().into()).collect()),
        "filament_extruder_id" | "filament_map" => (0.0).into(),
        "num_extruders" => (n as f64).into(),
        "nozzle_diameter" | "nozzle_diameter_at_nozzle_id" => vec![p.nozzle_diameter].into(),
        "printer_model" => p.model.as_str().into(),
        "printer_preset" | "printer_settings_id" => p.name.as_str().into(),
        "print_preset" | "print_settings_id" => q.name.as_str().into(),
        "printer_notes" | "filament_notes" | "notes" | "input_filename_base" | "plate_name" | "timelapse_type" if !p.extra.contains_key(name) => if name == "timelapse_type" { (0.0).into() } else { "".into() },
        "curr_bed_type" if !p.extra.contains_key(name) => "Textured PEI Plate".into(),
        "print_sequence" => "by layer".into(),
        "spiral_mode" | "spiral_vase" | "scan_first_layer" | "z_offset" | "zhop" | "multicolor_method" | "e_retracted" | "e_position" | "extruded_volume" | "extruded_weight" | "has_timelapse_safe_pos"
        | "has_single_extruder_multi_material_priming" | "long_retractions_when_cut" | "retraction_distances_when_cut" | "long_retraction_when_cut" | "long_retraction_when_ec" | "long_retractions_when_ec" | "retraction_distance_when_cut" | "retraction_distance_when_ec" | "retraction_distances_when_ec" => (0.0).into(),
        "position" => vec![0.0, 0.0, 0.0].into(),
        "retraction_length" | "retract_length" => each(&|f| if f.retraction_length < 0.0 { p.retraction_length } else { f.retraction_length }.into()),
        "retract_length_toolchange" | "new_retract_length" | "new_retract_length_toolchange" | "old_retract_length_toolchange" => p.change_retraction.into(),
        "retraction_speed" => p.retraction_speed.into(),
        "retract_restart_extra" => p.retract_extra.into(),
        "default_acceleration" | "machine_max_acceleration_extruding" | "machine_max_acceleration_travel" => p.acceleration.into(),
        "machine_max_acceleration_retracting" => (if p.max_acceleration[2] > 0.0 { p.max_acceleration[2] } else { p.acceleration }).into(),
        "print_bed_min" | "bed_min" => list(DVec2::ZERO),
        "print_bed_max" | "bed_max" => list(DVec2::new(p.bed_x, p.bed_y)),
        "print_bed_size" => vec![p.bed_x, p.bed_y].into(),
        "first_layer_print_min" => list(area.0),
        "first_layer_print_max" => list(area.1),
        "first_layer_print_size" => vec![area.1.x - area.0.x, area.1.y - area.0.y].into(),
        "first_layer_center_no_wipe_tower" | "first_layer_center" => list((area.0 + area.1) / 2.0),
        "first_layer_height" | "initial_layer_print_height" | "initial_layer_height" => q.first_layer_height.into(),
        "travel_speed" => q.travel_speed.into(),
        "travel_acceleration" => (if q.travel_acceleration > 0.0 { q.travel_acceleration } else { p.acceleration }).into(),
        "has_tpu_in_first_layer" => {
            let tpu = sliced.layers.first().is_some_and(|l| l.paths.iter().any(|x| s.fil(x.tool).material == "TPU"));
            (tpu as u8 as f64).into()
        }
        "travel_speed_z" => p.max_speed[1].into(),
        "outer_wall_volumetric_speed" => {
            let w = if q.outer_wall_line_width > 0.0 { q.outer_wall_line_width } else { q.line_width };
            (q.outer_wall_speed * bead_area(w, q.layer_height)).into()
        },
        "total_layer_count" => (sliced.layers.len() as f64).into(),
        "max_print_z" => top.into(),
        "total_toolchanges" => (sliced.layers.iter().flat_map(|l| &l.paths).map(|p| p.tool.max(1)).collect::<Vec<_>>().windows(2).filter(|w| w[0] != w[1]).count() as f64).into(),
        "initial_tool" | "initial_extruder" | "initial_no_support_extruder" | "initial_no_support_filament_id" | "initial_filament_id" | "first_non_support_filaments" | "first_filaments" => first.into(),
        "initial_nozzle_id" | "initial_no_support_hotend" | "initial_hotend" | "current_hotend" | "most_used_physical_extruder_id" | "current_physical_extruder" => (0.0).into(),
        "is_extruder_used" => Value::List((1..=n).map(|t| used(t).into()).collect()),
        "current_extruder" | "current_filament_id" => (tool.max(1) as f64 - 1.0).into(),
        "has_wipe_tower" | "enable_prime_tower" => (p.multi_material && q.prime_tower).into(),
        // El CFS-C espera sobre un punto cualquiera del borde de la torre. Aquí, siempre el centro.
        "wipe_tower_outer_wall_x" | "wipe_tower_outer_wall_y" => {
            let body = sliced.layers.iter().skip(1).flat_map(|l| &l.paths).filter(|p| p.role == Role::PrimeTower).flat_map(|p| &p.pts);
            let (x, y) = body.fold((f64::MIN, f64::MAX), |a, v| (a.0.max(v.x), a.1.min(v.y)));
            if x == f64::MIN {
                return None;
            }
            (if name.ends_with('x') { x + p.origin_x } else { y + p.origin_y }).into()
        }
        "wipe_tower_random_num" => (0.5).into(),
        "during_print_exhaust_fan_speed_num" => each(&|f| {
            let v = f.extra.get("during_print_exhaust_fan_speed").map(|v| v.get(0).unwrap_or(v));
            let v = v.and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok())).unwrap_or(60.0);
            (v * 2.55).floor().into()
        }),
        "wipe_tower_x" => q.prime_tower_x.into(),
        "wipe_tower_y" => q.prime_tower_y.into(),
        "layer_num" | "toolchange_count" => (0.0).into(),
        "layer_z" | "max_layer_z" => q.first_layer_height.into(),
        _ => {
            let own = |m: &crate::profile::Overrides| m.get(name).map(|v| match v {
                serde_json::Value::Array(l) => Value::List(l.iter().map(|x| Value::from_text(x.as_str().unwrap_or(&x.to_string()))).collect()),
                serde_json::Value::String(t) => Value::from_text(t),
                v => Value::from_text(&v.to_string()),
            });
            return own(&f.extra).or_else(|| own(&p.extra)).or_else(|| crate::threemf::meta_value(q, name)).or_else(|| usual(name, s, area));
        }
    })
}

/// Valores habituales de lo que un perfil usa sin definir.
fn usual(name: &str, s: &Settings, area: Area) -> Option<Value> {
    let p = &s.printer;
    // Malla de nivelado solo bajo la pieza, con 5 mm de margen.
    let edge = |v: DVec2| (v + DVec2::new(p.origin_x, p.origin_y)).round();
    let margin = DVec2::splat(5.0);
    let (lo, hi) = ((area.0 - margin).max(DVec2::ZERO), (area.1 + margin).min(DVec2::new(p.bed_x, p.bed_y)));
    let count = ((hi - lo) / 50.0).ceil().max(DVec2::splat(3.0));
    Some(match name {
        "adaptive_bed_mesh_min" => vec![edge(lo).x, edge(lo).y].into(),
        "adaptive_bed_mesh_max" => vec![edge(hi).x, edge(hi).y].into(),
        "bed_mesh_probe_count" => vec![count.x, count.y].into(),
        "bed_mesh_algo" => if count.x.min(count.y) < 4.0 { "lagrange" } else { "bicubic" }.into(),
        "enable_pressure_advance" => (s.filament.pressure_advance > 0.0).into(),
        "pressure_advance" => s.filament.pressure_advance.into(),
        "min_vitrification_temperature" => (60.0).into(),
        "hold_chamber_temp_for_flat_print" | "is_all_bbl_filament" | "support_air_filtration" | "activate_air_filtration" | "activate_chamber_temp_control" | "use_firmware_retraction" => false.into(),
        "output_filename_format" | "filename_format" => "".into(),
        "extruded_weight_total" | "extruded_volume_total" | "total_weight" | "total_cost" => (0.0).into(),
        "complete_print_exhaust_fan_speed" => (0.0).into(),
        "during_print_exhaust_fan_speed" => (60.0).into(),
        "activate_air_filtration_on_completion" => true.into(),
        _ => return None,
    })
}

/// Estado de la impresora mientras se escribe el archivo.
struct Writer<'a> {
    s: &'a Settings,
    sliced: &'a Sliced,
    out: String,
    st: Stats,
    area: Area,
    globals: HashMap<String, Value>,
    tool: u8,
    layer: usize,
    z: f64,
    pos: Option<DVec2>,
    /// La boquilla no está a la altura de la capa.
    lifted: bool,
    retracted: bool,
    accel: f64,
    fan: Option<u32>,
    aux: u32,
    temp: u32,
    /// Lo último impreso, para limpiar la boquilla encima.
    last: Vec<DVec2>,
}

macro_rules! line { ($w:expr, $($a:tt)*) => { let _ = writeln!($w.out, $($a)*); } }

impl<'a> Writer<'a> {
    fn fil(&self) -> &'a Filament {
        self.s.fil(self.tool)
    }

    fn p(&self) -> &'a Printer {
        &self.s.printer
    }

    fn x(&self, v: DVec2) -> DVec2 {
        v + DVec2::new(self.p().origin_x, self.p().origin_y)
    }

    fn z_speed(&self) -> f64 {
        let max = self.p().max_speed[1];
        self.s.process.travel_speed.min(if max > 0.0 { max } else { 20.0 })
    }

    /// Escribe una plantilla con las variables generales y las de este momento.
    fn template(&mut self, what: &str, text: &str, now: &[(&str, Value)]) -> Result<()> {
        if text.trim().is_empty() {
            return Ok(());
        }
        let (s, area, sliced, tool) = (self.s, self.area, self.sliced, self.tool);
        let lookup = |n: &str| now.iter().find(|v| v.0 == n).map(|v| v.1.clone()).or_else(|| variable(n, s, tool, area, sliced));
        let done = template::expand(text, &mut Vars { lookup: &lookup, tool: tool.max(1) as usize - 1, globals: &mut self.globals }).map_err(|e| format!("El G-code {what} tiene un error: {e}."))?;
        let done = done.replace("\r\n", "\n");
        line!(self, "{}", done.trim_end());
        Ok(())
    }

    fn layer_vars(&self) -> Vec<(&'static str, Value)> {
        vec![("layer_num", (self.layer as f64).into()), ("layer_z", ((self.z * 1e4).round() / 1e4).into()), ("max_layer_z", ((self.z * 1e4).round() / 1e4).into())]
    }

    fn retraction(&self) -> (f64, f64, f64) {
        let (p, f) = (self.p(), self.fil());
        let own = |v: f64, d: f64| if v < 0.0 { d } else { v };
        let speed = own(f.retraction_speed, p.retraction_speed);
        let back = if p.deretraction_speed > 0.0 && f.retraction_speed < 0.0 { p.deretraction_speed } else { speed };
        let tune = self.s.test.as_ref().map(|t| t.at(self.z)).unwrap_or_default();
        let (speed, back) = tune.retraction_speed.map_or((speed, back), |v| (v, v));
        (tune.retraction.unwrap_or(own(f.retraction_length, p.retraction_length)), speed.max(1.0), back.max(1.0))
    }

    fn retract(&mut self) {
        let (len, speed, _) = self.retraction();
        if len <= 0.0 || self.retracted {
            return;
        }
        self.retracted = true;
        let p = self.p();
        self.st.time_s += len / speed;
        if p.firmware_retraction {
            line!(self, "G10");
            return;
        }
        let mut left = len;
        if p.wipe && p.wipe_distance > 0.0 && self.last.len() > 1 {
            let before = len * p.retract_before_wipe / 100.0;
            if before > 0.0 {
                line!(self, "G1 E-{before:.4} F{:.0}", speed * 60.0);
                left -= before;
            }
            // Un contorno cerrado se repasa hacia delante; una línea abierta, hacia atrás.
            let closed = self.last[0].distance(self.last[self.last.len() - 1]) < 1e-3;
            if !closed {
                self.last.reverse();
            }
            let mut way = Vec::new();
            let mut rest = p.wipe_distance;
            for w in self.last.windows(2) {
                let d = w[0].distance(w[1]);
                if d < 1e-6 {
                    continue;
                }
                let t = (rest / d).min(1.0);
                way.push((w[0].lerp(w[1], t), d * t));
                rest -= d;
                if rest <= 0.0 {
                    break;
                }
            }
            let total: f64 = way.iter().map(|w| w.1).sum();
            if total > 0.05 {
                let v = (self.s.process.travel_speed * 0.8).min(if left > 0.0 { total * speed / left } else { f64::MAX }).max(5.0);
                line!(self, ";WIPE_START\nG1 F{:.0}", v * 60.0);
                for (q, d) in way {
                    let c = self.x(q);
                    line!(self, "G1 X{:.3} Y{:.3} E-{:.5}", c.x, c.y, left * d / total);
                    self.pos = Some(q);
                }
                line!(self, ";WIPE_END");
                self.st.time_s += total / v;
                left = 0.0;
            }
            self.last.clear();
        }
        if left > 1e-6 {
            line!(self, "G1 E-{left:.4} F{:.0}", speed * 60.0);
        }
    }

    fn unretract(&mut self) {
        if !self.retracted {
            return;
        }
        self.retracted = false;
        let (len, _, back) = self.retraction();
        self.st.time_s += len / back;
        if self.p().firmware_retraction {
            line!(self, "G11");
        } else {
            line!(self, "G1 E{:.4} F{:.0}", (len + self.p().retract_extra).max(0.0), back * 60.0);
        }
    }

    fn set_accel(&mut self, a: f64) {
        let max = self.p().max_acceleration[0];
        let a = if max > 0.0 { a.min(max) } else { a };
        if self.accel != a {
            line!(self, "M204 S{a:.0}");
            self.accel = a;
        }
    }

    fn set_fan(&mut self, percent: u32) {
        if self.fan != Some(percent) {
            line!(self, "M106 S{}", percent.min(100) * 255 / 100);
            self.fan = Some(percent);
        }
    }

    fn set_temp(&mut self, t: u32, wait: bool) {
        if self.temp != t || wait {
            line!(self, "{} S{t}", if wait { "M109" } else { "M104" });
            self.temp = t;
        }
    }

    fn set_advance(&mut self, k: f64) {
        match self.p().flavor {
            Flavor::Marlin => { line!(self, "M900 K{k:.4}"); }
            Flavor::Klipper => { line!(self, "SET_PRESSURE_ADVANCE ADVANCE={k:.4}"); }
            Flavor::Reprap => { line!(self, "M572 D{} S{k:.4}", if self.p().single_nozzle { 0 } else { self.tool.max(1) - 1 }); }
        }
    }

    /// Lleva la boquilla al principio del siguiente trazo.
    fn travel(&mut self, to: DVec2, accel: f64) {
        let dist = self.pos.map_or(f64::MAX, |c| c.distance(to));
        if dist <= 1e-3 && !self.lifted {
            return;
        }
        self.set_accel(accel);
        let (p, v) = (self.p(), self.s.process.travel_speed);
        let max = p.max_speed[0];
        let v = if max > 0.0 { v.min(max) } else { v };
        let known = self.pos.is_some();
        let long = known && dist > p.min_travel.max(1e-3);
        if long || (known && self.lifted && p.retract_on_layer_change) {
            self.retract();
        }
        let hop = if long || !known { if self.fil().z_hop < 0.0 { p.z_hop } else { self.fil().z_hop } } else { 0.0 };
        let (zf, c) = (self.z_speed() * 60.0, self.x(to));
        let from = self.pos.unwrap_or(to);
        let top = self.z + hop;
        // Subida gradual: 3° de pendiente.
        let ramp = hop / 3f64.to_radians().tan();
        if hop > 0.0 && long && p.hop_type == Hop::Slope && from.distance(to) > ramp {
            let m = self.x(from.lerp(to, ramp / from.distance(to)));
            line!(self, "G1 X{:.3} Y{:.3} Z{top:.3} F{:.0}", m.x, m.y, v * 60.0);
        } else if hop > 0.0 && long && p.hop_type == Hop::Spiral {
            let r = hop / (2.0 * PI * 3f64.to_radians().atan());
            let d = (to - from).normalize_or(DVec2::X).perp() * r;
            line!(self, "G17\nG2 Z{top:.3} I{:.3} J{:.3} P1 F{:.0}", d.x, d.y, v * 60.0);
        } else if !known || hop > 0.0 || self.lifted {
            line!(self, "G1 Z{top:.3} F{zf:.0}");
        }
        line!(self, "G1 X{:.3} Y{:.3} F{:.0}", c.x, c.y, v * 60.0);
        if hop > 0.0 {
            line!(self, "G1 Z{:.3} F{zf:.0}", self.z);
        }
        self.lifted = false;
        self.unretract();
        if known {
            self.st.time_s += move_time(from.distance(to), v, 0.0, 0.0, accel);
        }
        self.pos = Some(to);
    }

    /// Cambia de filamento con la plantilla de la impresora.
    fn change(&mut self, next: u8) -> Result<()> {
        let p = self.p();
        let (old, new) = (self.fil(), self.s.fil(next));
        let first = self.layer == 0;
        let temp = |f: &Filament| if first { f.nozzle_temp_first } else { f.nozzle_temp };
        let (t0, t1) = (temp(old), temp(new));
        line!(self, ";FILAMENT_CHANGE {next}");
        let now = self.layer_vars();
        self.template("final del filamento", &old.end_gcode, &now)?;
        let pull = if p.change_retraction > 0.0 { p.change_retraction } else { self.retraction().0 };
        let speed = p.retraction_speed.max(1.0) * 60.0;
        if pull > 0.0 && !self.retracted {
            line!(self, "G1 E-{pull:.4} F{speed:.0}");
        }
        line!(self, "G1 Z{:.3} F{:.0}", self.z + p.z_hop.max(0.4), self.z_speed() * 60.0);
        let fil_area = PI * new.diameter * new.diameter / 4.0;
        let volume = self.s.flush_volume(self.tool, next);
        // La purga se reparte en un máximo de cuatro tandas.
        let count = ((volume / 135.0).round() as usize).clamp(1, 4);
        let feed = |f: &Filament| 60.0 * f.max_volumetric_speed / (PI * f.diameter * f.diameter / 4.0);
        let at = self.pos.unwrap_or_default();
        let c = self.x(at);
        let mut vars = now;
        vars.extend([
            ("next_tool", (next as f64 - 1.0).into()), ("prev_tool", (self.tool as f64 - 1.0).into()), ("next_extruder", (next as f64 - 1.0).into()), ("previous_extruder", (self.tool as f64 - 1.0).into()),
            ("next_filament_id", (next as f64 - 1.0).into()), ("previous_filament_id", (self.tool as f64 - 1.0).into()), ("nozzle_temp", (t1 as f64).into()), ("z", self.z.into()),
            ("flush_mm", ((volume / fil_area * 100.0).round() / 100.0).into()), ("flush_length", ((volume / fil_area * 100.0).round() / 100.0).into()),
            ("toolchange_z", self.z.into()), ("toolchange_count", (self.st.changes as f64 + 1.0).into()), ("x_after_toolchange", c.x.into()), ("y_after_toolchange", c.y.into()), ("z_after_toolchange", self.z.into()),
            ("old_filament_temp", (t0 as f64).into()), ("new_filament_temp", (t1 as f64).into()), ("old_filament_e_feedrate", feed(old).round().into()), ("new_filament_e_feedrate", feed(new).round().into()),
            ("relative_e_axis", true.into()), ("first_flush_volume", 0.0.into()), ("second_flush_volume", 0.0.into()), ("wipe_avoid_perimeter", false.into()), ("wipe_avoid_pos_x", 0.0.into()),
        ]);
        const FLUSH: [&str; 6] = ["flush_length_1", "flush_length_2", "flush_length_3", "flush_length_4", "flush_length_5", "flush_length_6"];
        const POINTS: [&str; 6] = ["travel_point_1_x", "travel_point_1_y", "travel_point_2_x", "travel_point_2_y", "travel_point_3_x", "travel_point_3_y"];
        vars.extend(FLUSH.iter().enumerate().map(|(i, k)| (*k, (if i < count { (volume / fil_area / count as f64 * 100.0).round() / 100.0 } else { 0.0 }).into())));
        vars.extend(POINTS.iter().enumerate().map(|(i, k)| (*k, (if i % 2 == 0 { c.x } else { c.y }).into())));
        let before = self.out.len();
        self.template("de cambio de filamento", if p.change_gcode.trim().is_empty() { "T{next_tool}" } else { &p.change_gcode }, &vars)?;
        // Las plantillas de los fabricantes no siempre eligen la herramienta: lo hace el programa.
        if !has_tool(&self.out[before..], next - 1) {
            line!(self, "T{}", next - 1);
        }
        self.tool = next;
        if !self.out[before..].contains(&format!("S{t1}")) && (t0 != t1 || !p.single_nozzle) {
            self.set_temp(t1, true);
        }
        self.temp = t1;
        let now = self.layer_vars();
        self.template("inicial del filamento", &new.start_gcode, &now)?;
        if new.pressure_advance > 0.0 {
            self.set_advance(new.pressure_advance);
        }
        line!(self, "G90\nM83\nG92 E0");
        if pull > 0.0 {
            line!(self, "G1 E{pull:.4} F{speed:.0}");
        }
        (self.retracted, self.lifted, self.accel, self.pos, self.fan) = (false, true, 0.0, None, None);
        self.last.clear();
        self.st.changes += 1;
        self.st.time_s += p.change_time;
        Ok(())
    }
}

/// ¿Contiene la orden `T<n>`?
fn has_tool(text: &str, n: u8) -> bool {
    text.lines().any(|l| l.trim_start().strip_prefix('T').is_some_and(|r| r.split(|c: char| !c.is_ascii_digit()).next() == Some(&n.to_string())))
}

pub fn generate(sliced: &Sliced, s: &Settings) -> Result<(String, Stats)> {
    let (pr, q) = (&s.printer, &s.process);
    let first_tool = sliced.layers.iter().flat_map(|l| &l.paths).map(|p| p.tool.max(1)).next().unwrap_or(1);
    let own = |p: &ToolPath| &sliced.processes[p.process as usize];
    let vmax = if pr.max_speed[0] > 0.0 { pr.max_speed[0] } else { f64::MAX };
    let speed_of = |q: &Process, role: Role, layer: usize| {
        let v = match role {
            Role::OuterWall => q.outer_wall_speed,
            Role::InnerWall => q.inner_wall_speed,
            Role::Sparse => q.infill_speed,
            Role::Solid | Role::Bottom => q.solid_speed,
            Role::Top => q.top_speed,
            Role::Support => q.support_speed,
            Role::SupportInterface => q.support_interface_speed,
            Role::Skirt | Role::Brim => q.first_layer_speed,
            Role::Bridge | Role::Overhang => q.bridge_speed,
            Role::InternalBridge => q.internal_bridge_speed,
            Role::GapFill => q.gap_fill_speed,
            Role::Ironing => q.ironing_speed,
            Role::PrimeTower => q.infill_speed.min(90.0),
        };
        if layer == 0 { v.min(q.first_layer_speed) } else { v }.min(vmax)
    };
    // Tramos seguidos con la misma sección y velocidad: (desde, hasta, sección, velocidad, ventilador de puente).
    let runs = |p: &ToolPath, layer: usize| {
        let q = own(p);
        let f = s.fil(p.tool);
        let tune = s.test.as_ref().map(|t| t.at(sliced.layers[layer].z)).unwrap_or_default();
        let e_max = if pr.max_speed[2] > 0.0 { pr.max_speed[2] * PI * f.diameter * f.diameter / 4.0 } else { f64::MAX };
        let mut out: Vec<(usize, usize, f64, f64, bool)> = Vec::new();
        for k in 0..p.pts.len() - 1 {
            let area = p.section(k);
            let mut v = speed_of(q, p.role, layer);
            let level = p.seg(k).overhang as usize;
            match level {
                1..=4 if q.overhang_speeds[level - 1] > 0.0 => v = v.min(q.overhang_speeds[level - 1]),
                5 => v = v.min(q.bridge_speed),
                _ => {}
            }
            // En una prueba manda la velocidad o el caudal de la prueba.
            let v = match (tune.speed, tune.flow_rate) {
                (Some(t), _) if layer > 0 && p.role == Role::OuterWall => t.min(vmax),
                (_, Some(r)) if layer > 0 => (r / area).min(vmax),
                _ => v.min(f.max_volumetric_speed.min(e_max) / area),
            };
            let cool = level >= 3 || p.role == Role::Bridge;
            match out.last_mut() {
                Some(r) if r.2 == area && r.3 == v && r.4 == cool && p.seg(r.0).width == p.seg(k).width => r.1 = k + 1,
                _ => out.push((k, k + 1, area, v, cool)),
            }
        }
        out
    };
    let amax = if pr.max_acceleration[0] > 0.0 { pr.max_acceleration[0] } else { f64::MAX };
    let accel_of = |q: &Process, role: Role, layer: usize| {
        if let Some(a) = s.test.as_ref().and_then(|t| t.at(sliced.layers[layer].z).acceleration) {
            return a.min(amax);
        }
        let a = match role {
            _ if layer == 0 && q.first_layer_acceleration > 0.0 => q.first_layer_acceleration,
            Role::OuterWall => q.outer_wall_acceleration,
            Role::InnerWall | Role::GapFill => q.inner_wall_acceleration,
            Role::Sparse | Role::Solid | Role::Bottom => q.infill_acceleration,
            Role::Top | Role::Ironing => q.top_acceleration,
            Role::Bridge | Role::InternalBridge | Role::Overhang => q.bridge_acceleration,
            _ => 0.0,
        };
        if a > 0.0 { a } else { pr.acceleration }.min(amax)
    };
    let travel_accel = if q.travel_acceleration > 0.0 { q.travel_acceleration } else { pr.acceleration }.min(amax);

    let area = sliced.layers.first().map(|l| l.paths.iter().filter(|p| p.role != Role::Skirt).flat_map(|p| &p.pts).fold((DVec2::MAX, DVec2::MIN), |a, p| (a.0.min(*p), a.1.max(*p)))).filter(|a| a.0.x <= a.1.x).unwrap_or_default();
    let mut w = Writer {
        s, sliced, area, out: String::new(), st: Stats { layers: sliced.layers.len(), ..Default::default() }, globals: HashMap::new(), tool: first_tool, layer: 0,
        z: sliced.layers.first().map_or(0.0, |l| l.z), pos: None, lifted: true, retracted: false, accel: pr.acceleration, fan: Some(0), aux: 0, temp: s.fil(first_tool).nozzle_temp_first, last: vec![],
    };

    // Principio.
    let f0 = s.fil(first_tool);
    line!(w, "M107");
    if pr.emit_limits && pr.flavor != Flavor::Klipper {
        let ([sx, sz, se], [ax, az, ae]) = (pr.max_speed, pr.max_acceleration);
        let k = if pr.flavor == Flavor::Reprap { 60.0 } else { 1.0 };
        for (code, x, z, e) in [("M201", ax, az, ae), ("M203", sx * k, sz * k, se * k)] {
            if x > 0.0 && z > 0.0 && e > 0.0 {
                line!(w, "{code} X{x:.0} Y{x:.0} Z{z:.0} E{e:.0}");
            }
        }
        if pr.flavor == Flavor::Marlin {
            line!(w, "M205 X{0:.2} Y{0:.2}", pr.jerk);
        }
    }
    if pr.chamber_control && f0.chamber_temp > 0 {
        line!(w, "M141 S{}", f0.chamber_temp);
    }
    let mark = w.out.len();
    w.template("inicial de la impresora", &pr.start_gcode, &[])?;
    // Un G-code de inicio que no calienta dejaría la impresión en frío: se añade.
    let bed = if f0.bed_temp_first > 0 { f0.bed_temp_first } else { f0.bed_temp };
    let start = w.out.split_off(mark);
    let heats = |codes: [&str; 2], t: u32| codes.iter().any(|c| start.contains(c)) || start.contains(&format!("={t}")) || start.contains(&format!("S{t}"));
    if bed > 0 && !heats(["M140", "M190"], bed) {
        line!(w, "M190 S{bed}");
    }
    if !heats(["M104", "M109"], f0.nozzle_temp_first) {
        line!(w, "M109 S{}", f0.nozzle_temp_first);
    }
    w.out.push_str(&start);
    if pr.multi_material && !has_tool(&start, first_tool - 1) {
        line!(w, "T{}", first_tool - 1);
    }
    let now = w.layer_vars();
    w.template("inicial del filamento", &f0.start_gcode, &now)?;
    line!(w, "G90\nG21\nM83");
    if f0.pressure_advance > 0.0 {
        w.set_advance(f0.pressure_advance);
    }

    let mut events = s.events.iter().filter(|e| e.z > 0.0).collect::<Vec<_>>();
    events.sort_by(|a, b| a.z.total_cmp(&b.z));
    let mut events = events.into_iter().peekable();
    let (mut advance, mut band) = (None, None);
    for (i, l) in sliced.layers.iter().enumerate() {
        w.layer = i;
        w.z = l.z;
        w.lifted = true; // fuerza a colocar Z al empezar la capa
        let now = w.layer_vars();
        line!(w, ";LAYER_CHANGE\n;Z:{:.3}\n;HEIGHT:{:.3}", l.z, l.height);
        w.template("anterior al cambio de capa", &pr.before_layer_gcode, &now)?;
        w.template("de cambio de capa", &pr.layer_gcode, &now)?;
        let tune = s.test.as_ref().map(|t| t.at(l.z)).unwrap_or_default();
        while let Some(e) = events.next_if(|e| e.z <= l.z + 1e-6) {
            // Lo que se pide a una altura ocurre antes de imprimir esa capa.
            match &e.kind {
                EventKind::Pause => {
                    line!(w, ";PAUSE_PRINT");
                    w.template("de pausa", &pr.pause_gcode, &now)?;
                }
                EventKind::Change => {
                    line!(w, ";COLOR_CHANGE\nM600");
                    (w.pos, w.retracted) = (None, false);
                }
                EventKind::Custom { gcode } => {
                    line!(w, ";CUSTOM_GCODE");
                    w.template("propio de una capa", gcode, &now)?;
                }
            }
        }
        let fi = w.fil();
        if let Some(t) = tune.temp {
            w.set_temp(t, false);
        } else if i == 1 {
            w.set_temp(fi.nozzle_temp, false);
            if fi.bed_temp_first > 0 && fi.bed_temp_first != fi.bed_temp {
                line!(w, "M140 S{}", fi.bed_temp);
            }
        }
        if let Some(k) = tune.advance.filter(|k| advance != Some(*k)) {
            w.set_advance(k);
            advance = Some(k);
        }
        if let Some(b) = s.test.as_ref().and_then(|t| t.band(l.z)).filter(|b| band != Some(b.from)) {
            band = Some(b.from);
            if !b.tune.code.is_empty() {
                line!(w, "{}", b.tune.code);
            }
        }
        // Tiempo a velocidad nominal, para respetar el mínimo por capa.
        let nominal: f64 = l.paths.iter().map(|p| runs(p, i).iter().map(|r| path_time(&p.pts[r.0..=r.1], r.3, accel_of(own(p), p.role, i), pr.jerk)).sum::<f64>()).sum();
        let lead = l.paths.first().map_or(fi, |p| s.fil(p.tool));
        let slow = if s.test.as_ref().is_some_and(|t| t.fixed_speed()) || nominal <= 0.0 || nominal >= lead.min_layer_time { 1.0 } else { nominal / lead.min_layer_time };
        let fan_at = |f: &Filament| {
            if let Some(v) = tune.fan {
                return if i == 0 { 0 } else { v };
            }
            if i < f.no_fan_layers as usize {
                return 0;
            }
            let (lo, hi) = (f.fan_min.min(f.fan_percent) as f64, f.fan_percent as f64);
            let k = if nominal <= f.min_layer_time { 1.0 } else if nominal >= f.fan_layer_time { 0.0 } else { (f.fan_layer_time - nominal) / (f.fan_layer_time - f.min_layer_time).max(1e-6) };
            let ramp = if (f.full_fan_layer as usize) > i + 1 { (i + 1 - f.no_fan_layers as usize) as f64 / (f.full_fan_layer - f.no_fan_layers.min(f.full_fan_layer - 1)) as f64 } else { 1.0 };
            ((lo + (hi - lo) * k) * ramp.min(1.0)).round() as u32
        };
        if i as u32 >= fi.no_fan_layers {
            let v = fan_at(fi);
            w.set_fan(v);
            if pr.auxiliary_fan && w.aux != fi.auxiliary_fan {
                line!(w, "M106 P2 S{}", fi.auxiliary_fan * 255 / 100);
                w.aux = fi.auxiliary_fan;
            }
        }
        let mut role: Option<(Role, f64)> = None;
        let mut height = l.height;
        for p in &l.paths {
            if p.tool.max(1) != w.tool {
                w.change(p.tool.max(1))?;
                role = None;
            }
            let fi = w.fil();
            let fil_area = PI * fi.diameter * fi.diameter / 4.0;
            w.travel(p.pts[0], travel_accel);
            let a = accel_of(own(p), p.role, i);
            w.set_accel(a);
            if let Some(k) = s.test.as_ref().and_then(|t| t.advances.get(&p.process)).filter(|k| advance != Some(**k)) {
                w.set_advance(*k);
                advance = Some(*k);
            }
            if height != p.height {
                line!(w, ";HEIGHT:{:.3}", p.height);
                height = p.height;
            }
            for (from, to, area, nominal_v, cool) in runs(p, i) {
                let v = (nominal_v * slow).max(nominal_v.min(fi.min_speed));
                let base = fan_at(fi);
                let fan = if cool && i >= fi.no_fan_layers as usize && tune.fan.is_none() { base.max(fi.bridge_fan_percent) } else if p.role == Role::SupportInterface && fi.interface_fan >= 0 && base > 0 { fi.interface_fan as u32 } else { base };
                if i > 0 || fan > 0 {
                    w.set_fan(fan);
                }
                // El tramo en el aire se marca aparte.
                let shown = if p.seg(from).overhang >= 3 { Role::Overhang } else { p.role };
                let width = if p.area.is_some() && p.segs.is_empty() { p.width } else { p.seg(from).width };
                if role != Some((shown, width)) {
                    if role.is_none_or(|r| r.0 != shown) {
                        line!(w, ";TYPE:{}", shown.type_name());
                    }
                    line!(w, ";WIDTH:{width:.3}");
                    role = Some((shown, width));
                }
                line!(w, "G1 F{:.0}", v * 60.0);
                let before = w.st.volume_mm3;
                for k in from..to {
                    let q = &p.pts[k..=k + 1];
                    let len = q[0].distance(q[1]);
                    if len < 1e-4 {
                        continue;
                    }
                    let vol = area * len * fi.flow_ratio * own(p).flow;
                    let c = w.x(q[1]);
                    line!(w, "G1 X{:.3} Y{:.3} E{:.5}", c.x, c.y, vol / fil_area);
                    w.st.volume_mm3 += vol;
                    *w.st.by_role_mm3.entry(shown.type_name().into()).or_default() += vol;
                }
                let done = w.st.volume_mm3 - before;
                let grams = done / 1000.0 * fi.density;
                let st = &mut w.st;
                st.time_s += path_time(&p.pts[from..=to], v, a, pr.jerk);
                *st.by_filament_g.entry(w.tool).or_default() += grams;
                if p.role == Role::PrimeTower {
                    st.purged_g += grams;
                }
                st.filament_g += grams;
                st.filament_mm += done / fil_area;
                st.cost += grams / 1000.0 * fi.cost;
            }
            w.pos = p.pts.last().copied();
            if pr.wipe {
                w.last = p.pts.clone();
            }
        }
    }

    // Final.
    line!(w, ";END");
    let now = w.layer_vars();
    let fi = w.fil();
    w.template("final del filamento", &fi.end_gcode, &now)?;
    w.template("final de la impresora", &pr.end_gcode, &now)?;
    if pr.chamber_control && f0.chamber_temp > 0 {
        line!(w, "M141 S0");
    }
    let Writer { out: body, mut st, .. } = w;
    st.cost += st.time_s / 3600.0 * pr.hour_cost;
    let mut out = String::with_capacity(body.len() + 2048);
    let list = |f: &dyn Fn(&Filament) -> String| st.by_filament_g.keys().map(|t| f(s.fil(*t))).collect::<Vec<_>>().join("; ");
    let _ = writeln!(
        out,
        "; HEADER_BLOCK_START\n; generated by 3D Slicer by LQTAC {}\n; printer = {}\n; filament = {}\n; filament_type = {}\n; process = {}\n; total layers = {}\n; layer_height = {}\n; max_z_height: {:.2}\n; estimated printing time (normal mode) = {}\n; filament used [mm] = {:.1}\n; filament used [g] = {:.2}\n; HEADER_BLOCK_END",
        env!("CARGO_PKG_VERSION"),
        one_line(&pr.name),
        list(&|f| one_line(&f.name)),
        list(&|f| one_line(&f.material)),
        one_line(&q.name),
        st.layers,
        q.layer_height,
        sliced.layers.last().map_or(0.0, |l| l.z),
        human_time(st.time_s),
        st.filament_mm,
        st.filament_g
    );
    out.push_str(&body);
    Ok((out, st))
}

/// Miniatura en el formato que leen Klipper, OctoPrint y las pantallas de Creality: PNG en base64.
pub fn thumbnail(width: u32, height: u32, base64: &str) -> String {
    let clean: String = base64.chars().filter(|c| c.is_ascii_alphanumeric() || "+/=".contains(*c)).collect();
    let mut out = format!("; THUMBNAIL_BLOCK_START\n; thumbnail begin {width}x{height} {}\n", clean.len());
    for row in clean.as_bytes().chunks(78) {
        let _ = writeln!(out, "; {}", String::from_utf8_lossy(row));
    }
    out + "; thumbnail end\n; THUMBNAIL_BLOCK_END\n\n"
}

/// Un nombre con saltos de línea no puede colar órdenes en el G-code.
fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

pub fn human_time(s: f64) -> String {
    let m = (s / 60.0).round() as u64;
    if m >= 60 { format!("{}h {}m", m / 60, m % 60) } else { format!("{m}m") }
}
