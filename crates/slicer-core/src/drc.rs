//! Lectura de mallas Draco (.drc) versión 2.2, la habitual en piezas de ejemplo de otros laminadores.
//! Solo interesa la posición: colores, normales y texturas se saltan.

use crate::{mesh::Mesh, Result};
use glam::DVec3;

const NONE: usize = usize::MAX;

fn bad<T>(_: T) -> String {
    "El archivo DRC está dañado.".into()
}

struct Reader<'a> {
    d: &'a [u8],
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (a, b) = self.d.split_at_checked(n).ok_or_else(|| bad(()))?;
        self.d = b;
        Ok(a)
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().map_err(bad)?))
    }

    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.i32()? as u32))
    }

    fn varint(&mut self) -> Result<usize> {
        let mut v = 0u64;
        for i in 0..5 {
            let b = self.u8()?;
            v |= ((b & 127) as u64) << (7 * i);
            if b < 128 {
                return Ok(v as usize);
            }
        }
        Err(bad(()))
    }

    fn block(&mut self) -> Result<&'a [u8]> {
        let n = self.varint()?;
        self.take(n)
    }
}

/// Bits sueltos, empezando por el menos significativo.
struct Bits<'a> {
    d: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn get(&mut self, n: u32) -> Result<u32> {
        let mut v = 0;
        for i in 0..n {
            v |= ((*self.d.get(self.at / 8).ok_or_else(|| bad(()))? >> (self.at % 8) & 1) as u32) << i;
            self.at += 1;
        }
        Ok(v)
    }
}

/// Decodificador rANS: los datos se leen desde el final.
struct Ans<'a> {
    d: &'a [u8],
    state: u32,
    base: u32,
}

impl<'a> Ans<'a> {
    fn new(d: &'a [u8], base: u32) -> Result<Self> {
        let n = (d.last().ok_or_else(|| bad(()))? >> 6) as usize + 1;
        let at = d.len().checked_sub(n).ok_or_else(|| bad(()))?;
        let mut b = [0; 4];
        b[..n].copy_from_slice(&d[at..]);
        b[n - 1] &= 63;
        Ok(Ans { d: &d[..at], state: u32::from_le_bytes(b).wrapping_add(base), base })
    }

    fn fill(&mut self) {
        while self.state < self.base {
            let Some((b, rest)) = self.d.split_last() else { return };
            self.state = self.state << 8 | *b as u32;
            self.d = rest;
        }
    }

    /// Un bit, dada la probabilidad del cero sobre 256.
    fn bit(&mut self, zero: u8) -> bool {
        let p = 256 - zero as u32;
        self.fill();
        let (q, r) = (self.state / 256, self.state % 256);
        let one = r < p;
        self.state = if one { q * p + r } else { self.state - q * p - p };
        one
    }
}

/// Símbolos con su tabla de probabilidades.
struct Symbols<'a> {
    ans: Ans<'a>,
    bits: u32,
    /// Probabilidad y acumulada de cada símbolo.
    probs: Vec<(u32, u32)>,
    lut: Vec<u32>,
}

impl<'a> Symbols<'a> {
    fn new(r: &mut Reader<'a>, unique_bits: u32) -> Result<Self> {
        let bits = (3 * unique_bits / 2).clamp(12, 20);
        let n = r.varint()?;
        if n / 64 > r.d.len() {
            return Err(bad(()));
        }
        let mut probs = Vec::with_capacity(n);
        let mut lut = Vec::with_capacity(1 << bits);
        while probs.len() < n {
            let b = r.u8()? as u32;
            if b & 3 == 3 {
                probs.extend((0..=b >> 2).map(|_| (0, lut.len() as u32)));
                continue;
            }
            let mut p = b >> 2;
            for i in 0..b & 3 {
                p |= (r.u8()? as u32) << (8 * (i + 1) - 2);
            }
            if lut.len() + p as usize > 1 << bits {
                return Err(bad(()));
            }
            let id = probs.len() as u32;
            probs.push((p, lut.len() as u32));
            lut.resize(lut.len() + p as usize, id);
        }
        if probs.len() != n || lut.len() != 1 << bits {
            return Err(bad(()));
        }
        Ok(Symbols { ans: Ans::new(r.block()?, 4 << bits)?, bits, probs, lut })
    }

