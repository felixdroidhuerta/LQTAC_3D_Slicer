//! Lector de G-code para la vista previa: el nuestro y el de otros laminadores.

use crate::{gcode::path_time, slice::Role, Result};
use glam::{DVec2, DVec3};
use serde::Serialize;
use std::{collections::BTreeMap, f64::consts::PI};

/// Valores por tramo: x0 y0 z0 x1 y1 z1, alto, ancho, tipo, filamento, velocidad (mm/s),
/// caudal (mm³/s), ventilador (%) y temperatura.
pub const FIELDS: usize = 14;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerInfo {
    pub z: f64,
    pub height: f64,
    /// Tramos, viajes y marcas acumulados al acabar la capa.
    pub segments: u32,
    pub travels: u32,
    pub marks: u32,
    pub time_s: f64,
    /// Línea del archivo en la que empieza.
    pub line: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Retract = 0,
    Unretract,
    Seam,
    FilamentChange,
    Pause,
    Custom,
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub segments: Vec<f32>,
    /// x0 y0 z0 x1 y1 z1 de cada viaje.
    pub travels: Vec<f32>,
    /// x y z y tipo.
    pub marks: Vec<f32>,
    pub layers: Vec<LayerInfo>,
    pub filament_mm: BTreeMap<u8, f64>,
    pub time_s: f64,
}

/// Tipo de línea a partir del nombre que le dan los distintos laminadores.
fn role_of(name: &str) -> Option<Role> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "skirt" | "skirt/brim" => Role::Skirt,
        "brim" => Role::Brim,
        "support" | "support material" | "support transition" => Role::Support,
        "support interface" | "support material interface" | "support-interface" => Role::SupportInterface,
        "inner wall" | "perimeter" | "wall-inner" | "inner perimeter" => Role::InnerWall,
        "outer wall" | "external perimeter" | "wall-outer" | "outer perimeter" => Role::OuterWall,
        "sparse infill" | "internal infill" | "fill" | "infill" => Role::Sparse,
        "internal solid infill" | "solid infill" | "skin" | "solid layer" => Role::Solid,
        "bottom surface" => Role::Bottom,
        "top surface" | "top solid infill" => Role::Top,
        "bridge" | "bridge infill" => Role::Bridge,
        "internal bridge" => Role::InternalBridge,
        "gap infill" | "gap fill" => Role::GapFill,
        "ironing" => Role::Ironing,
        "overhang wall" | "overhang perimeter" => Role::Overhang,
        "prime tower" | "wipe tower" | "prime-tower" => Role::PrimeTower,
        "custom" => Role::Skirt,
        _ => return None,
    })
}

struct State {
    pos: DVec3,
    e: f64,
    f: f64,
    accel: f64,
    jerk: f64,
    absolute: bool,
    absolute_e: bool,
    offset: DVec3,
    tool: u8,
    fan: f64,
    temp: f64,
    role: Role,
    width: f64,
    height: f64,
    unit: f64,
    /// Trayectoria en curso para calcular su tiempo.
    run: Vec<DVec2>,
    run_f: f64,
    printing: bool,
    retracted: f64,
}

