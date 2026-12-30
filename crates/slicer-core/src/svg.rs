//! Lector de SVG: rellenos y trazos convertidos en contornos cerrados, en mm.

use crate::{
    slice::poly::{stroke, union2, union_even_odd, union, Poly},
    Result,
};
use glam::{DAffine2, DMat2, DVec2};
use quick_xml::{events::Event, Reader};
use std::collections::HashMap;

#[derive(Clone)]
struct Style {
    m: DAffine2,
    fill: bool,
    stroke: bool,
    width: f64,
    even_odd: bool,
    hidden: bool,
}

/// Números de una lista SVG: admite «1-2», «.5.5» y «1e-3».
fn numbers(s: &str) -> Vec<f64> {
    let mut sc = Scan { s: s.as_bytes(), i: 0 };
    std::iter::from_fn(|| sc.number()).collect()
}

struct Scan<'a> {
    s: &'a [u8],
    i: usize,
}

impl Scan<'_> {
    fn skip(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace() || *c == b',') {
            self.i += 1;
        }
    }
    fn number(&mut self) -> Option<f64> {
        self.skip();
        let from = self.i;
        let (mut dot, mut exp) = (false, false);
        while let Some(&c) = self.s.get(self.i) {
            let start = self.i == from || matches!(self.s[self.i - 1], b'e' | b'E');
            match c {
                b'0'..=b'9' => {}
                b'+' | b'-' if start => {}
                b'.' if !dot && !exp => dot = true,
                b'e' | b'E' if !exp && self.i > from => exp = true,
                _ => break,
            }
            self.i += 1;
        }
        std::str::from_utf8(&self.s[from..self.i]).ok()?.parse().ok()
    }
    fn point(&mut self, from: DVec2) -> Option<DVec2> {
        Some(from + DVec2::new(self.number()?, self.number()?))
    }
    /// Las banderas de un arco pueden ir pegadas a lo siguiente.
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let c = *self.s.get(self.i)?;
        self.i += 1;
        matches!(c, b'0' | b'1').then_some(c == b'1')
    }
}

fn transform(s: &str) -> DAffine2 {
    let mut m = DAffine2::IDENTITY;
    for f in s.split(')') {
        let Some((name, args)) = f.split_once('(') else { continue };
        let v = numbers(args);
        let g = |i: usize| v.get(i).copied();
        let a = g(0).unwrap_or(0.0);
        m *= match name.trim_matches(|c: char| c.is_whitespace() || c == ',') {
            "translate" => DAffine2::from_translation(DVec2::new(a, g(1).unwrap_or(0.0))),
            "scale" => DAffine2::from_scale(DVec2::new(a, g(1).unwrap_or(a))),
            "rotate" => {
                let c = DVec2::new(g(1).unwrap_or(0.0), g(2).unwrap_or(0.0));
                DAffine2::from_translation(c) * DAffine2::from_angle(a.to_radians()) * DAffine2::from_translation(-c)
            }
            "skewX" => DAffine2::from_mat2(DMat2::from_cols(DVec2::X, DVec2::new(a.to_radians().tan(), 1.0))),
            "skewY" => DAffine2::from_mat2(DMat2::from_cols(DVec2::new(1.0, a.to_radians().tan()), DVec2::Y)),
            "matrix" if v.len() >= 6 => DAffine2::from_cols_array(&[v[0], v[1], v[2], v[3], v[4], v[5]]),
            _ => DAffine2::IDENTITY,
        };
    }
    m
}

/// Longitud en px de usuario. Los porcentajes no se pueden resolver aquí.
fn length(s: &str) -> Option<f64> {
    let s = s.trim();
    let at = s.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(s.len());
    let v: f64 = s[..at].trim().parse().ok()?;
    Some(v * match &s[at..] {
        "" | "px" => 1.0,
        "mm" => 96.0 / 25.4,
        "cm" => 960.0 / 25.4,
        "in" => 96.0,
        "pt" => 4.0 / 3.0,
        "pc" => 16.0,
        _ => return None,
    })
}

const STEPS: usize = 24;