    fn next(&mut self) -> u32 {
        self.ans.fill();
        let (q, r) = (self.ans.state >> self.bits, self.ans.state & ((1 << self.bits) - 1));
        let s = self.lut[r as usize];
        let (p, c) = self.probs[s as usize];
        self.ans.state = q * p + r - c;
        s
    }
}

fn symbols(r: &mut Reader, n: usize, comps: usize) -> Result<Vec<u32>> {
    if n == 0 {
        return Ok(vec![]);
    }
    // Un archivo dañado puede pedir cualquier cantidad.
    if n > 300_000_000 {
        return Err(bad(()));
    }
    match r.u8()? {
        0 => {
            let mut tags = Symbols::new(r, 5)?;
            let mut bits = Bits { d: r.d, at: 0 };
            let mut out = Vec::new();
            for _ in 0..n / comps {
                let len = tags.next();
                if len > 32 {
                    return Err(bad(()));
                }
                for _ in 0..comps {
                    out.push(bits.get(len)?);
                }
            }
            r.take(bits.at.div_ceil(8))?;
            Ok(out)
        }
        1 => {
            let unique = r.u8()? as u32;
            if !(1..=18).contains(&unique) {
                return Err(bad(()));
            }
            let mut s = Symbols::new(r, unique)?;
            Ok((0..n).map(|_| s.next()).collect())
        }
        _ => Err(bad(())),
    }
}

/// Esquinas de los triángulos: `3·cara + 0..3`.
#[derive(Default)]
struct Corners {
    vert: Vec<usize>,
    opp: Vec<usize>,
    /// Esquina más a la izquierda de cada vértice.
    left: Vec<usize>,
}

fn next(c: usize) -> usize {
    if c == NONE { NONE } else if c % 3 == 2 { c - 2 } else { c + 1 }
}

fn prev(c: usize) -> usize {
    if c == NONE { NONE } else if c % 3 == 0 { c + 2 } else { c - 1 }
}

impl Corners {
    fn opposite(&self, c: usize) -> usize {
        if c == NONE { NONE } else { self.opp[c] }
    }

    fn swing_left(&self, c: usize) -> usize {
        next(self.opposite(next(c)))
    }

    fn swing_right(&self, c: usize) -> usize {
        prev(self.opposite(prev(c)))
    }

    fn join(&mut self, a: usize, b: usize) -> Result<()> {
        if self.opp[a] != NONE || self.opp[b] != NONE || a == b {
            return Err(bad(()));
        }
        (self.opp[a], self.opp[b]) = (b, a);
        Ok(())
    }

    fn vertex(&self, c: usize) -> Result<usize> {
        self.vert.get(c).copied().filter(|v| *v != NONE).ok_or_else(|| bad(()))
    }

    fn new_vertex(&mut self, c: usize) {
        self.vert[c] = self.left.len();
        self.left.push(c);
    }
}

enum Traversal<'a> {
    Standard(Bits<'a>),
    Valence { lists: Vec<Vec<u32>>, valence: Vec<i32>, context: Option<usize>, last: u32 },
}

const C: u32 = 0;
const S: u32 = 1;
const L: u32 = 3;
const R: u32 = 5;
const E: u32 = 7;

