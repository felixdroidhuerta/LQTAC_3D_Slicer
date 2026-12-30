//! Cada tipo de conexión: qué pide, cómo se envía, cómo se consulta y cómo se controla.

use crate::{
    hash,
    http::{self, encode, Request, Response, Url},
    ws::Socket,
    Progress, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read, Write},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    #[default]
    None,
    Moonraker,
    Creality,
    OctoPrint,
    PrusaLink,
    Duet,
    Repetier,
    Mks,
    Esp3d,
    Flashforge,
    Elegoo,
    ElegooCc2,
    Obico,
    SimplyPrint,
}

/// Lo que pregunta la interfaz por cada tipo: clave, contraseña, impresora y ayuda.
#[derive(Serialize)]
pub struct Info {
    pub id: Kind,
    pub name: &'static str,
    /// Nombre de la clave, o vacío si no usa.
    pub key: &'static str,
    pub login: bool,
    /// Nombre del dato que identifica a la impresora dentro del servidor.
    pub slot: &'static str,
    pub help: &'static str,
}

const fn info(id: Kind, name: &'static str, key: &'static str, login: bool, slot: &'static str, help: &'static str) -> Info {
    Info { id, name, key, login, slot, help }
}

pub const KINDS: [Info; 14] = [
    info(Kind::None, "Sin conexión", "", false, "", ""),
    info(Kind::Moonraker, "Klipper (Moonraker)", "Clave API, si la pide", false, "", "Dirección de la impresora, por ejemplo 192.168.1.50 o 192.168.1.50:7125."),
    info(Kind::Creality, "Creality (K1, K2, Ender-3 V3…)", "", false, "", "Dirección IP que aparece en la pantalla de la impresora, en Red."),
    info(Kind::OctoPrint, "OctoPrint", "Clave API", false, "", "Dirección de OctoPrint, por ejemplo octopi.local. La clave está en Ajustes, Claves de aplicación."),
    info(Kind::PrusaLink, "PrusaLink", "Clave API", true, "", "Usa la clave, o el usuario y la contraseña que aparecen en la pantalla."),
    info(Kind::Duet, "Duet", "Contraseña, si la pide", false, "", "Dirección del panel web de la Duet."),
    info(Kind::Repetier, "Repetier-Server", "Clave API", false, "Impresora (slug)", "Dirección y puerto, por ejemplo 192.168.1.50:3344."),
    info(Kind::Mks, "MKS Wi-Fi", "", false, "", "Dirección IP del módulo."),
    info(Kind::Esp3d, "ESP3D", "", false, "", "Dirección IP del módulo. Los nombres de archivo se recortan a ocho letras."),
    info(Kind::Flashforge, "Flashforge", "Código de acceso", false, "Número de serie", "Con número de serie y código usa el modo LAN de las Adventurer 5M; sin ellos, el protocolo antiguo."),
    info(Kind::Elegoo, "Elegoo (Centauri Carbon)", "", false, "", "Dirección IP de la impresora."),
    info(Kind::ElegooCc2, "Elegoo Centauri Carbon 2", "Código de acceso", false, "", "Solo envía el archivo: se empieza desde la pantalla de la impresora."),
    info(Kind::Obico, "Obico", "Token de acceso", false, "Número de impresora", "Dirección del servidor, por ejemplo https://app.obico.io."),
    info(Kind::SimplyPrint, "SimplyPrint", "Clave API", false, "Número de impresora", "En la dirección va el número de tu organización. La API de archivos pide el plan Print Farm. Sin número de impresora, el trabajo va a la cola."),
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Host {
    pub name: String,
    pub kind: Kind,
    pub address: String,
    pub key: String,
    pub user: String,
    pub password: String,
    /// Slug, número de serie o identificador.
    pub slot: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    #[default]
    Unknown,
    Idle,
    Printing,
    Paused,
    Finished,
    Error,
    Busy,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub state: State,
    pub file: String,
    /// De 0 a 1.
    pub progress: Option<f64>,
    pub left_s: Option<f64>,
    pub elapsed_s: Option<f64>,
    /// Actual y objetivo.
    pub nozzle: Option<[f64; 2]>,
    pub bed: Option<[f64; 2]>,
    pub chamber: Option<f64>,
    pub layer: Option<[u64; 2]>,
    pub message: String,
}

/// Bobina cargada en un cambiador (CFS de Creality, IFS de Flashforge).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spool {
    /// Caja, desde 1. 0 es el portabobinas externo.
    pub unit: i64,
    pub slot: i64,
    pub material: String,
    pub name: String,
    pub color: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Command {
    Pause,
    Resume,
    Cancel,
}

fn num(v: &Value, path: &str) -> Option<f64> {
    let v = v.pointer(path)?;
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|n| n.is_finite())
}

fn text(v: &Value, path: &str) -> String {
    v.pointer(path).and_then(|t| t.as_str()).unwrap_or("").into()
}

fn pair(v: &Value, now: &str, goal: &str) -> Option<[f64; 2]> {
    Some([num(v, now)?, num(v, goal).unwrap_or(0.0)])
}

fn millis() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// Nombre que aceptan todos los equipos: letras, números, punto, guion y guion bajo.
pub fn safe_name(name: &str) -> String {
    let plain = |c: char| match c { 'á' | 'à' => 'a', 'é' | 'è' => 'e', 'í' => 'i', 'ó' | 'ò' => 'o', 'ú' | 'ü' => 'u', 'ñ' => 'n', 'ç' => 'c', 'Á' => 'A', 'É' => 'E', 'Í' => 'I', 'Ó' => 'O', 'Ú' => 'U', 'Ñ' => 'N', c => c };
    let s: String = name.chars().map(plain).map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    let stem = s.trim_start_matches('.').trim_end_matches(".gcode").trim_matches('_');
    format!("{}.gcode", if stem.is_empty() { "pieza" } else { stem })
}

/// Consola de texto por TCP, como la de MKS y Flashforge.
struct Console(BufReader<std::net::TcpStream>);

impl Console {
    fn open(host: &str, port: u16) -> Result<Console> {
        let s = http::connect(host, port, 5)?;
        let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
        Ok(Console(BufReader::new(s)))
    }