fn arc(out: &mut Poly, a: DVec2, mut r: DVec2, turn: f64, large: bool, sweep: bool, b: DVec2) {
    r = r.abs();
    if r.x < 1e-12 || r.y < 1e-12 || a == b {
        return out.push(b);
    }
    // Conversión de extremos a centro del anexo de implementación de SVG.
    let rot = DMat2::from_angle(turn.to_radians());
    let p = rot.transpose() * ((a - b) / 2.0);
    let over = (p / r).length_squared();
    if over > 1.0 {
        r *= over.sqrt();
    }
    let (rx, ry, x, y) = (r.x * r.x, r.y * r.y, p.x * p.x, p.y * p.y);
    let k = ((rx * ry - rx * y - ry * x) / (rx * y + ry * x)).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let c = DVec2::new(r.x * p.y / r.y, -r.y * p.x / r.x) * k;
    let (u, v) = ((p - c) / r, (-p - c) / r);
    let mut d = u.angle_to(v);
    if sweep && d < 0.0 {
        d += std::f64::consts::TAU;
    } else if !sweep && d > 0.0 {
        d -= std::f64::consts::TAU;
    }
    let mid = rot * c + (a + b) / 2.0;
    let from = u.y.atan2(u.x);
    let n = ((d.abs() / std::f64::consts::TAU * 96.0).ceil() as usize).max(2);
    out.extend((1..n).map(|i| mid + rot * (DVec2::from_angle(from + d * i as f64 / n as f64) * r)));
    out.push(b);
}

/// Trazados de un atributo `d`. El segundo valor indica si están cerrados.
fn path(d: &str) -> Vec<(Poly, bool)> {
    let mut sc = Scan { s: d.as_bytes(), i: 0 };
    let mut out: Vec<(Poly, bool)> = Vec::new();
    let mut cur: Poly = vec![];
    let (mut p, mut start, mut ctrl) = (DVec2::ZERO, DVec2::ZERO, DVec2::ZERO);
    let (mut cmd, mut last) = (0u8, 0u8);
    loop {
        sc.skip();
        let Some(&c) = sc.s.get(sc.i) else { break };
        if c.is_ascii_alphabetic() {
            cmd = c;
            sc.i += 1;
        } else if matches!(cmd, 0 | b'z' | b'Z') {
            break;
        }
        let rel = if cmd.is_ascii_lowercase() { p } else { DVec2::ZERO };
        let up = cmd.to_ascii_uppercase();
        if up != b'M' && up != b'Z' && cur.is_empty() {
            cur.push(p);
        }
        let done = (|| -> Option<()> {
            match up {
                b'M' => {
                    let q = sc.point(rel)?;
                    if cur.len() > 1 {
                        out.push((std::mem::take(&mut cur), false));
                    }
                    cur = vec![q];
                    (p, start) = (q, q);
                    cmd = if cmd == b'm' { b'l' } else { b'L' };
                }
                b'L' => { p = sc.point(rel)?; cur.push(p) }
                b'H' => { p.x = rel.x + sc.number()?; cur.push(p) }
                b'V' => { p.y = rel.y + sc.number()?; cur.push(p) }
                b'C' | b'S' => {
                    let a = if up == b'C' { sc.point(rel)? } else if matches!(last, b'C' | b'S') { p * 2.0 - ctrl } else { p };
                    let (b, q) = (sc.point(rel)?, sc.point(rel)?);
                    for i in 1..=STEPS {
                        let t = i as f64 / STEPS as f64;
                        let s = 1.0 - t;
                        cur.push(p * s * s * s + a * 3.0 * s * s * t + b * 3.0 * s * t * t + q * t * t * t);
                    }
                    (p, ctrl) = (q, b);
                }
                b'Q' | b'T' => {
                    let a = if up == b'Q' { sc.point(rel)? } else if matches!(last, b'Q' | b'T') { p * 2.0 - ctrl } else { p };
                    let q = sc.point(rel)?;
                    for i in 1..=STEPS {
                        let t = i as f64 / STEPS as f64;
                        cur.push(p * (1.0 - t) * (1.0 - t) + a * 2.0 * t * (1.0 - t) + q * t * t);
                    }
                    (p, ctrl) = (q, a);
                }
                b'A' => {
                    let r = DVec2::new(sc.number()?, sc.number()?);
                    let (turn, large, sweep) = (sc.number()?, sc.flag()?, sc.flag()?);
                    let q = rel + DVec2::new(sc.number()?, sc.number()?);
                    arc(&mut cur, p, r, turn, large, sweep, q);
                    p = q;
                }
                b'Z' => {
                    if cur.len() > 1 {
                        out.push((std::mem::take(&mut cur), true));
                    }
                    cur.clear();
                    p = start;
                }
                _ => return None,
            }
            Some(())
        })();
        // Un dato incorrecto corta el trazado ahí, como hacen los navegadores.
        if done.is_none() {
            break;
        }
        last = up;
    }
    if cur.len() > 1 {
        out.push((cur, false));
    }
    out
}

