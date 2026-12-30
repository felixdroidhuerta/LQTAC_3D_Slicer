//! Cada conexión contra un equipo simulado en este mismo ordenador.
use printer_link::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
};

type Log = Arc<Mutex<Vec<(String, String, Vec<u8>)>>>;

/// Servidor HTTP: contesta según «MÉTODO ruta» y anota lo recibido.
fn serve(answer: impl Fn(&str, &str) -> (u16, String) + Send + Sync + 'static) -> (String, Log) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let (at, log) = (l.local_addr().unwrap().to_string(), Log::default());
    let (keep, answer) = (log.clone(), Arc::new(answer));
    thread::spawn(move || for s in l.incoming().flatten() {
        let (keep, answer) = (keep.clone(), answer.clone());
        thread::spawn(move || { let _ = one(s, &keep, &*answer); });
    });
    (at, log)
}

fn one(s: TcpStream, log: &Log, answer: &dyn Fn(&str, &str) -> (u16, String)) -> std::io::Result<()> {
    let mut r = BufReader::new(s);
    let (mut first, mut head) = (String::new(), String::new());
    r.read_line(&mut first)?;
    loop {
        let mut l = String::new();
        r.read_line(&mut l)?;
        if l.trim().is_empty() { break; }
        head += &l;
    }
    let n = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
    let mut body = vec![0; n];
    r.read_exact(&mut body)?;
    let what = first.rsplit_once(' ').map_or("", |x| x.0).to_string();
    let (status, text) = answer(&what, &head);
    log.lock().unwrap().push((what, head, body));
    let (extra, text) = text.split_once("\n\n").map_or((String::new(), text.clone()), |(h, b)| (format!("{h}\r\n"), b.into()));
    // La mitad de las respuestas van troceadas, como en muchos equipos.
    if text.len() % 2 == 0 {
        write!(r.get_mut(), "HTTP/1.1 {status} X\r\n{extra}Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{text}\r\n0\r\n\r\n", text.len())
    } else {
        write!(r.get_mut(), "HTTP/1.1 {status} X\r\n{extra}Content-Length: {}\r\n\r\n{text}", text.len())
    }
}

fn host(kind: Kind, address: &str) -> Host {
    Host { kind, address: address.into(), key: "clave".into(), slot: "uno".into(), ..Default::default() }
}

fn has(log: &Log, what: &str) -> (String, Vec<u8>) {
    let l = log.lock().unwrap();
    let r = l.iter().rev().find(|r| r.0 == what).unwrap_or_else(|| panic!("falta «{what}» en {:?}", l.iter().map(|r| &r.0).collect::<Vec<_>>()));
    (r.1.clone(), r.2.clone())
}

const GCODE: &[u8] = b"G28\nG1 X1 Y1\n";
fn send(h: &Host, start: bool) -> Result<String> {
    let mut last = 0.0;
    let r = h.upload("Pieza ñ (1).gcode", GCODE, start, &[], &mut |p| { last = p; true });
    if r.is_ok() { assert_eq!(last, 1.0); }
    r
}
fn body(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }

#[test]
fn moonraker() {
    let (at, log) = serve(|w, head| {
        if !head.contains("X-Api-Key: clave") { return (401, "{}".into()); }
        (200, match w {
            "GET /server/info" => r#"{"result":{"klippy_state":"ready","moonraker_version":"v0.9"}}"#.into(),
            "POST /server/files/upload" => r#"{"print_started":true}"#.into(),
            w if w.starts_with("GET /printer/objects") => r#"{"result":{"status":{"print_stats":{"state":"printing","filename":"a.gcode","print_duration":100,"info":{"current_layer":3,"total_layer":9}},"virtual_sdcard":{"progress":0.25},"extruder":{"temperature":210.4,"target":210},"heater_bed":{"temperature":60,"target":60}}}}"#.into(),
            _ => "{}".into(),
        })
    });
    let h = host(Kind::Moonraker, &at);
    assert_eq!(h.test().unwrap(), "Moonraker v0.9 · Klipper: listo");
    send(&h, true).unwrap();
    let b = body(&has(&log, "POST /server/files/upload").1);
    assert!(b.contains("name=\"print\"\r\n\r\ntrue") && b.contains("filename=\"Pieza_n__1.gcode\"") || b.contains("filename=\"Pieza_n__1_.gcode\""), "{b}");
    assert!(b.contains("G28\nG1 X1 Y1\n\r\n--"));
    let s = h.status().unwrap();
    assert_eq!((s.state, s.progress, s.left_s, s.nozzle, s.layer), (State::Printing, Some(0.25), Some(300.0), Some([210.4, 210.0]), Some([3, 9])));
    h.control(Command::Pause).unwrap();
    has(&log, "POST /printer/print/pause");
    let e = Host { key: String::new(), ..h }.test().unwrap_err();
    assert!(e.contains("autorizado"), "{e}");
}

