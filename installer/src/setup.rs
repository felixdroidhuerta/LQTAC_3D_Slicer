//! Lleva dentro el programa (`payload/programa.zip`) y lo copia en la carpeta del usuario, sin
//! permisos de administrador. La IA de Slicy (1,9 GB) y la conexión con Claude y Codex son
//! opcionales y las hace el propio 3D Slicer (`--components-cli`, `--mcp-register`). Se copia a sí
//! mismo como `desinstalar.exe` y se registra en «Aplicaciones instaladas». Al desinstalar borra
//! solo lo que instaló.

use crate::system;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Cursor},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    sync::{atomic::{AtomicBool, Ordering::SeqCst}, Mutex},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_dialog::DialogExt;
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

const PAYLOAD: &[u8] = include_bytes!("../payload/programa.zip");
const VERSION: &str = env!("CARGO_PKG_VERSION");
const NAME: &str = "3D Slicer by LQTAC";
const EXE: &str = "3D Slicer.exe";
const UNINSTALLER: &str = "desinstalar.exe";
/// Archivos de la versión anterior que seguían en uso al actualizar.
const ASIDE: &str = ".anterior";
/// Entradas de «Aplicaciones instaladas», solo para este usuario.
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
/// Datos del programa: en %APPDATA% los de la persona y en %LOCALAPPDATA% los del navegador integrado.
const DATA: &str = "com.lqtac.slicer3d";
const CANCELLED: &str = "cancelado";
const CLIENTS: &str = "claude,claude-desktop,codex";
/// Aplicaciones LQTAC de las que se puede copiar la IA: nombre, carpeta y ficha.
const SIBLINGS: [(&str, &str, &str); 1] = [("VS Voxi", "voxi", "voxi.json")];
const TEMP: &str = "desinstalar-3d-slicer-";
const NO_WINDOW: u32 = 0x0800_0000;

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, PartialEq)]
enum Mode {
    Install,
    Uninstall(PathBuf),
}

struct Setup {
    mode: Mode,
    /// Entrada del 3D Slicer que está instalando la IA: al soltarla, para y recoge.
    working: Mutex<Option<ChildStdin>>,
    cancelled: AtomicBool,
}

impl Setup {
    fn stop(&self) {
        self.cancelled.store(true, SeqCst);
        drop(self.working.lock().unwrap_or_else(|e| e.into_inner()).take());
    }
}

/// De dónde sale la IA de Slicy sin descargarla.
#[derive(Serialize)]
struct Source {
    /// «paquete» o el nombre de la aplicación.
    from: String,
    dir: PathBuf,
    bytes: u64,
    /// Espacio que hace falta mientras se instala.
    need: u64,
}

#[derive(Serialize)]
struct Client {
    id: &'static str,
    name: &'static str,
    detected: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    mode: &'static str,
    version: &'static str,
    dir: PathBuf,
    /// Versión ya instalada, si la hay.
    installed: Option<String>,
    slicy: bool,
    source: Option<Source>,
    app_size: u64,
    running: bool,
    /// Accesos directos que ya existen: al actualizar se mantienen como estaban.
    desktop: bool,
    start_menu: bool,
    clients: Vec<Client>,
    /// Hay perfiles, ajustes o memoria de la persona.
    user_data: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Options {
    dir: PathBuf,
    desktop: bool,
    start_menu: bool,
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn registered(app: &str, value: &str) -> Option<String> {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(format!(r"{UNINSTALL}\{app}")).ok()?.get_value(value).ok()
}

fn local() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from)
}

/// Lo que ocupa el programa, más la copia que queda como desinstalador.
fn app_size() -> u64 {
    let own = std::env::current_exe().and_then(fs::metadata).map_or(0, |m| m.len());
    let inside: u64 = zip::ZipArchive::new(Cursor::new(PAYLOAD)).map_or(0, |mut z| (0..z.len()).filter_map(|i| Some(z.by_index(i).ok()?.size())).sum());
    inside + own
}

fn folder_size(dir: &Path) -> u64 {
    fs::read_dir(dir).into_iter().flatten().flatten().map(|e| if e.file_type().is_ok_and(|t| t.is_dir()) { folder_size(&e.path()) } else { e.metadata().map_or(0, |m| m.len()) }).sum()
}

// ───────────── Programa en marcha ─────────────

