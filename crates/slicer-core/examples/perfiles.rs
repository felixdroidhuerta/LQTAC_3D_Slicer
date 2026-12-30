//! Importa impresoras de todos los fabricantes de una carpeta y lamina un cubo con cada una.
//! Uso: cargo run --release --example perfiles -- <carpeta de perfiles> [máximo por fabricante]
use rayon::prelude::*;
use slicer_core::{gcode, mesh::Mesh, profile::{EventKind, Event, Settings}, slice, vendor::{self, Vendor}};
use glam::DVec3;
use std::collections::BTreeMap;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = vendor::locate(a[1].as_ref()).unwrap();
    let max: usize = a.get(2).map_or(3, |n| n.parse().unwrap());
    let all: Vec<(String, String, bool)> = vendor::vendors(&dir).par_iter().flat_map(|v| {
        let v = Vendor::open(&dir, v).unwrap();
        let list = v.printers();
        let step = (list.len() / max).max(1);
        list.par_iter().step_by(step).take(max).map(|p| {
            let who = format!("{} / {}", v.name, p.name);
            let (lib, w) = match v.import(&p.name) { Ok(x) => x, Err(e) => return (who, format!("IMPORTAR {e}"), false) };
            let Some((f, q)) = lib.filaments.first().zip(lib.processes.first()) else { return (who, format!("SIN filamentos {} o procesos {} · {w:?}", lib.filaments.len(), lib.processes.len()), false) };
            let pr = lib.printers[0].clone();
            let s = Settings { filament: f.clone(), process: q.clone(), more_filaments: vec![lib.filaments[lib.filaments.len() - 1].clone()], colors: vec!["#FFFFFF".into(), "#FF0000".into()],
                events: vec![Event { z: 2.0, kind: EventKind::Pause }], printer: pr, ..Default::default() };
            let c = DVec3::new(s.printer.bed_x / 2.0, s.printer.bed_y / 2.0, 0.0);
            let h = |x: f64, n: u8| { let m = Mesh::cuboid(c + DVec3::new(x, 0.0, 0.0), c + DVec3::new(x + 8.0, 8.0, 3.0)); slice::Item { name: "cubo".into(), mesh: m, filament: n, ..Default::default() } };
            let mut r = match slice::slice_items(&[h(-9.0, 1), h(9.0, 2)], &s) { Ok(r) => r, Err(e) => return (who, format!("LAMINAR {e}"), false) };
            r.warnings.clear();
            match gcode::generate(&r, &s) {
                Ok((g, st)) => (who, format!("{:.0} s {:.2} g {} cambios {} líneas · {w:?}", st.time_s, st.filament_g, st.changes, g.lines().count()), true),
                Err(e) => (who, format!("GCODE {e}"), false),
            }
        }).collect::<Vec<_>>()
    }).collect();
    let bad = all.iter().filter(|x| !x.2).count();
    let mut by: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (w, m, ok) in &all {
        if !ok || a.len() > 3 { by.entry(m.clone()).or_default().push(w); }
    }
    for (m, l) in by { println!("{:3} {m}\n      {}", l.len(), l.iter().take(3).cloned().collect::<Vec<_>>().join(" | ")); }
    println!("{} impresoras, {bad} con error", all.len());
}