#[test]
fn octoprint_repetier_obico_mks() {
    let (at, log) = serve(|w, _| (200, match w {
        "GET /api/version" => r#"{"text":"OctoPrint 1.10"}"#,
        "GET /api/job" => r#"{"state":"Printing","job":{"file":{"name":"b.gcode"}},"progress":{"completion":50,"printTimeLeft":60}}"#,
        "GET /printer/list" => r#"{"data":[{"slug":"uno","name":"Uno","online":1,"job":"none"}]}"#,
        "GET /api/v1/printers/" => r#"[{"id":7,"name":"Siete"}]"#,
        _ => r#"{"err":0}"#,
    }.into()));
    let o = host(Kind::OctoPrint, &at);
    assert_eq!(o.test().unwrap(), "OctoPrint 1.10");
    send(&o, false).unwrap();
    assert!(body(&has(&log, "POST /api/files/local").1).contains("name=\"print\"\r\n\r\nfalse"));
    assert_eq!(o.status().unwrap().progress, Some(0.5));
    o.control(Command::Resume).unwrap();
    assert!(body(&has(&log, "POST /api/job").1).contains("resume"));
    let r = host(Kind::Repetier, &at);
    r.test().unwrap();
    send(&r, true).unwrap();
    has(&log, "POST /printer/job/uno");
    assert_eq!(r.status().unwrap().state, State::Idle);
    assert!(Host { slot: "dos".into(), ..r }.test().unwrap_err().contains("uno"));
    let b = host(Kind::Obico, &at);
    assert_eq!(b.printers().unwrap(), [("7".to_string(), "Siete".to_string())]);
    send(&b, true).unwrap();
    assert!(has(&log, "POST /api/v1/g_code_files/").0.contains("Authorization: Bearer clave"));
    send(&host(Kind::Mks, &at), false).unwrap();
    assert!(log.lock().unwrap().iter().any(|r| r.0.starts_with("POST /upload?X-Filename=Pieza") && r.2 == GCODE));
}