    /// Envía una orden y lee hasta el «ok».
    fn ask(&mut self, cmd: &str) -> Result<String> {
        self.0.get_mut().write_all(format!("{cmd}\r\n").as_bytes()).map_err(|_| "Se ha cortado la conexión con la impresora.")?;
        let mut out = String::new();
        for _ in 0..200 {
            let mut l = Vec::new();
            match (&mut self.0).take(4096).read_until(b'\n', &mut l) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let l = String::from_utf8_lossy(&l).trim().to_string();
            out += &l;
            out.push('\n');
            if l == "ok" || l.starts_with("ok ") {
                return Ok(out);
            }
            if l.to_lowercase().starts_with("error") {
                return Err(format!("La impresora ha respondido: {l}"));
            }
        }
        Err("La impresora no ha confirmado la orden.".into())
    }
}

/// `T0:210.0 /210.0 B:60.0 /60.0`
fn marlin_temps(t: &str, st: &mut Status) {
    let get = |names: &[&str]| names.iter().find_map(|n| {
        let r = t[t.find(n)? + n.len()..].trim_start();
        let first: String = r.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect();
        let goal = r[first.len()..].trim_start().strip_prefix('/').map(|g| g.trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<String>()).unwrap_or_default();
        Some([first.parse().ok()?, goal.parse().unwrap_or(0.0)])
    });
    st.nozzle = get(&["T0:", "T:"]);
    st.bed = get(&["B:"]);
}

impl Host {
    fn base(&self) -> Result<String> {
        let a = self.address.trim().trim_end_matches('/');
        if a.is_empty() {
            return Err("Falta la dirección de la impresora.".into());
        }
        let a = if a.contains("://") { a.to_string() } else { format!("http://{a}") };
        Url::parse(&a)?;
        Ok(a)
    }

    fn machine(&self) -> Result<Url> {
        Url::parse(&self.base()?)
    }

