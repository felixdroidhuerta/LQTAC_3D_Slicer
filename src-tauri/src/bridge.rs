//! Control desde fuera: servidor MCP por la entrada estándar (`3D Slicer.exe --mcp`) y puente local
//! con la ventana abierta. Las herramientas las ejecuta la propia ventana, igual que las de Slicy,
//! así que la persona ve lo mismo que pide el cliente.
//!
//! El puente solo escucha en 127.0.0.1, con un puerto y una clave nuevos en cada arranque.

use crate::{config_path, memory, Result};
use printer_link::{hex, http::Request, nonce};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager, State};

pub const CONFIG: &str = "asistente.json";
const DOOR: &str = "conexion-mcp.json";
const NAME: &str = "lqtac-3d-slicer";
/// Lo más largo que puede tardar una herramienta: laminar todas las camas de un proyecto grande.
const LONG: u64 = 1800;
const MAX_CALL: u64 = 16 << 20;
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Catálogo compartido por la ventana, Slicy y los clientes MCP.
const TOOLS: &str = include_str!("../../ui/tools.json");

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    /// Permite que Claude, Codex u otro cliente manejen la aplicación.
    pub mcp: bool,
    /// Permite que un cliente o Slicy envíen trabajos y manejen impresoras reales.
    pub printers: bool,
    /// Slicy pregunta antes de cualquier cambio; si no, solo antes de lo que no se puede deshacer.
    pub ask: bool,
    /// Recuerda las decisiones.
    pub learn: bool,
    /// Servidor compatible con OpenAI (Ollama, LM Studio…). Vacío: motor local.
    pub url: String,
    pub model: String,
    /// El modelo del servidor es pequeño: recibe menos herramientas.
    pub compact: bool,
    pub key: String,
    /// Carpeta con el motor local; vacía, se busca sola.
    pub folder: String,
}

impl Default for Config {
    fn default() -> Self {
        Config { mcp: false, printers: false, ask: false, learn: true, url: String::new(), model: String::new(), compact: false, key: String::new(), folder: String::new() }
    }
}

pub fn config(handle: &AppHandle) -> Config {
    crate::load(handle, CONFIG).unwrap_or_default()
}

#[derive(Serialize, Deserialize)]
struct Door {
    port: u16,
    token: String,
    pid: u32,
}

#[derive(Default)]
pub struct Bridge {
    waiting: Mutex<HashMap<u64, mpsc::Sender<Value>>>,
    next: AtomicU64,
    /// Una herramienta detrás de otra: cada una parte del resultado de la anterior.
    turn: Mutex<()>,
    open: Mutex<Option<Arc<AtomicBool>>>,
}

// ───────────── Dentro de la aplicación ─────────────

#[tauri::command]
pub fn tool_catalog() -> Value {
    serde_json::from_str(TOOLS).unwrap_or(Value::Null)
}

/// La ventana devuelve aquí el resultado de una herramienta.
#[tauri::command]
pub fn tool_result(bridge: State<Bridge>, id: u64, result: Value) {
    if let Some(tx) = bridge.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
        let _ = tx.send(result);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigReply {
    config: Config,
    /// El puente está escuchando.
    listening: bool,
    clients: Clients,
    path: String,
}

#[tauri::command]
pub fn assistant_config(handle: AppHandle, bridge: State<Bridge>) -> Result<ConfigReply> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(ConfigReply { config: config(&handle), listening: bridge.open.lock().unwrap_or_else(|e| e.into_inner()).is_some(), clients: clients(&exe.to_string_lossy()), path: config_path(&handle, CONFIG)?.display().to_string() })
}

#[tauri::command(async)]
pub fn save_assistant(handle: AppHandle, bridge: State<Bridge>, config: Config) -> Result<()> {
    crate::store(&handle, CONFIG, &config)?;
    if config.mcp { listen(&handle, &bridge) } else { close(&handle, &bridge); Ok(()) }
}

/// La ventana avisa de que ya puede ejecutar herramientas.
#[tauri::command(async)]
pub fn assistant_ready(handle: AppHandle, bridge: State<Bridge>) -> Result<()> {
    if config(&handle).mcp { listen(&handle, &bridge) } else { Ok(()) }
}

