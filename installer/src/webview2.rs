//! Microsoft Edge WebView2: lo necesitan 3D Slicer y su instalador para mostrar sus ventanas.
//! Windows 11 lo trae. Si falta, se instala con el instalador oficial de Microsoft, incluido aquí.
use crate::system::{ask, warn};
use std::{process::Command, time::Duration};
use winreg::{enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE}, RegKey};

const SETUP: &[u8] = include_bytes!("../payload/webview2-setup.exe");
const PAGE: &str = "https://developer.microsoft.com/microsoft-edge/webview2/";

/// Microsoft indica mirar `pv` en estas tres claves; vacía o 0.0.0.0 significa que no está.
fn present() -> bool {
    const CLIENT: &str = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    [(HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node"), (HKEY_LOCAL_MACHINE, "SOFTWARE"), (HKEY_CURRENT_USER, "Software")]
        .iter()
        .any(|(hive, base)| RegKey::predef(*hive).open_subkey(format!(r"{base}\{CLIENT}")).and_then(|k| k.get_value::<String, _>("pv")).is_ok_and(|v| !v.trim().is_empty() && v != "0.0.0.0"))
}

pub fn ensure() -> bool {
    if present() {
        return true;
    }
    if !ask("3D Slicer necesita Microsoft Edge WebView2 para mostrar sus ventanas y no está en este equipo.\n\nPulsa Aceptar para instalarlo ahora. Es un componente oficial de Microsoft, ocupa unos 150 MB y necesita conexión a internet.") {
        return false;
    }
    let file = std::env::temp_dir().join(format!("3d-slicer-webview2-{}.exe", std::process::id()));
    let ran = std::fs::write(&file, SETUP).and_then(|_| Command::new(&file).arg("/install").status());
    let _ = std::fs::remove_file(&file);
    // El registro puede tardar un momento en reflejar la instalación.
    let ok = ran.is_ok() && (0..20).any(|_| present() || { std::thread::sleep(Duration::from_millis(500)); false });
    if !ok {
        warn(&format!("No se ha podido instalar WebView2. Comprueba la conexión y vuelve a intentarlo, o instálalo desde:\n{PAGE}"));
    }
    ok
}
