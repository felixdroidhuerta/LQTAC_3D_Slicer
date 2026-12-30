//! Conexión con impresoras: todo lo que sale a la red pasa por aquí y solo cuando la persona lo pide.

use crate::{config_path, load, store, App, Result, Thumbnail};
use printer_link::{Command, Found, Host, Info, Spool, Status, KINDS};
use serde::{Deserialize, Serialize};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tauri::{
    ipc::{Channel, Response},
    State,
};

const FILE: &str = "conexiones.json";

/// Cancelación del envío en curso.
#[derive(Default)]
pub struct Sending {
    busy: AtomicBool,
    stop: AtomicBool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Connections {
    hosts: Vec<Host>,
    selected: usize,
}

#[derive(Serialize)]
pub struct ConnectionsReply {
    #[serde(flatten)]
    saved: Connections,
    kinds: &'static [Info],
    path: String,
}

#[tauri::command]
pub fn connections(handle: tauri::AppHandle) -> Result<ConnectionsReply> {
    let saved = load(&handle, FILE).unwrap_or_default();
    Ok(ConnectionsReply { saved, kinds: &KINDS, path: config_path(&handle, FILE)?.display().to_string() })
}

#[tauri::command(async)]
pub fn save_connections(handle: tauri::AppHandle, connections: Connections) -> Result<()> {
    store(&handle, FILE, &connections)
}

#[tauri::command(async)]
pub fn discover_printers() -> Vec<Found> {
    printer_link::discover(Duration::from_secs(4))
}

#[tauri::command(async)]
pub fn test_printer(host: Host) -> Result<String> {
    host.test()
}

#[tauri::command(async)]
pub fn host_printers(host: Host) -> Result<Vec<(String, String)>> {
    host.printers()
}

#[tauri::command(async)]
pub fn printer_status(host: Host) -> Result<Status> {
    host.status()
}

#[tauri::command(async)]
pub fn control_printer(host: Host, command: Command) -> Result<()> {
    host.control(command)
}

#[tauri::command(async)]
pub fn printer_spools(host: Host) -> Result<Vec<Spool>> {
    host.spools()
}

/// Imagen JPEG de la cámara.
#[tauri::command(async)]
pub fn printer_frame(host: Host) -> Result<Response> {
    Ok(Response::new(host.frame()?))
}

#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub fn send_gcode(app: State<App>, sending: State<Sending>, host: Host, plate: usize, name: String, start: bool, spools: Vec<Spool>, thumbnails: Vec<Thumbnail>, progress: Channel<f64>) -> Result<String> {
    let gcode = app.lock().printable(plate, &thumbnails)?;
    if sending.busy.swap(true, Ordering::SeqCst) {
        return Err("Ya se está enviando otro archivo.".into());
    }
    sending.stop.store(false, Ordering::SeqCst);
    let mut last = -1.0;
    let out = host.upload(&name, gcode.as_bytes(), start, &spools, &mut |p| {
        if p - last >= 0.01 || p >= 1.0 {
            last = p;
            let _ = progress.send(p);
        }
        !sending.stop.load(Ordering::SeqCst)
    });
    sending.busy.store(false, Ordering::SeqCst);
    out
}

#[tauri::command]
pub fn cancel_send(sending: State<Sending>) {
    sending.stop.store(true, Ordering::SeqCst);
}
