//! La IA de Slicy como componente opcional, con el mismo esquema que la de Voxi: no va en el
//! instalador, se descarga de las publicaciones de GitHub (etiqueta `components-vX.Y.Z`) en partes,
//! se comprueba con SHA-256 y solo entonces sustituye a la carpeta `slicy`.
//!
//! El instalador la pide sin ventana (`--components-cli=slicy`) y puede sacarla también de un paquete
//! local o de otra aplicación LQTAC (`--components-from=<carpeta>`).
//!
//! Aquí no se ejecuta nada de lo descargado.

use crate::{brain::{module, Brain}, Result};
use printer_link::{hex, Sha256};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tauri::{AppHandle, Emitter, State};

const REPOSITORY: &str = "felixdroidhuerta/LQTAC_3D_Slicer";
const TAG: &str = "components-v";
const SCHEMA: &str = "slicer3d.components.v1";
const MANIFEST: &str = "components.json";
/// Identificador y, a la vez, la única carpeta que puede tocar este componente.
const ID: &str = "slicy";
/// `3D Slicer.exe --install-components=slicy` abre la ventana y empieza a instalarla.
const ARG: &str = "--install-components=";
/// Sin ventana, para el instalador: escribe su avance en JSON, una línea por aviso.
const CLI: &str = "--components-cli=";
const FROM: &str = "--components-from=";
const STOP: &str = "Instalación cancelada.";

#[derive(Default)]
pub struct Component {
    busy: Mutex<()>,
    stop: AtomicBool,
}

#[derive(Deserialize)]
struct Part {
    name: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize)]
struct Item {
    id: String,
    version: String,
    size: u64,
    sha256: String,
    paths: Vec<String>,
    parts: Vec<Part>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    schema: String,
    #[serde(default)]
    min_app_version: String,
    components: Vec<Item>,
}

fn sha(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn version(s: &str) -> Vec<u32> {
    s.split(['.', '-']).map(|p| p.parse().unwrap_or(0)).collect()
}

/// Cualquier dato raro invalida el componente entero.
fn validate(text: &str) -> Result<Item> {
    let m: Manifest = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| "La lista de componentes no es válida.")?;
    if m.schema != SCHEMA {
        return Err("La lista de componentes no es de este programa.".into());
    }
    if version(&m.min_app_version) > version(env!("CARGO_PKG_VERSION")) && !m.min_app_version.is_empty() {
        return Err(format!("Este componente necesita 3D Slicer {} o posterior.", m.min_app_version));
    }
    let i = m.components.into_iter().find(|c| c.id == ID).ok_or("Esta publicación no incluye la IA de Slicy.")?;
    let named = |p: &Part| !p.name.is_empty() && !p.name.starts_with('.') && p.name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    let ok = i.paths == [ID] && sha(&i.sha256) && i.size > 0 && (1..=32).contains(&i.parts.len()) && i.parts.iter().all(|p| named(p) && sha(&p.sha256) && p.size > 0) && i.parts.iter().try_fold(0u64, |n, p| n.checked_add(p.size)) == Some(i.size);
    if ok { Ok(i) } else { Err("Los datos del componente no son válidos.".into()) }
}

fn hidden(program: &str) -> Command {
    // Los del sistema, no los que haya antes en la ruta de búsqueda.
    let own = std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32").join(format!("{program}.exe"))).filter(|p| cfg!(windows) && p.is_file());
    #[allow(unused_mut)]
    let mut c = Command::new(own.unwrap_or_else(|| program.into()));
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    c
}

