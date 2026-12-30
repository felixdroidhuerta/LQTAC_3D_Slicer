//! Búsqueda de impresoras en la red local: mDNS, y los avisos propios de Elegoo y Flashforge.

use crate::{http::Request, Kind};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found {
    pub name: String,
    pub kind: Kind,
    pub address: String,
    /// Número de serie, cuando el aviso lo trae.
    pub slot: String,
}

const SERVICES: [(&str, Kind); 5] = [
    ("_moonraker._tcp.local", Kind::Moonraker),
    ("_octoprint._tcp.local", Kind::OctoPrint),
    ("_prusalink._tcp.local", Kind::PrusaLink),
    ("_duet._tcp.local", Kind::Duet),
    ("_repetier._tcp.local", Kind::Repetier),
];
/// Nombre comercial según el código que da la impresora en `/info`.
pub(crate) fn creality_model(code: &str) -> Option<&'static str> {
    Some(match code {
        "F001" => "Ender-3 V3",
        "F002" => "Ender-3 V3 Plus",
        "F003" => "CR-10 SE",
        "F004" => "Ender-5 Max",
        "F005" => "Ender-3 V3 KE",
        "F006" => "CR-M4 SE",
        "F008" => "K2 Plus",
        "F009" => "Ender-3 V4",
        "F012" => "K2 Pro",
        "F016" => "K2 SE",
        "F018" => "Creality Hi",
        "F021" => "K2",
        "F022" => "SPARKX i7",
        "F025" => "Sermoon M300",
        "F029" => "GS-03",
        _ => return None,
    })
}

const ALL: &str = "_services._dns-sd._udp.local";

/// Pregunta a la red y espera las respuestas.
pub fn discover(wait: Duration) -> Vec<Found> {
    let mut out: BTreeMap<String, Found> = BTreeMap::new();
    let Ok(s) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else { return vec![] };
    let _ = s.set_broadcast(true);
    let _ = s.set_multicast_ttl_v4(4);
    let mdns = (Ipv4Addr::new(224, 0, 0, 251), 5353);
    let ask = || {
        for q in SERVICES.iter().map(|s| s.0).chain([ALL]) {
            let _ = s.send_to(&query(q), mdns);
        }
        let _ = s.send_to(b"M99999", (Ipv4Addr::BROADCAST, 3000));
        let _ = s.send_to(&FLASHFORGE, (Ipv4Addr::BROADCAST, 48899));
    };
    ask();
    let begin = Instant::now();
    let mut asked = 1;
    let mut buf = [0; 9000];
    while begin.elapsed() < wait {
        // Por Wi-Fi se pierden avisos: se repite la pregunta cada segundo.
        if begin.elapsed().as_secs() >= asked {
            asked += 1;
            ask();
        }
        let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
        let Ok((n, from)) = s.recv_from(&mut buf) else { continue };
        for f in parse(&buf[..n], from) {
            out.entry(f.address.clone()).or_insert(f);
        }
    }
    let mut out: Vec<Found> = out.into_values().collect();
    // El aviso de Creality no dice el modelo: se le pregunta a cada una, todas a la vez.
    std::thread::scope(|s| {
        for f in out.iter_mut().filter(|f| f.kind == Kind::Creality) {
            s.spawn(|| {
                let info = Request::get(format!("http://{}/info", f.address)).patience(3).send().and_then(|r| r.ok()?.json());
                if let Some(model) = info.ok().and_then(|v| creality_model(v["model"].as_str()?)) {
                    f.name = f.name.replacen("Creality", model, 1);
                }
            });
        }
    });
    out
}

const FLASHFORGE: [u8; 20] = [0x77, 0x77, 0x77, 0x2e, 0x75, 0x73, 0x72, 0x22, 0x65, 0x36, 0xc0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

fn query(name: &str) -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for l in name.split('.') {
        q.push(l.len() as u8);
        q.extend(l.as_bytes());
    }
    // PTR, clase IN, con respuesta directa a quien pregunta.
    q.extend([0, 0, 12, 0x80, 1]);
    q
}

/// Lee un nombre DNS y devuelve dónde sigue.
fn name(d: &[u8], mut i: usize) -> Option<(String, usize)> {
    let (mut out, mut end) = (Vec::new(), None);
    for _ in 0..64 {
        let n = *d.get(i)? as usize;
        if n == 0 {
            return Some((out.join("."), end.unwrap_or(i + 1)));
        }
        if n & 0xc0 == 0xc0 {
            end = end.or(Some(i + 2));
            i = (n & 0x3f) << 8 | *d.get(i + 1)? as usize;
        } else {
            out.push(String::from_utf8_lossy(d.get(i + 1..i + 1 + n)?).into_owned());
            i += n + 1;
        }
    }
    None
}