impl Traversal<'_> {
    fn symbol(&mut self) -> Result<u32> {
        match self {
            Traversal::Standard(b) => {
                Ok(if b.get(1)? == 0 { C } else { 1 | b.get(2)? << 1 })
            }
            Traversal::Valence { lists, context, last, .. } => {
                *last = match context {
                    Some(c) => *[C, S, L, R, E].get(lists[*c].pop().ok_or_else(|| bad(()))? as usize).ok_or_else(|| bad(()))?,
                    None => E,
                };
                Ok(*last)
            }
        }
    }

    fn reached(&mut self, t: &Corners, c: usize) {
        if let Traversal::Valence { valence, context, last, .. } = self {
            let add = match *last { C | S => [0, 1, 1], R => [1, 1, 2], L => [1, 2, 1], _ => [2, 2, 2] };
            for (k, n) in [c, next(c), prev(c)].into_iter().zip(add) {
                valence[t.vert[k]] += n;
            }
            *context = Some((valence[t.vert[next(c)]].clamp(2, 7) - 2) as usize);
        }
    }
}

/// Conectividad «edgebreaker»: reconstruye la malla triángulo a triángulo.
fn edgebreaker(r: &mut Reader) -> Result<Corners> {
    let kind = r.u8()?;
    let (nv, nf, data, ns, splits) = (r.varint()?, r.varint()?, r.u8()?, r.varint()?, r.varint()?);
    if nf > 100_000_000 || nv > 3 * nf || ns > nf || nf > ns + ns / 3 || splits > ns {
        return Err(bad(()));
    }
    // Uniones entre ramas: símbolo de origen, símbolo de destino y lado.
    let n = r.varint()?;
    if n > nf {
        return Err(bad(()));
    }
    let mut events = Vec::new();
    let mut last = 0;
    for _ in 0..n {
        last += r.varint()?;
        events.push((last, last.checked_sub(r.varint()?).ok_or_else(|| bad(()))?, false));
    }
    if n > 0 {
        let mut b = Bits { d: r.take(n.div_ceil(8))?, at: 0 };
        for e in &mut events {
            e.2 = b.get(1)? == 1;
        }
    }
    let mut t = match kind {
        0 => Some(Traversal::Standard(Bits { d: r.block()?, at: 0 })),
        2 => None,
        _ => return Err("Este DRC usa una compresión antigua que no se admite.".into()),
    };
    let zero = r.u8()?;
    let mut starts = Ans::new(r.block()?, 4096)?;
    for _ in 0..data {
        r.u8()?;
        r.block()?;
    }
    let max = nv + splits;
    let mut t = match t.take() {
        Some(t) => t,
        None => {
            let mut lists = Vec::new();
            for _ in 0..6 {
                let n = r.varint()?;
                if n > nf {
                    return Err(bad(()));
                }
                lists.push(symbols(r, n, 1)?);
            }
            Traversal::Valence { lists, valence: vec![0; max + 3], context: None, last: E }
        }
    };

    let mut m = Corners { vert: vec![NONE; nf * 3], opp: vec![NONE; nf * 3], left: Vec::with_capacity(max) };
    let mut stack: Vec<usize> = Vec::new();
    let mut pending = std::collections::HashMap::new();
    for id in 0..ns {
        let k = 3 * id;
        let s = t.symbol()?;
        let top = |st: &Vec<usize>| st.last().copied().ok_or_else(|| bad(()));
        match s {
            C => {
                let a = top(&stack)?;
                let x = m.vertex(next(a))?;
                let b = next(m.left[x]);
                if b == NONE {
                    return Err(bad(()));
                }
                m.join(a, k + 1)?;
                m.join(b, k + 2)?;
                let (va, vb) = (m.vertex(prev(a))?, m.vertex(next(b))?);
                (m.vert[k], m.vert[k + 1], m.vert[k + 2]) = (x, vb, va);
                m.left[va] = k + 2;
                *stack.last_mut().unwrap() = k;
            }
            R | L => {
                let a = top(&stack)?;
                let (o, l, r) = if s == R { (k + 2, k + 1, k) } else { (k + 1, k, k + 2) };
                m.join(o, a)?;
                m.new_vertex(o);
                let v = m.vertex(prev(a))?;
                m.vert[r] = v;
                m.left[v] = r;
                m.vert[l] = m.vertex(next(a))?;
                *stack.last_mut().unwrap() = k;
            }
            S => {
                let b = stack.pop().ok_or_else(|| bad(()))?;
                stack.extend(pending.remove(&id));
                let a = top(&stack)?;
                m.join(a, k + 2)?;
                m.join(b, k + 1)?;
                let (p, n) = (m.vertex(prev(a))?, m.vertex(next(b))?);
                m.vert[k] = p;
                m.vert[k + 1] = m.vertex(next(a))?;
                let v = m.vertex(prev(b))?;
                m.vert[k + 2] = v;
                m.left[v] = k + 2;
                if let Traversal::Valence { valence, .. } = &mut t {
                    valence[p] += valence[n];
                }
                m.left[p] = m.left[n];
                let first = next(b);
                let mut c = first;
                while c != NONE {
                    m.vert[c] = p;
                    c = m.swing_left(c);
                    if c == first {
                        return Err(bad(()));
                    }
                }
                m.left[n] = NONE;
                *stack.last_mut().unwrap() = k;
            }
            E => {
                (0..3).for_each(|i| m.new_vertex(k + i));
                stack.push(k);
            }
            _ => return Err(bad(())),
        }
        if m.left.len() > max {
            return Err(bad(()));
        }
        t.reached(&m, top(&stack)?);
        if matches!(s, R | L | E) {
            while let Some(e) = events.last().filter(|e| e.0 == ns - id - 1).copied() {
                events.pop();
                let a = top(&stack)?;
                pending.insert((ns - 1).checked_sub(e.1).ok_or_else(|| bad(()))?, if e.2 { next(a) } else { prev(a) });
            }
        }
    }
    // Triángulos que cierran cada trozo.
    let mut f = ns;
    while let Some(a) = stack.pop() {
        if !starts.bit(zero) {
            continue;
        }
        let k = 3 * f;
        if f >= nf {
            return Err(bad(()));
        }
        f += 1;
        let n = m.vertex(next(a))?;
        let b = next(m.left[n]);
        let x = m.vertex(next(b))?;
        let c = next(m.left[x]);
        let p = m.vertex(next(c))?;
        m.join(k, a)?;
        m.join(k + 1, b)?;
        m.join(k + 2, c)?;
        (m.vert[k], m.vert[k + 1], m.vert[k + 2]) = (x, p, n);
    }
    if f != nf { Err(bad(())) } else { Ok(m) }
}

