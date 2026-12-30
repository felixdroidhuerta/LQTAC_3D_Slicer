//! Plantillas de G-code con la sintaxis de los perfiles de fabricantes: `[variable]`, `{expresión}` y
//! `{if a}…{elsif b}…{else}…{endif}`.

use crate::Result;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(f64),
    Str(String),
    Bool(bool),
    List(Vec<Value>),
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Num(v)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Str(v.into())
    }
}

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}

impl From<Vec<f64>> for Value {
    fn from(v: Vec<f64>) -> Self {
        Value::List(v.into_iter().map(Value::Num).collect())
    }
}

impl Value {
    /// Valor de un perfil de fabricante: todo llega como texto.
    pub fn from_text(s: &str) -> Value {
        let t = s.trim();
        t.parse::<f64>().ok().or_else(|| t.strip_suffix('%').and_then(|t| t.parse().ok())).filter(|v| v.is_finite()).map_or_else(|| Value::Str(s.into()), Value::Num)
    }

    fn num(&self) -> Result<f64> {
        match self {
            Value::Num(v) => Ok(*v),
            Value::Bool(b) => Ok(*b as u8 as f64),
            Value::Str(s) => s.trim().parse().map_err(|_| format!("«{s}» no es un número")),
            Value::List(l) => l.first().ok_or("lista vacía")?.num(),
        }
    }

    fn truth(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            Value::Num(v) => *v != 0.0,
            Value::Str(s) => !s.is_empty(),
            Value::List(l) => l.first().is_some_and(Value::truth),
        }
    }

    fn text(&self) -> String {
        match self {
            Value::Num(v) => number(*v),
            Value::Bool(b) => if *b { "true" } else { "false" }.into(),
            Value::Str(s) => s.clone(),
            Value::List(l) => l.iter().map(Value::text).collect::<Vec<_>>().join(","),
        }
    }

    fn at(&self, i: usize) -> Value {
        match self {
            // Un índice de más devuelve el primero.
            Value::List(l) => l.get(i).or(l.first()).cloned().unwrap_or(Value::Num(0.0)),
            v => v.clone(),
        }
    }
}

fn number(v: f64) -> String {
    let r = (v * 1e5).round() / 1e5;
    if r == 0.0 { "0".into() } else { r.to_string() }
}

/// De dónde salen los valores. `tool` elige el elemento de las listas sin índice.
pub struct Vars<'a> {
    pub lookup: &'a dyn Fn(&str) -> Option<Value>,
    pub tool: usize,
    /// Variables que crea la propia plantilla con `global`.
    pub globals: &'a mut HashMap<String, Value>,
}