/// Descarga por HTTPS. GitHub redirige a `githubusercontent.com`; otro destino se descarta.
fn download(url: &str, to: &Path, stop: &AtomicBool, step: &dyn Fn(u64)) -> Result<()> {
    if !url.starts_with("https://github.com/") && !url.starts_with("https://api.github.com/") {
        return Err("Origen de descarga no permitido.".into());
    }
    let mut child = hidden("curl")
        .args(["-q", "--proto", "=https", "--proto-redir", "=https", "-L", "--max-redirs", "5", "--fail", "-sS", "--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "60", "-A", "3D-Slicer", "-w", "%{url_effective}", "-o"])
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Para descargar hace falta el programa «curl», que no está en este equipo.")?;
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(STOP.into());
        }
        step(fs::metadata(to).map_or(0, |m| m.len()));
        std::thread::sleep(Duration::from_millis(250));
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(match out.status.code() {
            Some(22) => "GitHub no tiene publicado lo que se ha pedido.".into(),
            _ => format!("No se ha podido descargar: {}", String::from_utf8_lossy(&out.stderr).trim()),
        });
    }
    let last = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
    let host = last.trim().strip_prefix("https://").and_then(|r| r.split(['/', ':', '?']).next()).unwrap_or("").to_string();
    if ["github.com", "githubusercontent.com"].iter().any(|h| host == *h || host.ends_with(&format!(".{h}"))) {
        Ok(())
    } else {
        let _ = fs::remove_file(to);
        Err("La descarga ha acabado en un servidor no permitido y se ha descartado.".into())
    }
}

/// `fetch(nombre, destino, avance)` trae una parte de la publicación.
type Fetch<'a> = &'a dyn Fn(&str, &Path, &dyn Fn(u64)) -> Result<()>;
/// `tell(fase, recibido, total)`.
type Tell<'a> = &'a dyn Fn(&str, u64, u64);

/// Copia un archivo avisando de lo que lleva; se puede parar.
fn pour(from: &Path, to: &Path, stop: &AtomicBool, step: &dyn Fn(u64)) -> Result<u64> {
    let fail = |e: std::io::Error| format!("No se ha podido copiar {}: {e}", from.display());
    let (mut input, mut out, mut buf, mut done) = (fs::File::open(from).map_err(fail)?, fs::File::create(to).map_err(fail)?, vec![0; 1 << 20], 0);
    loop {
        if stop.load(Ordering::Relaxed) { return Err(STOP.into()); }
        let n = input.read(&mut buf).map_err(fail)?;
        if n == 0 { return Ok(done); }
        out.write_all(&buf[..n]).map_err(fail)?;
        done += n as u64;
        step(done);
    }
}

/// Prepara la carpeta nueva aparte con `work(temporal, archivos)` y la cambia por la anterior de una vez.
fn swap(root: &Path, version: &str, tag: &str, stop: &AtomicBool, before: &dyn Fn(), work: &dyn Fn(&Path, &Path) -> Result<()>) -> Result<()> {
    let temp = root.join(format!(".component-{ID}.download"));
    let _ = fs::remove_dir_all(&temp);
    let files = temp.join("files");
    fs::create_dir_all(&files).map_err(|e| format!("No se puede escribir en la carpeta del programa: {e}"))?;
    let all = || -> Result<()> {
        work(&temp, &files)?;
        let fresh = files.join(ID);
        if !fresh.join("slicy.json").is_file() {
            return Err("El paquete no contiene la IA de Slicy.".into());
        }
        if stop.load(Ordering::Relaxed) { return Err(STOP.into()); }
        before();
        let (target, old) = (root.join(ID), temp.join("anterior"));
        let had = target.exists();
        if had {
            fs::rename(&target, &old).map_err(|_| "La versión anterior está en uso. Cierra lo que la use y repítelo.")?;
        }
        if let Err(e) = fs::rename(&fresh, &target) {
            if had { let _ = fs::rename(&old, &target); }
            return Err(format!("No se ha podido activar el componente: {e}"));
        }
        fs::create_dir_all(root.join("components")).map_err(|e| e.to_string())?;
        let mark = json!({ "id": ID, "version": version, "tag": tag, "paths": [ID] });
        fs::write(marker(root), serde_json::to_string_pretty(&mark).unwrap_or_default()).map_err(|e| e.to_string())
    };
    let r = all();
    let _ = fs::remove_dir_all(&temp);
    r
}