fn open_programs(dir: &Path) -> Vec<u32> {
    // Sin contar el desinstalador que nos abrió.
    system::processes_in(dir).into_iter().filter(|(_, exe)| !exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case(UNINSTALLER))).map(|(pid, _)| pid).collect()
}

/// Con la ventana abierta puede haber trabajo sin guardar: solo se cierra si la persona lo pide. El
/// servidor MCP que Claude y Codex dejan en segundo plano no tiene ventana y se cierra sin preguntar.
fn window_open(dir: &Path) -> bool {
    open_programs(dir).into_iter().any(system::has_window)
}

fn close_programs(dir: &Path) {
    for _ in 0..3 {
        let open = open_programs(dir);
        if open.is_empty() {
            return;
        }
        open.into_iter().for_each(system::terminate);
        // Windows tarda un instante en soltar el archivo.
        std::thread::sleep(Duration::from_millis(400));
    }
}

/// Windows no deja borrar ni sustituir un programa en marcha, pero sí cambiarlo de sitio.
fn set_aside(dir: &Path, file: &Path) -> io::Result<PathBuf> {
    let place = dir.join(ASIDE);
    fs::create_dir_all(&place)?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let free = (0..).map(|i| place.join(format!("{i}-{name}"))).find(|p| !p.exists()).unwrap();
    fs::rename(file, &free)?;
    Ok(free)
}

fn replace(dir: &Path, new: &Path, target: &Path) -> io::Result<()> {
    if fs::rename(new, target).is_ok() {
        return Ok(());
    }
    let old = target.exists().then(|| set_aside(dir, target)).transpose()?;
    fs::rename(new, target).inspect_err(|_| {
        if let Some(old) = old {
            let _ = fs::rename(old, target);
        }
    })
}

/// Aparta el programa, para que Claude o Codex no puedan volver a arrancarlo, y cierra lo que esté
/// en marcha. Si `job` falla, vuelve a su sitio.
fn with_program_closed(dir: &Path, job: impl FnOnce() -> Result<()>) -> Result<()> {
    if window_open(dir) {
        return Err("La ventana de 3D Slicer está abierta. Guarda lo que tengas a medias y ciérrala para seguir.".into());
    }
    let exe = dir.join(EXE);
    // Solo una carpeta con 3D Slicer dentro: nunca se cierran programas de otra carpeta.
    if !exe.is_file() {
        return job();
    }
    let old = set_aside(dir, &exe).map_err(|e| format!("No se pudo apartar la versión anterior: {e}"))?;
    close_programs(dir);
    let result = job();
    if result.is_err() && !exe.exists() {
        let _ = fs::rename(&old, &exe);
    }
    // Lo que siga en uso se borra en la próxima actualización o al desinstalar.
    let _ = fs::remove_dir_all(dir.join(ASIDE));
    result
}

/// 3D Slicer en uno de sus modos sin ventana.
fn slicer(dir: &Path, args: &[String]) -> Command {
    let mut c = Command::new(dir.join(EXE));
    c.args(args).current_dir(dir).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(NO_WINDOW);
    c
}

// ───────────── Qué hay en el equipo ─────────────

/// Escritorio y menú Inicio.
fn shortcuts(app: &AppHandle) -> [Option<PathBuf>; 2] {
    let file = format!("{NAME}.lnk");
    [app.path().desktop_dir().ok().map(|d| d.join(&file)), app.path().data_dir().ok().map(|d| d.join(r"Microsoft\Windows\Start Menu\Programs").join(&file))]
}

fn clients() -> Vec<Client> {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    let codex = std::env::var_os("CODEX_HOME").map_or_else(|| home.join(".codex"), PathBuf::from);
    vec![
        Client { id: "claude", name: "Claude Code", detected: home.join(".claude.json").exists() || home.join(".claude").is_dir() },
        Client { id: "claude-desktop", name: "Claude Desktop", detected: appdata.join("Claude").is_dir() },
        Client { id: "codex", name: "Codex", detected: codex.is_dir() },
    ]
}

