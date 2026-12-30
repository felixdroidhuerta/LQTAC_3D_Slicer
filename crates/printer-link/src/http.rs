//! Cliente HTTP mínimo. Las direcciones `https` pasan por el `curl` del sistema.

use crate::{hash, Progress, Result};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    process::{Command, Stdio},
    time::Duration,
};

/// Una respuesta de una impresora no necesita más.
const MAX_BODY: u64 = 32 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Url {
    pub https: bool,
    pub host: String,
    pub port: u16,
    /// Empieza por `/` e incluye la consulta.
    pub path: String,
}

impl Url {
    pub fn parse(text: &str) -> Result<Url> {
        let bad = || format!("La dirección «{text}» no es válida.");
        let (https, rest) = match text.trim().split_once("://") {
            Some((s, r)) if s.eq_ignore_ascii_case("http") => (false, r),
            Some((s, r)) if s.eq_ignore_ascii_case("https") => (true, r),
            Some(_) => return Err(bad()),
            None => (false, text.trim()),
        };
        let (host, path) = rest.find('/').map_or((rest, "/"), |i| (&rest[..i], &rest[i..]));
        let (host, port) = match host.strip_prefix('[') {
            Some(r) => { let (h, p) = r.split_once(']').ok_or_else(bad)?; (h, p.strip_prefix(':')) }
            None => host.split_once(':').map_or((host, None), |(h, p)| (h, Some(p))),
        };
        let port = port.map_or(Ok(if https { 443 } else { 80 }), |p| p.parse().map_err(|_| bad()))?;
        if host.is_empty() || !host.chars().all(|c| c.is_alphanumeric() || ".-_:".contains(c)) || path.chars().any(|c| c.is_control() || c == ' ') {
            return Err(bad());
        }
        Ok(Url { https, host: host.into(), port, path: path.into() })
    }

    fn authority(&self) -> String {
        let h = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == if self.https { 443 } else { 80 } { h } else { format!("{h}:{}", self.port) }
    }
}

pub fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub fn connect(host: &str, port: u16, wait: u64) -> Result<TcpStream> {
    let all = (host, port).to_socket_addrs().map_err(|_| format!("No se encuentra «{host}» en la red."))?;
    let mut last = None;
    for a in all {
        match TcpStream::connect_timeout(&a, Duration::from_secs(wait)) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
                let _ = s.set_write_timeout(Some(Duration::from_secs(30)));
                return Ok(s);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(match last {
        Some(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => format!("«{host}» está en la red, pero no acepta conexiones en el puerto {port}."),
        _ => format!("«{host}» no responde. Comprueba que la impresora esté encendida y en la misma red."),
    })
}

pub struct Request<'a> {
    method: &'a str,
    url: String,
    headers: Vec<(String, String)>,
    head: Vec<u8>,
    data: &'a [u8],
    tail: Vec<u8>,
    boundary: Option<String>,
    login: Option<(String, String)>,
    wait: u64,
    /// Segundos que se espera cada dato de la respuesta.
    patience: u64,
}

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> Result<serde_json::Value> {
        serde_json::from_slice(&self.body).map_err(|_| "La respuesta no es la que se esperaba: comprueba el tipo de conexión elegido.".into())
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|h| h.0.eq_ignore_ascii_case(name)).map(|h| h.1.as_str())
    }

    /// Convierte los códigos de error en un mensaje útil.
    pub fn ok(self) -> Result<Response> {
        let why = match self.status {
            200..=299 => return Ok(self),
            401 | 403 => "No autorizado: revisa la clave o la contraseña.".into(),
            404 => "Esa función no existe en el equipo: comprueba el tipo de conexión elegido.".into(),
            409 => "La impresora no puede hacerlo ahora: puede que esté ocupada.".into(),
            413 => "El archivo es demasiado grande para el equipo.".into(),
            s => format!("El equipo ha respondido con el error {s}."),
        };
        let v = serde_json::from_slice::<serde_json::Value>(&self.body).unwrap_or_default();
        let detail = ["/error/message", "/error", "/message", "/title"].iter().find_map(|p| v.pointer(p)?.as_str()).unwrap_or("").chars().take(200).collect::<String>();
        Err(if detail.is_empty() { why } else { format!("{why} ({detail})") })
    }
}