pub fn read(text: &str, diameter: f64) -> Result<View> {
    let area = PI * diameter * diameter / 4.0;
    let mut v = View::default();
    let mut s = State {
        pos: DVec3::ZERO, e: 0.0, f: 1800.0, accel: 1000.0, jerk: 8.0, absolute: true, absolute_e: true, offset: DVec3::ZERO, tool: 1, fan: 0.0, temp: 0.0,
        role: Role::Skirt, width: 0.0, height: 0.0, unit: 1.0, run: vec![], run_f: 0.0, printing: false, retracted: 0.0,
    };
    // Sin comentarios de capa, cada altura nueva en la que se extruye es una capa.
    let tagged = text.lines().take(200_000).any(|l| layer_tag(l));
    let mut fresh = false;
    let mut tag_line = 0;
    let mut last_z = 0.0f64;
    let mut started = false;
    // La purga del G-code inicial, antes de la primera marca, forma parte de la primera capa.
    let mut purge = false;
    let flush = |s: &mut State, v: &mut View| {
        if s.run.len() > 1 {
            let t = path_time(&s.run, s.run_f / 60.0, s.accel, s.jerk);
            v.time_s += t;
            if let Some(l) = v.layers.last_mut() {
                l.time_s += t;
            }
        }
        s.run.clear();
    };
    for (n, raw) in text.lines().enumerate() {
        let (code, comment) = raw.split_once(';').map_or((raw, ""), |(a, b)| (a, b));
        if !comment.is_empty() {
            let c = comment.trim();
            let value = |k: &str| c.strip_prefix(k).map(str::trim);
            if layer_tag(raw) {
                fresh = true;
                tag_line = n;
            } else if let Some(x) = value("TYPE:").or(value("FEATURE:")) {
                s.role = role_of(x).unwrap_or(Role::Solid);
            } else if let Some(x) = value("WIDTH:").or(value("LINE_WIDTH:")).and_then(|x| x.parse().ok()) {
                s.width = x;
            } else if let Some(x) = value("HEIGHT:").or(value("LAYER_HEIGHT:")).and_then(|x| x.parse().ok()) {
                s.height = x;
            }
        }
        let code = code.trim();
        if code.is_empty() {
            continue;
        }
        let (cmd, args) = split_command(code);
        let arg = |k: char| args.iter().find(|a| a.0 == k).map(|a| a.1);
        let mark = |s: &State, v: &mut View, m: Mark| v.marks.extend([s.pos.x as f32, s.pos.y as f32, s.pos.z as f32, m as u8 as f32]);
        match cmd {
            ('G', 0..=3) => {
                let from = s.pos;
                let mut to = s.pos;
                for (k, axis) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                    if let Some(x) = arg(axis) {
                        to[k] = x * s.unit + if s.absolute { s.offset[k] } else { from[k] };
                    }
                }
                if let Some(f) = arg('F').filter(|f| *f > 0.0) {
                    if (f * s.unit - s.f).abs() > 1e-6 {
                        flush(&mut s, &mut v);
                    }
                    s.f = f * s.unit;
                }
                let de = arg('E').map_or(0.0, |e| if s.absolute_e { e * s.unit - s.e } else { e * s.unit });
                if s.absolute_e {
                    s.e += de;
                }
                let pts = if cmd.1 >= 2 { arc(from, to, cmd.1 == 2, arg('I').map(|i| i * s.unit), arg('J').map(|j| j * s.unit), arg('R').map(|r| r * s.unit)) } else { vec![to] };
                let moved: f64 = std::iter::once(from).chain(pts.iter().copied()).zip(&pts).map(|(a, b)| a.truncate().distance(b.truncate())).sum();
                let print = de > 1e-9 && moved > 1e-6;
                if de != 0.0 && moved <= 1e-6 {
                    s.pos = to;
                    if de < 0.0 {
                        s.retracted -= de;
                        mark(&s, &mut v, Mark::Retract);
                    } else if s.retracted > 0.0 {
                        s.retracted = 0.0;
                        mark(&s, &mut v, Mark::Unretract);
                    }
                    flush(&mut s, &mut v);
                    v.time_s += de.abs() / (s.f / 60.0).max(0.1);
                    continue;
                }
                if print != s.printing {
                    flush(&mut s, &mut v);
                    s.printing = print;
                }
                if print {
                    let new = if tagged { fresh } else { (to.z - last_z).abs() > 1e-4 };
                    if new || !started {
                        flush(&mut s, &mut v);
                        close(&mut v);
                        let h = if purge { to.z } else { to.z - last_z };
                        let layer = LayerInfo { z: to.z, height: if h > 0.0 { h } else { s.height }, line: if tagged { tag_line } else { n } as u32, ..Default::default() };
                        match v.layers.last_mut() {
                            Some(l) if purge => *l = LayerInfo { time_s: l.time_s, ..layer },
                            _ => v.layers.push(layer),
                        }
                        purge = tagged && !fresh;
                        if !tagged || s.height <= 0.0 {
                            s.height = if h > 0.01 && h < 2.0 { h } else { 0.2 };
                        }
                        (fresh, started, last_z) = (false, true, to.z);
                    }
                    if s.run.is_empty() {
                        s.run.push(from.truncate());
                        if s.role == Role::OuterWall && v.segments.len() >= FIELDS && v.segments[v.segments.len() - FIELDS + 8] != s.role as u8 as f32 || s.role == Role::OuterWall && far(&v, from) {
                            mark(&s, &mut v, Mark::Seam);
                        }
                    }
                    let section = de * area / moved;
                    let width = if s.width > 0.0 { s.width } else { section / s.height + s.height * (1.0 - PI / 4.0) };
                    let speed = s.f / 60.0;
                    let mut a = from;
                    for b in &pts {
                        v.segments.extend([a.x, a.y, a.z, b.x, b.y, b.z, s.height, width, s.role as u8 as f64, s.tool as f64, speed, speed * section, s.fan, s.temp].map(|x| x as f32));
                        a = *b;
                    }
                    *v.filament_mm.entry(s.tool).or_default() += de;
                    s.retracted = 0.0;
                } else {
                    if from != to && started {
                        let mut a = from;
                        for b in &pts {
                            v.travels.extend([a.x, a.y, a.z, b.x, b.y, b.z].map(|x| x as f32));
                            a = *b;
                        }
                    }
                    if s.run.is_empty() {
                        s.run.push(from.truncate());
                    }
                    if moved <= 1e-6 {
                        v.time_s += (to.z - from.z).abs() / (s.f / 60.0).max(0.1);
                    }
                }
                s.run.extend(pts.iter().map(|p| p.truncate()));
                s.run_f = s.f;
                s.pos = to;
            }
            ('G', 20) => s.unit = 25.4,
            ('G', 21) => s.unit = 1.0,
            ('G', 28) => {
                let all = args.is_empty();
                for (k, axis) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                    if all || code.contains(axis) {
                        s.pos[k] = 0.0;
                    }
                }
                s.offset = DVec3::ZERO;
            }
            ('G', 90) => (s.absolute, s.absolute_e) = (true, true),
            ('G', 91) => (s.absolute, s.absolute_e) = (false, false),
            ('G', 92) => {
                for (k, axis) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                    if let Some(x) = arg(axis) {
                        s.offset[k] = s.pos[k] - x * s.unit;
                    }
                }
                if let Some(e) = arg('E') {
                    s.e = e * s.unit;
                }
            }
            ('G', 4) => v.time_s += arg('S').unwrap_or(0.0) + arg('P').unwrap_or(0.0) / 1000.0,
            ('M', 82) => s.absolute_e = true,
            ('M', 83) => s.absolute_e = false,
            ('M', 104 | 109) => s.temp = arg('S').or(arg('R')).filter(|t| *t > 0.0).unwrap_or(s.temp),
            ('M', 106) if arg('P').is_none_or(|p| p <= 1.0) => s.fan = (arg('S').unwrap_or(255.0) / 2.55).min(100.0),
            ('M', 107) => s.fan = 0.0,
            ('M', 204) => {
                if let Some(a) = arg('S').or(arg('P')).filter(|a| *a > 1.0) {
                    flush(&mut s, &mut v);
                    s.accel = a;
                }
            }
            ('M', 205) => s.jerk = arg('X').filter(|j| *j >= 1.0).unwrap_or(s.jerk),
            ('M', 0 | 1 | 25 | 226 | 600 | 601) => mark(&s, &mut v, if cmd.1 == 600 { Mark::FilamentChange } else { Mark::Pause }),
            ('T', t) if t < 32 => {
                if started && t as u8 + 1 != s.tool {
                    mark(&s, &mut v, Mark::FilamentChange);
                }
                s.tool = t as u8 + 1;
            }
            _ if code.eq_ignore_ascii_case("PAUSE") => mark(&s, &mut v, Mark::Pause),
            _ if code.starts_with("SET_VELOCITY_LIMIT") => {
                if let Some(a) = code.split_whitespace().find_map(|w| w.strip_prefix("ACCEL=")).and_then(|a| a.parse::<f64>().ok()) {
                    flush(&mut s, &mut v);
                    s.accel = a.max(1.0);
                }
            }
            _ => {}
        }
    }
    flush(&mut s, &mut v);
    close(&mut v);
    if v.layers.is_empty() {
        return Err("El archivo no tiene movimientos de impresión: no parece G-code de una impresora 3D.".into());
    }
    Ok(v)
}