/// Junta las partes, las comprueba y las descomprime.
fn install(root: &Path, item: &Item, tag: &str, fetch: Fetch, stop: &AtomicBool, progress: &dyn Fn(&str, u64), before: &dyn Fn()) -> Result<()> {
    swap(root, &item.version, tag, stop, before, &|temp, files| {
        let zip = temp.join("todo.zip");
        let mut out = fs::File::create(&zip).map_err(|e| e.to_string())?;
        let (mut all, mut done) = (Sha256::default(), 0);
        for p in &item.parts {
            let file = temp.join("parte");
            fetch(&p.name, &file, &|n| progress("download", done + n.min(p.size)))?;
            let (mut own, mut size, mut buf) = (Sha256::default(), 0u64, vec![0; 1 << 20]);
            let mut input = fs::File::open(&file).map_err(|e| e.to_string())?;
            loop {
                let n = input.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 { break; }
                if stop.load(Ordering::Relaxed) { return Err(STOP.into()); }
                size += n as u64;
                own.update(&buf[..n]);
                all.update(&buf[..n]);
                out.write_all(&buf[..n]).map_err(|e| format!("No se puede guardar la descarga: {e}"))?;
            }
            if size != p.size || !hex(&own.finish()).eq_ignore_ascii_case(&p.sha256) {
                return Err(format!("La comprobación SHA-256 de {} no coincide; se ha descartado.", p.name));
            }
            drop(input);
            let _ = fs::remove_file(&file);
            done += p.size;
        }
        drop(out);
        if !hex(&all.finish()).eq_ignore_ascii_case(&item.sha256) {
            return Err("La comprobación SHA-256 del componente no coincide; se ha descartado.".into());
        }
        progress("extract", item.size);
        let r = hidden("tar").arg("-xf").arg(&zip).arg("-C").arg(files).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        if !r.is_ok_and(|s| s.success()) {
            return Err("No se ha podido descomprimir el componente.".into());
        }
        Ok(())
    })
}

/// Un paquete de `build-components.ps1` que ya está en este equipo, con las mismas comprobaciones.
fn unpack(root: &Path, from: &Path, stop: &AtomicBool, tell: Tell) -> Result<()> {
    let item = validate(&fs::read_to_string(from.join(MANIFEST)).map_err(|e| format!("No se puede leer el paquete de Slicy: {e}"))?)?;
    let missing = |p: &&Part| !from.join(&p.name).is_file();
    if let Some(p) = item.parts.iter().find(missing) {
        return Err(format!("Al paquete de Slicy le falta el archivo {}.", p.name));
    }
    install(root, &item, "local", &|name, to, step| pour(&from.join(name), to, stop, step).map(drop), stop, &|phase, n| tell(phase, n, item.size), &|| ())
}

/// Copia el motor y el modelo de otra aplicación LQTAC. La copia es de Slicy: no depende de la otra.
fn adopt(root: &Path, from: &Path, stop: &AtomicBool, tell: Tell) -> Result<()> {
    let m = module(from).ok_or("En esa carpeta no hay ninguna IA que se pueda copiar.")?;
    let (runtime, licenses) = (m.engine.parent().filter(|d| *d != from).ok_or("Esa IA tiene los archivos en un orden que no se reconoce.")?, from.join("licenses"));
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // Solo archivos sueltos: motor, bibliotecas y licencias están siempre en un nivel.
    let inside = |d: &Path, to: &str| -> Vec<(PathBuf, String)> { fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).map(|p| { let n = name(&p); (p, format!("{to}/{n}")) }).collect() };
    let mut jobs = inside(runtime, "runtime");
    jobs.extend(inside(&licenses, "licenses"));
    jobs.push((m.model.clone(), format!("models/{}", name(&m.model))));
    let size = |p: &Path| fs::metadata(p).map_or(0, |m| m.len());
    let total = jobs.iter().map(|(p, _)| size(p)).sum();
    swap(root, "copia", "copia", stop, &|| (), &|_, files| {
        let fresh = files.join(ID);
        let mut done = 0;
        for (p, to) in &jobs {
            let to = fresh.join(to);
            fs::create_dir_all(to.parent().unwrap_or(&fresh)).map_err(|e| e.to_string())?;
            let n = pour(p, &to, stop, &|n| tell("download", done + n, total))?;
            if n != size(p) || size(&to) != n {
                return Err(format!("{} ha cambiado mientras se copiaba.", name(p)));
            }
            done += n;
        }
        let model = name(&m.model);
        let info = json!({ "version": "1.0.0", "engine": format!("llama.cpp + {}", model.trim_end_matches(".gguf")), "runtime": format!("runtime/{}", name(&m.engine)), "model": format!("models/{model}"), "context": m.context });
        fs::write(fresh.join("slicy.json"), serde_json::to_string_pretty(&info).unwrap_or_default()).map_err(|e| e.to_string())
    })
}

