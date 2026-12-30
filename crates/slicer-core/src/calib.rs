//! Pruebas de calibración: qué cambia a cada altura mientras se imprime una pieza de muestra.

use crate::{
    extrude::{extrude, fit, on_face},
    font::Font,
    mesh::Mesh,
    profile::{Flavor, Overrides, Process, Settings},
    slice::{poly::Poly, slice_items, Item, Layer, Role, Sliced, ToolPath},
    Result,
};
use glam::{DMat4, DVec2, DVec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, f64::consts::{FRAC_1_SQRT_2, TAU}};

/// Lo que una prueba fija a una altura.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tune {
    pub temp: Option<u32>,
    /// Velocidad de las paredes, en mm/s.
    pub speed: Option<f64>,
    /// Caudal de toda la pieza, en mm³/s.
    pub flow_rate: Option<f64>,
    pub acceleration: Option<f64>,
    pub advance: Option<f64>,
    pub retraction: Option<f64>,
    pub retraction_speed: Option<f64>,
    pub fan: Option<u32>,
    /// Órdenes propias del firmware, que se escriben al empezar el tramo.
    pub code: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Band {
    /// Altura a la que empieza.
    pub from: f64,
    pub tune: Tune,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Test {
    pub name: String,
    pub bands: Vec<Band>,
    /// Avance de presión de cada proceso, en las pruebas de líneas.
    pub advances: BTreeMap<u16, f64>,
    /// Pruebas que se dibujan línea a línea en vez de laminar una pieza.
    pub drawing: Option<Drawing>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    pub pattern: bool,
    pub start: f64,
    pub step: f64,
    pub count: usize,
    /// Trazos de los números, ya colocados.
    pub labels: Vec<Vec<[f64; 2]>>,
}

impl Test {
    pub fn band(&self, z: f64) -> Option<&Band> {
        self.bands.iter().rev().find(|b| b.from < z - 1e-6)
    }

    pub fn at(&self, z: f64) -> Tune {
        self.band(z).map(|b| b.tune.clone()).unwrap_or_default()
    }

    /// Frenar por el tiempo mínimo de capa falsearía la prueba.
    pub fn fixed_speed(&self) -> bool {
        !self.advances.is_empty() || self.bands.iter().any(|b| b.tune.speed.is_some() || b.tune.flow_rate.is_some() || b.tune.acceleration.is_some() || b.tune.advance.is_some() || !b.tune.code.is_empty())
    }
}

/// Qué muestra la interfaz de cada prueba.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub id: &'static str,
    pub group: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    pub unit: &'static str,
    pub start: f64,
    pub end: f64,
    pub step: f64,
    /// Altura de cada escalón, o 0 si la prueba no va por alturas.
    pub height: f64,
    /// Ajuste que recibe el resultado: `filament.nozzleTemp`. Vacío si va en el firmware.
    pub target: &'static str,
    /// El resultado es un cambio en % sobre el valor actual.
    pub relative: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Spec {
    pub id: String,
    pub start: f64,
    pub end: f64,
    pub step: f64,
}

pub struct Built {
    pub objects: Vec<(String, Mesh, Overrides)>,
    pub test: Test,
}

/// Todas las pruebas, con valores de partida para esta impresora y este filamento.
pub fn catalog(s: &Settings) -> Vec<Info> {
    let (p, f, q) = (&s.printer, &s.filament, &s.process);
    let t = |id, group, name, help, unit, range: (f64, f64, f64), height, target| Info { id, group, name, help, unit, start: range.0, end: range.1, step: range.2, height, target, relative: false };
    let temp = (f.nozzle_temp as f64 / 5.0).round() * 5.0;
    let direct = p.retraction_length <= 2.0;
    let klipper = p.flavor == Flavor::Klipper;
    vec![
        t("temp", "Filamento", "Torre de temperatura", "Cada bloque se imprime a la temperatura que lleva escrita. Elige el que tenga mejor puente, voladizo y texto.", "°C", (temp + 15.0, temp - 15.0, 5.0), 10.0, "filament.nozzleTemp"),
        Info { relative: true, ..t("flowCoarse", "Filamento", "Flujo, primera pasada", "Nueve placas con más o menos plástico. Elige la de superficie más lisa.", "%", (-20.0, 20.0, 5.0), 0.0, "filament.flowRatio") },
        Info { relative: true, ..t("flowFine", "Filamento", "Flujo, segunda pasada", "Igual que la anterior, con pasos de 1 %. Guarda antes el resultado de la primera.", "%", (-9.0, 0.0, 1.0), 0.0, "filament.flowRatio") },
        t("advanceLine", "Filamento", "Avance de presión, líneas", "Cada línea va lenta, rápida y lenta. Elige la que mantenga el mismo ancho en los cambios.", "K", if direct { (0.0, 0.1, 0.005) } else { (0.0, 1.0, 0.05) }, 0.0, "filament.pressureAdvance"),
        t("advancePattern", "Filamento", "Avance de presión, esquinas", "Cada grupo de ángulos usa un valor. Elige el de punta más afilada y sin hueco.", "K", if direct { (0.0, 0.08, 0.005) } else { (0.0, 1.0, 0.05) }, 0.0, "filament.pressureAdvance"),
        t("advanceTower", "Filamento", "Avance de presión, torre", "El valor aumenta con la altura. Mide dónde quedan mejor las esquinas.", "K", if direct { (0.0, 0.1, 0.002) } else { (0.0, 1.0, 0.02) }, 1.0, "filament.pressureAdvance"),
        t("flowRate", "Filamento", "Caudal máximo", "El caudal aumenta con la altura. Mide dónde empieza a faltar plástico y resta un 10 %.", "mm³/s", (5.0, (f.max_volumetric_speed * 1.6).max(20.0).round(), 0.5), 1.0, "filament.maxVolumetricSpeed"),
        t("retraction", "Filamento", "Retracción", "Dos columnas con la retracción cada vez mayor. Elige la primera altura sin hilos.", "mm", if direct { (0.0, 2.0, 0.1) } else { (1.0, 6.0, 0.2) }, 1.0, "printer.retractionLength"),
        t("retractionSpeed", "Filamento", "Velocidad de retracción", "Como la anterior, con la velocidad cada vez mayor.", "mm/s", (20.0, 80.0, 5.0), 3.0, "printer.retractionSpeed"),
        t("fan", "Filamento", "Ventilador", "Torre con voladizos y puentes en la que el ventilador aumenta con la altura.", "%", (0.0, 100.0, 20.0), 10.0, "filament.fanPercent"),
        t("vfa", "Movimiento", "Marcas verticales finas (VFA)", "La velocidad de pared aumenta con la altura. Busca las velocidades sin rayas regulares.", "mm/s", (40.0, 200.0, 10.0), 5.0, "process.outerWallSpeed"),
        t("speed", "Movimiento", "Torre de velocidad", "Sirve también para buscar el límite: sube el valor final hasta que la impresora pierda pasos o calidad.", "mm/s", (50.0, (q.outer_wall_speed * 2.5).clamp(200.0, 600.0).round(), 50.0), 5.0, "process.outerWallSpeed"),
        t("acceleration", "Movimiento", "Torre de aceleración", "Sirve también para buscar el límite. Mira el eco que queda después de cada esquina.", "mm/s²", (500.0, (p.acceleration * 2.0).clamp(5000.0, 20_000.0).round(), 500.0), 5.0, "process.outerWallAcceleration"),
        t("deceleration", "Movimiento", "Desaceleración", "Cambia el límite de frenada de Klipper (ACCEL_TO_DECEL). Solo con Klipper.", "mm/s²", (500.0, 5000.0, 500.0), 5.0, ""),
        t("jerk", "Movimiento", "Esquinas: sacudida", "Cambia la velocidad máxima en las esquinas. Elige la altura con esquinas limpias y sin eco.", "mm/s", (1.0, 20.0, 1.0), 5.0, "printer.jerk"),
        t("junction", "Movimiento", "Esquinas: desviación de unión", "Solo para Marlin con «junction deviation».", "mm", (0.0, 0.25, 0.01), 2.0, ""),
        t("arcs", "Movimiento", "Curvas", "Columnas redondas de varios diámetros, cada vez más rápido. Busca facetas o vibraciones en las curvas.", "mm/s", (50.0, 300.0, 50.0), 5.0, "process.outerWallSpeed"),
        t("shaperX", "Movimiento", "Resonancia en X, frecuencia", "Cambia la frecuencia de compensación con la altura. Mide dónde desaparece el eco en las caras que se imprimen a lo largo de Y y ponla en el firmware.", "Hz", (15.0, 110.0, 1.0), 0.8, ""),
        t("shaperY", "Movimiento", "Resonancia en Y, frecuencia", "Lo mismo para el eje Y.", "Hz", (15.0, 110.0, 1.0), 0.8, ""),
        t("damping", "Movimiento", "Resonancia, amortiguación", "Pon antes la frecuencia correcta en el firmware. Cambia la amortiguación con la altura.", if klipper { "ζ" } else { "D" }, (0.0, 0.5, 0.01), 1.0, ""),
    ]
}

fn slab(x0: f64, y0: f64, z0: f64, x1: f64, y1: f64, z1: f64) -> Mesh {
    Mesh::cuboid(DVec3::new(x0, y0, z0), DVec3::new(x1, y1, z1))
}

/// Anillo de lado recto o curvo: el contorno exterior menos el mismo hacia dentro.
fn prism(points: &[DVec2], h: f64) -> Mesh {
    extrude(&[points.to_vec()], 0.0, h)
}

pub fn short(v: f64) -> String {
    let t = format!("{v:.4}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Bloques con puente, voladizo de 45° y el valor en relieve.
fn block_tower(values: &[f64], h: f64, font: &Font) -> Result<Mesh> {
    let mut m = slab(-29.0, -8.0, 0.0, 29.0, 8.0, 1.0);
    for (i, v) in values.iter().enumerate() {
        let z = 1.0 + i as f64 * h;
        // Dos columnas y un dintel.
        m.append(&slab(-25.0, -5.0, z, -9.0, 5.0, z + h));
        m.append(&slab(13.0, -5.0, z, 21.0, 5.0, z + h));
        m.append(&slab(-9.0, -5.0, z + h - 1.6, 13.0, 5.0, z + h));
        // Cuña que sale hacia la derecha.
        let wedge: Poly = vec![DVec2::new(21.0, z + h - 5.0), DVec2::new(25.0, z + h - 1.0), DVec2::new(25.0, z + h), DVec2::new(21.0, z + h)];
        let side = extrude(&[wedge], -5.0, 5.0);
        // Del plano XY al XZ.
        m.append(&side.transformed(&DMat4::from_cols_array(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0])));
        let mut text = font.text(&short(*v), (h * 0.55).min(5.5), 0.0)?;
        fit(&mut text, None);
        let at = on_face(DVec3::new(-17.0, -5.0, z + h / 2.0), DVec3::NEG_Y, 0.0);
        m.append(&extrude(&text, -0.4, 0.6).transformed(&at));
    }
    Ok(m)
}

fn star(r: f64) -> Vec<DVec2> {
    // Esquinas de 90°, 135° y 45° en un mismo contorno.
    [(-1.0, -1.0), (0.2, -1.0), (1.0, -0.2), (1.0, 1.0), (0.0, 0.2), (-1.0, 1.0)].map(|(x, y)| DVec2::new(x * r, y * r)).to_vec()
}

fn round(center: DVec2, r: f64, n: usize) -> Vec<DVec2> {
    (0..n).map(|i| center + DVec2::from_angle(TAU * i as f64 / n as f64) * r).collect()
}

/// Escalones de una prueba. El final siempre entra aunque el paso no sea exacto.
pub fn steps(spec: &Spec) -> Result<Vec<f64>> {
    if ![spec.start, spec.end, spec.step].iter().all(|v| v.is_finite()) || spec.step.abs() < 1e-6 {
        return Err("El paso de la prueba debe ser mayor que cero.".into());
    }
    let n = ((spec.end - spec.start).abs() / spec.step.abs() + 1e-6).floor() as usize + 1;
    if !(2..=400).contains(&n) {
        return Err(format!("Con esos valores salen {n} escalones. Deben ser entre 2 y 400."));
    }
    let d = spec.step.abs().copysign(spec.end - spec.start);
    Ok((0..n).map(|i| ((spec.start + d * i as f64) * 1e6).round() / 1e6).collect())
}

pub fn build(spec: &Spec, s: &Settings, font: &Font) -> Result<Built> {
    let info = catalog(s).into_iter().find(|i| i.id == spec.id).ok_or("Esa prueba no existe.")?;
    let v = steps(spec)?;
    let (p, q) = (&s.printer, &s.process);
    let (nozzle, h) = (p.nozzle_diameter, info.height);
    let limit = |lo: f64, hi: f64| if v.iter().all(|x| (lo..=hi).contains(x)) { Ok(()) } else { Err(format!("Los valores de «{}» deben estar entre {} y {}.", info.name, short(lo), short(hi))) };
    let total = h * v.len() as f64 + if matches!(info.id, "temp" | "fan") { 1.0 } else { 0.0 };
    if total > p.max_z {
        return Err(format!("La prueba mediría {total:.0} mm de alto y la impresora admite {:.0}. Usa menos escalones.", p.max_z));
    }
    let set = |list: &[(&str, Value)]| -> Overrides { list.iter().map(|(k, v)| (k.to_string(), v.clone())).collect() };
    let one_wall = |fast: f64| set(&[("wallLoops", json!(1)), ("infillDensity", json!(0)), ("topShellLayers", json!(0)), ("bottomShellLayers", json!(1)), ("brimWidth", json!(5)), ("outerWallSpeed", json!(fast)), ("support", json!("none"))]);
    let two_walls = { let mut o = one_wall(q.outer_wall_speed.max(100.0)); o.insert("wallLoops".into(), json!(2)); o };
    let bands = |base: f64, f: &dyn Fn(f64) -> Tune| v.iter().enumerate().map(|(i, x)| Band { from: if i == 0 { 0.0 } else { base + i as f64 * h }, tune: f(*x) }).collect::<Vec<_>>();
    let mut test = Test { name: info.name.into(), ..Default::default() };
    let single = |m: Mesh, o: Overrides| vec![(info.name.to_string(), m, o)];
    let objects = match info.id {
        "temp" => {
            limit(150.0, 500.0)?;
            test.bands = bands(1.0, &|x| Tune { temp: Some(x.round() as u32), ..Default::default() });
            single(block_tower(&v, h, font)?, set(&[("support", json!("none")), ("brimWidth", json!(5)), ("infillDensity", json!(15))]))
        }
        "fan" => {
            limit(0.0, 100.0)?;
            test.bands = bands(1.0, &|x| Tune { fan: Some(x.round() as u32), ..Default::default() });
            single(block_tower(&v, h, font)?, set(&[("support", json!("none")), ("brimWidth", json!(5)), ("infillDensity", json!(15))]))
        }
        "flowCoarse" | "flowFine" => {
            limit(-40.0, 40.0)?;
            v.iter().map(|x| {
                let z = q.first_layer_height + q.layer_height * 6.0;
                let mut m = slab(0.0, 0.0, 0.0, 30.0, 30.0, z);
                // Pestaña con el valor, más baja que la placa.
                let low = q.first_layer_height + q.layer_height;
                m.append(&slab(8.0, -9.0, 0.0, 22.0, 1.0, low));
                let mut text = font.text(&if *x > 0.0 { format!("+{}", short(*x)) } else { short(*x) }, 5.5, 0.0)?;
                fit(&mut text, None);
                m.append(&extrude(&text, low - 0.1, low + q.layer_height * 2.0).transformed(&DMat4::from_translation(DVec3::new(15.0, -4.8, 0.0))));
                let o = set(&[("flow", json!(1.0 + x / 100.0)), ("infillDensity", json!(35)), ("topShellLayers", json!(5)), ("bottomShellLayers", json!(1)), ("wallLoops", json!(3)), ("ironing", json!("none")), ("support", json!("none")), ("topSpeed", json!(q.top_speed.min(100.0))), ("brimWidth", json!(0))]);
                Ok((format!("Flujo {}{} %", if *x > 0.0 { "+" } else { "" }, short(*x)), m, o))
            }).collect::<Result<Vec<_>>>()?
        }
        "advanceLine" | "advancePattern" => {
            limit(0.0, 2.0)?;
            let pattern = info.id == "advancePattern";
            let mut labels = Vec::new();
            for (i, x) in v.iter().enumerate().filter(|(i, _)| i % 2 == 0) {
                let mut t = font.text(&short(*x), if pattern { 3.5 } else { 3.0 }, 0.2)?;
                fit(&mut t, None);
                let (at, turn) = label_spot(pattern, i, nozzle);
                labels.extend(t.iter().map(|p| p.iter().chain(p.first()).map(|c| { let c = turn.rotate(*c) + at; [c.x, c.y] }).collect::<Vec<_>>()));
            }
            test.drawing = Some(Drawing { pattern, start: v[0], step: v[1] - v[0], count: v.len(), labels });
            test.advances = v.iter().enumerate().flat_map(|(i, k)| if pattern { vec![(i as u16 + 1, *k)] } else { vec![(2 * i as u16 + 1, *k), (2 * i as u16 + 2, *k)] }).collect();
            let size = drawing_size(test.drawing.as_ref().expect("recién creado"), nozzle);
            if size.x > p.bed_x - 4.0 || size.y > p.bed_y - 4.0 {
                return Err(format!("La prueba ocuparía {:.0} × {:.0} mm y no cabe en la placa. Usa menos pasos.", size.x, size.y));
            }
            vec![]
        }
        "advanceTower" => {
            limit(0.0, 2.0)?;
            test.bands = bands(0.0, &|x| Tune { advance: Some(x), ..Default::default() });
            single(prism(&star(25.0), total), two_walls)
        }
        "flowRate" => {
            limit(0.5, 500.0)?;
            test.bands = bands(0.0, &|x| Tune { flow_rate: Some(x), ..Default::default() });
            // Contorno largo y suave para que alcance la velocidad pedida.
            let wave: Vec<DVec2> = round(DVec2::ZERO, 1.0, 180).iter().map(|u| *u * DVec2::new(45.0, 28.0) * (1.0 + 0.04 * (8.0 * u.y.atan2(u.x)).cos())).collect();
            let mut o = one_wall(200.0);
            // Línea ancha y capa alta: más caudal sin pasar de la velocidad de la máquina.
            o.extend(set(&[("layerHeight", json!((nozzle * 0.5 * 100.0).round() / 100.0)), ("outerWallLineWidth", json!(nozzle * 1.75))]));
            single(prism(&wave, total), o)
        }
        "retraction" | "retractionSpeed" => {
            let len = info.id == "retraction";
            limit(if len { 0.0 } else { 1.0 }, if len { 20.0 } else { 300.0 })?;
            test.bands = bands(1.0, &|x| if len { Tune { retraction: Some(x), ..Default::default() } } else { Tune { retraction_speed: Some(x), ..Default::default() } });
            let mut m = slab(-35.0, -8.0, 0.0, 35.0, 8.0, 1.0);
            for x in [-25.0, 25.0] {
                m.append(&Mesh::cylinder(6.0, 0.0, total + 1.0, 64).transformed(&DMat4::from_translation(DVec3::new(x, 0.0, 0.0))));
            }
            single(m, set(&[("wallLoops", json!(2)), ("infillDensity", json!(0)), ("topShellLayers", json!(3)), ("seam", json!("aligned")), ("support", json!("none"))]))
        }
        "vfa" | "speed" => {
            limit(1.0, 2000.0)?;
            test.bands = bands(0.0, &|x| Tune { speed: Some(x), ..Default::default() });
            // Ocho caras: cada par usa los motores de una forma distinta.
            single(prism(&round(DVec2::ZERO, if info.id == "vfa" { 40.0 } else { 45.0 }, 8), total), one_wall(100.0))
        }
        "acceleration" => {
            limit(50.0, 100_000.0)?;
            test.bands = bands(0.0, &|x| Tune { acceleration: Some(x), ..Default::default() });
            single(prism(&star(35.0), total), one_wall(q.outer_wall_speed.max(200.0)))
        }
        "arcs" => {
            limit(1.0, 2000.0)?;
            test.bands = bands(0.0, &|x| Tune { speed: Some(x), ..Default::default() });
            let mut m = Mesh::default();
            for (x, r) in [(0.0, 25.0), (40.0, 12.0), (60.0, 5.0)] {
                m.append(&prism(&round(DVec2::new(x, 0.0), r, 256), total));
            }
            single(m, one_wall(100.0))
        }
        "deceleration" | "jerk" | "junction" | "shaperX" | "shaperY" | "damping" => {
            limit(0.0, 100_000.0)?;
            let code = |x: f64| -> Result<String> {
                let x = short(x);
                Ok(match (info.id, p.flavor) {
                    ("deceleration", Flavor::Klipper) => format!("SET_VELOCITY_LIMIT ACCEL_TO_DECEL={x}"),
                    ("jerk", Flavor::Marlin) => format!("M205 X{x} Y{x}"),
                    ("jerk", Flavor::Klipper) => format!("SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY={x}"),
                    ("jerk", Flavor::Reprap) => { let v = short(x.parse::<f64>().unwrap_or(0.0) * 60.0); format!("M566 X{v} Y{v}") }
                    ("junction", Flavor::Marlin) => format!("M205 J{x}"),
                    ("shaperX", Flavor::Marlin) => format!("M593 X F{x}"),
                    ("shaperY", Flavor::Marlin) => format!("M593 Y F{x}"),
                    ("shaperX", Flavor::Klipper) => format!("SET_INPUT_SHAPER SHAPER_FREQ_X={x}"),
                    ("shaperY", Flavor::Klipper) => format!("SET_INPUT_SHAPER SHAPER_FREQ_Y={x}"),
                    ("shaperX" | "shaperY", Flavor::Reprap) => format!("M593 F{x}"),
                    ("damping", Flavor::Marlin) => format!("M593 D{x}"),
                    ("damping", Flavor::Klipper) => format!("SET_INPUT_SHAPER DAMPING_RATIO_X={x} DAMPING_RATIO_Y={x}"),
                    ("damping", Flavor::Reprap) => format!("M593 S{x}"),
                    _ => return Err(format!("«{}» no existe en el firmware de esta impresora.", info.name)),
                })
            };
            let codes = v.iter().map(|x| code(*x)).collect::<Result<Vec<_>>>()?;
            test.bands = codes.into_iter().enumerate().map(|(i, code)| Band { from: i as f64 * h, tune: Tune { code, ..Default::default() } }).collect();
            // Paredes largas a buena velocidad para que se vea el eco.
            single(prism(&star(40.0), total), one_wall(q.outer_wall_speed.max(200.0)))
        }
        _ => return Err("Esa prueba no existe.".into()),
    };
    Ok(Built { objects, test })
}

const LINE_GAP: f64 = 4.0;
const SIDE: f64 = 28.0;
const NEST: usize = 3;

/// Ancho que ocupa cada grupo de ángulos a lo largo de X.
fn pitch(nozzle: f64) -> f64 {
    NEST as f64 * nozzle * 1.125 / FRAC_1_SQRT_2 + 2.5
}

/// Dónde va el número de un paso y cómo se gira, en coordenadas del dibujo.
fn label_spot(pattern: bool, i: usize, nozzle: f64) -> (DVec2, DVec2) {
    if pattern {
        (DVec2::new(4.0 + i as f64 * pitch(nozzle), SIDE * 2.0 * FRAC_1_SQRT_2 + 9.0), DVec2::Y)
    } else {
        (DVec2::new(92.0, i as f64 * LINE_GAP + 2.0), DVec2::X)
    }
}

fn drawing_size(d: &Drawing, nozzle: f64) -> DVec2 {
    if d.pattern {
        DVec2::new(4.0 + d.count as f64 * pitch(nozzle) + SIDE * FRAC_1_SQRT_2 + 2.0, SIDE * 2.0 * FRAC_1_SQRT_2 + 18.0)
    } else {
        DVec2::new(100.0, d.count as f64 * LINE_GAP + 2.0)
    }
}

/// Trayectorias de las pruebas de líneas, centradas en la placa.
fn draw(d: &Drawing, s: &Settings) -> Sliced {
    let (p, q) = (&s.printer, &s.process);
    let w = p.nozzle_diameter * 1.125;
    let at = (DVec2::new(p.bed_x, p.bed_y) - drawing_size(d, p.nozzle_diameter)) / 2.0;
    let slow = q.first_layer_speed.min(30.0);
    let fast = q.outer_wall_speed.max(q.inner_wall_speed).max(100.0);
    let with = |v: f64, first: f64| Process { outer_wall_speed: v, inner_wall_speed: v, first_layer_speed: first, ..q.clone() };
    let path = |role: Role, pts: Vec<DVec2>, process: usize, height: f64| ToolPath { height, process: process as u16, tool: 1, ..ToolPath::new(role, pts.into_iter().map(|c| c + at).collect(), w) };
    let mut processes = vec![with(slow, slow)];
    let h = q.first_layer_height;
    let mut paths: Vec<ToolPath> = Vec::new();
    let labels = |out: &mut Vec<ToolPath>, h: f64| out.extend(d.labels.iter().filter(|l| l.len() > 2).map(|l| path(Role::InnerWall, l.iter().map(|c| DVec2::from(*c)).collect(), 0, h)));
    let mut layers = Vec::new();
    if d.pattern {
        let size = drawing_size(d, p.nozzle_diameter);
        for k in 0..2 {
            let m = k as f64 * w;
            let (a, b) = (DVec2::splat(m), DVec2::new(size.x - m, size.y - 14.0 - m));
            paths.push(path(Role::InnerWall, vec![a, DVec2::new(b.x, a.y), b, DVec2::new(a.x, b.y), a], 0, h));
        }
        processes.extend((0..d.count).map(|_| with(fast, slow)));
        let mut z = h;
        for layer in 0..4 {
            let height = if layer == 0 { h } else { q.layer_height };
            z += if layer == 0 { 0.0 } else { height };
            for i in 0..d.count {
                for n in 0..NEST {
                    let x = 4.0 + i as f64 * pitch(p.nozzle_diameter) + n as f64 * w / FRAC_1_SQRT_2;
                    let (y0, leg) = (3.0 * w, SIDE * FRAC_1_SQRT_2);
                    paths.push(path(Role::OuterWall, vec![DVec2::new(x, y0), DVec2::new(x + leg, y0 + leg), DVec2::new(x, y0 + 2.0 * leg)], i + 1, height));
                }
            }
            if layer < 2 {
                labels(&mut paths, height);
            }
            layers.push(Layer { z, height, paths: std::mem::take(&mut paths) });
        }
    } else {
        for i in 0..d.count {
            let y = i as f64 * LINE_GAP + 2.0;
            processes.push(with(slow, slow));
            processes.push(with(fast, fast));
            let x = |a: f64, b: f64| vec![DVec2::new(a, y), DVec2::new(b, y)];
            for (a, b, k) in [(4.0, 24.0, 1), (24.0, 64.0, 2), (64.0, 84.0, 1)] {
                paths.push(path(Role::OuterWall, x(a, b), 2 * i + k, h));
            }
        }
        // Marcas donde cambia la velocidad y un borde para cebar la boquilla.
        let top = d.count as f64 * LINE_GAP + 1.0;
        let mut marks = vec![path(Role::InnerWall, vec![DVec2::new(1.0, 0.0), DVec2::new(1.0, top)], 0, h)];
        marks.extend([24.0, 64.0].map(|x| path(Role::InnerWall, vec![DVec2::new(x, top), DVec2::new(x, top + 3.0)], 0, h)));
        marks.append(&mut paths);
        labels(&mut marks, h);
        layers.push(Layer { z: h, height: h, paths: marks });
    }
    Sliced { layers, processes, warnings: vec![] }
}

/// Lamina una cama: sus piezas o el dibujo de su prueba.
pub fn slice(items: &[Item], s: &Settings) -> Result<Sliced> {
    match s.test.as_ref().and_then(|t| t.drawing.as_ref()) {
        Some(d) => {
            s.validate()?;
            if !items.is_empty() {
                return Err("Esta cama tiene una prueba de líneas: mueve las piezas a otra cama o quita la prueba.".into());
            }
            Ok(draw(d, s))
        }
        None if items.iter().any(|i| growth(i, s) != DVec3::ONE) => slice_items(&items.iter().map(|i| grown(i, s)).collect::<Vec<_>>(), s),
        None => slice_items(items, s),
    }
}

/// Cuánto hay que agrandar una pieza para que mida lo justo al enfriarse.
fn growth(i: &Item, s: &Settings) -> DVec3 {
    let f = s.fil(i.filament);
    let xy = 100.0 / f.shrink_xy.clamp(50.0, 150.0);
    DVec3::new(xy, xy, 100.0 / f.shrink_z.clamp(50.0, 150.0))
}

/// Crece desde el centro de su base.
fn grown(i: &Item, s: &Settings) -> Item {
    let (mut out, k) = (i.clone(), growth(i, s));
    let Some(b) = i.mesh.bounds() else { return out };
    let c = DVec3::new((b.min[0] + b.max[0]) / 2.0, (b.min[1] + b.max[1]) / 2.0, 0.0);
    let m = DMat4::from_translation(c) * DMat4::from_scale(k) * DMat4::from_translation(-c);
    out.mesh = i.mesh.transformed(&m);
    out.volumes.iter_mut().for_each(|v| v.mesh = v.mesh.transformed(&m));
    out.paint.iter_mut().flatten().for_each(|t| t.1 = t.1.map(|v| m.transform_point3(v)));
    out.heights.iter_mut().for_each(|h| h[0] *= k.z);
    out
}