#[test]
fn prusalink_con_digest() {
    let (at, log) = serve(|w, head| {
        if !head.contains("Digest username=\"maker\"") { return (401, "WWW-Authenticate: Digest realm=\"P\", nonce=\"n1\", qop=\"auth\"\n\n{}".into()); }
        (200, match w { "GET /api/version" => r#"{"hostname":"mk4","text":"PrusaLink"}"#, "GET /api/v1/storage" => r#"{"storage_list":[{"path":"/local","read_only":true,"available":true},{"path":"/usb","available":true}]}"#, "GET /api/v1/job" => r#"{"id":12}"#, _ => "{}" }.into())
    });
    let h = Host { key: String::new(), user: "maker".into(), password: "x".into(), ..host(Kind::PrusaLink, &at) };
    h.test().unwrap();
    send(&h, true).unwrap();
    let put = log.lock().unwrap().iter().rev().find(|r| r.0.starts_with("PUT")).cloned().unwrap();
    assert!(put.0.starts_with("PUT /api/v1/files/usb/Pieza") && put.1.contains("Print-After-Upload: ?1") && put.2 == GCODE);
    // La respuesta Digest se calcula como manda la norma.
    let get = |k: &str| put.1.split(&format!("{k}=\"")).nth(1).unwrap().split('"').next().unwrap().to_string();
    let md = |s: String| md5(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>();
    let want = md(format!("{}:n1:00000001:{}:auth:{}", md("maker:P:x".into()), get("cnonce"), md(format!("PUT:{}", get("uri")))));
    assert_eq!(get("response"), want);
    h.control(Command::Cancel).unwrap();
    has(&log, "DELETE /api/v1/job/12");
}

#[test]
fn duet_y_esp3d() {
    let (at, log) = serve(|w, _| if w.starts_with("GET /rr_model?key=state") { (200, r#"{"result":{"status":"processing"}}"#.into()) } else { (200, r#"{"err":0}"#.into()) });
    let d = host(Kind::Duet, &at);
    d.test().unwrap();
    send(&d, true).unwrap();
    assert!(log.lock().unwrap().iter().any(|r| r.0.starts_with("GET /rr_gcode?gcode=M32%20%220%3A%2Fgcodes%2FPieza")));
    assert_eq!(d.status().unwrap().state, State::Printing);
    let (at, log) = serve(|w, _| if w.contains("rr_") { (404, "{}".into()) } else { (200, "{}".into()) });
    let d = host(Kind::Duet, &at);
    assert!(d.test().unwrap().contains("ordenador"));
    send(&d, true).unwrap();
    assert!(body(&has(&log, "POST /machine/code").1).starts_with("M32 "));
    let e = host(Kind::Esp3d, &at);
    assert!(send(&e, true).unwrap().contains(".gco"));
    has(&log, "GET /command?plain=M24");
}

/// Los puertos fijos de estos equipos solo se pueden usar una vez a la vez.
#[test]
fn equipos_con_puerto_fijo() {
    // Consola de MKS.
    let console = |port: u16, seen: Log| {
        let l = TcpListener::bind(("127.0.0.1", port)).ok()?;
        thread::spawn(move || for s in l.incoming().flatten() {
            let mut r = BufReader::new(s);
            loop {
                let mut l = Vec::new();
                if r.read_until(b'\n', &mut l).unwrap_or(0) == 0 { break; }
                let t = String::from_utf8_lossy(&l).trim().to_string();
                if t.starts_with("~M28") {
                    let n: usize = t.split(' ').nth(1).unwrap().parse().unwrap();
                    r.get_mut().write_all(b"ok\r\n").unwrap();
                    let mut d = vec![0; n];
                    r.read_exact(&mut d).unwrap();
                    seen.lock().unwrap().push((t, String::new(), d));
                    continue;
                }
                let a = if t.contains("M105") { "T0:200.5 /210 B:59 /60\r\nok\r\n" } else if t.contains("M119") { "MachineStatus: BUILDING_FROM_SD\r\nok\r\n" } else if t.contains("M27") { "SD printing byte 25/100\r\nok\r\n" } else { "ok\r\n" };
                seen.lock().unwrap().push((t, String::new(), vec![]));
                if r.get_mut().write_all(a.as_bytes()).is_err() { break; }
            }
        });
        Some(())
    };
    let log = Log::default();
    if console(8899, log.clone()).is_some() {
        let f = Host { kind: Kind::Flashforge, address: "127.0.0.1".into(), ..Default::default() };
        f.test().unwrap();
        send(&f, true).unwrap();
        assert!(log.lock().unwrap().iter().any(|r| r.0.starts_with("~M28 13 0:/user/Pieza") && r.2 == GCODE));
        let s = f.status().unwrap();
        assert_eq!((s.state, s.progress, s.nozzle, s.bed), (State::Printing, Some(0.25), Some([200.5, 210.0]), Some([59.0, 60.0])));
    }
    let log = Log::default();
    if console(8080, log.clone()).is_some() {
        let m = Host { kind: Kind::Mks, address: "127.0.0.1".into(), ..Default::default() };
        m.test().unwrap();
        m.control(Command::Pause).unwrap();
        assert_eq!(m.status().unwrap().bed, Some([59.0, 60.0]));
        assert!(log.lock().unwrap().iter().any(|r| r.0 == "M25"));
    }
    // WebSocket de Creality: estado al conectar y CFS bajo demanda.
    let seen = Log::default();
    let keep = seen.clone();
    let Ok(l) = TcpListener::bind("127.0.0.1:9999") else { return };
    thread::spawn(move || for s in l.incoming().flatten() {
        let keep = keep.clone();
        thread::spawn(move || {
            let mut r = BufReader::new(s);
            loop { let mut l = String::new(); if r.read_line(&mut l).unwrap_or(0) < 3 { break; } }
            let say = |r: &mut BufReader<TcpStream>, t: &str| {
                let mut f = vec![0x81];
                if t.len() < 126 { f.push(t.len() as u8) } else { f.push(126); f.extend((t.len() as u16).to_be_bytes()) }
                f.extend(t.as_bytes());
                r.get_mut().write_all(&f)
            };
            r.get_mut().write_all(b"HTTP/1.1 101 X\r\n\r\n").unwrap();
            say(&mut r, r#"{"nozzleTemp":"219.5","targetNozzleTemp":220,"bedTemp0":"60"}"#).unwrap();
            say(&mut r, r#"{"state":1,"printProgress":40,"printFileName":"/usr/data/x/pieza.gcode","printLeftTime":600}"#).unwrap();
            loop {
                let mut h = [0; 2];
                if r.read_exact(&mut h).is_err() { break; }
                let mut n = (h[1] & 127) as usize;
                if n == 126 { let mut b = [0; 2]; r.read_exact(&mut b).unwrap(); n = u16::from_be_bytes(b) as usize; }
                let (mut m, mut d) = ([0; 4], vec![0; n]);
                r.read_exact(&mut m).unwrap();
                r.read_exact(&mut d).unwrap();
                d.iter_mut().enumerate().for_each(|(i, b)| *b ^= m[i % 4]);
                if h[0] & 15 == 8 { break; }
                let t = body(&d);
                if t.contains("boxsInfo") {
                    let _ = say(&mut r, r##"{"boxsInfo":{"materialBoxs":[{"id":0,"type":1,"materials":[{"id":0,"state":0}]},{"id":1,"type":0,"materials":[{"id":0,"state":1,"vendor":"Creality","type":"PLA","name":"Hyper PLA","color":"#0FF8800"},{"id":1,"state":0}]}]}}"##);
                }
                keep.lock().unwrap().push((t, String::new(), vec![]));
            }
        });
    });
    let c = Host { kind: Kind::Creality, address: "127.0.0.1".into(), ..Default::default() };
    let s = c.status().unwrap();
    assert_eq!((s.state, s.progress, s.file.as_str(), s.nozzle, s.left_s), (State::Printing, Some(0.4), "pieza.gcode", Some([219.5, 220.0]), Some(600.0)));
    let b = c.spools().unwrap();
    assert_eq!((b.len(), b[0].unit, b[0].color.as_str(), b[0].name.as_str()), (1, 1, "#FF8800", "Creality Hyper PLA"));
    c.control(Command::Cancel).unwrap();
    assert!(seen.lock().unwrap().iter().any(|r| r.0.contains("\"stop\":1")));
}

#[test]
fn camara_cancelar_y_errores() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let cam = l.local_addr().unwrap();
    thread::spawn(move || for mut s in l.incoming().flatten() {
        // Vídeo sin fin: se toma solo la primera imagen.
        let _ = s.write_all(b"HTTP/1.0 200 OK\r\n\r\n--x\r\nContent-Type: image/jpeg\r\n\r\n");
        while s.write_all(b"\xff\xd8foto\xff\xd9\r\n--x\r\n").is_ok() {}
    });
    let (at, _) = serve(move |w, _| (200, if w.contains("webcams") { format!(r#"{{"result":{{"webcams":[{{"stream_url":"http://{cam}/v"}}]}}}}"#) } else { "<html>".into() }));
    let h = host(Kind::Moonraker, &at);
    assert_eq!(h.frame().unwrap(), b"\xff\xd8foto\xff\xd9");
    assert!(h.test().unwrap_err().contains("tipo de conexión"));
    let big = vec![b'x'; 3 << 20];
    assert_eq!(h.upload("a", &big, false, &[], &mut |_| false).unwrap_err(), "Envío cancelado.");
    assert!(host(Kind::Moonraker, "").test().unwrap_err().contains("dirección"));
    assert!(host(Kind::Moonraker, "a b").test().is_err() && host(Kind::Moonraker, "ftp://x").test().is_err());
    // Puerto cerrado.
    let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    assert!(host(Kind::OctoPrint, &free.to_string()).test().is_err());
    assert!(host(Kind::SimplyPrint, "https://panel").test().unwrap_err().contains("organización"));
}
