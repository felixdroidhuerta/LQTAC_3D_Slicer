//! Capa Tauri: traduce órdenes de la interfaz al núcleo. Sin lógica de geometría.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod brain;
mod bridge;
mod component;
mod clients;
mod memory;
mod printers;
mod profiles;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use slicer_core::{
    calib,
    gcode::{self, Stats},
    gview::{self, LayerInfo, View, FIELDS},
    inlay,
    paint::{Channel, Tool},
    joint::JointSpec,
    extrude, font,
    ops::{BoolOp, CutSpec},
    profile::{Event, Overrides, Process, Scope, Settings},
    project::{PartKind, Project, ProjectView, Relief, Target},
    slice, svg, texture, Result,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};
use tauri::{ipc::Response, Manager, State};

struct Inner {
    project: Project,
    settings: Settings,
    /// Perfiles propios; se suman a los de serie.
    own: slicer_core::profile::Library,
    /// Último laminado de cada cama; se descartan al cambiar el proyecto o los ajustes.
    sliced: HashMap<usize, Output>,
    /// G-code abierto con el visor.
    opened: Option<Output>,
    /// Aumenta con cada cambio: un laminado que termina tarde no pisa el estado nuevo.
    revision: u64,
}

impl Default for Inner {
    fn default() -> Self {
        Inner { project: Default::default(), settings: Default::default(), own: profiles::empty(), sliced: HashMap::new(), opened: None, revision: 0 }
    }
}

struct Output {
    gcode: String,
    view: View,
}

impl Inner {
    /// Laminado de una cama o, sin número, el archivo abierto.
    fn output(&self, plate: Option<usize>) -> Result<&Output> {
        match plate {
            Some(p) => self.sliced.get(&p).ok_or_else(|| "No hay laminado.".into()),
            None => self.opened.as_ref().ok_or_else(|| "No hay ningún G-code abierto.".into()),
        }
    }

    fn touch(&mut self) {
        self.sliced.clear();
        self.revision += 1;
    }
}

#[derive(Default)]
struct App(Mutex<Inner>);

impl App {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // El proyecto solo cambia por sustitución completa, así que sigue siendo coherente.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Action {
    View,
    New,
    Undo,
    Redo,
    Commit,
    Cancel,
    SetMatrices { items: Vec<(u64, [f64; 16])>, drop: bool },
    Delete { ids: Vec<u64> },
    Duplicate { id: u64, copies: Option<usize> },
    Split { id: u64 },
    Group { ids: Vec<u64> },
    SelectPlate { plate: usize },
    AddPlate,
    DeletePlate { plate: usize },
    DuplicatePlate { plate: usize },
    RenamePlate { plate: usize, name: String },
    MoveToPlate { items: Vec<(u64, [f64; 16])>, plate: usize, arrange: bool },
    Rename { id: u64, name: String },
    SetFilament { id: u64, part: Option<u64>, filament: u8 },
    Arrange,
    AutoOrient { id: u64 },
    Repair { id: u64 },
    Cut { id: u64, z: f64 },
    Boolean { a: u64, b: u64, op: BoolOp },
    ProposeSeparation { id: u64, resolve_overlaps: bool },
    /// Con `check` solo mira qué se puede separar.
    ProposeInlay { id: u64, spec: inlay::Spec, check: bool },
    FindInterface { a: u64, b: u64 },
    ProposeJoint { a: u64, b: u64, spec: JointSpec },
    CalibrationKit { clearances: [f64; 3] },
    AddPrimitive { kind: String },
    PreviewCut { id: u64, spec: CutSpec, count: usize },
    CutPlane { id: u64, spec: CutSpec },
    Simplify { id: u64, keep: f64, max_error: f64 },
    /// `part`: posición de la pieza dentro del objeto, o todas.
    ProposeTexture { id: u64, part: Option<usize>, spec: texture::Spec },
    SetProcess { target: Target, process: Overrides },
    AddPart { id: u64, shape: String, kind: PartKind },
    SetPartKind { id: u64, kind: PartKind },
    DeletePart { id: u64 },
    TransformPart { id: u64, matrix: [f64; 16] },
    AdaptHeights { id: u64, coarse: f64 },
    SetHeights { id: u64, profile: Vec<[f64; 2]> },
    AddRelief { source: Source, relief: Relief },
    SetColor { filament: usize, color: String },
    DropFilament,
    AddTest { spec: calib::Spec },
    DropTest { plate: usize },
    SetEvents { plate: usize, events: Vec<Event> },
}