fn parse(d: &[u8], from: SocketAddr) -> Vec<Found> {
    let ip = from.ip().to_string();
    match from.port() {
        3000 => {
            let v: serde_json::Value = serde_json::from_slice(d).unwrap_or_default();
            let t = |k: &str| v["Data"][k].as_str().unwrap_or("").to_string();
            return if v["Data"].is_object() { vec![Found { name: format!("Elegoo {}", t("MachineName")), kind: Kind::Elegoo, address: ip, slot: t("MainboardID") }] } else { vec![] };
        }
        48899 if d.len() >= 0xc4 => {
            let t = |a: usize| String::from_utf8_lossy(d[a..a + 32].split(|b| *b == 0).next().unwrap_or(&[])).trim().to_string();
            return vec![Found { name: t(0), kind: Kind::Flashforge, address: ip, slot: t(0x92) }];
        }
        _ => {}
    }
    records(d).unwrap_or_default().into_iter().filter_map(|(owner, target, port)| {
        if owner == ALL {
            // «_Creality-54332428…._udp.local»
            let label = target.split('.').next()?;
            let id = label.trim_start_matches('_').strip_prefix("Creality").or_else(|| label.trim_start_matches('_').strip_prefix("creality"))?;
            let tail: String = id.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
            return Some(Found { name: format!("Creality {}", tail.trim_matches('-')).trim().into(), kind: Kind::Creality, address: ip.clone(), slot: String::new() });
        }
        let (service, kind) = SERVICES.iter().find(|s| s.0.eq_ignore_ascii_case(&owner))?;
        let label = target.strip_suffix(service).unwrap_or(&target).trim_end_matches('.');
        let address = port.filter(|p| *p != 80).map_or(ip.clone(), |p| format!("{ip}:{p}"));
        Some(Found { name: if label.is_empty() { ip.clone() } else { label.into() }, kind: *kind, address, slot: String::new() })
    }).collect()
}

/// Respuestas PTR con el puerto de su registro SRV, si viene en el mismo mensaje.
fn records(d: &[u8]) -> Option<Vec<(String, String, Option<u16>)>> {
    let int = |i: usize| Some((*d.get(i)? as usize) << 8 | *d.get(i + 1)? as usize);
    if int(2)? & 0x8000 == 0 {
        return None;
    }
    let mut i = 12;
    for _ in 0..int(4)? {
        i = name(d, i)?.1 + 4;
    }
    let (mut ptr, mut ports) = (Vec::new(), BTreeMap::new());
    for _ in 0..int(6)? + int(8)? + int(10)? {
        let (owner, at) = name(d, i)?;
        let (kind, len) = (int(at)?, int(at + 8)?);
        match kind {
            12 => ptr.push((owner, name(d, at + 10)?.0)),
            33 => { ports.insert(owner, int(at + 14)? as u16); }
            _ => {}
        }
        i = at + 10 + len;
    }
    Some(ptr.into_iter().map(|(o, t)| { let p = ports.get(&t).copied(); (o, t, p) }).collect())
}

#[test]
fn respuestas_de_la_red() {
    let label = |n: &str| n.split('.').flat_map(|l| std::iter::once(l.len() as u8).chain(l.bytes())).chain([0]).collect::<Vec<u8>>();
    let record = |owner: &str, kind: u8, data: Vec<u8>| [label(owner), vec![0, kind, 0, 1, 0, 0, 0, 9, (data.len() >> 8) as u8, data.len() as u8], data].concat();
    let from = |p: u16| SocketAddr::from(([192, 168, 1, 7], p));
    let mut m = vec![0, 0, 0x84, 0, 0, 0, 0, 2, 0, 0, 0, 0];
    m.extend(record("_moonraker._tcp.local", 12, label("Voron._moonraker._tcp.local")));
    m.extend(record("Voron._moonraker._tcp.local", 33, [vec![0, 0, 0, 0, 0x1b, 0xd5], label("voron.local")].concat()));
    assert_eq!(parse(&m, from(5353)), [Found { name: "Voron".into(), kind: Kind::Moonraker, address: "192.168.1.7:7125".into(), slot: String::new() }]);
    let mut c = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
    c.extend(record(ALL, 12, label("_Creality-543324280CDB19._udp.local")));
    assert_eq!(parse(&c, from(5353))[0].name, "Creality DB19");
    assert_eq!(parse(br#"{"Data":{"MachineName":"Centauri Carbon","MainboardID":"ab"}}"#, from(3000))[0].kind, Kind::Elegoo);
    // Mensajes cortados o que se apuntan a sí mismos.
    for n in 0..m.len() {
        parse(&m[..n], from(5353));
    }
    assert!(name(&[0xc0, 0], 0).is_none());
    assert_eq!(query("a.b")[12..], [1, b'a', 1, b'b', 0, 0, 12, 0x80, 1]);
}
