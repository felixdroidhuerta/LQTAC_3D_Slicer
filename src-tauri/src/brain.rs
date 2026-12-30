//! Modelo de lenguaje de Slicy: llama.cpp en este equipo o un servidor compatible con OpenAI.
//!
//! El módulo local es el mismo que usan Voxi y Qbit: una carpeta con un `.json` que dice dónde
//! están el motor y el modelo. Slicy lleva el suyo en la carpeta `slicy`; el de otra aplicación
//! solo se usa si la persona elige su carpeta en Ajustes.

use crate::{bridge, config_path, Result};
use printer_link::http::Request;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{atomic::{AtomicU32, Ordering}, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tauri::{AppHandle, State};

const MANIFESTS: [&str; 3] = ["slicy.json", "voxi.json", "qbit.json"];
const TRACE: &str = "motor.json";
const LOG: &str = "motor.log";

#[derive(Default)]
struct Running {
    child: Option<Child>,
    port: u16,
}

#[derive(Default)]
pub struct Brain {
    running: Mutex<Running>,
    /// Un solo arranque a la vez.
    starting: Mutex<()>,
    /// Veces que la persona ha pedido parar.
    stops: AtomicU32,
}

impl Brain {
    fn lock(&self) -> MutexGuard<'_, Running> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Puerto del motor si sigue vivo.
    fn port(&self) -> Option<u16> {
        let mut g = self.lock();
        let alive = g.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        if !alive {
            g.child = None;
        }
        alive.then_some(g.port)
    }

    pub fn stop(&self) {
        if let Some(mut c) = self.lock().child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

#[derive(Clone, Debug)]
pub struct Module {
    folder: PathBuf,
    pub engine: PathBuf,
    pub model: PathBuf,
    pub context: u64,
}

pub fn module(folder: &Path) -> Option<Module> {
    let info: Value = MANIFESTS.iter().find_map(|m| {
        let t = std::fs::read_to_string(folder.join(m)).ok()?;
        serde_json::from_str(t.trim_start_matches('\u{feff}')).ok()
    })?;
    let inside = |k: &str| {
        let rel = Path::new(info[k].as_str()?);
        let plain = rel.components().all(|c| matches!(c, std::path::Component::Normal(_)));
        Some(folder.join(rel)).filter(|p| plain && p.is_file())
    };
    Some(Module { engine: inside("runtime")?, model: inside("model")?, context: info["context"].as_u64().unwrap_or(8192).clamp(4096, 32768), folder: folder.into() })
}

/// Dónde puede estar el módulo, por orden.
fn find(handle: &AppHandle, own: &str) -> Option<Module> {
    let mut dirs: Vec<PathBuf> = vec![];
    if !own.trim().is_empty() {
        dirs.push(own.trim().into());
    }
    // Junto al programa. Al compilar, el programa está dentro de `target/` y la carpeta, en la raíz del proyecto.
    dirs.extend(std::env::current_exe().iter().flat_map(|e| e.ancestors().skip(1).take(5)).map(|d| d.join("slicy")));
    dirs.extend(config_path(handle, "slicy"));
    dirs.iter().find_map(|d| module(d))
}

#[derive(Serialize)]
pub struct BrainStatus {
    /// Hay con qué hablar.
    ready: bool,
    running: bool,
    /// Modelo en uso.
    model: String,
    place: String,
}

#[tauri::command(async)]
pub fn brain_status(handle: AppHandle, brain: State<Brain>) -> BrainStatus {
    let c = bridge::config(&handle);
    if !c.url.trim().is_empty() {
        return BrainStatus { ready: !c.model.trim().is_empty(), running: true, model: c.model, place: c.url };
    }
    let m = find(&handle, &c.folder);
    BrainStatus {
        ready: m.is_some(),
        running: brain.port().is_some(),
        model: m.as_ref().and_then(|m| m.model.file_stem()).map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
        place: m.map_or_else(String::new, |m| m.folder.display().to_string()),
    }
}

/// Arranca el motor local si hace falta y devuelve su dirección.
fn wake(handle: &AppHandle, brain: &Brain, folder: &str) -> Result<String> {
    let _one = brain.starting.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = brain.port() {
        return Ok(format!("http://127.0.0.1:{p}/v1"));
    }
    let m = find(handle, folder).ok_or("Slicy no tiene modelo de lenguaje. En Slicy → Ajustes elige la carpeta del motor o escribe la dirección de un servidor compatible.")?;
    sweep(handle);
    let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(1).clamp(2, 8);
    // Un modelo pequeño recibe textos cortos: con la mitad de contexto ocupa casi medio giga menos.
    let small = std::fs::metadata(&m.model).is_ok_and(|f| f.len() < 2_500_000_000);
    let context = if small { m.context.min(4096) } else { m.context };
    let mut c = Command::new(&m.engine);
    // Sin copias de conversaciones anteriores en memoria. Va por entorno: los motores que no lo conocen lo pasan por alto.
    c.env("LLAMA_ARG_CACHE_RAM", "0");
    c.arg("-m").arg(&m.model).args(["--host", "127.0.0.1", "--port", &port.to_string(), "-c", &context.to_string(), "-np", "1", "-t", &threads.to_string(), "--jinja", "--no-webui"]);
    if let Some(d) = m.engine.parent() {
        c.current_dir(d);
    }
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(config_path(handle, LOG).ok().and_then(|p| std::fs::File::create(p).ok()).map_or_else(Stdio::null, Stdio::from));
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    let child = c.spawn().map_err(|e| format!("No se puede arrancar el motor de Slicy: {e}"))?;
    #[cfg(windows)]
    leash::tie(&child);
    let _ = crate::store(handle, TRACE, &json!({ "pid": child.id(), "port": port }));
    *brain.lock() = Running { child: Some(child), port };
    let end = Instant::now() + Duration::from_secs(180);
    while Instant::now() < end {
        if brain.port().is_none() {
            return Err("El motor de Slicy se ha cerrado al arrancar. Puede faltar memoria libre.".into());
        }
        if healthy(port) {
            return Ok(format!("http://127.0.0.1:{port}/v1"));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    brain.stop();
    Err("El motor de Slicy no ha respondido a tiempo.".into())
}

fn healthy(port: u16) -> bool {
    Request::get(format!("http://127.0.0.1:{port}/health")).patience(3).send().is_ok_and(|r| r.status == 200 && r.text().contains("ok"))
}

/// Cierra un motor que quedara abierto tras un cierre brusco. Solo si contesta en el puerto que
/// abrimos nosotros: así no se toca el de otro programa.
fn sweep(handle: &AppHandle) {
    let Some(t) = crate::load::<Value>(handle, TRACE) else { return };
    let (Some(pid), Some(port)) = (t["pid"].as_u64(), t["port"].as_u64()) else { return };
    if healthy(port as u16) {
        let mut c = if cfg!(windows) { Command::new("taskkill") } else { Command::new("kill") };
        if cfg!(windows) { c.args(["/F", "/PID", &pid.to_string(), "/FI", "IMAGENAME eq llama-server.exe"]); } else { c.arg(pid.to_string()); }
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
        let _ = c.stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
}

fn endpoint(url: &str) -> String {
    let u = url.trim().trim_end_matches('/');
    let u = if u.contains("://") { u.to_string() } else { format!("http://{u}") };
    if u.ends_with("/chat/completions") { u } else if u.rsplit('/').next().is_some_and(|s| s.starts_with('v') && s[1..].parse::<u32>().is_ok()) { format!("{u}/chat/completions") } else { format!("{u}/v1/chat/completions") }
}

/// Una vuelta de conversación: devuelve el mensaje del modelo, con sus llamadas a herramientas.
#[tauri::command(async)]
pub fn brain_chat(handle: AppHandle, brain: State<Brain>, messages: Value, tools: Value, limit: u32, must: Option<bool>) -> Result<Value> {
    let c = bridge::config(&handle);
    let local = c.url.trim().is_empty();
    let mut body = json!({ "messages": messages, "temperature": 0.2, "max_tokens": limit.clamp(1, 8000) });
    if tools.as_array().is_some_and(|t| !t.is_empty()) {
        body["tools"] = tools;
        body["tool_choice"] = json!(if must == Some(true) { "required" } else { "auto" });
    }
    let url = if local {
        body["cache_prompt"] = json!(true);
        body["chat_template_kwargs"] = json!({ "enable_thinking": false });
        // Los modelos LFM se entrenaron para estos valores.
        if find(&handle, &c.folder).and_then(|m| m.model.file_stem().map(|s| s.to_string_lossy().to_uppercase())).is_some_and(|n| n.contains("LFM")) {
            body["temperature"] = json!(0.1);
            body["top_k"] = json!(50);
            body["repeat_penalty"] = json!(1.1);
        }
        wake(&handle, &brain, &c.folder)?
    } else {
        body["model"] = json!(c.model);
        c.url.clone()
    };
    let ask = |url: &str| {
        let mut r = Request::post(endpoint(url)).json(&body).patience(900);
        if !local && !c.key.is_empty() {
            r = r.header("Authorization", format!("Bearer {}", c.key));
        }
        r.send()
    };
    let turn = brain.stops.load(Ordering::Relaxed);
    let r = match ask(&url) {
        // El motor se ha caído solo: se arranca otra vez y se repite la pregunta, una vez.
        Err(_) if local && brain.stops.load(Ordering::Relaxed) == turn && brain.port().is_none() => {
            let url = wake(&handle, &brain, &c.folder)?;
            ask(&url).map_err(|_| "El motor de Slicy se cierra mientras piensa. Suele faltar memoria libre: cierra algún programa y repítelo. El detalle está en motor.log.".to_string())
        }
        Err(_) if local => Err("Slicy ha dejado de pensar.".to_string()),
        r => r,
    }?;
    let v: Value = r.json().map_err(|_| "El servidor del modelo no ha contestado como se esperaba.".to_string())?;
    if let Some(m) = v.pointer("/choices/0/message") {
        return Ok(m.clone());
    }
    let why = ["/error/message", "/error", "/message"].iter().find_map(|p| v.pointer(p)?.as_str()).unwrap_or("sin detalles");
    Err(format!("El modelo ha respondido con un error: {}", why.chars().take(300).collect::<String>()))
}

/// Arranca el motor sin preguntar nada, para que la primera respuesta no tarde tanto.
#[tauri::command(async)]
pub fn brain_wake(handle: AppHandle, brain: State<Brain>) -> Result<()> {
    let c = bridge::config(&handle);
    if c.url.trim().is_empty() { wake(&handle, &brain, &c.folder).map(|_| ()) } else { Ok(()) }
}

/// Deja de pensar ya y libera la memoria del modelo.
#[tauri::command(async)]
pub fn brain_stop(brain: State<Brain>) {
    brain.stops.fetch_add(1, Ordering::Relaxed);
    brain.stop();
}

/// Ata el motor a este programa: si se cierra de golpe, Windows cierra también el motor, que
/// ocupa más de un giga de memoria.
#[cfg(windows)]
mod leash {
    use std::{ffi::c_void, os::windows::io::AsRawHandle, process::Child, ptr::null, sync::OnceLock};

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(security: *const c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(job: *mut c_void, class: i32, info: *const c_void, size: u32) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    }

    /// JOBOBJECT_EXTENDED_LIMIT_INFORMATION.
    #[repr(C)]
    #[derive(Default)]
    struct Limits {
        times: [i64; 2],
        flags: u32,
        sets: [usize; 2],
        active: u32,
        affinity: usize,
        classes: [u32; 2],
        io: [u64; 6],
        memory: [usize; 4],
    }
    const EXTENDED_LIMITS: i32 = 9;
    const KILL_ON_CLOSE: u32 = 0x2000;

    pub fn tie(child: &Child) {
        // El grupo se cierra solo, con el último programa que lo tiene abierto: este.
        static JOB: OnceLock<usize> = OnceLock::new();
        let job = *JOB.get_or_init(|| {
            let limits = Limits { flags: KILL_ON_CLOSE, ..Default::default() };
            // SAFETY: la estructura tiene el tamaño y el orden que documenta Windows, y vive durante la llamada.
            unsafe {
                let job = CreateJobObjectW(null(), null());
                if job.is_null() || SetInformationJobObject(job, EXTENDED_LIMITS, (&raw const limits).cast(), size_of::<Limits>() as u32) == 0 { 0 } else { job as usize }
            }
        });
        if job != 0 {
            // SAFETY: los dos identificadores son válidos; si falla, queda el cierre normal.
            unsafe { AssignProcessToJobObject(job as *mut c_void, child.as_raw_handle()) };
        }
    }

    #[test]
    fn tamaño() {
        assert_eq!(size_of::<Limits>(), if cfg!(target_pointer_width = "64") { 144 } else { 112 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direcciones() {
        for (a, b) in [("http://localhost:11434", "http://localhost:11434/v1/chat/completions"), ("localhost:1234/v1/", "http://localhost:1234/v1/chat/completions"), ("https://x.com/api/v3", "https://x.com/api/v3/chat/completions"), ("https://x.com/v1/chat/completions", "https://x.com/v1/chat/completions")] {
            assert_eq!(endpoint(a), b);
        }
    }

    #[test]
    fn modulo() {
        let d = std::env::temp_dir().join(format!("slicy-{}", printer_link::hex(&printer_link::nonce())));
        std::fs::create_dir_all(d.join("r")).unwrap();
        std::fs::write(d.join("r/m.exe"), "").unwrap();
        std::fs::write(d.join("m.gguf"), "").unwrap();
        let put = |t: &str| std::fs::write(d.join("voxi.json"), t).unwrap();
        put("\u{feff}{\"runtime\":\"r/m.exe\",\"model\":\"m.gguf\",\"context\":99}");
        assert_eq!(module(&d).unwrap().context, 4096);
        for bad in ["{\"runtime\":\"r/m.exe\",\"model\":\"../m.gguf\"}", "{\"runtime\":\"r/m.exe\"}", "x"] {
            put(bad);
            assert!(module(&d).is_none());
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