/// Orden en que se guardaron los vértices: la esquina por la que se llegó a cada uno.
fn traverse(m: &Corners, degree: bool) -> Result<Vec<usize>> {
    let mut seen = vec![false; m.left.len()];
    let mut faces = vec![false; m.vert.len() / 3];
    let mut out = Vec::new();
    let mut degrees = vec![0u32; m.left.len()];
    for f in 0..faces.len() {
        if faces[f] {
            continue;
        }
        let start = 3 * f;
        let mut visit = |c: usize, seen: &mut Vec<bool>| -> Result<bool> {
            let v = m.vertex(c)?;
            Ok(if seen[v] { false } else { seen[v] = true; out.push(c); true })
        };
        visit(next(start), &mut seen)?;
        visit(prev(start), &mut seen)?;
        let done = |c: usize, faces: &[bool]| c == NONE || faces[c / 3];
        if degree {
            visit(start, &mut seen)?;
            let mut stacks = [vec![start], vec![], vec![]];
            let mut best = 0;
            while let Some(i) = (best..3).find(|i| !stacks[*i].is_empty()) {
                best = i;
                let mut c = stacks[i].pop().unwrap();
                if faces[c / 3] {
                    continue;
                }
                'walk: loop {
                    faces[c / 3] = true;
                    visit(c, &mut seen)?;
                    let (right, left) = (m.opposite(next(c)), m.opposite(prev(c)));
                    let (rd, ld) = (done(right, &faces), done(left, &faces));
                    for (n, d, follow) in [(left, ld, rd), (right, rd, true)] {
                        if d {
                            continue;
                        }
                        let v = m.vertex(n)?;
                        let p = if seen[v] { 0 } else { degrees[v] += 1; if degrees[v] > 1 { 1 } else { 2 } };
                        if follow && p <= best {
                            c = n;
                            continue 'walk;
                        }
                        stacks[p].push(n);
                        best = best.min(p);
                    }
                    break;
                }
            }
            continue;
        }
        let mut stack = vec![start];
        while let Some(&top) = stack.last() {
            let mut c = top;
            if done(c, &faces) {
                stack.pop();
                continue;
            }
            loop {
                faces[c / 3] = true;
                let v = m.vertex(c)?;
                let (right, left) = (m.opposite(next(c)), m.opposite(prev(c)));
                if visit(c, &mut seen)? && m.swing_left(m.left[v]) != NONE && right != NONE {
                    c = right;
                    continue;
                }
                match (done(right, &faces), done(left, &faces)) {
                    (true, true) => { stack.pop(); break; }
                    (true, false) => c = left,
                    (false, true) => c = right,
                    _ => { *stack.last_mut().unwrap() = left; stack.push(right); break; }
                }
            }
        }
    }
    Ok(out)
}