enum Piece<'a> {
    Text(&'a str),
    Index(&'a str),
    Code(&'a str),
}

fn split(src: &str) -> Result<Vec<Piece<'_>>> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut from) = (0, 0);
    while i < b.len() {
        if b[i] == b'{' {
            out.push(Piece::Text(&src[from..i]));
            let (start, mut quote, mut depth) = (i + 1, false, 1);
            i += 1;
            while i < b.len() {
                match b[i] {
                    b'\\' if quote => i += 1,
                    b'"' => quote = !quote,
                    b'{' if !quote => depth += 1,
                    b'}' if !quote => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            if i >= b.len() {
                return Err("falta cerrar una llave".into());
            }
            out.push(Piece::Code(&src[start..i]));
            from = i + 1;
        } else if b[i] == b'[' {
            let len = b[i + 1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count();
            if len > 0 && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == b'_') && b.get(i + 1 + len) == Some(&b']') {
                out.push(Piece::Text(&src[from..i]));
                out.push(Piece::Index(&src[i + 1..i + 1 + len]));
                i += len + 1;
                from = i + 1;
            }
        }
        i += 1;
    }
    out.push(Piece::Text(&src[from.min(src.len())..]));
    Ok(out)
}

pub fn expand(src: &str, vars: &mut Vars) -> Result<String> {
    if !src.contains(['{', '[']) {
        return Ok(src.into());
    }
    let mut out = String::with_capacity(src.len());
    let mut locals: HashMap<String, Value> = HashMap::new();
    // Por cada «if» abierto: se está escribiendo, ya se cumplió alguna rama, el exterior escribe.
    let mut stack: Vec<(bool, bool, bool)> = Vec::new();
    for p in split(src)? {
        let on = stack.last().is_none_or(|s| s.0);
        match p {
            Piece::Text(t) => {
                if on {
                    out.push_str(t);
                }
            }
            Piece::Index(name) => {
                if on {
                    out.push_str(&index(name, vars, &locals)?.text());
                }
            }
            Piece::Code(code) => {
                let toks = lex(code)?;
                let word = match toks.first() {
                    Some(Tok::Word(w)) => w.as_str(),
                    _ => "",
                };
                match word {
                    "if" | "elsif" => {
                        let run = if word == "if" { on } else {
                            let s = stack.last().ok_or("«elsif» sin «if»")?;
                            s.2 && !s.1
                        };
                        let mut e = Eval { toks: &toks, i: 1, vars, locals: &mut locals };
                        let yes = run && e.expr()?.truth();
                        // Forma corta: {if a then b else c endif}
                        if run && matches!(e.peek(), Some(Tok::Word(w)) if w == "then") {
                            out.push_str(&short_if(&toks, vars, &mut locals)?);
                            continue;
                        }
                        if !run && toks.iter().any(|t| matches!(t, Tok::Word(w) if w == "then")) {
                            continue;
                        }
                        if word == "if" {
                            stack.push((yes, yes, on));
                        } else if let Some(s) = stack.last_mut() {
                            s.0 = yes;
                            s.1 |= yes;
                        }
                    }
                    "else" => {
                        let s = stack.last_mut().ok_or("«else» sin «if»")?;
                        s.0 = s.2 && !s.1;
                        s.1 = true;
                    }
                    "endif" => {
                        stack.pop().ok_or("«endif» sin «if»")?;
                    }
                    _ if on => {
                        let mut e = Eval { toks: &toks, i: 0, vars, locals: &mut locals };
                        out.push_str(&e.statements()?);
                    }
                    _ => {}
                }
            }
        }
    }
    if stack.is_empty() { Ok(out) } else { Err("falta un «endif»".into()) }
}

fn short_if(toks: &[Tok], vars: &mut Vars, locals: &mut HashMap<String, Value>) -> Result<String> {
    let mut e = Eval { toks, i: 1, vars, locals };
    let mut done = false;
    let mut out = String::new();
    loop {
        let yes = e.expr()?.truth() && !done;
        e.word("then")?;
        let v = e.expr()?.text();
        if yes {
            out = v;
            done = true;
        }
        match e.next() {
            Some(Tok::Word(w)) if w == "elsif" => {}
            Some(Tok::Word(w)) if w == "else" => {
                let v = e.expr()?.text();
                if !done {
                    out = v;
                }
                e.word("endif")?;
                return Ok(out);
            }
            Some(Tok::Word(w)) if w == "endif" => return Ok(out),
            _ => return Err("condición corta sin «endif»".into()),
        }
    }
}

fn find(name: &str, vars: &Vars, locals: &HashMap<String, Value>) -> Option<Value> {
    locals.get(name).or_else(|| vars.globals.get(name)).cloned().or_else(|| (vars.lookup)(name))
}

/// `[nombre]`, con índice opcional al final: `[first_layer_print_min_0]`.
fn index(name: &str, vars: &Vars, locals: &HashMap<String, Value>) -> Result<Value> {
    if let Some(v) = find(name, vars, locals) {
        return Ok(v.at(vars.tool));
    }
    if let Some((base, i)) = name.rsplit_once('_').and_then(|(b, i)| Some((b, i.parse::<usize>().ok()?))) {
        if let Some(v) = find(base, vars, locals) {
            return Ok(v.at(i));
        }
    }
    // Algunos perfiles escriben el índice entre corchetes: [next_extruder] ya se ha probado como nombre.
    Err(unknown(name))
}

fn unknown(name: &str) -> String {
    format!("la variable «{name}» no existe")
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Regex(String),
    Word(String),
    Op(&'static str),
}

const OPS: [&str; 26] = ["=~", "!~", "==", "!=", "<>", "<=", ">=", "&&", "||", "+", "-", "*", "/", "%", "<", ">", "!", "(", ")", "[", "]", ",", "?", ":", ";", "="];

fn lex(code: &str) -> Result<Vec<Tok>> {
    let b = code.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    'next: while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            let n = b[i..].iter().take_while(|c| c.is_ascii_digit() || **c == b'.').count();
            out.push(Tok::Num(code[i..i + n].parse().map_err(|_| format!("número ilegible «{}»", &code[i..i + n]))?));
            i += n;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let n = b[i..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count();
            out.push(match &code[i..i + n] {
                "and" => Tok::Op("&&"),
                "or" => Tok::Op("||"),
                "not" => Tok::Op("!"),
                w => Tok::Word(w.into()),
            });
            i += n;
        } else if c == b'"' {
            let mut s = Vec::new();
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' && i + 1 < b.len() {
                    i += 1;
                    s.push(if b[i] == b'n' { b'\n' } else { b[i] });
                } else {
                    s.push(b[i]);
                }
                i += 1;
            }
            i += 1;
            out.push(Tok::Str(String::from_utf8_lossy(&s).into_owned()));
        } else if c == b'/' && matches!(out.last(), Some(Tok::Op("=~" | "!~"))) {
            let n = b[i + 1..].iter().take_while(|c| **c != b'/').count();
            out.push(Tok::Regex(code[i + 1..i + 1 + n].into()));
            i += n + 2;
        } else {
            for op in OPS {
                if code[i..].starts_with(op) {
                    out.push(Tok::Op(op));
                    i += op.len();
                    continue 'next;
                }
            }
            return Err(format!("no se entiende «{}»", code[i..].chars().take(12).collect::<String>()));
        }
    }
    Ok(out)
}

struct Eval<'a, 'b, 'c> {
    toks: &'a [Tok],
    i: usize,
    vars: &'a mut Vars<'b>,
    locals: &'c mut HashMap<String, Value>,
}