fn listen(handle: &AppHandle, bridge: &Bridge) -> Result<()> {
    let mut open = bridge.open.lock().unwrap_or_else(|e| e.into_inner());
    if open.is_some() {
        return Ok(());
    }
    let server = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("No se puede abrir el control MCP: {e}"))?;
    let port = server.local_addr().map_err(|e| e.to_string())?.port();
    let token = format!("{}{}", hex(&nonce()), hex(&nonce()));
    crate::store(handle, DOOR, &Door { port, token: token.clone(), pid: std::process::id() })?;
    let on = Arc::new(AtomicBool::new(true));
    *open = Some(on.clone());
    let handle = handle.clone();
    std::thread::spawn(move || {
        for s in server.incoming() {
            if !on.load(Ordering::SeqCst) {
                break;
            }
            let Ok(s) = s else { continue };
            let (handle, token, on) = (handle.clone(), token.clone(), on.clone());
            std::thread::spawn(move || attend(s, &handle, &token, &on));
        }
    });
    Ok(())
}

pub fn close(handle: &AppHandle, bridge: &Bridge) {
    let Some(on) = bridge.open.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    on.store(false, Ordering::SeqCst);
    if let Ok(path) = config_path(handle, DOOR) {
        // Otra ventana puede haber dejado la suya.
        if let Some(d) = door(&path).filter(|d| d.pid == std::process::id()) {
            let _ = std::fs::remove_file(&path);
            let _ = TcpStream::connect(("127.0.0.1", d.port));
        }
    }
    bridge.waiting.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

fn attend(s: TcpStream, handle: &AppHandle, token: &str, on: &AtomicBool) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = s.set_nodelay(true);
    let mut r = BufReader::new(s);
    let (status, body) = match read_call(&mut r, token) {
        Err(status) => (status, json!({ "error": "Acceso local no autorizado." })),
        Ok(v) if v["name"] == "ping" => (200, json!({ "result": "ok" })),
        Ok(v) => {
            let bridge = handle.state::<Bridge>();
            let _turn = bridge.turn.lock().unwrap_or_else(|e| e.into_inner());
            // La ventana contesta { result } o { error }.
            (200, if on.load(Ordering::SeqCst) { ask_window(handle, &bridge, &v) } else { json!({ "error": "El control MCP está apagado." }) })
        }
    };
    let body = body.to_string();
    let _ = write!(r.get_mut(), "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
}

fn ask_window(handle: &AppHandle, bridge: &Bridge, call: &Value) -> Value {
    let id = bridge.next.fetch_add(1, Ordering::SeqCst) + 1;
    let (tx, rx) = mpsc::channel();
    bridge.waiting.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
    let sent = handle.emit("tool-call", json!({ "id": id, "name": call["name"], "args": call["arguments"] }));
    let out = sent.ok().and_then(|()| rx.recv_timeout(Duration::from_secs(LONG)).ok());
    bridge.waiting.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
    out.unwrap_or_else(|| json!({ "error": "3D Slicer no ha contestado." }))
}

/// Lee una petición. Un navegador siempre manda `Origin`: se rechaza aunque supiera la clave.
fn read_call(r: &mut impl BufRead, token: &str) -> std::result::Result<Value, u16> {
    let mut line = || {
        let mut l = String::new();
        (&mut *r).take(1 << 14).read_line(&mut l).map_err(|_| 400u16).map(|_| l.trim_end().to_string())
    };
    let first = line()?;
    let (mut size, mut known, mut origin) = (0u64, false, false);
    for _ in 0..64 {
        let l = line()?;
        if l.is_empty() {
            break;
        }
        let Some((k, v)) = l.split_once(':') else { return Err(400) };
        match k.to_lowercase().as_str() {
            "content-length" => size = v.trim().parse().map_err(|_| 400u16)?,
            "authorization" => known = v.trim() == format!("Bearer {token}"),
            "origin" => origin = true,
            _ => {}
        }
    }
    if first != "POST /call HTTP/1.1" || !known || origin {
        return Err(403);
    }
    if size > MAX_CALL {
        return Err(413);
    }
    let mut body = vec![0; size as usize];
    r.read_exact(&mut body).map_err(|_| 400u16)?;
    serde_json::from_slice(&body).map_err(|_| 400)
}

// ───────────── Configuración para los clientes ─────────────

#[derive(Serialize)]
pub struct Clients {
    claude: String,
    desktop: String,
    codex: String,
}

fn clients(exe: &str) -> Clients {
    // En TOML una cadena entre comillas simples deja las barras como están.
    let toml = if exe.contains('\'') { json!(exe).to_string() } else { format!("'{exe}'") };
    Clients {
        claude: format!("claude mcp add {NAME} --scope user -- \"{exe}\" --mcp"),
        desktop: serde_json::to_string_pretty(&json!({ "mcpServers": { NAME: { "type": "stdio", "command": exe, "args": ["--mcp"] } } })).unwrap_or_default(),
        codex: format!("[mcp_servers.{NAME}]\ncommand = {toml}\nargs = ['--mcp']\nstartup_timeout_sec = 60\ntool_timeout_sec = {LONG}\n"),
    }
}

// ───────────── Servidor MCP ─────────────

/// Carpeta de configuración, sin Tauri: el servidor MCP no abre ninguna ventana.
fn home() -> Option<PathBuf> {
    let var = |k| std::env::var_os(k).map(PathBuf::from);
    if let Some(d) = var(crate::DATA) {
        return Some(d);
    }
    let base = if cfg!(windows) {
        var("APPDATA")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?
    };
    Some(base.join("com.lqtac.slicer3d"))
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn door(path: &Path) -> Option<Door> {
    read(path)
}

/// `Err(None)`: no hay nadie al otro lado.
fn knock(dir: &Path, name: &str, args: &Value) -> std::result::Result<Value, Option<String>> {
    let d = door(&dir.join(DOOR)).ok_or(None)?;
    let r = Request::post(format!("http://127.0.0.1:{}/call", d.port)).header("Authorization", format!("Bearer {}", d.token)).json(&json!({ "name": name, "arguments": args })).patience(LONG + 5).send().map_err(|e| if e.contains("cortado") || e.contains("tardado") { Some(e) } else { None })?;
    let v = r.json().map_err(Some)?;
    match v.get("error").and_then(Value::as_str) {
        _ if r.status == 403 => Err(None),
        Some(e) => Err(Some(e.into())),
        None => Ok(v["result"].clone()),
    }
}

/// Llama a la ventana y, si está cerrada, la abre.
fn call(dir: &Path, name: &str, args: &Value) -> Result<Value> {
    match knock(dir, name, args) {
        Ok(v) => return Ok(v),
        Err(Some(e)) => return Err(e),
        Err(None) => {}
    }
    if !read::<Config>(&dir.join(CONFIG)).unwrap_or_default().mcp {
        return Err("El control desde fuera está apagado. En 3D Slicer, abre Slicy → Ajustes y activa «Permitir que Claude, Codex y otros clientes manejen la aplicación».".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = std::process::Command::new(exe);
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0000_0208);
    c.spawn().map_err(|e| format!("No se puede abrir 3D Slicer: {e}"))?;
    let end = Instant::now() + Duration::from_secs(45);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(400));
        if knock(dir, "ping", &json!({})).is_ok() {
            return knock(dir, name, args).map_err(|e| e.unwrap_or_else(|| "3D Slicer se ha cerrado.".into()));
        }
    }
    Err("3D Slicer no ha terminado de abrirse.".into())
}

const HELP: &str = "Controla 3D Slicer by LQTAC, abierto en este equipo: modelos, camas, cortes, roscas, texturas, pintura, ajustes, perfiles, calibración, laminado, G-code e impresoras. Si está cerrado, se abre solo. \
Empieza por slicer_status y slicer_memory (action=list): ahí están las preferencias aprendidas de la persona; respétalas. Lee slicer_guide si dudas. \
Medidas en milímetros y grados; las camas se numeran desde 1. Los objetos se nombran por su id, su nombre o «seleccionado». \
Mira el resultado con slicer_view. Casi todo se deshace con slicer_history. \
Cuando la persona decida algo que valga para otras veces, guárdalo con slicer_memory (action=remember). \
Cuando repita una tarea, ofrécele guardarla con slicer_process: sus instrucciones deben tener al menos 1000 caracteres y ser completas. \
No envíes trabajos ni muevas impresoras sin que la persona lo pida en ese momento.";

/// Herramientas tal como las espera un cliente MCP.
fn public_tools() -> Vec<Value> {
    let all: Value = serde_json::from_str(TOOLS).unwrap_or_default();
    all["tools"].as_array().into_iter().flatten().map(|t| {
        let read = t["risk"] == "read";
        json!({ "name": t["name"], "title": t["title"], "description": t["description"], "inputSchema": t["inputSchema"],
            "annotations": { "title": t["title"], "readOnlyHint": read, "destructiveHint": t["risk"] == "danger", "openWorldHint": t["name"] == "slicer_printer" } })
    }).collect()
}

fn text(v: &Value) -> Value {
    if v.get("content").is_some_and(Value::is_array) {
        return v.clone();
    }
    let t = v.as_str().map_or_else(|| v.to_string(), str::to_string);
    json!({ "content": [{ "type": "text", "text": t }] })
}

const RESOURCES: [(&str, &str, &str, &str); 4] = [
    ("slicer://project/tree", "Proyecto", "slicer_project", "{}"),
    ("slicer://settings", "Ajustes en uso", "slicer_settings_get", "{}"),
    ("slicer://memory", "Preferencias aprendidas", "slicer_memory", "{\"action\":\"list\"}"),
    ("slicer://processes", "Procesos guardados", "slicer_process", "{\"action\":\"list\"}"),
];

/// Contesta a un mensaje. `run` ejecuta una herramienta en la ventana.
fn handle(m: &Value, dir: &Path, run: &dyn Fn(&str, &Value) -> Result<Value>) -> Option<Value> {
    let id = m.get("id").cloned();
    let fail = |code: i32, t: &str| Some(json!({ "jsonrpc": "2.0", "id": id.clone().unwrap_or(Value::Null), "error": { "code": code, "message": t } }));
    let (Some(method), "2.0") = (m["method"].as_str(), m["jsonrpc"].as_str().unwrap_or("")) else { return fail(-32600, "Invalid Request") };
    id.as_ref()?;
    let p = &m["params"];
    let result = match method {
        "initialize" => {
            let v = p["protocolVersion"].as_str().filter(|v| VERSIONS.contains(v)).unwrap_or(VERSIONS[0]);
            json!({ "protocolVersion": v, "capabilities": { "tools": {}, "prompts": {}, "resources": {} }, "serverInfo": { "name": NAME, "title": "3D Slicer by LQTAC", "version": env!("CARGO_PKG_VERSION") }, "instructions": HELP })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": public_tools() }),
        "tools/call" => {
            let name = p["name"].as_str().unwrap_or("");
            if !public_tools().iter().any(|t| t["name"] == name) {
                return fail(-32602, "Esa herramienta no existe.");
            }
            let args = if p["arguments"].is_object() { p["arguments"].clone() } else { json!({}) };
            match run(name, &args) {
                Ok(v) => text(&v),
                Err(e) => json!({ "isError": true, "content": [{ "type": "text", "text": e }] }),
            }
        }
        "resources/list" => json!({ "resources": RESOURCES.map(|r| json!({ "uri": r.0, "name": r.1, "mimeType": "application/json" })) }),
        "resources/templates/list" => json!({ "resourceTemplates": [] }),
        "resources/read" => {
            let Some(r) = RESOURCES.iter().find(|r| p["uri"] == r.0) else { return fail(-32002, "Ese recurso no existe.") };
            match run(r.2, &serde_json::from_str(r.3).unwrap_or_default()) {
                Ok(v) => json!({ "contents": [{ "uri": r.0, "mimeType": "application/json", "text": v.as_str().map_or_else(|| v.to_string(), str::to_string) }] }),
                Err(e) => return fail(-32603, &e),
            }
        }
        // Cada proceso guardado es una orden lista para usar en el cliente.
        "prompts/list" => json!({ "prompts": memory::read_processes(dir).iter().map(|q| json!({ "name": q.id, "title": q.name, "description": q.description, "arguments": [{ "name": "detalles", "description": "Lo que cambia esta vez (opcional)", "required": false }] })).collect::<Vec<_>>() }),
        "prompts/get" => {
            let Some(q) = memory::read_processes(dir).into_iter().find(|q| p["name"] == q.id.as_str()) else { return fail(-32602, "Ese proceso no existe.") };
            let extra = p["arguments"]["detalles"].as_str().filter(|t| !t.trim().is_empty()).map_or(String::new(), |t| format!("\n\nESTA VEZ: {t}"));
            json!({ "description": q.description, "messages": [{ "role": "user", "content": { "type": "text", "text": format!("Ejecuta en 3D Slicer el proceso «{}» con las herramientas slicer_*.\n\n{}{extra}", q.name, q.prompt) } }] })
        }
        _ => return fail(-32601, "Method not found"),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Bucle del servidor: un mensaje JSON por línea.
pub fn stdio() {
    let Some(dir) = home() else { return };
    let run = |name: &str, args: &Value| call(&dir, name, args);
    let mut input = std::io::stdin().lock();
    loop {
        let mut line = Vec::new();
        match (&mut input).take(MAX_CALL).read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let reply = match serde_json::from_slice::<Value>(&line) {
            Ok(m) => handle(&m, &dir, &run),
            Err(_) => Some(json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } })),
        };
        if let Some(r) = reply {
            let mut out = std::io::stdout().lock();
            if writeln!(out, "{r}").and_then(|()| out.flush()).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocolo() {
        let run = |name: &str, args: &Value| if name == "slicer_status" { Ok(json!({ "ok": args })) } else { Err("no".to_string()) };
        let ask = |v: Value| handle(&v, Path::new("/no/existe"), &run);
        let r = ask(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } })).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(ask(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "1999" } })).unwrap()["result"]["protocolVersion"], VERSIONS[0]);
        assert!(ask(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let t = ask(json!({ "jsonrpc": "2.0", "id": "a", "method": "tools/list" })).unwrap();
        assert!(t["result"]["tools"].as_array().unwrap().len() > 30 && t["id"] == "a");
        let ok = ask(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "slicer_status", "arguments": { "x": 1 } } })).unwrap();
        assert_eq!(ok["result"]["content"][0]["text"], "{\"ok\":{\"x\":1}}");
        assert_eq!(ask(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "slicer_new" } })).unwrap()["result"]["isError"], true);
        assert!(ask(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "borrar_disco" } })).unwrap()["error"].is_object());
        assert_eq!(ask(json!({ "id": 2 })).unwrap()["error"]["code"], -32600);
        // Los procesos de serie se ofrecen como órdenes del cliente.
        let list = ask(json!({ "jsonrpc": "2.0", "id": 3, "method": "prompts/list" })).unwrap();
        let first = list["result"]["prompts"][0]["name"].clone();
        let got = ask(json!({ "jsonrpc": "2.0", "id": 4, "method": "prompts/get", "params": { "name": first, "arguments": { "detalles": "en PETG" } } })).unwrap();
        let body = got["result"]["messages"][0]["content"]["text"].as_str().unwrap();
        assert!(body.chars().count() > 1000 && body.ends_with("ESTA VEZ: en PETG"));
    }

    #[test]
    fn puerta_cerrada() {
        let ask = |head: &str| read_call(&mut BufReader::new(format!("{head}\r\n\r\n{{\"name\":\"x\"}}").as_bytes()), "clave");
        let ok = "POST /call HTTP/1.1\r\nAuthorization: Bearer clave\r\nContent-Length: 12";
        assert_eq!(ask(ok).unwrap()["name"], "x");
        assert_eq!(ask(&ok.replace("clave", "otra")), Err(403));
        assert_eq!(ask(&format!("{ok}\r\nOrigin: http://malo.com")), Err(403));
        assert_eq!(ask(&ok.replace("POST", "GET")), Err(403));
        assert_eq!(ask(&ok.replace("12", "99999999999")), Err(413));
    }

    #[test]
    fn catalogo_bien_formado() {
        let all: Value = serde_json::from_str(TOOLS).unwrap();
        let mut names = std::collections::HashSet::new();
        for t in all["tools"].as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            assert!(name.starts_with("slicer_") && name.len() <= 48 && names.insert(name), "{name}");
            assert!(t["inputSchema"]["type"] == "object" && t["description"].as_str().unwrap().len() > 30, "{name}");
            assert!(["read", "edit", "danger", "mixed"].contains(&t["risk"].as_str().unwrap()), "{name}");
            let props = t["inputSchema"]["properties"].as_object().unwrap();
            for k in t["inputSchema"]["required"].as_array().into_iter().flatten().chain(t["core"].as_array().into_iter().flatten()) {
                assert!(props.contains_key(k.as_str().unwrap()), "{name}: {k}");
            }
        }
    }
}
