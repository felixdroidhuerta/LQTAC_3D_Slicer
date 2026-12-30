//! Texto de un archivo STEP: `#12 = NOMBRE(argumentos);`

use crate::Result;
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Ref(u32),
    Num(f64),
    Str(String),
    Enum(String),
    List(Vec<Value>),
    Typed(String, Vec<Value>),
    Null,
}

impl Value {
    pub fn id(&self) -> Option<u32> {
        if let Value::Ref(i) = self { Some(*i) } else { None }
    }

    pub fn num(&self) -> Option<f64> {
        if let Value::Num(n) = self { Some(*n) } else { None }
    }

    pub fn list(&self) -> Option<&[Value]> {
        if let Value::List(l) = self { Some(l) } else { None }
    }

    pub fn flag(&self) -> Option<bool> {
        match self { Value::Enum(s) if s == "T" => Some(true), Value::Enum(s) if s == "F" => Some(false), _ => None }
    }

    pub fn text(&self) -> String {
        if let Value::Str(s) = self { s.clone() } else { String::new() }
    }
}

type Entity = Vec<(String, Vec<Value>)>;

pub struct File(BTreeMap<u32, Entity>);

impl File {
    pub fn get(&self, id: u32) -> Option<&Entity> {
        self.0.get(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&u32, &Entity)> {
        self.0.iter()
    }

    pub fn of(&self, names: &[&str]) -> Vec<u32> {
        let set: HashSet<&str> = names.iter().copied().collect();
        self.0.iter().filter(|(_, e)| e.iter().any(|x| set.contains(x.0.as_str()))).map(|x| *x.0).collect()
    }

    pub fn parse(data: &[u8]) -> Result<File> {
        if !data.trim_ascii_start().starts_with(b"ISO-10303-21") {
            return Err("El archivo no es un STEP válido.".into());
        }
        let mut p = Parser { d: data, i: 0 };
        let mut out = BTreeMap::new();
        // Una entidad ilegible no impide leer las demás.
        while p.skip_to(b'#') {
            let at = p.i;
            if let Some((id, e)) = p.entity() {
                out.insert(id, e);
            } else {
                p.i = p.i.max(at);
            }
        }
        if out.is_empty() { Err("El STEP está vacío o dañado.".into()) } else { Ok(File(out)) }
    }
}

struct Parser<'a> {
    d: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    /// Avanza hasta después de un carácter, saltando textos y comentarios.
    fn skip_to(&mut self, c: u8) -> bool {
        loop {
            self.space();
            match self.d.get(self.i) {
                None => return false,
                Some(b'\'') => { self.string(); }
                Some(x) => {
                    self.i += 1;
                    if *x == c { return true; }
                }
            }
        }
    }