/// Un paquete de Slicy junto al instalador (o en una carpeta de al lado) o la IA de otra aplicación LQTAC.
fn source() -> Option<Source> {
    let own = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let near = fs::read_dir(&own).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir());
    for dir in std::iter::once(own.clone()).chain(near) {
        let Some(info) = fs::read_to_string(dir.join("components.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { continue };
        let Some(item) = info["components"].as_array().into_iter().flatten().find(|c| info["schema"] == "slicer3d.components.v1" && c["id"] == "slicy") else { continue };
        let (bytes, installed) = (item["size"].as_u64()?, item["installedSize"].as_u64()?);
        // Partes, archivo completo y archivos descomprimidos coinciden un momento.
        return Some(Source { from: "paquete".into(), dir, bytes, need: bytes + installed + (1 << 30) });
    }
    SIBLINGS.iter().find_map(|(app, folder, file)| {
        let places = registered(app, "InstallLocation").map(PathBuf::from).into_iter().chain([local().join("Programs").join(app)]);
        places.map(|p| p.join(folder)).find(|d| d.join(file).is_file() && d.join("runtime").is_dir() && d.join("models").is_dir()).map(|dir| {
            let bytes = folder_size(&dir);
            Source { from: app.to_string(), dir, bytes, need: bytes }
        })
    })
}

fn user_data() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join(DATA))
}

// ───────────── Instalar ─────────────

fn copy_program(app: &AppHandle, o: &Options) -> Result<()> {
    let dir = &o.dir;
    let mut archive = zip::ZipArchive::new(Cursor::new(PAYLOAD)).map_err(text)?;
    let total: u64 = (0..archive.len()).filter_map(|i| Some(archive.by_index(i).ok()?.size())).sum();
    let mut done = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(text)?;
        let Some(name) = entry.enclosed_name() else { continue };
        let target = dir.join(&name);
        fs::create_dir_all(target.parent().unwrap_or(dir)).map_err(text)?;
        // Se escribe aparte y se sustituye al final: un corte no deja un programa a medias.
        let new = PathBuf::from(format!("{}.nuevo", target.display()));
        done += File::create(&new).and_then(|mut f| io::copy(&mut entry, &mut f)).map_err(|e| format!("No se pudo escribir en la carpeta: {e}"))?;
        replace(dir, &new, &target).map_err(|e| format!("No se pudo colocar {}: {e}", name.display()))?;
        let _ = app.emit("copia", json!({ "done": done, "total": total }));
    }
    let own = std::env::current_exe().map_err(text)?;
    let uninstaller = dir.join(UNINSTALLER);
    if own != uninstaller {
        let new = dir.join(format!("{UNINSTALLER}.nuevo"));
        fs::copy(&own, &new).and_then(|_| replace(dir, &new, &uninstaller)).map_err(|e| format!("No se pudo preparar el desinstalador: {e}"))?;
    }
    let exe = dir.join(EXE);
    let register = || -> io::Result<()> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(format!(r"{UNINSTALL}\{NAME}"))?;
        for (n, v) in [("DisplayName", NAME.to_string()), ("DisplayVersion", VERSION.into()), ("Publisher", "LQTAC Solutions".into()), ("DisplayIcon", exe.display().to_string()), ("InstallLocation", dir.display().to_string()), ("UninstallString", format!("\"{}\" --desinstalar", uninstaller.display()))] {
            key.set_value(n, &v)?;
        }
        key.set_value("NoModify", &1u32)?;
        key.set_value("NoRepair", &1u32)
    };
    register().map_err(|e| format!("No se pudo registrar 3D Slicer en Windows: {e}"))?;
    for (place, wanted) in shortcuts(app).into_iter().zip([o.desktop, o.start_menu]) {
        let Some(place) = place else { continue };
        if wanted {
            let _ = fs::create_dir_all(place.parent().unwrap_or(dir));
            system::shortcut(&exe, &place, "Prepara piezas para impresión 3D").map_err(|e| format!("No se pudo crear el acceso directo: {e}"))?;
        } else {
            let _ = fs::remove_file(place);
        }
    }
    register_size(dir);
    Ok(())
}

/// Lo que ocupa la instalación, para «Aplicaciones instaladas» (en KB).
fn register_size(dir: &Path) {
    if let Ok((key, _)) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(format!(r"{UNINSTALL}\{NAME}")) {
        let _ = key.set_value("EstimatedSize", &((folder_size(dir) / 1024).min(u32::MAX as u64) as u32));
    }
}