/// ¿Empieza este trazo lejos del final del anterior?
fn far(v: &View, p: DVec3) -> bool {
    let n = v.segments.len();
    n < FIELDS || (DVec2::new(v.segments[n - FIELDS + 3] as f64, v.segments[n - FIELDS + 4] as f64)).distance(p.truncate()) > 0.05
}

impl View {
    /// Pasa de las coordenadas de la impresora a las de la placa.
    pub fn shift(&mut self, x: f64, y: f64) {
        let (x, y) = (x as f32, y as f32);
        if x == 0.0 && y == 0.0 {
            return;
        }
        for s in self.segments.chunks_mut(FIELDS).map(|s| &mut s[..6]).chain(self.travels.chunks_mut(6)) {
            (s[0], s[1], s[3], s[4]) = (s[0] + x, s[1] + y, s[3] + x, s[4] + y);
        }
        for m in self.marks.chunks_mut(4) {
            (m[0], m[1]) = (m[0] + x, m[1] + y);
        }
    }
}

fn close(v: &mut View) {
    let ends = ((v.segments.len() / FIELDS) as u32, (v.travels.len() / 6) as u32, (v.marks.len() / 4) as u32);
    if let Some(l) = v.layers.last_mut() {
        (l.segments, l.travels, l.marks) = ends;
    }
}