/// Dibujo de un relieve.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Source {
    /// Sin ruta se usa la fuente de la aplicación.
    Text { text: String, font: Option<PathBuf>, size: f64, spacing: f64 },
    Svg { path: PathBuf, width: Option<f64> },
}

const FONT: &[u8] = include_bytes!("../../ui/assets/fonts/Oxanium-VariableFont_wght.ttf");

/// Nombre, contornos centrados y avisos.
fn draw(source: &Source) -> Result<(String, Vec<slice::poly::Poly>, Vec<String>)> {
    let open = |p: &Path| std::fs::read(p).map_err(|e| format!("No se puede leer «{}»: {e}", p.display()));
    let (name, mut polys, width, warnings) = match source {
        Source::Text { text, font: path, size, spacing } => {
            if !(0.5..=500.0).contains(size) || !(-20.0..=100.0).contains(spacing) || text.chars().count() > 500 {
                return Err("El tamaño, el espaciado o la longitud del texto no son válidos.".into());
            }
            let data = path.as_deref().map_or_else(|| Ok(FONT.to_vec()), open)?;
            (text.trim().to_string(), font::Font::parse(data)?.text(text, *size, *spacing)?, None, vec![])
        }
        Source::Svg { path, width } => {
            if width.is_some_and(|w| !(0.5..=1000.0).contains(&w)) {
                return Err("El ancho del dibujo debe estar entre 0,5 y 1000 mm.".into());
            }
            let (p, w) = svg::read(&open(path)?)?;
            (path.file_stem().map_or("SVG".into(), |s| s.to_string_lossy().into_owned()), p, *width, w)
        }
    };
    extrude::fit(&mut polys, width);
    Ok((name, polys, warnings))
}

#[derive(Serialize)]
struct Reply {
    project: ProjectView,
    data: Value,
}