fn shape(tag: &str, a: &HashMap<String, String>) -> Vec<(Poly, bool)> {
    let n = |k: &str| a.get(k).and_then(|v| length(v)).unwrap_or(0.0);
    let round = |c: DVec2, r: DVec2| (0..96).map(|i| c + DVec2::from_angle(std::f64::consts::TAU * i as f64 / 96.0) * r).collect();
    match tag {
        "path" => a.get("d").map(|d| path(d)).unwrap_or_default(),
        "circle" => vec![(round(DVec2::new(n("cx"), n("cy")), DVec2::splat(n("r"))), true)],
        "ellipse" => vec![(round(DVec2::new(n("cx"), n("cy")), DVec2::new(n("rx"), n("ry"))), true)],
        "line" => vec![(vec![DVec2::new(n("x1"), n("y1")), DVec2::new(n("x2"), n("y2"))], false)],
        "polygon" | "polyline" => {
            let v = numbers(a.get("points").map_or("", |s| s));
            vec![(v.chunks_exact(2).map(|c| DVec2::new(c[0], c[1])).collect(), tag == "polygon")]
        }
        "rect" => {
            let (x, y, w, h) = (n("x"), n("y"), n("width"), n("height"));
            let (rx, ry) = match (a.contains_key("rx"), a.contains_key("ry")) {
                (true, false) => (n("rx"), n("rx")),
                (false, true) => (n("ry"), n("ry")),
                _ => (n("rx"), n("ry")),
            };
            let r = DVec2::new(rx.min(w / 2.0), ry.min(h / 2.0));
            let corners = [(x + w - r.x, y + r.y, -0.25), (x + w - r.x, y + h - r.y, 0.0), (x + r.x, y + h - r.y, 0.25), (x + r.x, y + r.y, 0.5)];
            let k = if r.x > 0.0 && r.y > 0.0 { 12 } else { 0 };
            let p = corners.iter().flat_map(|&(cx, cy, t)| (0..=k).map(move |i| DVec2::new(cx, cy) + DVec2::from_angle(std::f64::consts::TAU * (t + 0.25 * i as f64 / k.max(1) as f64)) * r));
            vec![(p.collect(), true)]
        }
        _ => vec![],
    }
}

