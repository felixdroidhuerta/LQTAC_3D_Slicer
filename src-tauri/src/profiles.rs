//! Perfiles propios: guardar, borrar, importar de otros laminadores y comparar.

use crate::{store, write_file, App, Result};
use serde::Serialize;
use serde_json::Value;
use slicer_core::{
    profile::Library,
    vendor::{self, Preset, Vendor},
};
use std::{collections::BTreeMap, path::PathBuf};
use tauri::State;

pub const FILE: &str = "perfiles.json";

pub fn empty() -> Library {
    Library { printers: vec![], filaments: vec![], processes: vec![] }
}

/// Todos los perfiles y los nombres de los que se pueden borrar.
#[derive(Serialize)]
pub struct Catalog {
    #[serde(flatten)]
    all: Library,
    own: BTreeMap<&'static str, Vec<String>>,
}

pub fn catalog(own: &Library) -> Catalog {
    let mut all = Library::default();
    all.merge(own.clone());
    let names = BTreeMap::from([
        ("printers", own.printers.iter().map(|p| p.name.clone()).collect()),
        ("filaments", own.filaments.iter().map(|p| p.name.clone()).collect()),
        ("processes", own.processes.iter().map(|p| p.name.clone()).collect()),
    ]);
    Catalog { all, own: names }
}

/// Guarda en disco antes de cambiar la lista: si falla, todo sigue como estaba.
fn change(app: &App, handle: &tauri::AppHandle, f: impl FnOnce(&mut Library) -> Result<()>) -> Result<Catalog> {
    let mut g = app.lock();
    let mut next = g.own.clone();
    f(&mut next)?;
    store(handle, FILE, &next)?;
    g.own = next;
    Ok(catalog(&g.own))
}

#[tauri::command(async)]
pub fn profile_sources() -> Vec<PathBuf> {
    vendor::sources()
}

/// Carpeta de perfiles y sus fabricantes. Admite la carpeta del programa.
#[tauri::command(async)]
pub fn profile_vendors(dir: PathBuf) -> Result<(PathBuf, Vec<String>)> {
    let dir = vendor::locate(&dir)?;
    let list = vendor::vendors(&dir);
    Ok((dir, list))
}

#[tauri::command(async)]
pub fn profile_printers(dir: PathBuf, vendor: String) -> Result<Vec<Preset>> {
    Ok(Vendor::open(&dir, &vendor)?.printers())
}

#[derive(Serialize)]
pub struct Added {
    /// Lo que se ha añadido.
    added: Library,
    library: Catalog,
    warnings: Vec<String>,
}

#[tauri::command(async)]
pub fn add_printer(app: State<App>, handle: tauri::AppHandle, dir: PathBuf, vendor: String, preset: String) -> Result<Added> {
    let (added, warnings) = Vendor::open(&dir, &vendor)?.import(&preset)?;
    let library = change(&app, &handle, |l| { l.merge(added.clone()); Ok(()) })?;
    Ok(Added { added, library, warnings })
}

#[tauri::command(async)]
pub fn import_profiles(app: State<App>, handle: tauri::AppHandle, path: PathBuf) -> Result<Added> {
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let data = std::fs::read(&path).map_err(|e| format!("No se puede leer «{name}»: {e}"))?;
    let base = app.lock().settings.printer.clone();
    let (added, warnings) = vendor::read(&name, &data, &vendor::sources(), &base)?;
    let library = change(&app, &handle, |l| { l.merge(added.clone()); Ok(()) })?;
    Ok(Added { added, library, warnings })
}

/// Añade perfiles o sustituye los del mismo nombre.
#[tauri::command(async)]
pub fn save_profiles(app: State<App>, handle: tauri::AppHandle, library: Library) -> Result<Catalog> {
    let names = library.printers.iter().map(|p| &p.name).chain(library.filaments.iter().map(|p| &p.name)).chain(library.processes.iter().map(|p| &p.name));
    if names.into_iter().any(|n| n.trim().is_empty() || n.chars().count() > 120) {
        return Err("Escribe un nombre de hasta 120 letras.".into());
    }
    change(&app, &handle, |l| {
        // El guardado manda también sobre la lista de impresoras compatibles.
        l.filaments.retain(|f| !library.filaments.iter().any(|g| g.name == f.name));
        l.merge(library);
        Ok(())
    })
}

#[tauri::command(async)]
pub fn delete_profile(app: State<App>, handle: tauri::AppHandle, kind: String, name: String) -> Result<Catalog> {
    change(&app, &handle, |l| {
        let before = l.printers.len() + l.filaments.len() + l.processes.len();
        match kind.as_str() {
            "printers" => {
                let base = l.printers.iter().find(|p| p.name == name).map(|p| p.base.clone()).unwrap_or_default();
                l.printers.retain(|p| p.name != name);
                // Los perfiles que solo servían para ella se van con ella.
                if !base.is_empty() && !l.printers.iter().any(|p| p.base == base) {
                    let orphan = |c: &mut Vec<String>| { let had = !c.is_empty(); c.retain(|n| *n != base); had && c.is_empty() };
                    l.filaments.retain_mut(|f| !orphan(&mut f.compatible));
                    l.processes.retain_mut(|q| !orphan(&mut q.compatible));
                }
            }
            "filaments" => l.filaments.retain(|p| p.name != name),
            "processes" => l.processes.retain(|p| p.name != name),
            _ => {}
        }
        if l.printers.len() + l.filaments.len() + l.processes.len() == before {
            return Err(format!("«{name}» es un perfil de serie: no se puede borrar."));
        }
        Ok(())
    })
}

#[tauri::command(async)]
pub fn export_profiles(path: PathBuf, library: Library) -> Result<()> {
    write_file(&path, "json", vendor::export(&library)?.as_bytes())
}

#[tauri::command]
pub fn compare_profiles(a: Value, b: Value) -> BTreeMap<String, (Value, Value)> {
    vendor::compare(&a, &b)
}