    fn auth<'a>(&self, r: Request<'a>) -> Request<'a> {
        match self.kind {
            Kind::Obico => r.header("Authorization", format!("Bearer {}", self.key.trim())),
            Kind::SimplyPrint => r.header("X-API-KEY", self.key.trim()).header("Accept", "application/json"),
            Kind::ElegooCc2 => r.header("X-Token", self.cc2_token()).header("Accept", "application/json"),
            Kind::PrusaLink if self.key.trim().is_empty() => r.login(&self.user, &self.password),
            _ if self.key.trim().is_empty() => r,
            _ => r.header("X-Api-Key", self.key.trim()),
        }
    }

    fn cc2_token(&self) -> &str {
        // Es el código que traen de fábrica cuando no se ha puesto ninguno.
        if self.key.trim().is_empty() { "123456" } else { self.key.trim() }
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> Result<Response> {
        let r = self.auth(Request::new(method, format!("{}/{path}", self.base()?)));
        match body {
            Some(b) => r.json(&b),
            None => r,
        }.send()?.ok()
    }

    fn get(&self, path: &str) -> Result<Value> {
        self.call("GET", path, None)?.json()
    }

    fn simply(&self) -> Result<String> {
        let id: String = self.address.trim().trim_end_matches('/').rsplit('/').next().unwrap_or("").into();
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            return Err("En la dirección va el número de tu organización de SimplyPrint.".into());
        }
        Ok(id)
    }

    fn simply_call(&self, path: &str, body: Option<Value>) -> Result<Value> {
        let url = format!("https://api.simplyprint.io/{}/{path}", self.simply()?);
        let r = self.auth(if body.is_some() { Request::post(url) } else { Request::get(url) });
        let v = match &body { Some(b) => r.json(b), None => r }.send()?.ok()?.json()?;
        if v["status"] == false { Err(format!("SimplyPrint: {}", text(&v, "/message"))) } else { Ok(v) }
    }

    fn flashforge_lan(&self) -> bool {
        self.kind == Kind::Flashforge && !self.key.trim().is_empty() && !self.slot.trim().is_empty()
    }

    fn flashforge(&self, path: &str, extra: Value) -> Result<Value> {
        let mut b = json!({ "serialNumber": self.slot.trim(), "checkCode": self.key.trim() });
        if let (Some(b), Value::Object(e)) = (b.as_object_mut(), extra) {
            b.extend(e);
        }
        let v = Request::post(format!("http://{}:8898/{path}", self.machine()?.host)).json(&b).send()?.ok()?.json()?;
        flashforge_ok(v)
    }

    fn flashforge_console(&self) -> Result<Console> {
        let mut c = Console::open(&self.machine()?.host, 8899)?;
        c.ask("~M601 S1")?;
        Ok(c)
    }

    /// Duet con ordenador (DSF) o sin él.
    fn duet(&self) -> Result<bool> {
        let pass = if self.key.is_empty() { "reprap" } else { &self.key };
        let r = Request::get(format!("{}/rr_connect?password={}", self.base()?, encode(pass))).send()?;
        if r.status == 200 {
            return match r.json().ok().and_then(|v| num(&v, "/err")).unwrap_or(0.0) as i64 {
                0 => Ok(false),
                1 => Err("Contraseña incorrecta.".into()),
                _ => Err("La Duet no admite más conexiones ahora mismo.".into()),
            };
        }
        self.get("machine/status").map(|_| true)
    }

    fn duet_code(&self, dsf: bool, code: &str) -> Result<()> {
        if dsf {
            self.auth(Request::post(format!("{}/machine/code", self.base()?))).body("text/plain", code.as_bytes()).send()?.ok()?;
        } else {
            self.call("GET", &format!("rr_gcode?gcode={}", encode(code)), None)?;
        }
        Ok(())
    }

    fn esp(&self, code: &str) -> Result<String> {
        Ok(self.call("GET", &format!("command?plain={}", encode(code)), None)?.text())
    }

    fn elegoo(&self, cmd: u32, data: Value) -> Result<Value> {
        let mut s = Socket::open(&self.machine()?.host, 3030, "/websocket")?;
        let id = hash::hex(&hash::nonce());
        let ask = json!({ "Id": "", "Data": { "Cmd": cmd, "Data": data, "RequestID": id, "MainboardID": "", "TimeStamp": millis() as u64, "From": 1 } });
        s.send(&ask.to_string())?;
        // El estado llega como mensaje aparte; el resto, como confirmación de la orden.
        let v = s.wait(20.0, |t| serde_json::from_str::<Value>(t).ok().filter(|v| if cmd == 0 { v.get("Status").is_some() } else { v["Data"]["Cmd"] == cmd }))?;
        s.close();
        let v = v.ok_or("La impresora no ha contestado a la orden.")?;
        match v.pointer("/Data/Data/Ack").and_then(|a| a.as_i64()) {
            None | Some(0) => Ok(v),
            Some(1) => Err("La impresora está ocupada.".into()),
            Some(2) => Err("La impresora no encuentra el archivo.".into()),
            Some(3) => Err("El archivo ha llegado dañado a la impresora.".into()),
            Some(7) => Err("El archivo es para otro modelo de impresora.".into()),
            Some(n) => Err(format!("La impresora ha rechazado la orden (código {n}).")),
        }
    }

    fn creality(&self) -> Result<Socket> {
        Socket::open(&self.machine()?.host, 9999, "/")
    }

    fn creality_info(&self) -> Result<Value> {
        Request::get(format!("http://{}/info", self.machine()?.host)).send()?.ok()?.json()
    }

    /// Modelos con CFS y su propia carpeta de archivos.
    fn creality_cfs(&self) -> bool {
        self.creality_info().is_ok_and(|v| ["F008", "F012", "F021", "F022"].contains(&text(&v, "/model").as_str()))
    }

    /// Comprueba la conexión y dice con qué ha hablado.
    pub fn test(&self) -> Result<String> {
        Ok(match self.kind {
            Kind::None => return Err("Elige un tipo de conexión.".into()),
            Kind::Moonraker => {
                let v = self.get("server/info")?;
                let s = v.pointer("/result/klippy_state").and_then(|s| s.as_str()).ok_or("El equipo responde, pero no es Moonraker.")?;
                format!("{} · Klipper: {}", format!("Moonraker {}", text(&v, "/result/moonraker_version")).trim(), if s == "ready" { "listo" } else { s })
            }
            Kind::Creality => {
                let v = self.creality_info()?;
                let m = text(&v, "/model");
                format!("{} · conectada", crate::discover::creality_model(&m).map_or_else(|| format!("Creality {m}").trim().to_string(), String::from))
            }
            Kind::OctoPrint => {
                let v = self.get("api/version")?;
                let t = text(&v, "/text");
                if t.is_empty() { "Servidor compatible con OctoPrint".into() } else { t }
            }
            Kind::PrusaLink => {
                let v = self.get("api/version")?;
                format!("PrusaLink {}", [text(&v, "/hostname"), text(&v, "/text")].join(" ").trim())
            }
            Kind::Duet => if self.duet()? { "Duet con ordenador integrado" } else { "Duet" }.into(),
            Kind::Repetier => {
                let l = self.printers()?;
                if !self.slot.is_empty() && !l.iter().any(|p| p.0 == self.slot) {
                    return Err(format!("Repetier no tiene ninguna impresora «{}». Tiene: {}.", self.slot, l.iter().map(|p| p.0.as_str()).collect::<Vec<_>>().join(", ")));
                }
                format!("Repetier-Server con {} impresoras", l.len())
            }
            Kind::Mks => { Console::open(&self.machine()?.host, 8080)?.ask("M105")?; "Módulo MKS".into() }
            Kind::Esp3d => { self.esp("M105")?; "Módulo ESP3D".into() }
            Kind::Flashforge if self.flashforge_lan() => format!("Flashforge {}", text(&self.flashforge("detail", json!({}))?, "/detail/name")),
            Kind::Flashforge => { self.flashforge_console()?; "Flashforge".into() }
            Kind::Elegoo => {
                self.elegoo(0, json!({}))?;
                "Elegoo".into()
            }
            Kind::ElegooCc2 => { elegoo_ok(self.get(&format!("system/info?X-Token={}", encode(self.cc2_token())))?)?; "Elegoo Centauri Carbon 2".into() }
            Kind::Obico => { self.get("api/v1/version/")?; format!("Obico con {} impresoras", self.printers()?.len()) }
            Kind::SimplyPrint => { self.simply_call("account/Test", None)?; "SimplyPrint".into() }
        }.trim().to_string())
    }

    /// Impresoras de un servidor que maneja varias: identificador y nombre.
    pub fn printers(&self) -> Result<Vec<(String, String)>> {
        let list = |v: Value, id: &str, name: &str| v.as_array().into_iter().flatten().map(|p| (p[id].as_str().map_or_else(|| p[id].to_string(), String::from), text(p, name))).collect();
        Ok(match self.kind {
            Kind::Repetier => list(self.get("printer/list")?["data"].take(), "slug", "/name"),
            Kind::Obico => {
                let mut v = self.get("api/v1/printers/")?;
                list(if v.is_array() { v } else { v["results"].take() }, "id", "/name")
            }
            Kind::SimplyPrint => list(self.simply_call("printers/Get", Some(json!({ "page": 1, "page_size": 100 })))?["data"].take(), "id", "/printer/name"),
            _ => vec![],
        })
    }

    /// Envía un G-code y, si se pide, empieza a imprimirlo. Devuelve lo que hay que contar.
    pub fn upload(&self, name: &str, data: &[u8], start: bool, spools: &[Spool], progress: Progress) -> Result<String> {
        let name = safe_name(name);
        let sent = if start { "Enviado: la impresora está empezando." } else { "Enviado a la impresora." }.to_string();
        let base = if self.kind == Kind::SimplyPrint { String::new() } else { self.base()? };
        let flag = |b: bool| if b { "true" } else { "false" };
        match self.kind {
            Kind::None => return Err("Elige un tipo de conexión.".into()),
            Kind::Moonraker => {
                let r = self.auth(Request::post(format!("{base}/server/files/upload"))).field("root", "gcodes").field("print", flag(start)).file("file", &name, data).send_with(progress)?.ok()?.json()?;
                if start && r["print_started"] == false {
                    return Err("El archivo se ha enviado, pero la impresora no ha empezado: puede que esté ocupada.".into());
                }
            }
            Kind::OctoPrint => {
                self.auth(Request::post(format!("{base}/api/files/local"))).field("print", flag(start)).field("path", "").file("file", &name, data).send_with(progress)?.ok()?;
            }
            Kind::PrusaLink => {
                let store = self.get("api/v1/storage").ok().and_then(|v| {
                    v["storage_list"].as_array()?.iter().find(|s| s["available"] == true && s["read_only"] != true).map(|s| text(s, "/path"))
                }).unwrap_or_else(|| "/usb".into());
                self.auth(Request::new("PUT", format!("{base}/api/v1/files{}/{}", store.trim_end_matches('/'), encode(&name)))).header("Overwrite", "?1").header("Print-After-Upload", if start { "?1" } else { "?0" })
                    .body("text/x.gcode", data).send_with(progress)?.ok()?;
            }
            Kind::Duet => {
                let dsf = self.duet()?;
                if dsf {
                    self.auth(Request::new("PUT", format!("{base}/machine/file/gcodes/{}", encode(&name)))).body("application/octet-stream", data).send_with(progress)?.ok()?;
                } else {
                    let r = Request::post(format!("{base}/rr_upload?name=0:/gcodes/{}", encode(&name))).body("application/octet-stream", data).send_with(progress)?.ok()?;
                    if r.json().ok().and_then(|v| num(&v, "/err")).unwrap_or(0.0) != 0.0 {
                        return Err("La Duet no ha podido guardar el archivo.".into());
                    }
                }
                if start {
                    self.duet_code(dsf, &format!("M32 \"0:/gcodes/{name}\""))?;
                }
            }
            Kind::Repetier => {
                if self.slot.is_empty() {
                    return Err("Elige la impresora de Repetier-Server.".into());
                }
                let r = self.auth(Request::post(format!("{base}/printer/{}/{}", if start { "job" } else { "model" }, encode(&self.slot))));
                let r = if start { r.field("name", &name).field("autostart", "true") } else { r };
                r.field("a", "upload").file("filename", &name, data).send_with(progress)?.ok()?;
            }
            Kind::Mks => {
                let r = Request::post(format!("{base}/upload?X-Filename={}", encode(&name))).body("application/octet-stream", data).send_with(progress)?.ok()?;
                if r.json().ok().and_then(|v| num(&v, "/err")).unwrap_or(0.0) != 0.0 {
                    return Err("El módulo no ha podido guardar el archivo.".into());
                }
                if start {
                    let mut c = Console::open(&self.machine()?.host, 8080)?;
                    c.ask(&format!("M23 {name}"))?;
                    c.ask("M24")?;
                }
            }
            Kind::Esp3d => {
                // Marlin solo entiende nombres 8.3 en la tarjeta.
                let short = format!("{}.gco", name.trim_end_matches(".gcode").chars().take(8).collect::<String>());
                self.auth(Request::post(format!("{base}/upload_serial"))).file("file", &short, data).send_with(progress)?.ok()?;
                if start {
                    self.esp(&format!("M23 {short}"))?;
                    self.esp("M24")?;
                }
                return Ok(format!("{sent} Se ha guardado como «{short}»."));
            }
            Kind::Flashforge if self.flashforge_lan() => {
                let r = Request::post(format!("http://{}:8898/uploadGcode", self.machine()?.host)).header("serialNumber", self.slot.trim()).header("checkCode", self.key.trim()).header("fileSize", data.len().to_string())
                    .header("printNow", flag(start)).header("levelingBeforePrint", "false").header("flowCalibration", "false").header("firstLayerInspection", "false").header("timeLapseVideo", "false")
                    .header("useMatlStation", "false").header("gcodeToolCnt", "0").header("materialMappings", hash::base64(b"[]")).file("gcodeFile", &name, data);
                flashforge_ok(r.send_with(progress)?.ok()?.json()?)?;
            }
            Kind::Flashforge => {
                let mut c = self.flashforge_console()?;
                c.ask(&format!("~M28 {} 0:/user/{name}", data.len()))?;
                for (i, b) in data.chunks(4096).enumerate() {
                    c.0.get_mut().write_all(b).map_err(|_| "Se ha cortado el envío.")?;
                    if !progress((i * 4096) as f64 / data.len() as f64) {
                        return Err("Envío cancelado.".into());
                    }
                }
                c.ask("~M29")?;
                if start {
                    c.ask(&format!("~M23 0:/user/{name}"))?;
                }
            }
            Kind::Elegoo => {
                let (md5, id) = (hash::hex(&hash::md5(data)), hash::hex(&hash::nonce()));
                const PART: usize = 1 << 20;
                let parts = data.len().div_ceil(PART).max(1);
                for (i, part) in data.chunks(PART).enumerate() {
                    let r = Request::post(format!("{base}/uploadFile/upload")).field("Check", "1").field("S-File-MD5", &md5).field("Offset", &(i * PART).to_string()).field("Uuid", &id).field("TotalSize", &data.len().to_string())
                        .file("File", &name, part).send_with(&mut |p| progress((i as f64 + p) / parts as f64))?.ok()?.json()?;
                    elegoo_ok(r)?;
                }
                if start {
                    // Tarda un momento en revisar el archivo antes de aceptar la orden.
                    for _ in 0..30 {
                        let v = self.elegoo(0, json!({}))?;
                        if !v.pointer("/Status/CurrentStatus").and_then(|s| s.as_array()).is_some_and(|l| l.contains(&json!(8))) {
                            break;
                        }
                        std::thread::sleep(Duration::from_secs(1));
                    }
                    self.elegoo(128, json!({ "Filename": format!("/local/{name}"), "StartLayer": 0, "Calibration_switch": 0, "PrintPlatformType": 0, "Tlp_Switch": 0 }))?;
                }
            }
            Kind::ElegooCc2 => {
                let md5 = hash::hex(&hash::md5(data));
                const PART: usize = 1 << 20;
                let parts = data.len().div_ceil(PART).max(1);
                for (i, part) in data.chunks(PART).enumerate() {
                    let from = i * PART;
                    let r = self.auth(Request::new("PUT", format!("{base}/upload"))).header("Content-Range", format!("bytes {from}-{}/{}", from + part.len() - 1, data.len())).header("X-File-Name", &name).header("X-File-MD5", &md5)
                        .body("application/octet-stream", part).send_with(&mut |p| progress((i as f64 + p) / parts as f64))?.ok()?.json()?;
                    elegoo_ok(r)?;
                }
                if start {
                    return Ok("Enviado. Este modelo se empieza desde su pantalla.".into());
                }
            }
            Kind::Obico => {
                if self.slot.is_empty() {
                    return Err("Elige la impresora de Obico.".into());
                }
                self.auth(Request::post(format!("{base}/api/v1/g_code_files/"))).field("print", flag(start)).field("path", "").field("printer_id", &self.slot).field("filename", &name).file("file", &name, data).send_with(progress)?.ok()?;
            }
            Kind::SimplyPrint => {
                if data.len() > 100_000_000 {
                    return Err("SimplyPrint admite archivos de hasta 100 MB por esta vía.".into());
                }
                let r = self.auth(Request::post(format!("https://files.simplyprint.io/{}/files/Upload", self.simply()?))).file("file", &name, data).send_with(progress)?.ok()?.json()?;
                let id = text(&r, "/file/id");
                if id.is_empty() {
                    return Err(format!("SimplyPrint no ha aceptado el archivo. {}", text(&r, "/message")));
                }
                if start && !self.slot.is_empty() {
                    self.simply_call(&format!("printers/actions/CreateJob?pid={}", encode(&self.slot)), Some(json!({ "select_mode": "file_id", "file_id": id })))?;
                } else {
                    self.simply_call("queue/AddItem", Some(json!({ "fileId": id, "amount": 1 })))?;
                    return Ok("Añadido a la cola de SimplyPrint.".into());
                }
            }
            Kind::Creality => {
                self.auth(Request::post(format!("http://{}/upload/{}", self.machine()?.host, encode(&name)))).file("file", &name, data).send_with(progress)?.ok()?;
                if start {
                    self.creality_start(&name, spools)?;
                }
            }
        }
        progress(1.0);
        Ok(sent)
    }

    fn creality_start(&self, name: &str, spools: &[Spool]) -> Result<()> {
        let cfs = self.creality_cfs();
        let path = format!("{}/printer_data/gcodes/{name}", if cfs { "/mnt/UDISK" } else { "/usr/data" });
        let mut s = self.creality()?;
        if cfs && !spools.is_empty() && spools.iter().all(|x| x.unit > 0) {
            let list: Vec<Value> = spools.iter().enumerate().map(|(i, x)| json!({ "id": format!("T{}{}", i / 4 + 1, (b'A' + (i % 4) as u8) as char), "type": x.material, "color": x.color, "boxId": x.unit, "materialId": x.slot })).collect();
            s.send(&json!({ "method": "set", "params": { "colorMatch": { "path": path, "list": list } } }).to_string())?;
            s.send(&json!({ "method": "set", "params": { "multiColorPrint": { "gcode": path, "enableSelfTest": 0 } } }).to_string())?;
        } else {
            let mut p = json!({ "opGcodeFile": format!("printprt:{path}") });
            if cfs {
                p["enableSelfTest"] = json!(0);
            }
            s.send(&json!({ "method": "set", "params": p }).to_string())?;
        }
        // Algunas cierran nada más aceptar la orden: no es un fallo.
        let _ = s.wait(1.0, |_| Some(()));
        s.close();
        Ok(())
    }

    pub fn status(&self) -> Result<Status> {
        let mut st = Status::default();
        match self.kind {
            Kind::Moonraker => {
                let v = self.get("printer/objects/query?print_stats&virtual_sdcard&extruder&heater_bed&display_status&webhooks")?;
                let s = v.pointer("/result/status").cloned().unwrap_or_default();
                st.state = match text(&s, "/print_stats/state").as_str() { "standby" | "cancelled" => State::Idle, "printing" => State::Printing, "paused" => State::Paused, "complete" => State::Finished, "error" => State::Error, _ => State::Unknown };
                st.file = text(&s, "/print_stats/filename");
                st.progress = num(&s, "/virtual_sdcard/progress").or(num(&s, "/display_status/progress"));
                st.elapsed_s = num(&s, "/print_stats/print_duration");
                st.left_s = st.elapsed_s.zip(st.progress).filter(|x| x.1 > 0.01).map(|(e, p)| e / p - e);
                (st.nozzle, st.bed) = (pair(&s, "/extruder/temperature", "/extruder/target"), pair(&s, "/heater_bed/temperature", "/heater_bed/target"));
                st.layer = num(&s, "/print_stats/info/current_layer").zip(num(&s, "/print_stats/info/total_layer")).map(|l| [l.0 as u64, l.1 as u64]);
                st.message = text(&s, "/print_stats/message");
                if text(&s, "/webhooks/state") != "ready" && !text(&s, "/webhooks/state").is_empty() {
                    (st.state, st.message) = (State::Error, text(&s, "/webhooks/state_message"));
                }
            }
            Kind::OctoPrint => {
                let j = self.get("api/job")?;
                let t = text(&j, "/state").to_lowercase();
                st.state = if t.contains("paus") { State::Paused } else if t.contains("printing") { State::Printing } else if t.contains("operational") { State::Idle } else if t.contains("error") || t.contains("offline") { State::Error } else { State::Busy };
                st.message = if st.state == State::Error { text(&j, "/state") } else { String::new() };
                st.file = text(&j, "/job/file/name");
                st.progress = num(&j, "/progress/completion").map(|p| p / 100.0);
                (st.elapsed_s, st.left_s) = (num(&j, "/progress/printTime"), num(&j, "/progress/printTimeLeft"));
                // Sin impresora conectada esta consulta falla, y no importa.
                if let Ok(p) = self.get("api/printer") {
                    (st.nozzle, st.bed) = (pair(&p, "/temperature/tool0/actual", "/temperature/tool0/target"), pair(&p, "/temperature/bed/actual", "/temperature/bed/target"));
                }
            }
            Kind::PrusaLink => {
                let v = self.get("api/v1/status")?;
                st.state = match text(&v, "/printer/state").as_str() { "IDLE" | "READY" | "STOPPED" => State::Idle, "PRINTING" => State::Printing, "PAUSED" => State::Paused, "FINISHED" => State::Finished, "ERROR" | "ATTENTION" => State::Error, _ => State::Busy };
                st.progress = num(&v, "/job/progress").map(|p| p / 100.0);
                (st.elapsed_s, st.left_s) = (num(&v, "/job/time_printing"), num(&v, "/job/time_remaining"));
                (st.nozzle, st.bed) = (pair(&v, "/printer/temp_nozzle", "/printer/target_nozzle"), pair(&v, "/printer/temp_bed", "/printer/target_bed"));
                if v.get("job").is_some() {
                    st.file = self.get("api/v1/job").map(|j| { let t = text(&j, "/file/display_name"); if t.is_empty() { text(&j, "/file/name") } else { t } }).unwrap_or_default();
                }
            }
            Kind::Duet => {
                let dsf = self.duet()?;
                let v = if dsf { self.get("machine/status")? } else {
                    let part = |k: &str| self.get(&format!("rr_model?key={k}&flags=v")).map(|mut v| v["result"].take()).unwrap_or_default();
                    json!({ "state": part("state"), "job": part("job"), "heat": part("heat") })
                };
                st.state = match text(&v, "/state/status").as_str() { "idle" => State::Idle, "processing" | "simulating" => State::Printing, "paused" => State::Paused, "halted" | "off" => State::Error, "" => State::Unknown, _ => State::Busy };
                st.file = text(&v, "/job/file/fileName").rsplit('/').next().unwrap_or("").into();
                st.elapsed_s = num(&v, "/job/duration");
                st.progress = num(&v, "/job/filePosition").zip(num(&v, "/job/file/size")).filter(|x| x.1 > 0.0).map(|(p, s)| p / s);
                st.left_s = num(&v, "/job/timesLeft/slicer").or(num(&v, "/job/timesLeft/file"));
                let heater = |i: Option<f64>| i.filter(|i| *i >= 0.0).and_then(|i| pair(&v, &format!("/heat/heaters/{i}/current"), &format!("/heat/heaters/{i}/active")));
                st.bed = heater(num(&v, "/heat/bedHeaters/0"));
                st.nozzle = heater(Some(num(&v, "/heat/bedHeaters/0").map_or(0.0, |b| if b == 0.0 { 1.0 } else { 0.0 })));
            }
            Kind::Repetier => {
                let id = encode(&self.slot);
                let l = self.get("printer/list")?;
                let p = l["data"].as_array().and_then(|l| l.iter().find(|p| p["slug"] == self.slot.as_str())).cloned().ok_or("Repetier no tiene esa impresora.")?;
                let job = text(&p, "/job");
                st.state = if num(&p, "/online") == Some(0.0) { State::Error } else if job == "none" || job.is_empty() { State::Idle } else if p["paused"] == true { State::Paused } else { State::Printing };
                st.message = if st.state == State::Error { "La impresora no está conectada al servidor.".into() } else { String::new() };
                st.file = if st.state == State::Idle { String::new() } else { job };
                st.progress = num(&p, "/done").map(|d| d / 100.0);
                (st.elapsed_s, st.left_s) = (num(&p, "/printedTimeComp"), num(&p, "/printTime").zip(num(&p, "/printedTimeComp")).map(|(a, b)| (a - b).max(0.0)));
                if let Ok(s) = self.get(&format!("printer/api/{id}?a=stateList&data=%7B%7D")) {
                    let s = &s[self.slot.as_str()];
                    (st.nozzle, st.bed) = (pair(s, "/extruder/0/tempRead", "/extruder/0/tempSet"), pair(s, "/heatedBeds/0/tempRead", "/heatedBeds/0/tempSet"));
                }
            }
            Kind::Mks | Kind::Flashforge if !self.flashforge_lan() => {
                let mks = self.kind == Kind::Mks;
                let (mut c, m) = if mks { (Console::open(&self.machine()?.host, 8080)?, "") } else { (self.flashforge_console()?, "~") };
                marlin_temps(&c.ask(&format!("{m}M105"))?, &mut st);
                if mks {
                    let t = c.ask("M997").unwrap_or_default();
                    st.state = if t.contains("PRINTING") { State::Printing } else if t.contains("PAUSE") { State::Paused } else { State::Idle };
                    st.progress = c.ask("M27").ok().and_then(|t| t.split("M27").nth(1)?.trim().split(|c: char| !c.is_ascii_digit()).next()?.parse::<f64>().ok()).map(|p| p / 100.0);
                } else {
                    let t = c.ask("~M119").unwrap_or_default();
                    st.state = if t.contains("BUILDING") { State::Printing } else if t.contains("PAUSED") { State::Paused } else { State::Idle };
                    st.progress = c.ask("~M27").ok().and_then(|t| {
                        let (a, b) = t.split("byte").nth(1)?.trim().split_once('/')?;
                        Some(a.trim().parse::<f64>().ok()? / b.split_whitespace().next()?.parse::<f64>().ok()?.max(1.0))
                    });
                }
            }
            Kind::Esp3d => {
                // La respuesta de Marlin suele ir por otro canal: solo se sabe que el módulo contesta.
                marlin_temps(&self.esp("M105")?, &mut st);
                st.message = "ESP3D no informa del avance.".into();
            }
            Kind::Flashforge => {
                let v = self.flashforge("detail", json!({}))?;
                let d = v.get("detail").unwrap_or(&v);
                st.state = match text(d, "/status").as_str() { "ready" => State::Idle, "printing" => State::Printing, "pause" | "paused" | "pausing" => State::Paused, "completed" => State::Finished, "error" => State::Error, _ => State::Busy };
                st.file = text(d, "/printFileName");
                st.progress = num(d, "/printProgress");
                (st.elapsed_s, st.left_s) = (num(d, "/printDuration"), num(d, "/estimatedTime"));
                (st.nozzle, st.bed) = (pair(d, "/rightTemp", "/rightTargetTemp"), pair(d, "/platTemp", "/platTargetTemp"));
                st.chamber = num(d, "/chamberTemp");
                st.layer = num(d, "/printLayer").zip(num(d, "/targetPrintLayer")).map(|l| [l.0 as u64, l.1 as u64]);
                st.message = text(d, "/errorCode");
            }
            Kind::Elegoo => {
                let v = self.elegoo(0, json!({}))?;
                let s = &v["Status"];
                let now = s["CurrentStatus"].as_array().and_then(|l| l.first()?.as_i64()).unwrap_or(-1);
                st.state = match (now, num(s, "/PrintInfo/Status").unwrap_or(0.0) as i64) { (_, 6 | 5) => State::Paused, (_, 9) => State::Finished, (0, _) => State::Idle, (1, _) => State::Printing, (-1, _) => State::Unknown, _ => State::Busy };
                st.file = text(s, "/PrintInfo/Filename");
                st.progress = num(s, "/PrintInfo/Progress").map(|p| p / 100.0);
                st.elapsed_s = num(s, "/PrintInfo/CurrentTicks");
                st.left_s = num(s, "/PrintInfo/TotalTicks").zip(st.elapsed_s).map(|(t, e)| (t - e).max(0.0));
                (st.nozzle, st.bed) = (pair(s, "/TempOfNozzle", "/TempTargetNozzle"), pair(s, "/TempOfHotbed", "/TempTargetHotbed"));
                st.chamber = num(s, "/TempOfBox");
                st.layer = num(s, "/PrintInfo/CurrentLayer").zip(num(s, "/PrintInfo/TotalLayer")).map(|l| [l.0 as u64, l.1 as u64]);
            }
            Kind::Creality => {
                let mut s = self.creality()?;
                // La impresora manda su estado por partes nada más conectar.
                let mut all = serde_json::Map::new();
                let full = |m: &serde_json::Map<String, Value>| m.contains_key("nozzleTemp") && m.contains_key("printProgress") && m.contains_key("state");
                let _ = s.wait(3.0, |t| {
                    if let Ok(Value::Object(m)) = serde_json::from_str(t) {
                        all.extend(m);
                    }
                    full(&all).then_some(())
                });
                s.close();
                if all.is_empty() {
                    return Err("La impresora no ha enviado su estado.".into());
                }
                let v = Value::Object(all);
                let file = text(&v, "/printFileName");
                st.state = match num(&v, "/state").map(|s| s as i64) { Some(1) => State::Printing, Some(5) => State::Paused, Some(2) => State::Finished, Some(3) => State::Error, Some(_) => State::Idle, None => State::Unknown };
                st.file = file.rsplit('/').next().unwrap_or("").into();
                st.progress = num(&v, "/printProgress").map(|p| p / 100.0);
                (st.elapsed_s, st.left_s) = (num(&v, "/printJobTime"), num(&v, "/printLeftTime"));
                (st.nozzle, st.bed) = (pair(&v, "/nozzleTemp", "/targetNozzleTemp"), pair(&v, "/bedTemp0", "/targetBedTemp0"));
                st.chamber = num(&v, "/boxTemp");
                st.layer = num(&v, "/layer").zip(num(&v, "/TotalLayer")).map(|l| [l.0 as u64, l.1 as u64]);
                if num(&v, "/err/errcode").is_some_and(|e| e != 0.0) {
                    st.message = format!("Aviso {} de la impresora.", num(&v, "/err/errcode").unwrap_or(0.0));
                }
            }
            Kind::Obico => {
                let v = self.get(&format!("api/v1/printers/{}/", encode(&self.slot)))?;
                let s = &v["status"];
                st.state = match text(s, "/state/text").to_lowercase().as_str() { "operational" => State::Idle, "printing" => State::Printing, "paused" => State::Paused, "" => State::Unknown, _ => State::Busy };
                st.file = text(s, "/job/file/name");
                st.progress = num(s, "/progress/completion").map(|p| p / 100.0);
                (st.elapsed_s, st.left_s) = (num(s, "/progress/printTime"), num(s, "/progress/printTimeLeft"));
                (st.nozzle, st.bed) = (pair(s, "/temperatures/tool0/actual", "/temperatures/tool0/target"), pair(s, "/temperatures/bed/actual", "/temperatures/bed/target"));
            }
            Kind::SimplyPrint => {
                let v = self.simply_call("printers/Get", Some(json!({ "page": 1, "page_size": 100 })))?;
                let p = v["data"].as_array().and_then(|l| l.iter().find(|p| p["id"].to_string() == self.slot)).ok_or("Escribe el número de la impresora para ver su estado.")?;
                st.state = match text(p, "/printer/state").as_str() { "operational" => State::Idle, "printing" => State::Printing, "paused" | "pausing" => State::Paused, "error" | "offline" => State::Error, _ => State::Busy };
                st.file = text(p, "/job/file");
                st.progress = num(p, "/job/percentage").map(|x| x / 100.0);
                (st.nozzle, st.bed) = (pair(p, "/printer/temps/current/tool/0", "/printer/temps/target/tool/0"), pair(p, "/printer/temps/current/bed", "/printer/temps/target/bed"));
            }
            _ => return Err("Esta conexión solo envía archivos.".into()),
        }
        Ok(st)
    }

    pub fn control(&self, c: Command) -> Result<()> {
        let pick = |p: &'static str, r: &'static str, x: &'static str| match c { Command::Pause => p, Command::Resume => r, Command::Cancel => x };
        match self.kind {
            Kind::Moonraker => { self.call("POST", &format!("printer/print/{}", pick("pause", "resume", "cancel")), None)?; }
            Kind::OctoPrint => {
                let b = if c == Command::Cancel { json!({ "command": "cancel" }) } else { json!({ "command": "pause", "action": pick("pause", "resume", "") }) };
                self.call("POST", "api/job", Some(b))?;
            }
            Kind::PrusaLink => {
                let id = num(&self.get("api/v1/job")?, "/id").ok_or("No hay ninguna impresión en marcha.")?;
                if c == Command::Cancel { self.call("DELETE", &format!("api/v1/job/{id}"), None)?; } else { self.call("PUT", &format!("api/v1/job/{id}/{}", pick("pause", "resume", "")), None)?; }
            }
            Kind::Duet => {
                let dsf = self.duet()?;
                if c == Command::Cancel {
                    self.duet_code(dsf, "M25")?;
                }
                self.duet_code(dsf, pick("M25", "M24", "M0"))?;
            }
            Kind::Repetier => {
                let id = encode(&self.slot);
                let ask = match c {
                    Command::Pause => format!("a=send&data={}", encode(r#"{"cmd":"@pause"}"#)),
                    Command::Resume => "a=continueJob&data=%7B%7D".into(),
                    Command::Cancel => "a=stopJob&data=%7B%7D".into(),
                };
                self.call("GET", &format!("printer/api/{id}?{ask}"), None)?;
            }
            Kind::Mks => { Console::open(&self.machine()?.host, 8080)?.ask(pick("M25", "M24", "M26"))?; }
            Kind::Esp3d => { self.esp(pick("M25", "M24", "M524"))?; }
            Kind::Flashforge if self.flashforge_lan() => {
                self.flashforge("control", json!({ "payload": { "cmd": "jobCtl_cmd", "args": { "jobID": "", "action": pick("pause", "continue", "cancel") } } }))?;
            }
            Kind::Flashforge => { self.flashforge_console()?.ask(pick("~M25", "~M24", "~M26"))?; }
            Kind::Elegoo => { self.elegoo(match c { Command::Pause => 129, Command::Cancel => 130, Command::Resume => 131 }, json!({}))?; }
            Kind::Creality => {
                let mut s = self.creality()?;
                let p = match c { Command::Pause => json!({ "pause": 1 }), Command::Resume => json!({ "pause": 0 }), Command::Cancel => json!({ "stop": 1 }) };
                s.send(&json!({ "method": "set", "params": p }).to_string())?;
                let _ = s.wait(1.0, |_| Some(()));
                s.close();
            }
            Kind::SimplyPrint if !self.slot.is_empty() => { self.simply_call(&format!("printers/actions/{}?pid={}", pick("Pause", "Resume", "Cancel"), encode(&self.slot)), Some(json!({})))?; }
            _ => return Err("Esta conexión no permite controlar la impresión.".into()),
        }
        Ok(())
    }

    /// Bobinas del cambiador, si el equipo informa de ellas.
    pub fn spools(&self) -> Result<Vec<Spool>> {
        let color = |c: &str| {
            // Creality escribe «#0RRGGBB».
            let h: String = c.chars().filter(char::is_ascii_hexdigit).collect();
            if h.len() >= 6 { format!("#{}", h[h.len() - 6..].to_uppercase()) } else { "#FFFFFF".into() }
        };
        match self.kind {
            Kind::Creality => {
                let mut s = self.creality()?;
                s.send(&json!({ "method": "get", "params": { "boxsInfo": 1 } }).to_string())?;
                let v = s.wait(5.0, |t| serde_json::from_str::<Value>(t).ok()?.get("boxsInfo").cloned())?.ok_or("La impresora no ha informado de ningún CFS.")?;
                s.close();
                Ok(v["materialBoxs"].as_array().into_iter().flatten().flat_map(|b| {
                    // Tipo 1: portabobinas externo.
                    let unit = if b["type"] == 1 { 0 } else { b["id"].as_i64().unwrap_or(0) };
                    b["materials"].as_array().into_iter().flatten().filter(|m| m["state"].as_i64().unwrap_or(0) > 0).map(move |m| Spool { unit, slot: m["id"].as_i64().unwrap_or(0), material: text(m, "/type"), name: [text(m, "/vendor"), text(m, "/name")].join(" ").trim().into(), color: color(&text(m, "/color")) }).collect::<Vec<_>>()
                }).collect())
            }
            Kind::Flashforge if self.flashforge_lan() => {
                let v = self.flashforge("detail", json!({}))?;
                Ok(v.pointer("/detail/matlStationInfo/slotInfos").and_then(|l| l.as_array()).into_iter().flatten().filter(|s| s["hasFilament"] == true)
                    .map(|s| Spool { unit: 1, slot: s["slotId"].as_i64().unwrap_or(0), material: text(s, "/materialName"), name: text(s, "/materialName"), color: color(&text(s, "/materialColor")) }).collect())
            }
            _ => Err("Esta conexión no informa de las bobinas cargadas.".into()),
        }
    }

    /// Una imagen JPEG de la cámara.
    pub fn frame(&self) -> Result<Vec<u8>> {
        let host = self.machine()?.host;
        let local = |u: String| if u.contains("://") { u } else { format!("http://{host}/{}", u.trim_start_matches('/')) };
        let url = match self.kind {
            Kind::Moonraker => {
                let v = self.get("server/webcams/list")?;
                let w = v.pointer("/result/webcams/0").ok_or("La impresora no tiene ninguna cámara configurada.")?;
                let shot = text(w, "/snapshot_url");
                local(if shot.is_empty() { text(w, "/stream_url") } else { shot })
            }
            Kind::OctoPrint => {
                let v = self.get("api/settings")?;
                let u = ["/webcam/snapshotUrl", "/webcam/streamUrl"].iter().map(|p| text(&v, p)).find(|u| !u.is_empty()).ok_or("OctoPrint no tiene ninguna cámara configurada.")?;
                // «localhost» es el propio OctoPrint, no este ordenador.
                local(u.replace("://localhost", &format!("://{host}")).replace("://127.0.0.1", &format!("://{host}")))
            }
            Kind::PrusaLink => return Ok(self.call("GET", "api/v1/cameras/snap", None)?.body),
            Kind::Creality => format!("http://{host}:8080/?action=snapshot"),
            Kind::Elegoo => format!("http://{host}:3031/video"),
            Kind::Flashforge => format!("http://{host}:8080/?action=stream"),
            _ => return Err("Esta conexión no da acceso a la cámara.".into()),
        };
        jpeg(&url)
    }
}

/// Primera imagen de una dirección: una foto suelta o un vídeo MJPEG.
fn jpeg(url: &str) -> Result<Vec<u8>> {
    let u = Url::parse(url)?;
    let find = |b: &[u8], from: usize, m: [u8; 2]| b.get(from..).and_then(|r| r.windows(2).position(|w| w == m)).map(|i| i + from);
    if u.https {
        return Ok(Request::get(url).send()?.ok()?.body);
    }
    let mut s = http::connect(&u.host, u.port, 4)?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    s.write_all(format!("GET {} HTTP/1.0\r\nHost: {}:{}\r\nConnection: close\r\n\r\n", u.path, u.host, u.port).as_bytes()).map_err(|_| "La cámara no responde.")?;
    let (mut data, mut buf) = (Vec::new(), vec![0; 1 << 16]);
    let (mut start, mut seen) = (None, 0);
    while data.len() < 16 << 20 {
        let n = s.read(&mut buf).unwrap_or(0);
        if n == 0 {
            break;
        }
        data.extend(&buf[..n]);
        start = start.or_else(|| find(&data, seen, [0xff, 0xd8]));
        if let Some(a) = start {
            if let Some(b) = find(&data, seen.max(a + 2), [0xff, 0xd9]) {
                return Ok(data[a..b + 2].to_vec());
            }
        }
        seen = data.len().saturating_sub(1);
    }
    Err("La cámara no ha enviado ninguna imagen.".into())
}

fn flashforge_ok(v: Value) -> Result<Value> {
    match num(&v, "/code").or(num(&v, "/err")).unwrap_or(0.0) as i64 {
        0 => Ok(v),
        n => Err(format!("La impresora ha respondido con el error {n}. {}", text(&v, "/message")).trim().into()),
    }
}

fn elegoo_ok(v: Value) -> Result<()> {
    let code = v.get("code").or(v.get("error_code")).map(|c| c.as_str().map_or_else(|| c.to_string(), String::from)).unwrap_or_default();
    if code.is_empty() || code.trim_matches('0').is_empty() { Ok(()) } else { Err(format!("La impresora ha rechazado el archivo (código {code}).")) }
}