fn marker(root: &Path) -> PathBuf {
    root.join("components").join(format!("{ID}.json"))
}

fn mark(root: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(marker(root)).ok()?).ok()
}

/// Solo quita lo que instaló este programa.
fn uninstall(root: &Path) -> Result<()> {
    mark(root).ok_or("Esta copia no se instaló desde 3D Slicer: bórrala a mano si no la quieres.")?;
    let target = root.join(ID);
    if target.exists() {
        fs::remove_dir_all(&target).map_err(|e| format!("No se ha podido quitar del todo: {e}"))?;
    }
    fs::remove_file(marker(root)).map_err(|e| e.to_string())
}

fn root() -> Result<PathBuf> {
    std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())).ok_or_else(|| "No se encuentra la carpeta del programa.".into())
}

#[derive(Serialize)]
pub struct ComponentStatus {
    /// Se instaló desde aquí, así que también se puede quitar.
    managed: bool,
    version: Option<String>,
    /// El instalador ha pedido instalarlo.
    requested: bool,
}

#[tauri::command]
pub fn component_status() -> ComponentStatus {
    let m = root().ok().and_then(|r| mark(&r));
    ComponentStatus {
        managed: m.is_some(),
        version: m.and_then(|m| Some(m["version"].as_str()?.to_string())),
        requested: std::env::args().any(|a| a.strip_prefix(ARG).is_some_and(|l| l.split(',').any(|x| x == ID))),
    }
}

#[tauri::command(async)]
pub fn component_install(handle: AppHandle, component: State<Component>, brain: State<Brain>) -> Result<()> {
    let _one = component.busy.try_lock().map_err(|_| "Ya hay una instalación en curso.")?;
    component.stop.store(false, Ordering::Relaxed);
    let tell = |phase: &str, received: u64, total: u64| { let _ = handle.emit("component", json!({ "phase": phase, "received": received, "total": total })); };
    github(&root()?, &component.stop, &tell, &|| brain.stop())
}

/// Descarga e instala la última publicación.
fn github(root: &Path, stop: &AtomicBool, tell: Tell, before: &dyn Fn()) -> Result<()> {
    tell("check", 0, 0);
    let file = std::env::temp_dir().join(format!("lqtac-{}.json", hex(&printer_link::nonce())));
    let text = |url: &str| {
        let r = download(url, &file, stop, &|_| ()).and_then(|_| fs::read_to_string(&file).map_err(|e| e.to_string()));
        let _ = fs::remove_file(&file);
        r
    };
    let none = "Todavía no hay ninguna IA de Slicy publicada en GitHub. Mientras tanto puedes elegir la carpeta de un motor que ya tengas.";
    let list: Value = serde_json::from_str(&text(&format!("https://api.github.com/repos/{REPOSITORY}/releases?per_page=50")).map_err(|e| if e.starts_with("GitHub") { none.to_string() } else { e })?).map_err(|_| "GitHub no ha contestado como se esperaba.")?;
    let tag = |r: &Value| Some(r["tag_name"].as_str()?.strip_prefix(TAG)?.to_string());
    let mut all: Vec<&Value> = list.as_array().into_iter().flatten().filter(|r| r["draft"] != true && r["prerelease"] != true && tag(r).is_some()).collect();
    all.sort_by_key(|r| version(&tag(r).unwrap_or_default()));
    let release = all.last().ok_or(none)?;
    let url = |name: &str| release["assets"].as_array().into_iter().flatten().find(|a| a["name"] == name).and_then(|a| a["browser_download_url"].as_str()).map(String::from).ok_or_else(|| format!("La publicación no contiene {name}."));
    let item = validate(&text(&url(MANIFEST)?)?)?;
    install(root, &item, release["tag_name"].as_str().unwrap_or(""), &|name, to, step| download(&url(name)?, to, stop, step), stop, &|phase, n| tell(phase, n, item.size), before)
}