    fn space(&mut self) {
        loop {
            while self.d.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) { self.i += 1; }
            if !self.d[self.i.min(self.d.len())..].starts_with(b"/*") { return; }
            self.i += 2;
            while self.i < self.d.len() && !self.d[self.i..].starts_with(b"*/") { self.i += 1; }
            self.i += 2;
        }
    }

    fn eat(&mut self, c: u8) -> Option<()> {
        self.space();
        (self.d.get(self.i) == Some(&c)).then(|| self.i += 1)
    }

    fn word(&mut self, ok: impl Fn(u8) -> bool) -> String {
        let a = self.i.min(self.d.len());
        while self.d.get(self.i).is_some_and(|c| ok(*c)) { self.i += 1; }
        String::from_utf8_lossy(&self.d[a..self.i.max(a)]).into_owned()
    }

    fn name(&mut self) -> Option<String> {
        self.space();
        Some(self.word(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'!').to_uppercase()).filter(|n| !n.is_empty())
    }

    fn entity(&mut self) -> Option<(u32, Entity)> {
        let id = self.word(|c| c.is_ascii_digit()).parse().ok()?;
        self.eat(b'=')?;
        let mut e = Vec::new();
        if self.eat(b'(').is_some() {
            while self.eat(b')').is_none() {
                let n = self.name()?;
                self.eat(b'(')?;
                e.push((n, self.list(0)?));
            }
        } else {
            let n = self.name()?;
            self.eat(b'(')?;
            e.push((n, self.list(0)?));
        }
        Some((id, e))
    }

    fn list(&mut self, depth: u32) -> Option<Vec<Value>> {
        let mut out = Vec::new();
        if depth > 20 { return None; }
        loop {
            if self.eat(b')').is_some() { return Some(out); }
            out.push(self.value(depth)?);
            if self.eat(b',').is_none() {
                self.eat(b')')?;
                return Some(out);
            }
        }
    }

    fn value(&mut self, depth: u32) -> Option<Value> {
        self.space();
        Some(match *self.d.get(self.i)? {
            b'#' => { self.i += 1; Value::Ref(self.word(|c| c.is_ascii_digit()).parse().ok()?) }
            b'\'' => Value::Str(self.string()),
            b'(' => { self.i += 1; Value::List(self.list(depth + 1)?) }
            b'.' if self.d.get(self.i + 1).is_some_and(|c| c.is_ascii_alphabetic()) => {
                self.i += 1;
                let w = self.word(|c| c != b'.' && c != b';');
                self.eat(b'.')?;
                Value::Enum(w)
            }
            b'$' | b'*' => { self.i += 1; Value::Null }
            b'"' => { self.i += 1; self.word(|c| c != b'"'); self.i += 1; Value::Null }
            c if c.is_ascii_digit() || b"+-.".contains(&c) => {
                let w = self.word(|c| c.is_ascii_digit() || b"+-.eE".contains(&c));
                Value::Num(w.parse().ok()?)
            }
            _ => {
                let n = self.name()?;
                self.eat(b'(')?;
                Value::Typed(n, self.list(depth + 1)?)
            }
        })
    }

    fn string(&mut self) -> String {
        self.i += 1;
        let mut raw = Vec::new();
        while let Some(c) = self.d.get(self.i) {
            self.i += 1;
            if *c == b'\'' {
                if self.d.get(self.i) != Some(&b'\'') { break; }
                self.i += 1;
            }
            if !b"\r\n".contains(c) { raw.push(*c); }
        }
        unescape(&String::from_utf8_lossy(&raw))
    }
}

/// `\X2\00F1\X0\` y `\X\F1` son letras; `\S\q` es una letra con el bit alto.
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut r = s;
    while let Some(i) = r.find('\\') {
        out += &r[..i];
        r = &r[i..];
        if let Some((hex, rest)) = r.strip_prefix("\\X2\\").and_then(|t| t.split_once("\\X0\\")) {
            let units: Vec<u16> = hex.as_bytes().chunks(4).filter_map(|c| u16::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect();
            out += &String::from_utf16_lossy(&units);
            r = rest;
        } else if let Some((c, rest)) = r.strip_prefix("\\X\\").and_then(|t| Some((u8::from_str_radix(t.get(..2)?, 16).ok()?, t.get(2..)?))) {
            out.push(c as char);
            r = rest;
        } else if let Some(t) = r.strip_prefix("\\S\\") {
            let mut c = t.chars();
            out.extend(c.next().map(|c| char::from_u32(c as u32 + 128).unwrap_or(c)));
            r = c.as_str();
        } else {
            out.push('\\');
            r = &r[1..];
        }
    }
    out + r
}

#[test]
fn texto_de_step() {
    let f = File::parse(b"ISO-10303-21; /* #1=NO(); */ DATA; #2 = A('it''s \\X2\\00F1\\X0\\',(#1,-1.E-3,.T.),$,*,L(2.)); #3=(B()C(.UNO.)); #4=ROTO(; #5=D();").unwrap();
    assert_eq!(f.get(2).unwrap()[0].1, [Value::Str("it's ñ".into()), Value::List(vec![Value::Ref(1), Value::Num(-0.001), Value::Enum("T".into())]), Value::Null, Value::Null, Value::Typed("L".into(), vec![Value::Num(2.0)])]);
    assert_eq!(f.get(3).unwrap().len(), 2);
    assert!(f.get(1).is_none() && f.get(4).is_none() && f.get(5).is_some());
    assert!(File::parse(b"solid x").is_err());
}
