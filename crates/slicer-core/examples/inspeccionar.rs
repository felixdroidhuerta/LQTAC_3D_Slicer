//! Diagnóstico por consola: `cargo run --release --example inspeccionar -- modelo.3mf [...]`

use slicer_core::{color, gcode, profile::Settings, project::Project};

fn main() {
    for path in std::env::args().skip(1) {
        println!("\n== {path}");
        if let Err(e) = inspect(&path) {
            println!("   ERROR: {e}");
        }
    }
}

fn inspect(path: &str) -> slicer_core::Result<()> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut s = Settings::default();
    (s.printer.bed_x, s.printer.bed_y) = (350.0, 350.0);
    let mut p = Project::default();
    let t = std::time::Instant::now();
    for w in p.import(path, &data, &s)? {
        println!("   aviso: {w}");
    }
    println!("   importado en {:?}; paleta {:?}", t.elapsed(), p.scene().palette);
    let ids: Vec<u64> = p.scene().objects.iter().map(|o| o.id).collect();
    for id in ids {
        let o = p.scene().object(id)?.clone();
        let a = color::analyze(&o);
        println!("   «{}» {:?} filamentos {:?}: {}", o.name, a.class, a.filaments, a.message);
        for q in &o.parts {
            let r = q.mesh.report();
            println!("      {} · f{} · {} tri · {:.1} mm³ · cerrado {}", q.name, q.filament, r.triangles, r.volume_mm3, r.watertight);
        }
        if a.class == color::SeparationClass::DiscreteColorVolumes {
            let t = std::time::Instant::now();
            match p.propose_separation(id, true) {
                Ok(rs) => {
                    for r in rs {
                        println!("      → {} · {:.1} mm³ · cerrado {} · recortado {:.2} · {:?}", r.name, r.report.volume_mm3, r.report.watertight, r.trimmed_mm3, r.warnings);
                    }
                }
                Err(e) => println!("      → {e}"),
            }
            println!("      separación en {:?}", t.elapsed());
            p.cancel();
        }
    }
    let t = std::time::Instant::now();
    let r = p.slice(&s)?;
    let (g, st) = gcode::generate(&r, &s).unwrap();
    println!("   laminado en {:?}: {} capas, {:.1} g, {}, {} KB, avisos {:?}", t.elapsed(), st.layers, st.filament_g, gcode::human_time(st.time_s), g.len() / 1024, r.warnings);
    Ok(())
}