impl<'a> Request<'a> {
    pub fn new(method: &'a str, url: impl Into<String>) -> Self {
        Request { method, url: url.into(), headers: vec![], head: vec![], data: &[], tail: vec![], boundary: None, login: None, wait: 5, patience: 30 }
    }

    pub fn get(url: impl Into<String>) -> Self {
        Self::new("GET", url)
    }

    pub fn post(url: impl Into<String>) -> Self {
        Self::new("POST", url)
    }

    /// Para servidores que tardan en contestar, como un modelo de lenguaje.
    pub fn patience(mut self, seconds: u64) -> Self {
        self.patience = seconds;
        self
    }

    pub fn header(mut self, name: &str, value: impl AsRef<str>) -> Self {
        // Un salto de línea en una clave copiada añadiría cabeceras.
        self.headers.push((name.into(), value.as_ref().chars().filter(|c| !c.is_control()).collect()));
        self
    }

    /// Usuario y contraseña para Digest o Basic, si el equipo los pide.
    pub fn login(mut self, user: &str, password: &str) -> Self {
        self.login = Some((user.into(), password.into()));
        self
    }

    pub fn body(mut self, kind: &str, data: &'a [u8]) -> Self {
        self.data = data;
        self.header("Content-Type", kind)
    }

    pub fn json(mut self, v: &serde_json::Value) -> Self {
        self.head = v.to_string().into_bytes();
        self.header("Content-Type", "application/json")
    }

    /// Campo de un formulario. Debe ir antes del archivo.
    pub fn field(mut self, name: &str, value: &str) -> Self {
        let b = self.boundary.get_or_insert_with(|| format!("----lqtac{}", hash::hex(&hash::nonce()))).clone();
        self.head.extend(format!("--{b}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").into_bytes());
        self
    }