impl Eval<'_, '_, '_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.i)
    }

    fn next(&mut self) -> Option<Tok> {
        self.i += 1;
        self.toks.get(self.i - 1).cloned()
    }

    fn eat(&mut self, op: &str) -> bool {
        let yes = matches!(self.peek(), Some(Tok::Op(o)) if *o == op);
        self.i += yes as usize;
        yes
    }

    fn need(&mut self, op: &str) -> Result<()> {
        if self.eat(op) { Ok(()) } else { Err(format!("falta «{op}»")) }
    }

    fn word(&mut self, w: &str) -> Result<()> {
        match self.next() {
            Some(Tok::Word(x)) if x == w => Ok(()),
            _ => Err(format!("falta «{w}»")),
        }
    }

    /// Una o varias órdenes separadas por `;`: asignaciones o expresiones que se escriben.
    fn statements(&mut self) -> Result<String> {
        let mut out = String::new();
        while self.i < self.toks.len() {
            if self.eat(";") {
                continue;
            }
            let mut scope = None;
            if let Some(Tok::Word(w)) = self.peek() {
                if w == "local" || w == "global" {
                    scope = Some(w == "global");
                    self.i += 1;
                }
            }
            let (name, assign) = match (self.peek(), self.toks.get(self.i + 1)) {
                (Some(Tok::Word(w)), Some(Tok::Op("="))) => (w.clone(), true),
                _ => (String::new(), false),
            };
            if assign {
                self.i += 2;
                let v = self.expr()?;
                if scope == Some(true) || (scope.is_none() && !self.locals.contains_key(&name) && self.vars.globals.contains_key(&name)) {
                    self.vars.globals.insert(name, v);
                } else {
                    self.locals.insert(name, v);
                }
            } else if scope.is_some() {
                return Err("falta el valor de una variable".into());
            } else {
                out.push_str(&self.expr()?.at(self.vars.tool).text());
            }
            if self.i < self.toks.len() {
                self.need(";")?;
            }
        }
        Ok(out)
    }

    fn expr(&mut self) -> Result<Value> {
        let c = self.or()?;
        if self.eat("?") {
            let a = self.expr()?;
            self.need(":")?;
            let b = self.expr()?;
            return Ok(if c.truth() { a } else { b });
        }
        Ok(c)
    }

    fn or(&mut self) -> Result<Value> {
        let mut a = self.and()?;
        while self.eat("||") {
            let b = self.and()?;
            a = Value::Bool(a.truth() || b.truth());
        }
        Ok(a)
    }

    fn and(&mut self) -> Result<Value> {
        let mut a = self.compare()?;
        while self.eat("&&") {
            let b = self.compare()?;
            a = Value::Bool(a.truth() && b.truth());
        }
        Ok(a)
    }

    fn compare(&mut self) -> Result<Value> {
        let a = self.sum()?;
        let op = match self.peek() {
            Some(Tok::Op(o)) if ["==", "=", "!=", "<>", "<", ">", "<=", ">=", "=~", "!~"].contains(o) => *o,
            _ => return Ok(a),
        };
        self.i += 1;
        if op == "=~" || op == "!~" {
            let Some(Tok::Regex(r)) = self.next() else { return Err("falta la expresión regular".into()) };
            return Ok(Value::Bool(regex(&r, &a.at(self.vars.tool).text())? == (op == "=~")));
        }
        let b = self.sum()?;
        let (a, b) = (a.at(self.vars.tool), b.at(self.vars.tool));
        let ord = if matches!((&a, &b), (Value::Str(_), _) | (_, Value::Str(_))) { a.text().partial_cmp(&b.text()) } else { a.num()?.partial_cmp(&b.num()?) };
        let ord = ord.ok_or("comparación imposible")?;
        Ok(Value::Bool(match op {
            "==" | "=" => ord.is_eq(),
            "!=" | "<>" => ord.is_ne(),
            "<" => ord.is_lt(),
            ">" => ord.is_gt(),
            "<=" => ord.is_le(),
            _ => ord.is_ge(),
        }))
    }

    fn sum(&mut self) -> Result<Value> {
        let mut a = self.product()?;
        loop {
            if self.eat("+") {
                let b = self.product()?;
                a = if matches!(a, Value::Str(_)) || matches!(b, Value::Str(_)) { Value::Str(a.text() + &b.text()) } else { Value::Num(a.at(self.vars.tool).num()? + b.at(self.vars.tool).num()?) };
            } else if self.eat("-") {
                let b = self.product()?;
                a = Value::Num(a.at(self.vars.tool).num()? - b.at(self.vars.tool).num()?);
            } else {
                return Ok(a);
            }
        }
    }

    fn product(&mut self) -> Result<Value> {
        let mut a = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op(o)) if ["*", "/", "%"].contains(o) => *o,
                _ => return Ok(a),
            };
            self.i += 1;
            let b = self.unary()?;
            let (x, y) = (a.at(self.vars.tool).num()?, b.at(self.vars.tool).num()?);
            if op != "*" && y == 0.0 {
                return Err("división entre cero".into());
            }
            a = Value::Num(match op {
                "*" => x * y,
                "/" => x / y,
                _ => x % y,
            });
        }
    }

    fn unary(&mut self) -> Result<Value> {
        if self.eat("-") {
            return Ok(Value::Num(-self.unary()?.at(self.vars.tool).num()?));
        }
        if self.eat("+") {
            return self.unary();
        }
        if self.eat("!") {
            return Ok(Value::Bool(!self.unary()?.truth()));
        }
        self.atom()
    }

    fn args(&mut self) -> Result<Vec<Value>> {
        self.need("(")?;
        let mut out = Vec::new();
        while !self.eat(")") {
            // Un punto de una tabla: (x, y).
            let mark = self.i;
            let pair = if self.eat("(") {
                let x = self.expr();
                let two = x.is_ok() && self.eat(",");
                let y = if two { self.expr().ok() } else { None };
                match (x, y) {
                    (Ok(x), Some(y)) if self.eat(")") && matches!(self.peek(), Some(Tok::Op("," | ")"))) => Some(Value::List(vec![x, y])),
                    _ => None,
                }
            } else {
                None
            };
            out.push(match pair {
                Some(p) => p,
                None => {
                    self.i = mark;
                    self.expr()?
                }
            });
            if !self.eat(",") {
                self.need(")")?;
                break;
            }
        }
        Ok(out)
    }

    fn atom(&mut self) -> Result<Value> {
        match self.next() {
            Some(Tok::Num(v)) => Ok(Value::Num(v)),
            Some(Tok::Str(s)) => Ok(Value::Str(s)),
            Some(Tok::Op("(")) => {
                let v = self.expr()?;
                self.need(")")?;
                Ok(v)
            }
            Some(Tok::Word(w)) => {
                if matches!(self.peek(), Some(Tok::Op("("))) {
                    let args = self.args()?;
                    return self.function(&w, &args);
                }
                match w.as_str() {
                    "true" => return Ok(Value::Bool(true)),
                    "false" => return Ok(Value::Bool(false)),
                    _ => {}
                }
                let v = match find(&w, self.vars, self.locals) {
                    Some(v) => v,
                    None => index(&w, self.vars, self.locals)?,
                };
                if self.eat("[") {
                    let i = self.expr()?.num()?;
                    self.need("]")?;
                    return Ok(v.at(i.max(0.0) as usize));
                }
                Ok(v)
            }
            _ => Err("expresión incompleta".into()),
        }
    }

    fn function(&mut self, name: &str, a: &[Value]) -> Result<Value> {
        let tool = self.vars.tool;
        let n = |i: usize| a.get(i).ok_or_else(|| format!("faltan datos en «{name}»"))?.at(tool).num();
        Ok(match name {
            "min" => Value::Num(n(0)?.min(n(1)?)),
            "max" => Value::Num(n(0)?.max(n(1)?)),
            "int" => Value::Num(n(0)?.trunc()),
            "round" => Value::Num(n(0)?.round()),
            "floor" => Value::Num(n(0)?.floor()),
            "ceil" => Value::Num(n(0)?.ceil()),
            "abs" => Value::Num(n(0)?.abs()),
            // Siempre el mismo valor: el archivo debe ser reproducible.
            "random" => Value::Num(((n(0)? + n(1)?) / 2.0).round()),
            "digits" | "zdigits" => {
                let (w, d) = (n(1)?.max(0.0) as usize, if a.len() > 2 { n(2)?.max(0.0) as usize } else { 0 });
                Value::Str(if name == "digits" { format!("{:w$.d$}", n(0)?) } else { format!("{:0w$.d$}", n(0)?) })
            }
            "size" => Value::Num(if let Some(Value::List(l)) = a.first() { l.len() as f64 } else { 1.0 }),
            "empty" => Value::Bool(match a.first() {
                Some(Value::List(l)) => l.is_empty(),
                Some(v) => v.text().is_empty(),
                None => true,
            }),
            "is_nil" => Value::Bool(a.first().is_some_and(|v| v.at(tool).text() == "nil")),
            "one_of" => {
                let v = a.first().map(|v| v.at(tool).text());
                Value::Bool(a[1.min(a.len())..].iter().any(|x| Some(x.text()) == v))
            }
            "interpolate_table" => {
                let x = n(0)?;
                let t = a[1..].iter().map(|p| match p {
                    Value::List(l) if l.len() == 2 => Ok((l[0].at(tool).num()?, l[1].at(tool).num()?)),
                    _ => Err("tabla no válida".to_string()),
                }).collect::<Result<Vec<_>>>()?;
                let last = *t.last().ok_or("tabla vacía")?;
                let i = t.iter().position(|p| p.0 >= x);
                Value::Num(match i {
                    None => last.1,
                    Some(0) => t[0].1,
                    Some(i) => {
                        let (p, q) = (t[i - 1], t[i]);
                        p.1 + (q.1 - p.1) * (x - p.0) / (q.0 - p.0).max(1e-9)
                    }
                })
            }
            _ => return Err(format!("la función «{name}» no existe")),
        })
    }
}