/// Instala la IA sin ventana y cuenta su avance por la salida. Se para al cerrarse la entrada, así
/// que tampoco sigue sola si el instalador se cierra. `true` si el argumento era para esto.
pub fn cli(args: &[String]) -> bool {
    let Some(list) = args.get(1).and_then(|a| a.strip_prefix(CLI)) else { return false };
    let from = args.get(2).and_then(|a| a.strip_prefix(FROM)).map(PathBuf::from);
    let say = |v: Value| { let mut o = std::io::stdout().lock(); let _ = writeln!(o, "{v}").and_then(|_| o.flush()); };
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || { let _ = std::io::stdin().read_to_end(&mut vec![]); flag.store(true, Ordering::Relaxed); });
    let last = std::cell::Cell::new((0u8, 1000));
    let tell = |phase: &str, received: u64, total: u64| {
        // Un aviso por milésima basta.
        let now = (phase.bytes().next().unwrap_or(0), received * 1000 / total.max(1));
        if last.replace(now) != now { say(json!({ "phase": phase, "id": ID, "received": received, "total": total })); }
    };
    let work = || match (&from, root()?) {
        _ if list != ID => Err("Ese componente no existe.".into()),
        (None, root) => github(&root, &stop, &tell, &|| ()),
        (Some(d), root) if d.join(MANIFEST).is_file() => unpack(&root, d, &stop, &tell),
        (Some(d), root) => adopt(&root, d, &stop, &tell),
    };
    let r: Result<()> = work();
    say(json!({ "phase": "result", "ok": r.is_ok(), "error": r.err() }));
    true
}

#[tauri::command]
pub fn component_cancel(component: State<Component>) {
    component.stop.store(true, Ordering::Relaxed);
}