#[tauri::command(async)]
fn act(app: State<App>, action: Action) -> Result<Reply> {
    let mut g = app.lock();
    let inner = &mut *g;
    let (p, s) = (&mut inner.project, &inner.settings);
    let reads_only = matches!(action, Action::View | Action::FindInterface { .. } | Action::ProposeInlay { check: true, .. } | Action::SelectPlate { .. } | Action::PreviewCut { .. });
    let data = match action {
        Action::View => Value::Null,
        Action::New => {
            *p = Project::default();
            Value::Null
        }
        Action::Undo => json!(p.undo()?),
        Action::Redo => json!(p.redo()?),
        Action::Commit => json!(p.commit(s)?),
        Action::Cancel => json!(p.cancel()),
        Action::SetMatrices { items, drop } => json!(p.set_matrices(&items, drop)?),
        Action::Delete { ids } => json!(p.delete(&ids)?),
        Action::Duplicate { id, copies } => json!(p.duplicate(id, copies.unwrap_or(1), s)?),
        Action::Split { id } => json!(p.split(id)?),
        Action::Group { ids } => json!(p.group(&ids)?),
        Action::SelectPlate { plate } => json!(p.select_plate(plate)?),
        Action::AddPlate => json!(p.add_plate()?),
        Action::DeletePlate { plate } => json!(p.delete_plate(plate)?),
        Action::DuplicatePlate { plate } => json!(p.duplicate_plate(plate)?),
        Action::RenamePlate { plate, name } => json!(p.rename_plate(plate, &name)?),
        Action::MoveToPlate { items, plate, arrange } => json!(p.move_to_plate(&items, plate, arrange.then_some(s))?),
        Action::Rename { id, name } => json!(p.rename(id, &name)?),
        Action::SetFilament { id, part, filament } => json!(p.set_filament(id, part, filament)?),
        Action::Arrange => json!(p.arrange(s)?),
        Action::AutoOrient { id } => json!(p.auto_orient(id)?),
        Action::Repair { id } => json!(p.repair(id)?),
        Action::Cut { id, z } => json!(p.cut(id, z, s)?),
        Action::Boolean { a, b, op } => json!(p.boolean(a, b, op)?),
        Action::ProposeSeparation { id, resolve_overlaps } => json!(p.propose_separation(id, resolve_overlaps)?),
        Action::ProposeInlay { id, spec, check } => json!(p.propose_inlay(id, &spec, check)?),
        Action::FindInterface { a, b } => json!(p.find_interface(a, b)?),
        Action::ProposeJoint { a, b, spec } => {
            let (at, report) = p.propose_joint(a, b, &spec, s.process.layer_height)?;
            json!({ "interface": at, "report": report })
        }
        Action::CalibrationKit { clearances } => json!(p.add_calibration_kit(clearances, s)?),
        Action::AddPrimitive { kind } => json!(p.add_primitive(&kind, s)?),
        Action::PreviewCut { id, spec, count } => json!(p.preview_cut(id, &spec, count)?),
        Action::CutPlane { id, spec } => json!(p.cut_plane(id, &spec, s)?),
        Action::ProposeTexture { id, part, spec } => {
            let (warnings, triangles) = p.propose_texture(id, part, &spec)?;
            json!({ "warnings": warnings, "triangles": triangles })
        }
        Action::Simplify { id, keep, max_error } => json!(p.simplify(id, keep, max_error)?),
        Action::SetProcess { target, process } => json!(p.set_process(target, process, s)?),
        Action::AddPart { id, shape, kind } => json!(p.add_part(id, &shape, kind)?),
        Action::SetPartKind { id, kind } => json!(p.set_part_kind(id, kind)?),
        Action::DeletePart { id } => json!(p.delete_part(id)?),
        Action::TransformPart { id, matrix } => json!(p.transform_part(id, matrix)?),
        Action::AdaptHeights { id, coarse } => json!(p.adapt_heights(id, coarse, s)?),
        Action::SetHeights { id, profile } => json!(p.set_heights(id, profile, s)?),
        Action::SetColor { filament, color } => json!(p.set_color(filament, &color)?),
        Action::DropFilament => json!(p.drop_filament()?),
        Action::AddTest { spec } => json!(p.add_test(&spec, &font::Font::parse(FONT.to_vec())?, s)?),
        Action::DropTest { plate } => json!(p.drop_test(plate)?),
        Action::SetEvents { plate, events } => json!(p.set_events(plate, events)?),
        Action::AddRelief { source, relief } => {
            let (name, polys, warnings) = draw(&source)?;
            p.add_relief(&name, &polys, &relief, s)?;
            json!(warnings)
        }
    };
    let project = p.view();
    if !reads_only {
        inner.touch();
    }
    Ok(Reply { project, data })
}

/// Vértices sin indexar: 9 `f32` por triángulo.
#[tauri::command(async)]
fn part_mesh(app: State<App>, id: u64) -> Result<Response> {
    let part = app.lock().project.part(id)?;
    let mut out = Vec::with_capacity(part.mesh.tris.len() * 36);
    for t in &part.mesh.tris {
        for v in part.mesh.tri(*t) {
            for c in v.to_array() {
                out.extend((c as f32).to_le_bytes());
            }
        }
    }
    Ok(Response::new(out))
}

/// Aristas defectuosas de una parte: 6 `f32` por arista, en coordenadas de la parte.
#[tauri::command(async)]
fn part_defects(app: State<App>, id: u64) -> Result<Response> {
    let part = app.lock().project.part(id)?;
    Ok(Response::new(part.mesh.defects().iter().flatten().flat_map(|v| v.to_array()).flat_map(|c| (c as f32).to_le_bytes()).collect::<Vec<u8>>()))
}

