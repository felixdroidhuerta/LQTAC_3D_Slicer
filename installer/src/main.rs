//! Instalador y desinstalador de 3D Slicer. Sigue el de VS Voxi.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod setup;
mod system;
mod webview2;

fn main() {
    // Sin WebView2 no se puede mostrar la ventana: se instala antes, o no se continúa.
    if !webview2::ensure() {
        std::process::exit(1);
    }
    setup::run();
}
