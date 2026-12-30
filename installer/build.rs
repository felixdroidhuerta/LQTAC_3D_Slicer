//! Copia los dibujos de Slicy a la interfaz del instalador y comprueba la carga que prepara
//! `build/build-installer.ps1`.
use std::{fs, path::Path};

fn main() {
    let (app, ui) = (Path::new("../ui/assets"), Path::new("ui/assets"));
    let copy = |from: &str, to: &str| {
        let (from, to) = (app.join(from), ui.join(to));
        println!("cargo:rerun-if-changed={}", from.display());
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(&from, to).unwrap_or_else(|e| panic!("No se pudo copiar {}: {e}", from.display()));
    };
    for n in ["reposo", "saludo", "escuchando", "pensando", "procesando", "hablando", "exito", "aviso", "error", "durmiendo"] {
        copy(&format!("slicy/{n}.webp"), &format!("slicy/{n}.webp"));
        copy(&format!("slicy/quieto/{n}.webp"), &format!("slicy/quieto/{n}.webp"));
    }
    copy("carga/fondo.webp", "fondo.webp");
    copy("carga/icono.webp", "icono.webp");
    copy("fonts/Oxanium-VariableFont_wght.ttf", "Oxanium.ttf");
    for f in ["programa.zip", "webview2-setup.exe"] {
        println!("cargo:rerun-if-changed=payload/{f}");
        assert!(Path::new("payload").join(f).exists(), "Falta payload/{f}. Crea el instalador con build\\build-installer.ps1");
    }
    tauri_build::build();
}