/// Instala la IA con el propio 3D Slicer y reenvía su avance a la ventana.
fn slicy(app: &AppHandle, setup: &Setup, dir: &Path, from: Option<PathBuf>) -> Result<()> {
    setup.cancelled.store(false, SeqCst);
    let mut args = vec!["--components-cli=slicy".to_string()];
    args.extend(from.map(|f| format!("--components-from={}", f.display())));
    let mut child = slicer(dir, &args).spawn().map_err(|e| format!("No se pudo abrir 3D Slicer: {e}"))?;
    *setup.working.lock().unwrap_or_else(|e| e.into_inner()) = child.stdin.take();
    let mut result = None;
    for line in BufReader::new(child.stdout.take().ok_or("3D Slicer no respondió")?).lines().map_while(io::Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if v["phase"] == "result" { result = Some(v) } else { let _ = app.emit("modulo", v); }
    }
    let _ = child.wait();
    drop(setup.working.lock().unwrap_or_else(|e| e.into_inner()).take());
    register_size(dir);
    match result {
        Some(v) if v["ok"] == true => Ok(()),
        _ if setup.cancelled.load(SeqCst) => Err(CANCELLED.into()),
        Some(v) => Err(v["error"].as_str().unwrap_or("No se pudo instalar.").into()),
        None => Err("La instalación se interrumpió.".into()),
    }
}

// ───────────── Desinstalar ─────────────

/// Un programa en marcha no se puede borrar: el desinstalador se copia a una carpeta temporal y sigue desde allí.
fn relaunch_from_temp(dir: &Path) -> io::Result<()> {
    let place = std::env::temp_dir().join(format!("{TEMP}{}", std::process::id()));
    fs::create_dir_all(&place)?;
    fs::copy(std::env::current_exe()?, place.join(UNINSTALLER))?;
    Command::new(place.join(UNINSTALLER)).arg("--desinstalar").arg(dir).current_dir(&place).spawn().map(drop)
}

fn remove_path(path: &Path) -> Result<()> {
    for last in (0..10).rev() {
        match if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) } {
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) if last == 0 => return Err(format!("No se pudo borrar {}: {e}", path.display())),
            // Un programa recién cerrado o el antivirus pueden retener el archivo un momento.
            Err(_) => std::thread::sleep(Duration::from_millis(250)),
            Ok(()) => break,
        }
    }
    Ok(())
}

fn uninstall(app: &AppHandle, dir: &Path, delete_data: bool) -> Result<()> {
    // Primero se quita la conexión de Claude y Codex, mientras el programa sigue ahí.
    if dir.join(EXE).is_file() && !window_open(dir) {
        let _ = slicer(dir, &[format!("--mcp-unregister={CLIENTS}")]).output();
    }
    with_program_closed(dir, || {
        // Solo lo que puso el instalador, nunca la carpeta entera a ciegas.
        let mut gone: Vec<PathBuf> = [EXE, ASIDE, "docs", "slicy", "components", ".component-slicy.download", UNINSTALLER].iter().map(|f| dir.join(f)).collect();
        gone.extend(shortcuts(app).into_iter().flatten());
        gone.extend(user_data().filter(|_| delete_data));
        for (i, path) in gone.iter().enumerate() {
            remove_path(path)?;
            let _ = app.emit("copia", json!({ "done": i + 1, "total": gone.len() }));
        }
        let _ = fs::remove_dir(dir);
        match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(format!(r"{UNINSTALL}\{NAME}")) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(format!("No se pudo quitar 3D Slicer de la lista de Windows: {e}")),
            _ => {}
        }
        // Datos del navegador integrado: solo si no lo usa otra copia del programa.
        let web = local().join(DATA);
        let lock = web.join("EBWebView").join("lockfile");
        if !lock.exists() || File::options().write(true).open(lock).is_ok() {
            let _ = fs::remove_dir_all(web);
        }
        Ok(())
    })
}

/// La copia temporal del desinstalador, con los datos de su ventana, se borra tras cerrarse.
fn clean_after_exit() {
    let Some(place) = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf())) else { return };
    if place.starts_with(std::env::temp_dir()) && place.file_name().is_some_and(|n| n.to_string_lossy().starts_with(TEMP)) {
        let _ = Command::new("cmd").args(["/D", "/C"]).raw_arg(format!("ping -n 4 127.0.0.1 >NUL & rmdir /S /Q \"{}\"", place.display())).current_dir(std::env::temp_dir()).creation_flags(NO_WINDOW).spawn();
    }
}

// ───────────── Órdenes de la ventana ─────────────