#[tauri::command(async)]
fn paint_mesh(app: State<App>, id: u64, channel: Channel) -> Result<Response> {
    Ok(Response::new(app.lock().project.paint_mesh(id, channel)?))
}

/// Un paso de pintura. Devuelve solo la capa pintada: el resto del proyecto no cambia.
#[tauri::command(async)]
fn paint(app: State<App>, id: u64, channel: Channel, tool: Tool, state: u8, stroke: u64) -> Result<Response> {
    let mut g = app.lock();
    g.project.paint(id, channel, &tool, state, stroke)?;
    g.touch();
    Ok(Response::new(g.project.paint_mesh(id, channel)?))
}

#[tauri::command(async)]
fn textures() -> Vec<texture::Info> {
    texture::catalog()
}

/// Imagen elegida como textura. La descodifica la propia ventana.
#[tauri::command(async)]
fn read_image(path: PathBuf) -> Result<Response> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    if !["png", "jpg", "jpeg", "webp", "bmp", "gif"].contains(&ext.as_str()) {
        return Err("Elige una imagen PNG, JPG, WebP, BMP o GIF.".into());
    }
    let fail = |e: std::io::Error| format!("No se puede leer la imagen: {e}");
    if std::fs::metadata(&path).map_err(fail)?.len() > 100 << 20 {
        return Err("La imagen ocupa más de 100 MB: redúcela antes.".into());
    }
    Ok(Response::new(std::fs::read(&path).map_err(fail)?))
}

#[tauri::command(async)]
fn import_file(app: State<App>, path: PathBuf) -> Result<Reply> {
    let name = path.file_name().and_then(|n| n.to_str()).ok_or("Ruta de archivo no válida.")?.to_string();
    let data = std::fs::read(&path).map_err(|e| format!("No se puede leer «{name}»: {e}"))?;
    let mut g = app.lock();
    let inner = &mut *g;
    let warnings = inner.project.import(&name, &data, &inner.settings)?;
    inner.touch();
    Ok(Reply { project: inner.project.view(), data: json!(warnings) })
}

/// Escribe primero en un temporal: un fallo a medias no destruye el archivo anterior.
fn write_file(path: &Path, ext: &str, data: &[u8]) -> Result<()> {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
        return Err(format!("El archivo debe terminar en .{ext}"));
    }
    let tmp = path.with_extension(format!("{ext}.tmp"));
    let res = std::fs::write(&tmp, data).and_then(|()| std::fs::rename(&tmp, path));
    res.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("No se puede guardar «{}»: {e}", path.display())
    })
}

#[tauri::command(async)]
fn save_project(app: State<App>, path: PathBuf) -> Result<Reply> {
    let mut g = app.lock();
    write_file(&path, "3mf", &g.project.save(&g.settings)?)?;
    g.project.mark_saved();
    Ok(Reply { project: g.project.view(), data: Value::Null })
}

#[tauri::command(async)]
fn export_stl(app: State<App>, id: u64, path: PathBuf) -> Result<()> {
    let data = app.lock().project.export_stl(id)?;
    write_file(&path, "stl", &data)
}

#[tauri::command(async)]
fn export_gcode(app: State<App>, plate: usize, path: PathBuf, thumbnails: Vec<Thumbnail>) -> Result<()> {
    write_file(&path, "gcode", app.lock().printable(plate, &thumbnails)?.as_bytes())
}

/// Imagen PNG de la cama, en base64.
#[derive(Deserialize)]
struct Thumbnail {
    width: u32,
    height: u32,
    png: String,
}

