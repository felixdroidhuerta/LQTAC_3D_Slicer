//! Lee piezas en cualquier formato y dice cómo han quedado: `leer archivo...`
use slicer_core::{profile::Settings, project::Project};

fn main() {
    let s = Settings::default();
    for path in std::env::args().skip(1) {
        let name = std::path::Path::new(&path).file_name().unwrap().to_string_lossy().into_owned();
        let t = std::time::Instant::now();
        let mut p = Project::default();
        match p.import(&name, &std::fs::read(&path).unwrap(), &s) {
            Err(e) => println!("{name}: ERROR {e}"),
            Ok(w) => {
                let ms = t.elapsed().as_millis();
                for o in &p.scene().objects {
                    for part in &o.parts {
                        let (r, b) = (part.mesh.report(), part.mesh.bounds().unwrap());
                        let size: Vec<String> = (0..3).map(|i| format!("{:.2}", b.max[i] - b.min[i])).collect();
                        println!("{name} «{}»: {} tri, vol {:.2}, área {:.2}, {} mm, cerrada {}, abiertas {}, raras {}, invertidas {}, {ms} ms {w:?}", part.name, r.triangles, r.volume_mm3, r.area_mm2, size.join("×"), r.watertight, r.open_edges, r.non_manifold_edges, r.flipped_edges);
                    }
                }
            }
        }
    }
}