async fn blocking<T: Send + 'static>(job: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tauri::async_runtime::spawn_blocking(job).await.map_err(text)?
}

#[tauri::command]
fn status(app: AppHandle, setup: State<Setup>) -> Status {
    let found = registered(NAME, "InstallLocation").map(PathBuf::from).filter(|d| d.join(EXE).is_file());
    let (dir, mode) = match &setup.mode {
        Mode::Uninstall(dir) => (dir.clone(), "uninstall"),
        Mode::Install => (found.unwrap_or_else(|| local().join("Programs").join(NAME)), "install"),
    };
    let [desktop, start] = shortcuts(&app).map(|p| p.is_some_and(|p| p.exists()));
    Status {
        mode,
        version: VERSION,
        installed: dir.join(EXE).is_file().then(|| registered(NAME, "DisplayVersion").unwrap_or_default()),
        slicy: dir.join("slicy").join("slicy.json").is_file(),
        source: source(),
        app_size: app_size(),
        running: window_open(&dir),
        desktop,
        start_menu: start,
        clients: clients(),
        user_data: user_data().is_some_and(|d| d.is_dir()),
        dir,
    }
}

/// Espacio libre y si se puede escribir en la carpeta, o en la primera que exista por encima. Las del
/// sistema, como Archivos de programa, piden permisos que ni el instalador ni el programa tienen.
#[tauri::command]
fn place(dir: PathBuf) -> (Option<u64>, bool) {
    let Some(real) = dir.ancestors().find(|p| p.is_dir()).filter(|_| dir.is_absolute()) else { return (None, false) };
    let probe = real.join(format!(".3d-slicer-prueba-{}", std::process::id()));
    let ok = fs::write(&probe, b"").is_ok();
    let _ = fs::remove_file(&probe);
    (system::free_disk(real), ok)
}

/// La persona ha pedido cerrar 3D Slicer. Devuelve si su ventana sigue abierta.
#[tauri::command]
async fn close_running(dir: PathBuf) -> Result<bool> {
    blocking(move || {
        if dir.join(EXE).is_file() {
            close_programs(&dir);
        }
        Ok(window_open(&dir))
    })
    .await
}

#[tauri::command]
async fn is_window_open(dir: PathBuf) -> Result<bool> {
    blocking(move || Ok(window_open(&dir))).await
}

#[tauri::command]
async fn pick_folder(app: AppHandle, current: PathBuf) -> Option<PathBuf> {
    let mut dialog = app.dialog().file().set_title("Carpeta donde instalar 3D Slicer");
    if let Some(d) = current.ancestors().find(|p| p.is_dir()) {
        dialog = dialog.set_directory(d);
    }
    let p = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_folder()).await.ok()??.into_path().ok()?;
    Some(if p.ends_with(NAME) { p } else { p.join(NAME) })
}

#[tauri::command]
async fn install_app(app: AppHandle, options: Options) -> Result<()> {
    blocking(move || {
        if !options.dir.is_absolute() {
            return Err("Elige una carpeta completa, con su unidad.".into());
        }
        fs::create_dir_all(&options.dir).map_err(|e| format!("No se puede usar esa carpeta: {e}"))?;
        with_program_closed(&options.dir, || copy_program(&app, &options))
    })
    .await
}

#[tauri::command]
async fn connect_mcp(dir: PathBuf, targets: Vec<String>) -> Result<Vec<Value>> {
    blocking(move || {
        let out = slicer(&dir, &[format!("--mcp-register={}", targets.join(","))]).output().map_err(|e| format!("No se pudo abrir 3D Slicer: {e}"))?;
        let list: Vec<Value> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
        if list.is_empty() { Err("3D Slicer no respondió.".into()) } else { Ok(list) }
    })
    .await
}

#[tauri::command]
async fn install_slicy(app: AppHandle, dir: PathBuf, from: Option<PathBuf>) -> Result<()> {
    blocking(move || slicy(&app, &app.state::<Setup>(), &dir, from)).await
}

#[tauri::command]
fn cancel(setup: State<Setup>) {
    setup.stop();
}

#[tauri::command]
fn open_app(dir: PathBuf) -> Result<()> {
    Command::new(dir.join(EXE)).current_dir(&dir).spawn().map(drop).map_err(|e| format!("No se pudo abrir 3D Slicer: {e}"))
}

