//! Lector mínimo de fuentes TrueType: lo justo para sacar el contorno de un texto.

use crate::{
    slice::poly::{union, Poly},
    Result,
};
use glam::{DMat2, DVec2};

pub struct Font {
    data: Vec<u8>,
    base: usize,
    units: f64,
    long_loca: bool,
    metrics: usize,
    glyphs: usize,
}

impl Font {
    fn u8(&self, at: usize) -> Option<u8> {
        self.data.get(at).copied()
    }
    fn u16(&self, at: usize) -> Option<usize> {
        Some(u16::from_be_bytes(self.data.get(at..at + 2)?.try_into().ok()?) as usize)
    }
    fn i16(&self, at: usize) -> Option<f64> {
        Some(self.u16(at)? as u16 as i16 as f64)
    }
    fn u32(&self, at: usize) -> Option<usize> {
        Some(u32::from_be_bytes(self.data.get(at..at + 4)?.try_into().ok()?) as usize)
    }

    /// Posición y longitud de una tabla.
    fn table(&self, tag: &[u8; 4]) -> Option<(usize, usize)> {
        (0..self.u16(self.base + 4)?).map(|i| self.base + 12 + i * 16).find(|&r| self.data.get(r..r + 4) == Some(tag)).and_then(|r| Some((self.u32(r + 8)?, self.u32(r + 12)?)))
    }

    pub fn parse(data: Vec<u8>) -> Result<Font> {
        let mut f = Font { data, base: 0, units: 0.0, long_loca: false, metrics: 0, glyphs: 0 };
        if f.data.starts_with(b"ttcf") {
            f.base = f.u32(12).unwrap_or(0);
        }
        let load = |f: &Font| {
            f.table(b"glyf")?;
            f.table(b"loca")?;
            let head = f.table(b"head")?.0;
            Some((f.u16(head + 18)? as f64, f.u16(head + 50)? != 0, f.u16(f.table(b"hhea")?.0 + 34)?, f.u16(f.table(b"maxp")?.0 + 4)?))
        };
        let (units, long, metrics, glyphs) = load(&f).filter(|l| l.0 > 0.0 && l.2 > 0).ok_or("Esa fuente no se puede usar: solo se admiten fuentes TrueType con contornos.")?;
        (f.units, f.long_loca, f.metrics, f.glyphs) = (units, long, metrics, glyphs);
        Ok(f)
    }

