//! Perfiles jerárquicos: impresora, filamento y proceso. Los nombres son los habituales en los laminadores.

use crate::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Dialecto de G-code del firmware.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Flavor {
    Marlin,
    Klipper,
    Reprap,
}

/// Cómo se levanta la boquilla en los viajes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hop {
    Normal,
    Slope,
    Spiral,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Printer {
    pub name: String,
    /// Fabricante y modelo de los perfiles importados.
    pub vendor: String,
    pub model: String,
    /// Perfil de partida: con él se buscan los filamentos y procesos compatibles.
    pub base: String,
    pub flavor: Flavor,
    pub bed_x: f64,
    pub bed_y: f64,
    pub max_z: f64,
    /// Coordenada de la impresora en la esquina de la placa: negativa si el origen está en el centro.
    pub origin_x: f64,
    pub origin_y: f64,
    /// Contorno de la placa medido desde esa esquina. Vacío: rectángulo entero.
    pub bed_shape: Vec<[f64; 2]>,
    /// Zona en la que no se puede imprimir.
    pub excluded: Vec<[f64; 2]>,
    pub nozzle_diameter: f64,
    pub min_layer_height: f64,
    pub max_layer_height: f64,
    pub retraction_length: f64,
    pub retraction_speed: f64,
    /// 0 usa la de retracción.
    pub deretraction_speed: f64,
    /// Plástico de más al volver a extruir, en mm.
    pub retract_extra: f64,
    /// Los viajes más cortos no retraen.
    pub min_travel: f64,
    pub retract_on_layer_change: bool,
    pub firmware_retraction: bool,
    /// Retrocede sobre lo último impreso mientras retrae.
    pub wipe: bool,
    pub wipe_distance: f64,
    /// Parte de la retracción que se hace antes de moverse, en %.
    pub retract_before_wipe: f64,
    pub z_hop: f64,
    pub hop_type: Hop,
    pub acceleration: f64,
    /// Topes de la máquina: X/Y, Z y extrusor. 0 no limita.
    pub max_speed: [f64; 3],
    pub max_acceleration: [f64; 3],
    /// Cambio brusco de velocidad que admite en una esquina, en mm/s.
    pub jerk: f64,
    /// Escribe esos topes al principio del archivo.
    pub emit_limits: bool,
    /// Tiene un segundo ventilador (P2).
    pub auxiliary_fan: bool,
    /// Controla la temperatura de la cámara.
    pub chamber_control: bool,
    /// Coste por hora de uso, para el cálculo.
    pub hour_cost: f64,
    /// Miniaturas dentro del G-code: ancho y alto.
    pub thumbnails: Vec<[u32; 2]>,
    pub before_layer_gcode: String,
    pub layer_gcode: String,
    pub pause_gcode: String,
    /// Cambia de filamento durante la impresión (AMS, CFS, MMU o varias herramientas).
    pub multi_material: bool,
    /// Todos los filamentos salen por la misma boquilla y hay que limpiarla.
    pub single_nozzle: bool,
    /// Órdenes para cambiar. Vacío usa T0, T1… Admite las variables de `template.rs`, {next_tool}, {prev_tool}, {z} y {flush_mm}.
    pub change_gcode: String,
    /// Segundos que tarda cada cambio, para el cálculo de tiempo.
    pub change_time: f64,
    /// Retracción antes de cambiar, en mm.
    pub change_retraction: f64,
    /// Admite las variables de `template.rs` y {nozzle_temp}, {bed_temp}, {bed_x}, {bed_y} y {max_z}.
    pub start_gcode: String,
    pub end_gcode: String,
    /// Holgura de unión medida con el kit, por tipo de material.
    pub clearances: BTreeMap<String, f64>,
    /// Valores del perfil original que usan sus plantillas.
    pub extra: Overrides,
}

const START: &str = "G90\nM83\nM140 S{bed_temp}\nM104 S{nozzle_temp}\nM190 S{bed_temp}\nM109 S{nozzle_temp}\nG28\nG92 E0\nG1 Z5 F3000";
const END: &str = "M104 S0\nM140 S0\nM107\nG91\nG1 E-2 F1800\nG1 Z10 F3000\nG90\nG1 X0 Y{bed_y} F6000\nM84";