#[tauri::command]
async fn uninstall_app(app: AppHandle, delete_data: bool) -> Result<()> {
    blocking(move || match app.state::<Setup>().mode.clone() {
        Mode::Uninstall(dir) => uninstall(&app, &dir, delete_data),
        Mode::Install => Err("Este programa se abrió para instalar.".into()),
    })
    .await
}

#[tauri::command]
fn minimize(window: WebviewWindow) {
    let _ = window.minimize();
}

#[tauri::command]
fn close(window: WebviewWindow) {
    let _ = window.close();
}

/// Datos de la ventana: con la copia temporal del desinstalador, que se borra entera al terminar.
fn window_data() -> PathBuf {
    let own = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf()));
    own.filter(|d| d.file_name().is_some_and(|n| n.to_string_lossy().starts_with(TEMP))).map_or_else(|| std::env::temp_dir().join("3d-slicer-instalador"), |d| d.join("ventana"))
}

pub fn run() {
    let args: Vec<_> = std::env::args_os().collect();
    let mode = match (args.get(1).is_some_and(|a| a == "--desinstalar"), args.get(2)) {
        (false, _) => Mode::Install,
        (true, Some(dir)) => Mode::Uninstall(dir.into()),
        (true, None) => {
            let dir = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf())).unwrap_or_default();
            if relaunch_from_temp(&dir).is_ok() {
                return;
            }
            Mode::Uninstall(dir)
        }
    };
    let title = format!("{} {NAME}", if mode == Mode::Install { "Instalar" } else { "Desinstalar" });
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Setup { mode, working: Mutex::default(), cancelled: AtomicBool::new(false) })
        .setup(move |app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title(title)
                .inner_size(900.0, 600.0)
                .resizable(false)
                .maximizable(false)
                .decorations(false)
                .center()
                .background_color(tauri::window::Color(28, 28, 31, 255))
                .data_directory(window_data())
                .build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![status, place, close_running, is_window_open, pick_folder, install_app, connect_mcp, install_slicy, cancel, open_app, uninstall_app, minimize, close])
        .build(tauri::generate_context!())
        .expect("no se ha podido iniciar el instalador de 3D Slicer")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                let setup = app.state::<Setup>();
                setup.stop();
                if setup.mode != Mode::Install {
                    clean_after_exit();
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un programa cualquiera que tarda un minuto hace de 3D Slicer en segundo plano.
    #[test]
    fn cierra_solo_lo_de_su_carpeta() {
        let root = std::env::temp_dir().join(format!("instalador-prueba-{}", std::process::id()));
        let (ours, other) = (root.join("nuestra"), root.join("otra"));
        let start = |dir: &Path| {
            fs::create_dir_all(dir).unwrap();
            fs::copy(PathBuf::from(std::env::var("SystemRoot").unwrap()).join(r"System32\ping.exe"), dir.join(EXE)).unwrap();
            Command::new(dir.join(EXE)).args(["-n", "60", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap()
        };
        let (mut mine, mut foreign) = (start(&ours), start(&other));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(open_programs(&ours).len(), 1);
        assert!(!window_open(&ours), "un programa sin ventana no debe impedir seguir");
        // Aunque siga en marcha se puede sustituir.
        let (new, exe) = (ours.join("nuevo"), ours.join(EXE));
        fs::write(&new, "nueva").unwrap();
        replace(&ours, &new, &exe).unwrap();
        assert!(mine.try_wait().unwrap().is_none());
        // Si algo falla, el programa vuelve a su sitio; mientras tanto nadie puede arrancarlo.
        let r = with_program_closed(&ours, || { assert!(!exe.exists()); Err("fallo".into()) });
        assert_eq!(r, Err("fallo".into()));
        assert_eq!(fs::read_to_string(&exe).unwrap(), "nueva");
        assert!(!mine.wait().unwrap().success() && open_programs(&ours).is_empty() && !ours.join(ASIDE).exists());
        assert!(foreign.try_wait().unwrap().is_none(), "ha cerrado un programa de otra carpeta");
        foreign.kill().unwrap();
        foreign.wait().unwrap();
        remove_path(&root).unwrap();
        assert!(!root.exists());
    }

    #[test]
    fn la_carga_lleva_el_programa() {
        assert!(zip::ZipArchive::new(Cursor::new(PAYLOAD)).unwrap().by_name(EXE).is_ok());
    }
}