/// Devuelve los contornos en mm, con Y hacia arriba, y los avisos sobre lo que se ha omitido.
pub fn read(data: &[u8]) -> Result<(Vec<Poly>, Vec<String>)> {
    let mut rd = Reader::from_reader(data);
    let mut buf = Vec::new();
    let base = Style { m: DAffine2::from_scale(DVec2::splat(25.4 / 96.0)), fill: true, stroke: false, width: 1.0, even_odd: false, hidden: false };
    let mut stack: Vec<(String, Style)> = Vec::new();
    let mut classes: HashMap<String, String> = HashMap::new();
    let mut out: Vec<Poly> = Vec::new();
    let (mut found, mut skipped) = (false, 0);
    loop {
        buf.clear();
        let ev = rd.read_event_into(&mut buf).map_err(|e| format!("El SVG está dañado: {e}"))?;
        let (e, opens) = match &ev {
            Event::Start(e) => (e, true),
            Event::Empty(e) => (e, false),
            Event::End(_) => {
                stack.pop();
                continue;
            }
            Event::Text(t) if stack.last().is_some_and(|s| s.0 == "style") => {
                parse_css(&String::from_utf8_lossy(t.as_ref().as_ref()), &mut classes);
                continue;
            }
            Event::CData(t) if stack.last().is_some_and(|s| s.0 == "style") => {
                parse_css(&String::from_utf8_lossy(t.as_ref().as_ref()), &mut classes);
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        let tag = e.local_name().as_ref().to_string();
        let a = crate::threemf::attrs(e);
        let mut st = stack.last().map_or_else(|| base.clone(), |s| s.1.clone());
        if tag == "svg" {
            found = true;
            let size = |k: &str| a.get(k).and_then(|v| length(v));
            let vb = a.get("viewBox").map(|v| numbers(v)).filter(|v| v.len() == 4 && v[2] > 0.0 && v[3] > 0.0);
            if let Some(v) = vb {
                let k = match (size("width"), size("height")) {
                    (Some(w), Some(h)) => (w / v[2]).min(h / v[3]),
                    (Some(w), None) => w / v[2],
                    (None, Some(h)) => h / v[3],
                    _ => 1.0,
                };
                st.m = st.m * DAffine2::from_scale(DVec2::splat(k)) * DAffine2::from_translation(-DVec2::new(v[0], v[1]));
            }
        }
        if let Some(t) = a.get("transform") {
            st.m *= transform(t);
        }
        let mut set = |k: &str, v: &str| {
            let v = v.trim();
            match k.trim() {
                "fill" => st.fill = v != "none" && v != "transparent",
                "stroke" => st.stroke = v != "none" && v != "transparent",
                "stroke-width" => st.width = length(v).unwrap_or(st.width),
                "fill-rule" => st.even_odd = v == "evenodd",
                "display" => st.hidden |= v == "none",
                _ => {}
            }
        };
        for k in ["fill", "stroke", "stroke-width", "fill-rule", "display"] {
            if let Some(v) = a.get(k) {
                set(k, v);
            }
        }
        // De menor a mayor prioridad: atributos, clases y estilo propio.
        let rules = a.get("class").into_iter().flat_map(|c| c.split_whitespace()).filter_map(|c| classes.get(c)).chain(a.get("style"));
        for rule in rules.cloned().collect::<Vec<_>>() {
            for (k, v) in rule.split(';').filter_map(|d| d.split_once(':')) {
                set(k, v);
            }
        }
        st.hidden |= matches!(tag.as_str(), "defs" | "clipPath" | "mask" | "symbol" | "pattern" | "marker");
        if !st.hidden {
            if matches!(tag.as_str(), "text" | "image" | "use") {
                skipped += 1;
            }
            let shapes = shape(&tag, &a);
            let put = |p: &Poly| -> Poly { p.iter().map(|q| { let r = st.m.transform_point2(*q); DVec2::new(r.x, -r.y) }).collect() };
            let all: Vec<(Poly, bool)> = shapes.iter().map(|(p, c)| (put(p), *c)).filter(|(p, _)| p.iter().all(|q| q.is_finite() && q.abs().max_element() < 1e5)).collect();
            if st.fill && tag != "line" {
                let ps: Vec<Poly> = all.iter().filter(|p| p.0.len() >= 3).map(|p| p.0.clone()).collect();
                out = union2(&out, &if st.even_odd { union_even_odd(&ps) } else { union(&ps) });
            }
            let w = st.width * st.m.matrix2.determinant().abs().sqrt();
            if st.stroke && w > 0.0 {
                for (p, closed) in &all {
                    out = union2(&out, &stroke(p, *closed, w));
                }
            }
        }
        if opens {
            stack.push((tag, st));
        }
    }
    if !found {
        return Err("El archivo no es un SVG.".into());
    }
    if out.is_empty() {
        return Err("El SVG no contiene ninguna forma que se pueda usar. Convierte antes los textos en trazados.".into());
    }
    let warn = (skipped > 0).then(|| format!("Se han omitido {skipped} elementos del SVG (textos, imágenes o referencias). Conviértelos en trazados para incluirlos."));
    Ok((out, warn.into_iter().collect()))
}

/// Solo reglas de clase simples, como las que escriben los programas de dibujo.
fn parse_css(css: &str, out: &mut HashMap<String, String>) {
    for (names, body) in css.split('}').filter_map(|r| r.split_once('{')) {
        for n in names.split(',') {
            if let Some(c) = n.trim().strip_prefix('.') {
                let e = out.entry(c.to_string()).or_default();
                e.push(';');
                e.push_str(body);
            }
        }
    }
}