impl Inner {
    /// G-code de una cama con sus miniaturas detrás de la cabecera.
    fn printable(&self, plate: usize, thumbnails: &[Thumbnail]) -> Result<String> {
        let gcode = &self.sliced.get(&plate).ok_or("Lamina la cama antes de exportar.")?.gcode;
        let mark = "; HEADER_BLOCK_END\n";
        let at = gcode.find(mark).map_or(0, |i| i + mark.len());
        let images: String = thumbnails.iter().take(8).map(|t| gcode::thumbnail(t.width, t.height, &t.png)).collect();
        Ok([&gcode[..at], &images, &gcode[at..]].concat())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SliceReply {
    stats: Stats,
    layers: Vec<LayerInfo>,
    warnings: Vec<String>,
}

#[tauri::command(async)]
fn slice_plate(app: State<App>, plate: usize) -> Result<SliceReply> {
    let (meshes, settings, mut warnings, revision) = {
        let g = app.lock();
        (g.project.plate(plate)?, g.project.plate_settings(plate, &g.settings)?, g.project.color_warnings(plate, &g.settings), g.revision)
    };
    let sliced = calib::slice(&meshes, &settings)?;
    warnings.extend(sliced.warnings.iter().cloned());
    let (gcode, stats) = gcode::generate(&sliced, &settings)?;
    // La vista previa lee el mismo archivo que recibirá la impresora.
    let mut view = gview::read(&gcode, settings.filament.diameter)?;
    view.shift(-settings.printer.origin_x, -settings.printer.origin_y);
    let layers = view.layers.clone();
    let mut g = app.lock();
    if g.revision != revision {
        return Err("El proyecto ha cambiado mientras se laminaba. Vuelve a laminar.".into());
    }
    g.sliced.insert(plate, Output { gcode, view });
    Ok(SliceReply { stats, layers, warnings })
}

#[tauri::command(async)]
fn preview_data(app: State<App>, plate: Option<usize>) -> Result<Response> {
    let g = app.lock();
    let v = &g.output(plate)?.view;
    let counts = [v.segments.len() / FIELDS, v.travels.len() / 6, v.marks.len() / 4];
    let mut out = Vec::with_capacity((v.segments.len() + v.travels.len() + v.marks.len() + 3) * 4);
    counts.iter().for_each(|n| out.extend((*n as u32).to_le_bytes()));
    [&v.segments, &v.travels, &v.marks].into_iter().flatten().for_each(|x| out.extend(x.to_le_bytes()));
    Ok(Response::new(out))
}

/// Unas líneas del G-code, para leerlo junto a la vista previa.
#[tauri::command(async)]
fn gcode_lines(app: State<App>, plate: Option<usize>, from: usize, count: usize) -> Result<String> {
    let g = app.lock();
    Ok(g.output(plate)?.gcode.lines().skip(from).take(count.min(2000)).collect::<Vec<_>>().join("\n"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenedReply {
    name: String,
    layers: Vec<LayerInfo>,
    time_s: f64,
    filament_mm: std::collections::BTreeMap<u8, f64>,
}

#[tauri::command(async)]
fn open_gcode(app: State<App>, path: PathBuf) -> Result<OpenedReply> {
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let data = std::fs::read(&path).map_err(|e| format!("No se puede leer «{name}»: {e}"))?;
    let gcode = String::from_utf8_lossy(&data).into_owned();
    let (diameter, x, y) = { let g = app.lock(); (g.settings.filament.diameter, g.settings.printer.origin_x, g.settings.printer.origin_y) };
    let mut view = gview::read(&gcode, diameter)?;
    view.shift(-x, -y);
    let reply = OpenedReply { name, layers: view.layers.clone(), time_s: view.time_s, filament_mm: view.filament_mm.clone() };
    app.lock().opened = Some(Output { gcode, view });
    Ok(reply)
}

#[tauri::command(async)]
fn path_exists(path: PathBuf) -> bool {
    path.exists()
}

/// Archivos que el programa sabe abrir, del más reciente al más antiguo: ruta y tamaño.
#[tauri::command(async)]
fn find_files(handle: tauri::AppHandle, text: String, folder: Option<PathBuf>) -> Result<Vec<(PathBuf, u64)>> {
    const KNOWN: [&str; 20] = ["stl", "3mf", "step", "stp", "obj", "amf", "drc", "gcode", "gco", "svg", "png", "jpg", "jpeg", "webp", "json", "orca_printer", "orca_filament", "bbscfg", "bbsflmt", "zip"];
    let dirs = match folder {
        Some(f) if f.is_dir() => vec![f],
        Some(f) => return Err(format!("No existe la carpeta «{}».", f.display())),
        None => {
            let p = handle.path();
            let mut d: Vec<PathBuf> = [p.download_dir(), p.desktop_dir(), p.document_dir()].into_iter().flatten().collect();
            d.extend(p.home_dir().map(|h| h.join("3D Objects")));
            d
        }
    };
    let plain = |s: &str| s.to_lowercase().chars().map(|c| match c { 'á' => 'a', 'é' => 'e', 'í' => 'i', 'ó' => 'o', 'ú' | 'ü' => 'u', 'ñ' => 'n', c => c }).collect::<String>();
    let words: Vec<String> = plain(&text).split_whitespace().map(str::to_string).collect();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut todo: std::collections::VecDeque<(PathBuf, u8)> = dirs.into_iter().map(|d| (d, 0)).collect();
    let mut out = Vec::new();
    while let Some((dir, depth)) = todo.pop_front() {
        if std::time::Instant::now() > end {
            break;
        }
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let (path, name) = (e.path(), plain(&e.file_name().to_string_lossy()));
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                if depth < 5 && !name.starts_with('.') && !["node_modules", "target"].contains(&name.as_str()) {
                    todo.push_back((path, depth + 1));
                }
            } else if path.extension().is_some_and(|x| KNOWN.iter().any(|k| x.eq_ignore_ascii_case(k))) && words.iter().all(|w| name.contains(w.as_str())) {
                if let Ok(m) = e.metadata() {
                    out.push((m.modified().ok(), path, m.len()));
                }
            }
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(out.into_iter().take(40).map(|(_, p, n)| (p, n)).collect())
}

/// Cambia la carpeta de datos: sirve para probar sin tocar los ajustes de siempre.
const DATA: &str = "LQTAC_SLICER_DATA";

fn config_path(handle: &tauri::AppHandle, name: &str) -> Result<PathBuf> {
    let dir = match std::env::var_os(DATA) {
        Some(d) => d.into(),
        None => handle.path().app_config_dir().map_err(|e| e.to_string())?,
    };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join(name))
}

/// Fuentes TrueType instaladas: nombre y ruta.
#[tauri::command(async)]
fn fonts() -> Vec<(String, PathBuf)> {
    let home = std::env::var_os(if cfg!(windows) { "LOCALAPPDATA" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    let dirs = if cfg!(windows) {
        let win = std::env::var_os("WINDIR").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
        vec![win.join("Fonts"), home.join("Microsoft\\Windows\\Fonts")]
    } else if cfg!(target_os = "macos") {
        vec!["/System/Library/Fonts".into(), "/System/Library/Fonts/Supplemental".into(), "/Library/Fonts".into(), home.join("Library/Fonts")]
    } else {
        vec!["/usr/share/fonts".into(), "/usr/local/share/fonts".into(), home.join(".local/share/fonts"), home.join(".fonts")]
    };
    let mut todo: Vec<(PathBuf, u8)> = dirs.into_iter().map(|d| (d, 0)).collect();
    let mut out = Vec::new();
    while let Some((dir, depth)) = todo.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() && depth < 4 {
                todo.push((path, depth + 1));
            } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("ttf") || x.eq_ignore_ascii_case("ttc")) {
                if let Some(name) = std::fs::read(&path).ok().and_then(|d| font::Font::parse(d).ok()).and_then(|f| f.name()) {
                    out.push((name, path));
                }
            }
        }
    }
    out.sort_by_key(|f| f.0.to_lowercase());
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

/// Lee un archivo de la configuración. Si está dañado se aparta con otro nombre en vez de pisarlo.
fn load<T: serde::de::DeserializeOwned>(handle: &tauri::AppHandle, name: &str) -> Option<T> {
    let path = config_path(handle, name).ok()?;
    let data = std::fs::read(&path).ok()?;
    let out = serde_json::from_slice(&data).ok();
    if out.is_none() {
        let _ = std::fs::rename(&path, path.with_extension("json.roto"));
    }
    out
}

fn store<T: Serialize>(handle: &tauri::AppHandle, name: &str, value: &T) -> Result<()> {
    let body = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    write_file(&config_path(handle, name)?, "json", body.as_bytes())
}

#[derive(Serialize)]
struct SettingsReply {
    settings: Settings,
    library: profiles::Catalog,
    /// Ajustes que admite cada ámbito.
    scopes: HashMap<&'static str, Vec<String>>,
}

#[tauri::command]
fn get_settings(app: State<App>) -> SettingsReply {
    let g = app.lock();
    let settings = g.settings.clone();
    let keys: Vec<String> = json!(settings.process).as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    let of = |s: Scope| keys.iter().filter(|k| Process::allows(k, s)).cloned().collect();
    let scopes = HashMap::from([("plate", of(Scope::Plate)), ("object", of(Scope::Object)), ("part", of(Scope::Part))]);
    SettingsReply { settings, library: profiles::catalog(&g.own), scopes }
}

#[tauri::command(async)]
fn set_settings(app: State<App>, handle: tauri::AppHandle, settings: Settings) -> Result<()> {
    settings.validate()?;
    {
        let mut g = app.lock();
        if g.settings == settings {
            return Ok(());
        }
        g.settings = settings.clone();
        g.touch();
    }
    store(&handle, SETTINGS, &settings)
}

const SETTINGS: &str = "ajustes.json";

/// Pruebas de calibración con los valores propuestos para la impresora y el filamento actuales.
#[tauri::command]
fn tests(app: State<App>) -> Vec<calib::Info> {
    calib::catalog(&app.lock().settings)
}

fn main() {
    // Los clientes MCP y el instalador arrancan este mismo programa sin ventana.
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--mcp") => return bridge::stdio(),
        Some(a) if clients::cli(a) || component::cli(&args) => return,
        _ => {}
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(App::default())
        .manage(printers::Sending::default())
        .manage(bridge::Bridge::default())
        .manage(brain::Brain::default())
        .manage(component::Component::default())
        .setup(|app| {
            let state = app.state::<App>();
            let mut g = state.lock();
            if let Some(s) = load::<Settings>(app.handle(), SETTINGS).filter(|s| s.validate().is_ok()) {
                g.settings = s;
            }
            if let Some(l) = load(app.handle(), profiles::FILE) {
                g.own = l;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            act, part_mesh, part_defects, paint_mesh, paint, import_file, save_project, export_stl, export_gcode, slice_plate, preview_data, gcode_lines, open_gcode, fonts, textures, read_image, get_settings, set_settings, tests, path_exists, find_files,
            profiles::profile_sources, profiles::profile_vendors, profiles::profile_printers, profiles::add_printer, profiles::save_profiles, profiles::delete_profile, profiles::export_profiles, profiles::import_profiles, profiles::compare_profiles,
            printers::connections, printers::save_connections, printers::discover_printers, printers::test_printer, printers::host_printers, printers::printer_status, printers::control_printer, printers::printer_spools, printers::printer_frame, printers::send_gcode, printers::cancel_send,
            bridge::tool_catalog, bridge::tool_result, bridge::assistant_config, bridge::save_assistant, bridge::assistant_ready,
            memory::memory_load, memory::memory_save, memory::vocabulary_load, memory::vocabulary_open, memory::processes_load, memory::process_save, memory::process_delete,
            brain::brain_status, brain::brain_chat, brain::brain_wake, brain::brain_stop,
            component::component_status, component::component_install, component::component_cancel, component::component_remove
        ])
        .build(tauri::generate_context!())
        .expect("no se ha podido iniciar 3D Slicer")
        .run(|handle, event| {
            if let tauri::RunEvent::Exit = event {
                handle.state::<brain::Brain>().stop();
                bridge::close(handle, &handle.state::<bridge::Bridge>());
            }
        });
}