/// Lo que usan los perfiles: texto, `.`, `*`, `+`, `?`, clases y alternativas. Debe coincidir entero.
fn regex(pat: &str, text: &str) -> Result<bool> {
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let mut steps = 0u32;
    Ok(alt(&p, &t, &mut |rest| rest.is_empty(), &mut steps) && steps < 1_000_000)
}

/// Prueba cada alternativa de `p` y, si casa, sigue con `then` sobre el resto.
fn alt(p: &[char], t: &[char], then: &mut dyn FnMut(&[char]) -> bool, steps: &mut u32) -> bool {
    let (mut depth, mut from) = (0, 0);
    for i in 0..=p.len() {
        match p.get(i) {
            Some('\\') => continue,
            Some('(') => depth += 1,
            Some(')') => depth -= 1,
            Some('|') | None if depth == 0 => {
                if seq(&p[from..i], t, then, steps) {
                    return true;
                }
                from = i + 1;
            }
            _ => {}
        }
    }
    false
}

fn seq(p: &[char], t: &[char], then: &mut dyn FnMut(&[char]) -> bool, steps: &mut u32) -> bool {
    *steps += 1;
    if *steps > 1_000_000 {
        return false;
    }
    let Some(&c) = p.first() else { return then(t) };
    let end = match c {
        '\\' => 2.min(p.len()),
        '[' => p.iter().position(|c| *c == ']').map_or(p.len(), |i| i + 1),
        '(' => {
            let mut depth = 0;
            p.iter().position(|c| {
                depth += match c { '(' => 1, ')' => -1, _ => 0 };
                depth == 0
            }).map_or(p.len(), |i| i + 1)
        }
        _ => 1,
    };
    let (item, rest) = p.split_at(end);
    if c == '(' {
        let inner = &item[1..item.len().saturating_sub(1).max(1)];
        let optional = rest.first() == Some(&'?');
        let rest = if optional { &rest[1..] } else { rest };
        let mut inner_steps = 0;
        let hit = alt(inner, t, &mut |r| seq(rest, r, then, &mut inner_steps), steps);
        return hit || (optional && seq(rest, t, then, steps));
    }
    let one = |x: char| match c {
        '.' => true,
        '\\' => match item.get(1) { Some('d') => x.is_ascii_digit(), Some('w') => x.is_alphanumeric() || x == '_', Some('s') => x.is_whitespace(), Some(e) => *e == x, None => false },
        '[' => {
            let set = &item[1..item.len() - 1];
            let (not, set) = if set.first() == Some(&'^') { (true, &set[1..]) } else { (false, set) };
            let has = (0..set.len()).any(|i| set[i] == x || (i + 2 < set.len() && set[i + 1] == '-' && (set[i]..=set[i + 2]).contains(&x)));
            has != not
        }
        _ => c == x,
    };
    let (min, max, rest) = match rest.first() {
        Some('*') => (0, usize::MAX, &rest[1..]),
        Some('+') => (1, usize::MAX, &rest[1..]),
        Some('?') => (0, 1, &rest[1..]),
        _ => (1, 1, rest),
    };
    let most = t.iter().take(max).take_while(|x| one(**x)).count();
    (min..=most).rev().any(|n| n >= min && seq(rest, &t[n..], then, steps))
}