    pub fn file(mut self, name: &str, filename: &str, data: &'a [u8]) -> Self {
        let b = self.boundary.get_or_insert_with(|| format!("----lqtac{}", hash::hex(&hash::nonce()))).clone();
        let safe: String = filename.chars().map(|c| if c.is_control() || c == '"' { '_' } else { c }).collect();
        self.head.extend(format!("--{b}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{safe}\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes());
        self.data = data;
        self.tail = b"\r\n".to_vec();
        self
    }

    pub fn send(self) -> Result<Response> {
        self.send_with(&mut |_| true)
    }

    pub fn send_with(mut self, progress: Progress) -> Result<Response> {
        if let Some(b) = self.boundary.take() {
            self.tail.extend(format!("--{b}--\r\n").into_bytes());
            self = self.header("Content-Type", format!("multipart/form-data; boundary={b}"));
        }
        let url = Url::parse(&self.url)?;
        if url.https {
            return self.through_curl();
        }
        // Una petición sin cuerpo averigua cómo identificarse antes de enviar un archivo grande.
        let mut auth = None;
        if self.login.is_some() && self.data.len() > 1 << 16 {
            let probe = Request { login: self.login.clone(), ..Request::get(self.url.clone()) };
            let r = probe.exchange(&url, None, &mut |_| true)?;
            auth = self.authorization(&r, &url);
        }
        let first = self.exchange(&url, auth.as_deref(), progress)?;
        if first.status == 401 {
            if let Some(a) = self.authorization(&first, &url) {
                return self.exchange(&url, Some(&a), progress);
            }
        }
        Ok(first)
    }

    fn authorization(&self, r: &Response, url: &Url) -> Option<String> {
        let (user, pass) = self.login.as_ref()?;
        let ask = r.headers.iter().filter(|h| h.0.eq_ignore_ascii_case("www-authenticate")).map(|h| h.1.as_str()).collect::<Vec<_>>();
        if let Some(d) = ask.iter().find(|a| a.to_lowercase().starts_with("digest") && !a.to_lowercase().contains("sha-256")) {
            let get = |k: &str| {
                let i = d.find(&format!("{k}="))? + k.len() + 1;
                let v = &d[i..];
                Some(if let Some(q) = v.strip_prefix('"') { q.split('"').next()? } else { v.split([',', ' ']).next()? })
            };
            let (realm, nonce) = (get("realm")?, get("nonce")?);
            let md = |s: String| hash::hex(&hash::md5(s.as_bytes()));
            let (ha1, ha2) = (md(format!("{user}:{realm}:{pass}")), md(format!("{}:{}", self.method, url.path)));
            let opaque = get("opaque").map_or(String::new(), |o| format!(", opaque=\"{o}\""));
            return Some(if get("qop").is_some() {
                let c = hash::hex(&hash::nonce());
                let r = md(format!("{ha1}:{nonce}:00000001:{c}:auth:{ha2}"));
                format!("Digest username=\"{user}\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{}\", qop=auth, nc=00000001, cnonce=\"{c}\", response=\"{r}\"{opaque}", url.path)
            } else {
                format!("Digest username=\"{user}\", realm=\"{realm}\", nonce=\"{nonce}\", uri=\"{}\", response=\"{}\"{opaque}", url.path, md(format!("{ha1}:{nonce}:{ha2}")))
            });
        }
        ask.iter().any(|a| a.to_lowercase().starts_with("basic")).then(|| format!("Basic {}", hash::base64(format!("{user}:{pass}").as_bytes())))
    }

    fn exchange(&self, url: &Url, auth: Option<&str>, progress: Progress) -> Result<Response> {
        let mut s = connect(&url.host, url.port, self.wait)?;
        let _ = s.set_read_timeout(Some(Duration::from_secs(self.patience)));
        let mut head = format!("{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nUser-Agent: LQTAC-3D-Slicer\r\nAccept: */*\r\n", self.method, url.path, url.authority());
        for (k, v) in &self.headers {
            head += &format!("{k}: {v}\r\n");
        }
        if let Some(a) = auth {
            head += &format!("Authorization: {a}\r\n");
        }
        let size = self.head.len() + self.data.len() + self.tail.len();
        if size > 0 || self.method != "GET" {
            head += &format!("Content-Length: {size}\r\n");
        }
        head += "\r\n";
        let lost = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => "El equipo ha tardado demasiado en responder.".to_string(),
            _ => format!("Se ha cortado la conexión con «{}».", url.host),
        };
        s.write_all(head.as_bytes()).and_then(|()| s.write_all(&self.head)).map_err(lost)?;
        let mut done = 0;
        let mut cut = None;
        for c in self.data.chunks(1 << 16) {
            if let Err(e) = s.write_all(c) {
                // Un equipo que rechaza el envío contesta y cierra sin leerlo entero.
                cut = Some(e);
                break;
            }
            done += c.len();
            if !progress(done as f64 / self.data.len() as f64) {
                return Err("Envío cancelado.".into());
            }
        }
        if cut.is_none() {
            let _ = s.write_all(&self.tail);
        }
        match read_response(BufReader::new(s), self.method == "HEAD") {
            Ok(r) => Ok(r),
            Err(e) => Err(cut.map_or(e, lost)),
        }
    }

    /// Las claves van por la entrada estándar: en los argumentos las vería cualquier programa.
    fn through_curl(self) -> Result<Response> {
        let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let mut cfg = format!("url = \"{}\"\nrequest = \"{}\"\nsilent\nshow-error\ninclude\nproto = \"=https\"\nconnect-timeout = 10\nmax-time = 900\nheader = \"Expect:\"\n", q(&self.url), self.method);
        for (k, v) in &self.headers {
            cfg += &format!("header = \"{}: {}\"\n", q(k), q(v));
        }
        if let Some((u, p)) = &self.login {
            cfg += &format!("anyauth\nuser = \"{}:{}\"\n", q(u), q(p));
        }
        let size = self.head.len() + self.data.len() + self.tail.len();
        let file = (size > 0).then(|| std::env::temp_dir().join(format!("lqtac-{}.tmp", hash::hex(&hash::nonce()))));
        if let Some(f) = &file {
            let write = || -> std::io::Result<()> {
                let mut o = std::fs::File::create_new(f)?;
                [&self.head[..], self.data, &self.tail].iter().try_for_each(|d| o.write_all(d))
            };
            write().map_err(|e| format!("No se puede preparar el envío: {e}"))?;
            cfg += &format!("data-binary = \"@{}\"\n", q(&f.to_string_lossy()));
        }
        let run = || -> std::io::Result<std::process::Output> {
            let mut c = Command::new("curl");
            c.args(["-q", "-K", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
            let mut p = c.spawn()?;
            p.stdin.take().map_or(Ok(()), |mut i| i.write_all(cfg.as_bytes()))?;
            p.wait_with_output()
        };
        let out = run();
        if let Some(f) = &file {
            let _ = std::fs::remove_file(f);
        }
        let out = out.map_err(|_| "Para conectar por https hace falta el programa «curl», que no está en este equipo.")?;
        if !out.status.success() {
            return Err(format!("No se ha podido conectar: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        // Puede haber varias cabeceras seguidas: solo cuenta la última respuesta.
        let mut data = &out.stdout[..];
        loop {
            let end = data.windows(4).position(|w| w == b"\r\n\r\n").ok_or("La respuesta está incompleta.")?;
            let (head, body) = (&data[..end], &data[end + 4..]);
            if body.starts_with(b"HTTP/") {
                data = body;
                continue;
            }
            let (status, headers) = parse_head(&String::from_utf8_lossy(head))?;
            return Ok(Response { status, headers, body: body.to_vec() });
        }
    }
}

fn parse_head(head: &str) -> Result<(u16, Vec<(String, String)>)> {
    let mut lines = head.lines();
    let status = lines.next().and_then(|l| l.split(' ').nth(1)).and_then(|s| s.parse().ok()).ok_or("El equipo no habla HTTP: comprueba la dirección y el puerto.")?;
    Ok((status, lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().into(), v.trim().into())).collect()))
}

pub(crate) fn read_head(r: &mut impl BufRead) -> Result<(u16, Vec<(String, String)>)> {
    let mut head = String::new();
    loop {
        let mut line = Vec::new();
        let n = r.take(1 << 16).read_until(b'\n', &mut line).map_err(|_| "El equipo no ha respondido.")?;
        if n == 0 && head.is_empty() {
            return Err("El equipo ha cerrado la conexión sin responder.".into());
        }
        if n < 3 && line.iter().all(|b| b.is_ascii_whitespace()) {
            return parse_head(&head);
        }
        head += &String::from_utf8_lossy(&line);
        if head.len() > 1 << 18 {
            return Err("La respuesta del equipo no es válida.".into());
        }
    }
}

fn read_response(mut r: impl BufRead, bodyless: bool) -> Result<Response> {
    let (mut status, mut headers) = read_head(&mut r)?;
    while status == 100 {
        (status, headers) = read_head(&mut r)?;
    }
    let mut out = Response { status, headers, body: vec![] };
    if bodyless || status == 204 || status == 304 {
        return Ok(out);
    }
    let broken = |_| "La respuesta del equipo se ha cortado.".to_string();
    if out.header("transfer-encoding").is_some_and(|t| t.to_lowercase().contains("chunked")) {
        loop {
            let mut line = String::new();
            r.read_line(&mut line).map_err(broken)?;
            let n = u64::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16).map_err(|_| "La respuesta del equipo no es válida.")?;
            if n == 0 {
                return Ok(out);
            }
            if out.body.len() as u64 + n > MAX_BODY {
                return Err("La respuesta del equipo es demasiado grande.".into());
            }
            (&mut r).take(n).read_to_end(&mut out.body).map_err(broken)?;
            line.clear();
            r.read_line(&mut line).map_err(broken)?;
        }
    }
    match out.header("content-length").and_then(|l| l.parse::<u64>().ok()) {
        Some(n) if n > MAX_BODY => return Err("La respuesta del equipo es demasiado grande.".into()),
        Some(n) => {
            r.take(n).read_to_end(&mut out.body).map_err(broken)?;
        }
        // Sin longitud termina al cerrar; algunos equipos cierran de golpe y vale lo recibido.
        None => { let _ = r.take(MAX_BODY).read_to_end(&mut out.body); }
    }
    Ok(out)
}