#[tauri::command(async)]
pub fn component_remove(component: State<Component>, brain: State<Brain>) -> Result<()> {
    let _one = component.busy.try_lock().map_err(|_| "Hay una instalación en curso.")?;
    brain.stop();
    uninstall(&root()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(d: &[u8]) -> String {
        let mut h = Sha256::default();
        h.update(d);
        hex(&h.finish())
    }

    #[test]
    fn manifiesto() {
        let good = json!({ "schema": SCHEMA, "minAppVersion": "0.1.0", "components": [{ "id": "slicy", "version": "1.0.0", "size": 3, "sha256": "a".repeat(64), "paths": ["slicy"], "parts": [{ "name": "slicy.zip.001", "size": 3, "sha256": "b".repeat(64) }] }] });
        assert!(validate(&good.to_string()).is_ok());
        for (at, v) in [("/schema", json!("vs-voxi.components.v1")), ("/minAppVersion", json!("99.0")), ("/components/0/id", json!("voxi")), ("/components/0/size", json!(4)), ("/components/0/paths/0", json!("../ui")), ("/components/0/sha256", json!("x")), ("/components/0/parts/0/name", json!("../x")), ("/components/0/parts", json!([]))] {
            let mut bad = good.clone();
            *bad.pointer_mut(at).unwrap() = v;
            assert!(validate(&bad.to_string()).is_err(), "{at}");
        }
        assert!(download("https://example.com/x", Path::new("x"), &AtomicBool::new(false), &|_| ()).is_err());
    }

    #[test]
    fn instalar_y_quitar() {
        let root = std::env::temp_dir().join(format!("componente-{}", hex(&printer_link::nonce())));
        let src = root.join("src");
        fs::create_dir_all(src.join("slicy")).unwrap();
        fs::write(src.join("slicy/slicy.json"), "{}").unwrap();
        fs::write(src.join("slicy/peso"), vec![7u8; 5000]).unwrap();
        assert!(hidden("tar").args(["-a", "-cf"]).arg(root.join("p.zip")).arg("-C").arg(&src).arg("slicy").status().unwrap().success());
        let zip = fs::read(root.join("p.zip")).unwrap();
        let (a, b) = zip.split_at(zip.len() / 2);
        let part = |name: &str, d: &[u8]| Part { name: name.into(), size: d.len() as u64, sha256: digest(d) };
        let mut item = Item { id: ID.into(), version: "1.0.0".into(), size: zip.len() as u64, sha256: digest(&zip), paths: vec![ID.into()], parts: vec![part("p.001", a), part("p.002", b)] };
        let app = root.join("app");
        // Lo que hubiera antes se conserva si algo falla.
        fs::create_dir_all(app.join("slicy")).unwrap();
        fs::write(app.join("slicy/viejo"), "").unwrap();
        let fetch = |name: &str, to: &Path, _: &dyn Fn(u64)| fs::write(to, if name == "p.001" { a } else { b }).map_err(|e| e.to_string());
        let stop = AtomicBool::new(false);
        assert!(uninstall(&app).is_err());
        let real = std::mem::replace(&mut item.parts[1].sha256, "0".repeat(64));
        assert!(install(&app, &item, "t", &fetch, &stop, &|_, _| (), &|| ()).unwrap_err().contains("SHA-256"));
        assert!(app.join("slicy/viejo").exists() && fs::read_dir(&app).unwrap().count() == 1);
        item.parts[1].sha256 = real;
        install(&app, &item, "t", &fetch, &stop, &|_, _| (), &|| ()).unwrap();
        assert_eq!(fs::read(app.join("slicy/peso")).unwrap().len(), 5000);
        assert!(!app.join("slicy/viejo").exists());
        assert_eq!(mark(&app).unwrap()["version"], "1.0.0");
        uninstall(&app).unwrap();
        assert!(!app.join("slicy").exists());

        // El mismo paquete, en una carpeta del equipo.
        let pack = root.join("paquete");
        fs::create_dir_all(&pack).unwrap();
        let parts: Vec<Value> = item.parts.iter().map(|p| json!({ "name": p.name, "size": p.size, "sha256": p.sha256 })).collect();
        fs::write(pack.join(MANIFEST), json!({ "schema": SCHEMA, "components": [{ "id": ID, "version": "1.0.0", "size": item.size, "sha256": item.sha256, "paths": [ID], "parts": parts }] }).to_string()).unwrap();
        fs::write(pack.join("p.001"), a).unwrap();
        assert!(unpack(&app, &pack, &stop, &|_, _, _| ()).unwrap_err().contains("p.002"));
        fs::write(pack.join("p.002"), b).unwrap();
        unpack(&app, &pack, &stop, &|_, _, _| ()).unwrap();
        assert_eq!(fs::read(app.join("slicy/peso")).unwrap().len(), 5000);

        // La IA de otra aplicación: se copia con el nombre de Slicy y la original no cambia.
        let other = root.join("voxi");
        for d in ["runtime", "models", "licenses"] { fs::create_dir_all(other.join(d)).unwrap(); }
        for f in ["runtime/llama-server.exe", "runtime/ggml.dll", "models/m.gguf", "licenses/L"] { fs::write(other.join(f), f).unwrap(); }
        assert!(adopt(&app, &other, &stop, &|_, _, _| ()).is_err());
        fs::write(other.join("voxi.json"), json!({ "runtime": "runtime/llama-server.exe", "model": "models/m.gguf", "context": 8192 }).to_string()).unwrap();
        stop.store(true, Ordering::Relaxed);
        assert_eq!(adopt(&app, &other, &stop, &|_, _, _| ()).unwrap_err(), STOP);
        assert!(app.join("slicy/peso").exists(), "al parar se conserva lo anterior");
        stop.store(false, Ordering::Relaxed);
        let seen = std::cell::Cell::new((0, 0));
        adopt(&app, &other, &stop, &|_, n, t| seen.set((n, t))).unwrap();
        assert!(seen.get().0 == seen.get().1 && seen.get().1 > 0);
        assert!(module(&app.join("slicy")).is_some() && app.join("slicy/runtime/ggml.dll").exists() && app.join("slicy/licenses/L").exists() && !app.join("slicy/voxi.json").exists() && other.join("voxi.json").exists());
        assert!(!app.join(".component-slicy.download").exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