/// Identificadores que aparecen en una plantilla, para saber qué valores conservar.
pub fn names(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for p in split(src).unwrap_or_default() {
        match p {
            Piece::Index(n) => out.push(n.to_string()),
            Piece::Code(c) => out.extend(lex(c).unwrap_or_default().into_iter().filter_map(|t| if let Tok::Word(w) = t { Some(w) } else { None })),
            Piece::Text(_) => {}
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Result<String> {
        let mut globals = HashMap::new();
        let lookup = |n: &str| Some(match n {
            "layer_z" => 1.2.into(),
            "layer_num" => 5.0.into(),
            "printable_height" => 250.0.into(),
            "nozzle_temperature" => vec![210.0, 240.0].into(),
            "print_bed_max" => vec![220.0, 200.0].into(),
            "filament_type" => Value::List(vec!["PLA".into(), "PETG".into()]),
            "printer_notes" => "uno PRINTER_MODEL_MK4S dos".into(),
            "next_extruder" => 1.0.into(),
            _ => return None,
        });
        expand(src, &mut Vars { lookup: &lookup, tool: 1, globals: &mut globals })
    }

    #[test]
    fn plantillas_de_fabricantes() {
        for (src, want) in [
            ("G1 X0 ; nada", "G1 X0 ; nada"),
            ("M104 S[nozzle_temperature]", "M104 S240"),
            ("M104 S{nozzle_temperature[0] - 5}", "M104 S205"),
            ("{if layer_z < printable_height}G1 Z{min(layer_z+2, printable_height)}{endif}", "G1 Z3.2"),
            ("{if layer_num == 1}a{elsif layer_num==5}b{else}c{endif}", "b"),
            ("{if layer_num == 1}a{if true}x{endif}{else}c{if false}y{else}z{endif}{endif}", "cz"),
            ("{if filament_type[next_extruder]==\"PETG\"}si{endif}", "si"),
            ("{local a = 3; b = a * 2}{b + 0.5}", "6.5"),
            ("{print_bed_max[1]*0.5}", "100"),
            ("[print_bed_max_0]", "220"),
            ("{layer_num > 3 && layer_z > 9 ? \"a\" : \"b\"}", "b"),
            ("{if printer_notes=~/.*PRINTER_MODEL_(MK4S|XL).*/}ok{endif}", "ok"),
            ("{if printer_notes!~/.*MK3.*/}ok{endif}", "ok"),
            ("{digits(layer_z,0,3)}", "1.200"),
            ("{interpolate_table(5, (0,0), (10,100))}", "50"),
            ("{if layer_num > 9 then 1 else 2 endif}", "2"),
            ("{-1}{round(2.5)}{10 % 4}", "-132"),
            ("SET X=[1, 2] Y=[a b]", "SET X=[1, 2] Y=[a b]"),
        ] {
            assert_eq!(run(src).unwrap(), want, "{src}");
        }
        for bad in ["{nada}", "[nada]", "{if 1}a", "{endif}", "{1/0}", "{1 +}", "{abierta"] {
            assert!(run(bad).is_err(), "{bad}");
        }
        assert_eq!(names("[uno] {dos + 1}{if tres}x{endif}"), ["dos", "endif", "if", "tres", "uno"]);
    }
}