/// Deshace la predicción: cada valor se guardó como diferencia con el que se esperaba.
fn integers(r: &mut Reader, count: usize, comps: usize, mesh: Option<(&Corners, &[usize], &[usize])>) -> Result<Vec<i32>> {
    let method = r.u8()? as i8;
    if method != -2 && r.u8()? != 1 {
        return Err("Este DRC guarda las posiciones de una forma que no se admite.".into());
    }
    let n = count * comps;
    let raw: Vec<u32> = if r.u8()? > 0 {
        symbols(r, n, comps)?
    } else {
        let size = r.u8()? as usize;
        if size == 0 || size > 4 {
            return Err(bad(()));
        }
        r.take(n * size)?.chunks(size).map(|c| c.iter().rev().fold(0, |a, b| a << 8 | *b as u32)).collect()
    };
    let mut v: Vec<i32> = raw.iter().map(|x| if x & 1 == 1 { -((x >> 1) as i32) - 1 } else { (x >> 1) as i32 }).collect();
    if method == -2 {
        return Ok(v);
    }
    let mut creases: Vec<std::vec::IntoIter<bool>> = Vec::new();
    if method == 4 {
        for _ in 0..4 {
            let n = r.varint()?;
            if n > 300_000_000 {
                return Err(bad(()));
            }
            let mut flags = Vec::new();
            if n > 0 {
                let zero = r.u8()?;
                let mut a = Ans::new(r.block()?, 4096)?;
                flags = (0..n).map(|_| a.bit(zero)).collect();
            }
            creases.push(flags.into_iter());
        }
    }
    let (min, max) = (r.i32()?, r.i32()?);
    if min > max {
        return Err(bad(()));
    }
    let span = (max as i64 - min as i64 + 1) as i32;
    let fix = |guess: i32, corr: i32| {
        let x = guess.clamp(min, max).wrapping_add(corr);
        if x > max { x.wrapping_sub(span) } else if x < min { x.wrapping_add(span) } else { x }
    };
    let mesh = match method { 0 => None, 1 | 4 => Some(mesh.ok_or_else(|| bad(()))?), _ => return Err("Este DRC usa una predicción que no se admite.".into()) };
    let mut guess = vec![0i32; comps];
    for i in 0..count {
        // Por defecto se espera el valor anterior.
        (0..comps).for_each(|c| guess[c] = if i == 0 { 0 } else { v[(i - 1) * comps + c] });
        if let (Some((m, order, index)), true) = (mesh, i > 0) {
            // Paralelogramo con el triángulo vecino ya conocido.
            let parallelogram = |c: usize, v: &[i32]| -> Option<Vec<i32>> {
                let o = m.opposite(c);
                if o == NONE {
                    return None;
                }
                let [a, b, d] = [o, next(o), prev(o)].map(|x| index[m.vert[x]]);
                (a < i && b < i && d < i).then(|| (0..comps).map(|k| v[b * comps + k].wrapping_add(v[d * comps + k]).wrapping_sub(v[a * comps + k])).collect())
            };
            if method == 1 {
                if let Some(g) = parallelogram(order[i], &v) {
                    guess = g;
                }
            } else {
                let start = order[i];
                let mut found = Vec::new();
                let (mut c, mut left) = (start, true);
                while c != NONE {
                    found.extend(parallelogram(c, &v));
                    if found.len() == 4 {
                        break;
                    }
                    c = if left { m.swing_left(c) } else { m.swing_right(c) };
                    if c == start {
                        break;
                    }
                    if c == NONE && left {
                        left = false;
                        c = m.swing_right(start);
                    }
                }
                let mut used = 0;
                let mut sum = vec![0i32; comps];
                for g in &found {
                    if !creases[found.len() - 1].next().ok_or_else(|| bad(()))? {
                        used += 1;
                        sum.iter_mut().zip(g).for_each(|(s, g)| *s = s.wrapping_add(*g));
                    }
                }
                if used > 0 {
                    guess = sum.iter().map(|s| s / used).collect();
                }
            }
        }
        for c in 0..comps {
            v[i * comps + c] = fix(guess[c], v[i * comps + c]);
        }
    }
    Ok(v)
}