fn layer_tag(l: &str) -> bool {
    let Some(c) = l.trim_start().strip_prefix(';') else { return false };
    let c = c.trim_start();
    c.starts_with("LAYER_CHANGE") || c.starts_with("CHANGE_LAYER") || c.strip_prefix("LAYER:").is_some_and(|x| x.trim().parse::<i32>().is_ok()) || c.starts_with("layer ") && c.contains("Z =")
}

/// `G1 X1 Y2` → (('G', 1), [('X', 1), ('Y', 2)]). Admite órdenes sin espacios.
fn split_command(code: &str) -> ((char, u32), Vec<(char, f64)>) {
    let mut words = Vec::with_capacity(6);
    let bytes = code.as_bytes();
    // Las macros con nombre no llevan parámetros de este tipo.
    if bytes.len() > 1 && bytes[1].is_ascii_alphabetic() || bytes[0] == b'_' {
        return ((' ', 0), words);
    }
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i].to_ascii_uppercase();
        i += 1;
        if !c.is_ascii_uppercase() {
            continue;
        }
        let from = i;
        while i < bytes.len() && (bytes[i].is_ascii_digit() || matches!(bytes[i], b'.' | b'-' | b'+')) {
            i += 1;
        }
        if let Ok(v) = code[from..i].parse::<f64>() {
            words.push((c as char, v));
        }
    }
    if words.is_empty() {
        return ((' ', 0), words);
    }
    let (c, n) = words.remove(0);
    // G1.5 y otros subcódigos no son G1.
    if n < 0.0 || n.fract() != 0.0 { ((' ', 0), words) } else { ((c, n as u32), words) }
}

/// Puntos de un arco G2 (horario) o G3.
fn arc(from: DVec3, to: DVec3, clockwise: bool, i: Option<f64>, j: Option<f64>, r: Option<f64>) -> Vec<DVec3> {
    let (a, b) = (from.truncate(), to.truncate());
    let center = match r {
        Some(r) if i.is_none() && j.is_none() => {
            let d = b - a;
            let h = (r * r - d.length_squared() / 4.0).max(0.0).sqrt() * if (r > 0.0) == clockwise { -1.0 } else { 1.0 };
            (a + b) / 2.0 + d.perp().normalize_or_zero() * h
        }
        _ => a + DVec2::new(i.unwrap_or(0.0), j.unwrap_or(0.0)),
    };
    let radius = a.distance(center);
    if radius < 1e-6 {
        return vec![to];
    }
    let (a0, a1) = ((a - center).to_angle(), (b - center).to_angle());
    let mut sweep = if clockwise { (a0 - a1).rem_euclid(2.0 * PI) } else { (a1 - a0).rem_euclid(2.0 * PI) };
    if a.distance(b) < 1e-6 || sweep < 1e-9 {
        sweep = 2.0 * PI;
    }
    let step = 2.0 * (1.0 - (0.01 / radius).min(1.0)).acos().max(0.02);
    let n = (sweep / step).ceil().clamp(1.0, 720.0) as usize;
    (1..=n)
        .map(|k| {
            let t = k as f64 / n as f64;
            if k == n {
                return to;
            }
            let p = center + DVec2::from_angle(a0 + if clockwise { -sweep } else { sweep } * t) * radius;
            p.extend(from.z + (to.z - from.z) * t)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn la_purga_inicial_no_es_otra_capa() {
        let g = "M83\nG1 X0 Y0 Z0.3\nG1 X50 E3 F1200\n;LAYER_CHANGE\n;HEIGHT:0.2\nG1 X10 Y10 Z0.2\nG1 X30 E1\n;LAYER_CHANGE\nG1 X10 Y10 Z0.4\nG1 X30 E1\n";
        let v = super::read(g, 1.75).unwrap();
        assert_eq!(v.layers.iter().map(|l| (l.z * 10.0).round() as i32).collect::<Vec<_>>(), [2, 4]);
        assert_eq!(v.layers.iter().map(|l| l.segments).collect::<Vec<_>>(), [2, 3]);
        assert!(v.layers[0].time_s > v.layers[1].time_s);
    }
}