impl Default for Printer {
    fn default() -> Self {
        Self {
            name: "Genérica Marlin 220 × 220".into(),
            vendor: String::new(),
            model: String::new(),
            base: String::new(),
            flavor: Flavor::Marlin,
            bed_x: 220.0,
            bed_y: 220.0,
            max_z: 250.0,
            origin_x: 0.0,
            origin_y: 0.0,
            bed_shape: vec![],
            excluded: vec![],
            nozzle_diameter: 0.4,
            min_layer_height: 0.08,
            max_layer_height: 0.32,
            retraction_length: 0.8,
            retraction_speed: 35.0,
            deretraction_speed: 0.0,
            retract_extra: 0.0,
            min_travel: 1.5,
            retract_on_layer_change: false,
            firmware_retraction: false,
            wipe: false,
            wipe_distance: 1.0,
            retract_before_wipe: 70.0,
            z_hop: 0.2,
            hop_type: Hop::Normal,
            acceleration: 1000.0,
            max_speed: [0.0, 20.0, 0.0],
            max_acceleration: [0.0; 3],
            jerk: 8.0,
            emit_limits: false,
            auxiliary_fan: false,
            chamber_control: false,
            hour_cost: 0.0,
            thumbnails: vec![],
            before_layer_gcode: String::new(),
            layer_gcode: String::new(),
            pause_gcode: "M0".into(),
            multi_material: false,
            single_nozzle: true,
            change_gcode: String::new(),
            change_time: 30.0,
            change_retraction: 0.0,
            start_gcode: START.into(),
            end_gcode: END.into(),
            clearances: BTreeMap::new(),
            extra: Overrides::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filament {
    pub name: String,
    pub vendor: String,
    /// Impresoras con las que se ofrece. Vacío: todas.
    pub compatible: Vec<String>,
    /// Color de la bobina, o vacío.
    pub color: String,
    pub material: String,
    pub diameter: f64,
    pub density: f64,
    pub flow_ratio: f64,
    pub nozzle_temp: u32,
    pub nozzle_temp_first: u32,
    pub bed_temp: u32,
    /// 0 usa la general.
    pub bed_temp_first: u32,
    /// Temperatura de la cámara; 0 no la controla.
    pub chamber_temp: u32,
    pub max_volumetric_speed: f64,
    /// Porcentaje de ventilador de capa a partir de la segunda capa.
    pub fan_percent: u32,
    /// Mínimo del ventilador en capas lentas de enfriar por sí solas.
    pub fan_min: u32,
    /// Capas que duran más que esto usan el mínimo, en segundos.
    pub fan_layer_time: f64,
    /// Primeras capas sin ventilador.
    pub no_fan_layers: u32,
    /// El ventilador sube poco a poco hasta esta capa. 0 no espera.
    pub full_fan_layer: u32,
    /// Ventilador en el techo de los soportes; −1 usa el normal.
    pub interface_fan: i32,
    pub auxiliary_fan: u32,
    /// Ventilador en puentes y voladizos.
    pub bridge_fan_percent: u32,
    /// Segundos mínimos por capa: por debajo se frena.
    pub min_layer_time: f64,
    /// Al frenar no se baja de esta velocidad, en mm/s.
    pub min_speed: f64,
    /// Avance de presión (K); 0 no lo cambia.
    pub pressure_advance: f64,
    /// Retracción propia; −1 usa la de la impresora.
    pub retraction_length: f64,
    pub retraction_speed: f64,
    pub z_hop: f64,
    /// Encogimiento al enfriar, en %: 100 no compensa.
    pub shrink_xy: f64,
    pub shrink_z: f64,
    /// Precio por kilo.
    pub cost: f64,
    pub start_gcode: String,
    pub end_gcode: String,
    /// Holgura de unión de partida si la impresora no está calibrada.
    pub default_clearance: f64,
    pub extra: Overrides,
}

impl Default for Filament {
    fn default() -> Self {
        Self {
            name: "PLA genérico".into(),
            vendor: String::new(),
            compatible: vec![],
            color: String::new(),
            material: "PLA".into(),
            diameter: 1.75,
            density: 1.24,
            flow_ratio: 0.98,
            nozzle_temp: 210,
            nozzle_temp_first: 215,
            bed_temp: 60,
            bed_temp_first: 0,
            chamber_temp: 0,
            max_volumetric_speed: 12.0,
            fan_percent: 100,
            fan_min: 100,
            fan_layer_time: 60.0,
            no_fan_layers: 1,
            full_fan_layer: 0,
            interface_fan: -1,
            auxiliary_fan: 0,
            bridge_fan_percent: 100,
            min_layer_time: 8.0,
            min_speed: 10.0,
            pressure_advance: 0.0,
            retraction_length: -1.0,
            retraction_speed: -1.0,
            z_hop: -1.0,
            shrink_xy: 100.0,
            shrink_z: 100.0,
            cost: 0.0,
            start_gcode: String::new(),
            end_gcode: String::new(),
            default_clearance: 0.20,
            extra: Overrides::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InfillPattern {
    Rectilinear,
    Grid,
    Triangles,
    Cubic,
    Gyroid,
    Concentric,
    AlignedRectilinear,
    TriHexagon,
    Honeycomb,
    TpmsD,
    Hilbert,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ironing {
    None,
    Top,
    /// Solo la última capa de cada objeto.
    Topmost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SupportStyle {
    Normal,
    Tree,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FuzzySkin {
    /// Solo donde esté pintada.
    None,
    External,
    /// También los agujeros.
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SeamPosition {
    Nearest,
    Aligned,
    Random,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SupportMode {
    None,
    BuildPlate,
    Everywhere,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Process {
    pub name: String,
    /// Impresoras con las que se ofrece. Vacío: todas.
    pub compatible: Vec<String>,
    pub layer_height: f64,
    pub first_layer_height: f64,
    pub line_width: f64,
    pub wall_loops: u32,
    pub top_shell_layers: u32,
    pub bottom_shell_layers: u32,
    pub infill_density: f64,
    pub infill_pattern: InfillPattern,
    pub seam: SeamPosition,
    pub support: SupportMode,
    /// Ángulo respecto a la horizontal: se sostiene lo que esté por debajo.
    pub support_angle: f64,
    pub support_xy: f64,
    pub brim_width: f64,
    pub skirt_loops: u32,
    pub elephant_foot: f64,
    pub first_layer_speed: f64,
    pub outer_wall_speed: f64,
    pub inner_wall_speed: f64,
    pub infill_speed: f64,
    pub solid_speed: f64,
    pub top_speed: f64,
    pub support_speed: f64,
    pub travel_speed: f64,
    /// Anchos por tipo de línea, en mm. 0 usa `line_width`.
    pub first_layer_line_width: f64,
    pub outer_wall_line_width: f64,
    pub inner_wall_line_width: f64,
    pub infill_line_width: f64,
    pub solid_line_width: f64,
    pub top_line_width: f64,
    pub support_line_width: f64,
    /// Paredes de ancho variable donde no caben dos líneas, y relleno de huecos.
    pub variable_walls: bool,
    pub outer_wall_first: bool,
    pub infill_angle: f64,
    /// Solape del relleno con las paredes, en % del ancho de línea.
    pub infill_overlap: f64,
    /// Superficies superior e inferior con anillos en vez de líneas.
    pub concentric_surfaces: bool,
    pub ironing: Ironing,
    pub ironing_flow: f64,
    pub ironing_spacing: f64,
    pub ironing_speed: f64,
    pub bridge_flow: f64,
    pub thick_bridges: bool,
    pub bridge_speed: f64,
    pub internal_bridge_speed: f64,
    pub gap_fill_speed: f64,
    pub slow_overhangs: bool,
    /// Velocidad con el 10-25, 25-50, 50-75 y 75-100 % de la línea en el aire. 0 no frena.
    pub overhang_speeds: [f64; 4],
    pub support_interface_speed: f64,
    /// Aceleraciones, en mm/s². 0 usa la de la impresora.
    pub first_layer_acceleration: f64,
    pub outer_wall_acceleration: f64,
    pub inner_wall_acceleration: f64,
    pub infill_acceleration: f64,
    pub top_acceleration: f64,
    pub bridge_acceleration: f64,
    pub travel_acceleration: f64,
    pub support_style: SupportStyle,
    /// Aire entre el soporte y la pieza; se redondea a capas.
    pub support_z_gap: f64,
    pub support_density: f64,
    pub support_interface_layers: u32,
    pub support_interface_density: f64,
    pub tree_branch_angle: f64,
    pub tree_branch_diameter: f64,
    pub tree_tip_diameter: f64,
    pub tree_diameter_angle: f64,
    pub raft_layers: u32,
    pub raft_gap: f64,
    pub raft_expansion: f64,
    pub fuzzy_skin: FuzzySkin,
    pub fuzzy_thickness: f64,
    pub fuzzy_point_distance: f64,
    pub fuzzy_first_layer: bool,
    /// Filamento de cada tipo de línea; 0 usa el de la pieza (o cualquiera, en los soportes).
    pub wall_filament: u8,
    pub infill_filament: u8,
    pub solid_filament: u8,
    pub support_filament: u8,
    pub support_interface_filament: u8,
    /// Hasta dónde entra el color pintado, en mm. 0 llega al centro de la pieza.
    pub color_depth: f64,
    pub prime_tower: bool,
    pub prime_tower_width: f64,
    pub prime_tower_brim: f64,
    /// Esquina de la torre; negativo la coloca sola.
    pub prime_tower_x: f64,
    pub prime_tower_y: f64,
    /// Purga mínima de cada cambio, en mm³.
    pub prime_volume: f64,
    /// Factor sobre el volumen de purga calculado con los colores.
    pub flush_multiplier: f64,
    pub flush_into_infill: bool,
    /// Factor sobre todo el plástico extruido.
    pub flow: f64,
}

/// Ajustes de proceso que cambian respecto al general: clave en camelCase y valor.
pub type Overrides = BTreeMap<String, serde_json::Value>;

/// A qué se aplican unos ajustes propios.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Plate,
    Object,
    /// Parte de un objeto o modificador.
    Part,
}

/// Comunes a toda la cama.
const PLATE_KEYS: [&str; 14] = [
    "name", "compatible", "firstLayerHeight", "skirtLoops", "travelSpeed", "travelAcceleration", "primeTower", "primeTowerWidth", "primeTowerBrim", "primeTowerX", "primeTowerY",
    "primeVolume", "flushMultiplier", "flushIntoInfill",
];
/// Comunes a todo el objeto.
const OBJECT_KEYS: [&str; 27] = [
    "layerHeight", "elephantFoot", "brimWidth", "raftLayers", "raftGap", "raftExpansion", "support", "supportAngle", "supportXy", "supportSpeed",
    "supportInterfaceSpeed", "supportLineWidth", "supportStyle", "supportZGap", "supportDensity", "supportInterfaceLayers", "supportInterfaceDensity",
    "treeBranchAngle", "treeBranchDiameter", "treeTipDiameter", "treeDiameterAngle", "firstLayerSpeed", "firstLayerAcceleration", "firstLayerLineWidth",
    "supportFilament", "supportInterfaceFilament", "colorDepth",
];

impl Process {
    fn map(&self) -> serde_json::Map<String, serde_json::Value> {
        match serde_json::to_value(self) {
            Ok(serde_json::Value::Object(m)) => m,
            _ => unreachable!("un proceso siempre es un objeto JSON"),
        }
    }

    /// Los ajustes que admite cada ámbito.
    pub fn allows(key: &str, scope: Scope) -> bool {
        let known = Process::default().map().contains_key(key);
        known && match scope {
            Scope::Plate => !matches!(key, "name" | "compatible"),
            Scope::Object => !PLATE_KEYS.contains(&key),
            Scope::Part => !PLATE_KEYS.contains(&key) && !OBJECT_KEYS.contains(&key),
        }
    }

    /// Este proceso con unos cambios encima.
    pub fn with(&self, o: &Overrides) -> Result<Process> {
        if o.is_empty() {
            return Ok(self.clone());
        }
        let mut m = self.map();
        m.extend(o.iter().map(|(k, v)| (k.clone(), v.clone())));
        serde_json::from_value(serde_json::Value::Object(m)).map_err(|e| format!("Hay un ajuste propio no válido: {e}"))
    }

    /// Lo que deben compartir dos objetos para laminarse juntos: rejilla de capas, soportes y adhesión.
    pub fn object_part(&self) -> Process {
        let mut m = self.map();
        m.retain(|k, _| PLATE_KEYS.contains(&k.as_str()) || OBJECT_KEYS.contains(&k.as_str()) || k == "lineWidth");
        serde_json::from_value(serde_json::Value::Object(m)).expect("un subconjunto de un proceso es válido")
    }

    /// Lo que influye en las paredes. Dos zonas que coinciden en esto comparten contorno.
    pub fn wall_part(&self) -> Process {
        let d = Process::default();
        Process {
            top_shell_layers: d.top_shell_layers,
            bottom_shell_layers: d.bottom_shell_layers,
            infill_density: d.infill_density,
            infill_pattern: d.infill_pattern,
            infill_angle: d.infill_angle,
            infill_overlap: d.infill_overlap,
            infill_speed: d.infill_speed,
            solid_speed: d.solid_speed,
            top_speed: d.top_speed,
            infill_line_width: d.infill_line_width,
            solid_line_width: d.solid_line_width,
            top_line_width: d.top_line_width,
            concentric_surfaces: d.concentric_surfaces,
            ironing: d.ironing,
            ironing_flow: d.ironing_flow,
            ironing_spacing: d.ironing_spacing,
            ironing_speed: d.ironing_speed,
            bridge_flow: d.bridge_flow,
            thick_bridges: d.thick_bridges,
            internal_bridge_speed: d.internal_bridge_speed,
            infill_acceleration: d.infill_acceleration,
            top_acceleration: d.top_acceleration,
            infill_filament: d.infill_filament,
            solid_filament: d.solid_filament,
            ..self.clone()
        }
    }
}

impl Default for Process {
    fn default() -> Self {
        Self {
            name: "0,20 mm · Calidad".into(),
            compatible: vec![],
            layer_height: 0.2,
            first_layer_height: 0.2,
            line_width: 0.44,
            wall_loops: 3,
            top_shell_layers: 5,
            bottom_shell_layers: 4,
            infill_density: 20.0,
            infill_pattern: InfillPattern::Grid,
            seam: SeamPosition::Aligned,
            support: SupportMode::None,
            support_angle: 30.0,
            support_xy: 0.5,
            brim_width: 0.0,
            skirt_loops: 1,
            elephant_foot: 0.1,
            first_layer_speed: 20.0,
            outer_wall_speed: 40.0,
            inner_wall_speed: 60.0,
            infill_speed: 80.0,
            solid_speed: 60.0,
            top_speed: 35.0,
            support_speed: 60.0,
            travel_speed: 150.0,
            first_layer_line_width: 0.0,
            outer_wall_line_width: 0.0,
            inner_wall_line_width: 0.0,
            infill_line_width: 0.0,
            solid_line_width: 0.0,
            top_line_width: 0.0,
            support_line_width: 0.0,
            variable_walls: true,
            outer_wall_first: false,
            infill_angle: 45.0,
            infill_overlap: 15.0,
            concentric_surfaces: false,
            ironing: Ironing::None,
            ironing_flow: 10.0,
            ironing_spacing: 0.1,
            ironing_speed: 20.0,
            bridge_flow: 100.0,
            thick_bridges: false,
            bridge_speed: 25.0,
            internal_bridge_speed: 40.0,
            gap_fill_speed: 30.0,
            slow_overhangs: true,
            overhang_speeds: [0.0, 30.0, 20.0, 10.0],
            support_interface_speed: 40.0,
            first_layer_acceleration: 0.0,
            outer_wall_acceleration: 0.0,
            inner_wall_acceleration: 0.0,
            infill_acceleration: 0.0,
            top_acceleration: 0.0,
            bridge_acceleration: 0.0,
            travel_acceleration: 0.0,
            support_style: SupportStyle::Normal,
            support_z_gap: 0.2,
            support_density: 18.0,
            support_interface_layers: 2,
            support_interface_density: 60.0,
            tree_branch_angle: 40.0,
            tree_branch_diameter: 5.0,
            tree_tip_diameter: 0.8,
            tree_diameter_angle: 5.0,
            raft_layers: 0,
            raft_gap: 0.1,
            raft_expansion: 2.0,
            fuzzy_skin: FuzzySkin::None,
            fuzzy_thickness: 0.3,
            fuzzy_point_distance: 0.8,
            fuzzy_first_layer: false,
            wall_filament: 0,
            infill_filament: 0,
            solid_filament: 0,
            support_filament: 0,
            support_interface_filament: 0,
            color_depth: 0.0,
            prime_tower: true,
            prime_tower_width: 35.0,
            prime_tower_brim: 3.0,
            prime_tower_x: -1.0,
            prime_tower_y: -1.0,
            prime_volume: 45.0,
            flush_multiplier: 0.3,
            flush_into_infill: false,
            flow: 1.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub printer: Printer,
    pub filament: Filament,
    pub process: Process,
    /// Filamentos 2, 3… en orden. Los que faltan usan el primero.
    pub more_filaments: Vec<Filament>,
    /// Color de cada filamento; lo pone el proyecto.
    #[serde(skip)]
    pub colors: Vec<String>,
    /// Pausas, cambios y órdenes a una altura, y prueba de calibración. Los pone la cama.
    #[serde(skip)]
    pub events: Vec<Event>,
    #[serde(skip)]
    pub test: Option<crate::calib::Test>,
}

/// Algo que ocurre al llegar a una altura.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub z: f64,
    pub kind: EventKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum EventKind {
    Pause,
    /// Cambio de bobina a mano.
    Change,
    Custom { gcode: String },
}

impl Settings {
    /// Filamento por su número, desde 1.
    pub fn fil(&self, n: u8) -> &Filament {
        if n < 2 { &self.filament } else { self.more_filaments.get(n as usize - 2).unwrap_or(&self.filament) }
    }

    /// Plástico que hay que descartar al pasar de un filamento a otro, en mm³.
    pub fn flush_volume(&self, from: u8, to: u8) -> f64 {
        let q = &self.process;
        if from == to {
            return 0.0;
        }
        if !self.printer.single_nozzle {
            return q.prime_volume;
        }
        let color = |n: u8| self.colors.get(n.max(1) as usize - 1).map_or("#FFFFFF", |c| c.as_str());
        // El volumen interior de la boquilla se vacía siempre.
        const NOZZLE: f64 = 107.0;
        ((crate::slice::multi::flush_volume(color(from), color(to)) + NOZZLE) * q.flush_multiplier).max(q.prime_volume)
    }

    /// La parte de esa purga que va a la torre. Si la máquina ya purga al cambiar, solo el mínimo.
    pub fn purge_volume(&self, from: u8, to: u8) -> f64 {
        if from != to && ["flush_length", "flush_mm"].iter().any(|v| self.printer.change_gcode.contains(v)) {
            return self.process.prime_volume;
        }
        self.flush_volume(from, to)
    }

    /// Holgura calibrada para esta impresora y material, o la de partida del filamento.
    pub fn clearance(&self) -> f64 {
        self.printer.clearances.get(&self.filament.material).copied().unwrap_or(self.filament.default_clearance)
    }

    pub fn validate(&self) -> Result<()> {
        let (p, f, q) = (&self.printer, &self.filament, &self.process);
        let range = |v: f64, lo: f64, hi: f64, what: &str| {
            if (lo..=hi).contains(&v) { Ok(()) } else { {
                let n = |x: f64| ((x * 1000.0).round() / 1000.0).to_string().replace('.', ",");
                Err(format!("{what} debe estar entre {} y {} (ahora es {}).", n(lo), n(hi), n(v)))
            } }
        };
        range(p.bed_x, 20.0, 2000.0, "El ancho de placa")?;
        range(p.bed_y, 20.0, 2000.0, "El fondo de placa")?;
        range(p.max_z, 20.0, 3000.0, "La altura máxima")?;
        range(p.nozzle_diameter, 0.1, 10.0, "La boquilla")?;
        range(p.retraction_length, 0.0, 50.0, "La retracción")?;
        range(p.deretraction_speed, 0.0, 500.0, "La velocidad de reposición")?;
        range(p.retract_extra, -5.0, 50.0, "La extrusión extra")?;
        range(p.min_travel, 0.0, 100.0, "El viaje mínimo para retraer")?;
        range(p.wipe_distance, 0.0, 20.0, "La distancia de limpieza")?;
        range(p.retract_before_wipe, 0.0, 100.0, "La retracción antes de limpiar")?;
        range(p.jerk, 0.5, 100.0, "El cambio brusco de velocidad")?;
        range(p.hour_cost, 0.0, 10_000.0, "El coste por hora")?;
        for v in p.max_speed.into_iter().chain(p.max_acceleration) {
            range(v, 0.0, 1_000_000.0, "Cada tope de la máquina")?;
        }
        range(p.origin_x.abs().max(p.origin_y.abs()), 0.0, 5000.0, "El origen de la placa")?;
        if p.thumbnails.iter().flatten().any(|v| !(16..=1024).contains(v)) || p.thumbnails.len() > 8 {
            return Err("Cada miniatura debe medir entre 16 y 1024 píxeles.".into());
        }
        if p.bed_shape.iter().chain(&p.excluded).flatten().any(|v| !v.is_finite() || v.abs() > 5000.0) || (1..3).contains(&p.bed_shape.len()) {
            return Err("El contorno de la placa no es válido.".into());
        }
        range(p.retraction_speed, 1.0, 500.0, "La velocidad de retracción")?;
        range(p.z_hop, 0.0, 5.0, "La elevación en Z")?;
        range(p.acceleration, 50.0, 1_000_000.0, "La aceleración")?;
        for f in std::iter::once(f).chain(&self.more_filaments) {
            range(f.diameter, 1.0, 4.0, "El diámetro del filamento")?;
            range(f.density, 0.1, 25.0, "La densidad del filamento")?;
            range(f.flow_ratio, 0.2, 2.0, "El flujo")?;
            range(f.nozzle_temp as f64, 150.0, 500.0, "La temperatura de boquilla")?;
            range(f.nozzle_temp_first as f64, 150.0, 500.0, "La temperatura de la primera capa")?;
            range(f.bed_temp as f64, 0.0, 200.0, "La temperatura de placa")?;
            range(f.max_volumetric_speed, 0.1, 2000.0, "La velocidad volumétrica máxima")?;
            range(f.min_layer_time, 0.0, 300.0, "El tiempo mínimo por capa")?;
            range(f.bed_temp_first as f64, 0.0, 200.0, "La temperatura de placa en la primera capa")?;
            range(f.chamber_temp as f64, 0.0, 120.0, "La temperatura de la cámara")?;
            range(f.min_speed, 1.0, 200.0, "La velocidad mínima")?;
            range(f.pressure_advance, 0.0, 2.0, "El avance de presión")?;
            range(f.retraction_length, -1.0, 15.0, "La retracción del filamento")?;
            range(f.retraction_speed, -1.0, 500.0, "La velocidad de retracción del filamento")?;
            range(f.z_hop, -1.0, 5.0, "La elevación en Z del filamento")?;
            range(f.shrink_xy, 90.0, 110.0, "El encogimiento")?;
            range(f.shrink_z, 90.0, 110.0, "El encogimiento en Z")?;
            range(f.cost, 0.0, 100_000.0, "El precio del filamento")?;
            range(f.interface_fan as f64, -1.0, 100.0, "El ventilador en el techo de los soportes")?;
            range(f.fan_layer_time, 0.0, 1000.0, "El tiempo de capa del ventilador mínimo")?;
            for v in [f.fan_min, f.auxiliary_fan] {
                range(v as f64, 0.0, 100.0, "Cada ventilador")?;
            }
            range(f.fan_percent as f64, 0.0, 100.0, "El ventilador")?;
            range(f.bridge_fan_percent as f64, 0.0, 100.0, "El ventilador en puentes")?;
        }
        let n = p.nozzle_diameter;
        range(q.layer_height, 0.03, n, "La altura de capa")?;
        range(q.first_layer_height, 0.05, n, "La altura de la primera capa")?;
        range(q.line_width, n * 0.75 - 1e-6, n * 3.0 + 1e-6, "El ancho de línea")?;
        range(q.wall_loops as f64, 1.0, 50.0, "El número de paredes")?;
        range(q.infill_density, 0.0, 100.0, "El relleno")?;
        range(q.support_angle, 0.0, 85.0, "El ángulo de soporte")?;
        range(q.support_xy, 0.0, 5.0, "La separación de soporte")?;
        range(q.brim_width, 0.0, 50.0, "El brim")?;
        range(q.skirt_loops as f64, 0.0, 50.0, "La falda")?;
        range(q.elephant_foot, 0.0, 1.0, "La compensación de pata de elefante")?;
        for v in [q.first_layer_speed, q.outer_wall_speed, q.inner_wall_speed, q.infill_speed, q.solid_speed, q.top_speed, q.support_speed, q.travel_speed, q.bridge_speed, q.internal_bridge_speed, q.gap_fill_speed, q.ironing_speed, q.support_interface_speed] {
            range(v, 1.0, 5000.0, "Cada velocidad")?;
        }
        for v in q.overhang_speeds {
            range(v, 0.0, 1000.0, "La velocidad en voladizos")?;
        }
        for v in [q.first_layer_line_width, q.outer_wall_line_width, q.inner_wall_line_width, q.infill_line_width, q.solid_line_width, q.top_line_width, q.support_line_width] {
            if v != 0.0 {
                range(v, n * 0.75 - 1e-6, n * 3.0 + 1e-6, "Cada ancho de línea que no sea 0")?;
            }
        }
        for v in [q.first_layer_acceleration, q.outer_wall_acceleration, q.inner_wall_acceleration, q.infill_acceleration, q.top_acceleration, q.bridge_acceleration, q.travel_acceleration] {
            if v != 0.0 {
                range(v, 1.0, 1_000_000.0, "Cada aceleración que no sea 0")?;
            }
        }
        range(q.infill_angle, 0.0, 360.0, "El ángulo del relleno")?;
        range(q.infill_overlap, 0.0, 60.0, "El solape del relleno")?;
        range(q.ironing_flow, 1.0, 100.0, "El flujo del planchado")?;
        range(q.ironing_spacing, 0.05, 1.0, "La separación del planchado")?;
        range(q.bridge_flow, 50.0, 200.0, "El flujo de los puentes")?;
        range(q.support_z_gap, 0.0, 2.0, "La separación vertical del soporte")?;
        range(q.support_density, 5.0, 100.0, "La densidad del soporte")?;
        range(q.support_interface_layers as f64, 0.0, 20.0, "Las capas de techo del soporte")?;
        range(q.support_interface_density, 10.0, 100.0, "La densidad del techo del soporte")?;
        range(q.tree_branch_angle, 5.0, 60.0, "El ángulo de las ramas")?;
        range(q.tree_tip_diameter, n, 20.0, "El diámetro de la punta de las ramas")?;
        range(q.tree_branch_diameter, q.tree_tip_diameter, 60.0, "El diámetro de las ramas")?;
        range(q.tree_diameter_angle, 0.0, 20.0, "El ensanche de las ramas")?;
        range(q.raft_layers as f64, 0.0, 20.0, "Las capas de balsa")?;
        range(q.raft_gap, 0.0, 1.0, "La separación de la balsa")?;
        range(q.raft_expansion, 0.0, 30.0, "El margen de la balsa")?;
        range(q.fuzzy_thickness, 0.01, 2.0, "El grosor de la piel rugosa")?;
        range(q.fuzzy_point_distance, 0.1, 5.0, "La distancia entre puntos de la piel rugosa")?;
        for v in [q.wall_filament, q.infill_filament, q.solid_filament, q.support_filament, q.support_interface_filament] {
            range(v as f64, 0.0, 18.0, "Cada número de filamento")?;
        }
        range(q.color_depth, 0.0, 100.0, "La profundidad del color")?;
        range(q.prime_tower_width, 10.0, 200.0, "El ancho de la torre de purga")?;
        range(q.prime_tower_brim, 0.0, 30.0, "El borde de la torre de purga")?;
        range(q.prime_volume, 1.0, 1000.0, "La purga mínima")?;
        range(q.flow, 0.5, 1.5, "El factor de flujo")?;
        range(q.flush_multiplier, 0.0, 5.0, "El factor de purga")?;
        range(p.change_time, 0.0, 1000.0, "El tiempo de cambio de filamento")?;
        range(p.change_retraction, 0.0, 150.0, "La retracción al cambiar de filamento")?;
        Ok(())
    }
}

/// Catálogo inicial. Los datos del usuario se guardan aparte.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Library {
    pub printers: Vec<Printer>,
    pub filaments: Vec<Filament>,
    pub processes: Vec<Process>,
}

impl Library {
    /// Añade otros perfiles; los de igual nombre se sustituyen.
    pub fn merge(&mut self, other: Library) {
        fn put<T>(own: &mut Vec<T>, new: Vec<T>, name: impl Fn(&T) -> &str) {
            for x in new {
                match own.iter().position(|y| name(y) == name(&x)) {
                    Some(i) => own[i] = x,
                    None => own.push(x),
                }
            }
        }
        put(&mut self.printers, other.printers, |p| &p.name);
        put(&mut self.processes, other.processes, |p| &p.name);
        // El mismo filamento de fábrica vale para varias impresoras.
        for mut f in other.filaments {
            match self.filaments.iter_mut().find(|g| g.name == f.name) {
                Some(g) => {
                    let same = Filament { compatible: vec![], ..g.clone() } == Filament { compatible: vec![], ..f.clone() };
                    if same && !g.compatible.is_empty() && !f.compatible.is_empty() {
                        for c in f.compatible.drain(..) {
                            if !g.compatible.contains(&c) {
                                g.compatible.push(c);
                            }
                        }
                    } else {
                        *g = f;
                    }
                }
                None => self.filaments.push(f),
            }
        }
    }
}

impl Default for Library {
    fn default() -> Self {
        let voron = |s: f64| Printer {
            name: format!("Voron 2.4 · {s:.0} mm (Klipper)"),
            bed_x: s,
            bed_y: s,
            max_z: s - 10.0,
            retraction_length: 0.5,
            acceleration: 3000.0,
            flavor: Flavor::Klipper,
            pause_gcode: "PAUSE".into(),
            // Klipper calienta y nivela dentro de sus propias macros.
            start_gcode: "PRINT_START BED={bed_temp} EXTRUDER={nozzle_temp}\nG90\nM83\nG92 E0".into(),
            end_gcode: "PRINT_END".into(),
            ..Default::default()
        };
        let fil = |m: &str, density, t, t1, bed, vol, fan, clr| Filament {
            name: format!("{m} genérico"),
            material: m.into(),
            density,
            nozzle_temp: t,
            nozzle_temp_first: t1,
            bed_temp: bed,
            max_volumetric_speed: vol,
            fan_percent: fan,
            fan_min: fan,
            bridge_fan_percent: if m == "ASA" { 40 } else { 100 },
            default_clearance: clr,
            ..Default::default()
        };
        let q = Process::default();
        Library {
            printers: vec![Printer::default(), voron(250.0), voron(300.0), voron(350.0)],
            filaments: vec![
                fil("PLA", 1.24, 210, 215, 60, 12.0, 100, 0.20),
                fil("PETG", 1.27, 240, 245, 80, 9.0, 40, 0.22),
                fil("ASA", 1.07, 260, 260, 100, 11.0, 15, 0.25),
            ],
            processes: vec![
                q.clone(),
                Process { name: "0,12 mm · Fino".into(), layer_height: 0.12, top_shell_layers: 7, bottom_shell_layers: 6, ..q.clone() },
                Process { name: "0,28 mm · Borrador".into(), layer_height: 0.28, first_layer_height: 0.28, top_shell_layers: 4, bottom_shell_layers: 3, ..q.clone() },
                Process { name: "0,20 mm · Roscas y uniones".into(), wall_loops: 4, infill_density: 30.0, seam: SeamPosition::Random, outer_wall_speed: 30.0, ..q },
            ],
        }
    }
}