fn skip_metadata(r: &mut Reader, depth: u32) -> Result<()> {
    if depth > 16 {
        return Err(bad(()));
    }
    let name = |r: &mut Reader| { let n = r.u8()? as usize; r.take(n).map(|_| ()) };
    for _ in 0..r.varint()? {
        name(r)?;
        r.block()?;
    }
    for _ in 0..r.varint()? {
        name(r)?;
        skip_metadata(r, depth + 1)?;
    }
    Ok(())
}

pub fn read(data: &[u8]) -> Result<Mesh> {
    let mut r = Reader { d: data };
    if r.take(5).ok() != Some(b"DRACO") {
        return Err("El archivo no es un DRC válido.".into());
    }
    let (version, kind, method) = ((r.u8()?, r.u8()?), r.u8()?, r.u8()?);
    let flags = r.take(2)?;
    if version != (2, 2) {
        return Err(format!("El DRC es de una versión antigua ({}.{}) que no se admite.", version.0, version.1));
    }
    if kind != 1 {
        return Err("El DRC contiene una nube de puntos, no una malla.".into());
    }
    if flags[1] & 0x80 != 0 {
        for _ in 0..r.varint()? {
            r.varint()?;
            skip_metadata(&mut r, 0)?;
        }
        skip_metadata(&mut r, 0)?;
    }
    let mut points = 0;
    let mut corners = Corners::default();
    if method == 1 {
        corners = edgebreaker(&mut r)?;
    } else {
        let nf = r.varint()?;
        points = r.varint()?;
        if nf > r.d.len() * 64 || points > 3 * nf {
            return Err(bad(()));
        }
        corners.vert = if r.u8()? == 0 {
            let mut last = 0i64;
            symbols(&mut r, nf * 3, 1)?.into_iter().map(|s| { last += if s & 1 == 1 { -((s >> 1) as i64) } else { (s >> 1) as i64 }; last as usize }).collect()
        } else {
            (0..nf * 3).map(|_| match points {
                0..=255 => r.u8().map(usize::from),
                256..=65535 => r.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize),
                65536..=2097151 => r.varint(),
                _ => r.i32().map(|v| v as u32 as usize),
            }).collect::<Result<_>>()?
        };
    }
    // Primero la descripción de todos los grupos de atributos; después, sus valores.
    let groups = r.u8()?;
    let heads: Vec<(i8, u8, u8)> = (0..groups).map(|_| if method == 1 { Ok((r.u8()? as i8, r.u8()?, r.u8()?)) } else { Ok((-1, 0, 0)) }).collect::<Result<_>>()?;
    let mut lists = Vec::new();
    for _ in 0..groups {
        let n = r.varint()?;
        if n == 0 || n > r.d.len() {
            return Err(bad(()));
        }
        let mut l: Vec<[u8; 4]> = Vec::new();
        for _ in 0..n {
            let a = r.take(4)?;
            r.varint()?;
            l.push([a[0], a[1], a[2], 0]);
        }
        for a in &mut l {
            a[3] = r.u8()?;
        }
        lists.push(l);
    }
    // La posición va siempre en el primer grupo; el resto no hace falta.
    let (head, list) = heads.first().zip(lists.first()).ok_or("El DRC no contiene posiciones.")?;
    if head.0 >= 0 || !list.iter().any(|a| a[0] == 0 && a[2] == 3) {
        return Err("El DRC no guarda las posiciones en primer lugar, y no se admite.".into());
    }
    let mut index = vec![NONE; corners.left.len()];
    let order = if method == 1 { traverse(&corners, head.2 == 1)? } else { vec![] };
    order.iter().enumerate().for_each(|(i, c)| index[corners.vert[*c]] = i);
    let count = if method == 1 { order.len() } else { points };
    let mut values = Vec::new();
    for a in list {
        let comps = a[2] as usize;
        values.push(match a[3] {
            0 => {
                let size = match a[1] { 1 | 2 | 11 => 1, 3 | 4 => 2, 5 | 6 | 9 => 4, 7 | 8 | 10 => 8, _ => return Err(bad(())) };
                let b = r.take(count * comps * size)?;
                if a[0] == 0 && a[1] != 9 {
                    return Err("El DRC guarda las posiciones en un formato que no se admite.".into());
                }
                if a[0] == 0 { b.chunks(4).map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect() } else { vec![] }
            }
            1 | 2 => integers(&mut r, count, comps, (method == 1).then_some((&corners, &order[..], &index[..])))?,
            _ => return Err("El DRC mezcla posiciones y normales de una forma que no se admite.".into()),
        });
    }
    let mut verts = None;
    for (a, v) in list.iter().zip(&values) {
        let f: Vec<f64> = match a[3] {
            2 => {
                let min: Vec<f64> = (0..a[2]).map(|_| r.f32().map(f64::from)).collect::<Result<_>>()?;
                let (range, bits) = (r.f32()? as f64, r.u8()?);
                if !(1..=30).contains(&bits) {
                    return Err(bad(()));
                }
                let k = range / ((1u32 << bits) - 1) as f64;
                v.iter().enumerate().map(|(i, x)| (min[i % min.len()] + *x as f64 * k) as f32 as f64).collect()
            }
            1 => v.iter().map(|x| *x as f64).collect(),
            _ => v.iter().map(|x| f32::from_bits(*x as u32) as f64).collect(),
        };
        if a[0] == 0 && verts.is_none() {
            verts = Some(f.chunks(3).map(DVec3::from_slice).collect::<Vec<_>>());
        }
    }
    let verts = verts.unwrap_or_default();
    let mut tris = Vec::with_capacity(corners.vert.len() / 3);
    for t in corners.vert.chunks(3) {
        let t: Vec<usize> = t.iter().map(|v| if method == 1 { index.get(*v).copied().unwrap_or(NONE) } else { *v }).collect();
        if t.iter().any(|i| *i >= verts.len()) {
            return Err(bad(()));
        }
        tris.push([t[0] as u32, t[1] as u32, t[2] as u32]);
    }
    if verts.iter().any(|v| !v.is_finite()) {
        return Err(bad(()));
    }
    let mut m = Mesh::new(verts, tris);
    m.weld(0.0);
    if m.is_empty() { Err("El DRC no contiene triángulos utilizables.".into()) } else { Ok(m) }
}