    /// Nombre completo de la fuente («Arial Negrita»).
    pub fn name(&self) -> Option<String> {
        let t = self.table(b"name")?.0;
        let strings = t + self.u16(t + 4)?;
        let read = |r: usize| -> Option<String> {
            let (len, at) = (self.u16(r + 8)?, strings + self.u16(r + 10)?);
            let b = self.data.get(at..at + len)?;
            Some(String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()))
        };
        (0..self.u16(t + 2)?).map(|i| t + 6 + i * 12).filter(|&r| self.u16(r) == Some(3) && self.u16(r + 6) == Some(4)).max_by_key(|&r| self.u16(r + 4) == Some(0x409)).and_then(read)
    }

    fn glyph(&self, c: char) -> Option<usize> {
        let t = self.table(b"cmap")?.0;
        let subs: Vec<usize> = (0..self.u16(t + 2)?).filter_map(|i| Some(t + self.u32(t + 8 + i * 8)?)).collect();
        let c = c as usize;
        for at in subs {
            let g = match self.u16(at)? {
                12 => (0..self.u32(at + 12)?).map(|i| at + 16 + i * 12).find_map(|g| {
                    let (a, b) = (self.u32(g)?, self.u32(g + 4)?);
                    (a..=b).contains(&c).then_some(self.u32(g + 8)? + c - a)
                }),
                4 if c < 0x10000 => {
                    let n = self.u16(at + 6)?;
                    (0..n / 2).find(|i| self.u16(at + 14 + i * 2).is_some_and(|e| e >= c)).and_then(|i| {
                        let start = self.u16(at + 16 + n + i * 2)?;
                        let delta = self.u16(at + 16 + 2 * n + i * 2)?;
                        let slot = at + 16 + 3 * n + i * 2;
                        let off = self.u16(slot)?;
                        if c < start {
                            return None;
                        }
                        let g = if off == 0 { c } else { self.u16(slot + off + (c - start) * 2).filter(|&g| g != 0)? };
                        Some((g + delta) & 0xFFFF)
                    })
                }
                _ => None,
            };
            if g.is_some_and(|g| g != 0) {
                return g;
            }
        }
        None
    }

    fn advance(&self, g: usize) -> f64 {
        self.table(b"hmtx").and_then(|t| self.u16(t.0 + g.min(self.metrics - 1) * 4)).unwrap_or(0) as f64
    }

    fn outline(&self, g: usize, m: DMat2, d: DVec2, depth: usize, out: &mut Vec<Poly>) -> Option<()> {
        if g >= self.glyphs || depth > 6 {
            return None;
        }
        let loca = self.table(b"loca")?.0;
        let off = |i: usize| if self.long_loca { self.u32(loca + i * 4) } else { self.u16(loca + i * 2).map(|v| v * 2) };
        let (a, b) = (off(g)?, off(g + 1)?);
        if a == b {
            return Some(());
        }
        let at = self.table(b"glyf")?.0 + a;
        let count = self.i16(at)?;
        let mut p = at + 10;
        if count < 0.0 {
            loop {
                let (flags, sub) = (self.u16(p)?, self.u16(p + 2)?);
                p += 4;
                let mv = if flags & 1 != 0 {
                    p += 4;
                    DVec2::new(self.i16(p - 4)?, self.i16(p - 2)?)
                } else {
                    p += 2;
                    DVec2::new(self.u8(p - 2)? as i8 as f64, self.u8(p - 1)? as i8 as f64)
                };
                let f = |q: usize| self.i16(q).map(|v| v / 16384.0);
                let s = if flags & 8 != 0 {
                    p += 2;
                    DMat2::from_diagonal(DVec2::splat(f(p - 2)?))
                } else if flags & 0x40 != 0 {
                    p += 4;
                    DMat2::from_diagonal(DVec2::new(f(p - 4)?, f(p - 2)?))
                } else if flags & 0x80 != 0 {
                    p += 8;
                    DMat2::from_cols(DVec2::new(f(p - 8)?, f(p - 6)?), DVec2::new(f(p - 4)?, f(p - 2)?))
                } else {
                    DMat2::IDENTITY
                };
                // Los desplazamientos por puntos coincidentes casi no se usan: se tratan como cero.
                let mv = if flags & 2 != 0 { mv } else { DVec2::ZERO };
                self.outline(sub, m * s, d + m * mv, depth + 1, out);
                if flags & 0x20 == 0 {
                    return Some(());
                }
            }
        }
        let ends: Vec<usize> = (0..count as usize).map(|i| self.u16(p + i * 2)).collect::<Option<_>>()?;
        p += count as usize * 2;
        p += 2 + self.u16(p)?;
        let n = ends.last()? + 1;
        let mut flags = Vec::with_capacity(n);
        while flags.len() < n {
            let f = self.u8(p)?;
            p += 1;
            flags.push(f);
            if f & 8 != 0 {
                flags.extend(std::iter::repeat_n(f, self.u8(p)? as usize));
                p += 1;
            }
        }
        let mut axis = |short: u8, same: u8| -> Option<Vec<f64>> {
            let mut v = 0.0;
            flags[..n].iter().map(|f| {
                if f & short != 0 {
                    v += self.u8(p)? as f64 * if f & same != 0 { 1.0 } else { -1.0 };
                    p += 1;
                } else if f & same == 0 {
                    v += self.i16(p)?;
                    p += 2;
                }
                Some(v)
            }).collect()
        };
        let (xs, ys) = (axis(2, 16)?, axis(4, 32)?);
        let mut from = 0;
        for end in ends {
            let pts: Vec<(DVec2, bool)> = (from..=end).map(|i| (d + m * DVec2::new(xs[i], ys[i]), flags[i] & 1 != 0)).collect();
            from = end + 1;
            if pts.len() >= 3 {
                out.push(contour(&pts, self.units));
            }
        }
        Some(())
    }

    /// Contorno de un texto de una o varias líneas centradas, con las mayúsculas a `size` mm.
    pub fn text(&self, text: &str, size: f64, spacing: f64) -> Result<Vec<Poly>> {
        let mut cap = Vec::new();
        self.glyph('H').and_then(|g| self.outline(g, DMat2::IDENTITY, DVec2::ZERO, 0, &mut cap));
        let top = cap.iter().flatten().map(|p| p.y).fold(0.0, f64::max);
        let k = size / if top > 0.0 { top } else { self.units * 0.7 };
        let mut out = Vec::new();
        let mut missing = String::new();
        for (row, line) in text.lines().enumerate() {
            let mut x = 0.0;
            let mut polys = Vec::new();
            for c in line.chars() {
                let Some(g) = self.glyph(c) else {
                    if !c.is_whitespace() && !missing.contains(c) {
                        missing.push(c);
                    }
                    x += self.units * 0.3;
                    continue;
                };
                self.outline(g, DMat2::IDENTITY, DVec2::new(x, 0.0), 0, &mut polys);
                x += self.advance(g) + spacing / k;
            }
            let shift = DVec2::new(-(x - spacing / k) / 2.0, row as f64 * -self.units * 1.2);
            polys.iter_mut().flatten().for_each(|p| *p = (*p + shift) * k);
            // TrueType recorre los exteriores en sentido horario.
            polys.iter_mut().for_each(|p| p.reverse());
            out.extend(polys);
        }
        if !missing.is_empty() {
            return Err(format!("La fuente no tiene estos caracteres: {missing}"));
        }
        let out = union(&out);
        if out.is_empty() { Err("Escribe algún texto.".into()) } else { Ok(out) }
    }
}

/// Curvas cuadráticas de TrueType a segmentos.
fn contour(pts: &[(DVec2, bool)], units: f64) -> Poly {
    // Entre dos puntos de control seguidos hay uno implícito en medio.
    let mut full: Vec<(DVec2, bool)> = Vec::new();
    for (i, &(p, on)) in pts.iter().enumerate() {
        let (q, was) = pts[(i + pts.len() - 1) % pts.len()];
        if !on && !was {
            full.push(((p + q) / 2.0, true));
        }
        full.push((p, on));
    }
    let start = full.iter().position(|p| p.1).unwrap_or(0);
    full.rotate_left(start);
    let mut out = Vec::new();
    for i in 0..full.len() {
        let (p, on) = full[i];
        if on {
            out.push(p);
            continue;
        }
        let (a, b) = (full[i - 1].0, full[(i + 1) % full.len()].0);
        let n = (((a - p * 2.0 + b).length() / (units * 0.004)).sqrt().ceil() as usize).clamp(1, 16);
        for k in 1..n {
            let t = k as f64 / n as f64;
            out.push(a * (1.0 - t) * (1.0 - t) + p * 2.0 * t * (1.0 - t) + b * t * t);
        }
    }
    out
}
