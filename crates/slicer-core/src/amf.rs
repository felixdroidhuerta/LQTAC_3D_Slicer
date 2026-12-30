//! Lectura de AMF, en XML o comprimido en ZIP. Un cuerpo por volumen y material.

use crate::{
    mesh::Mesh,
    project::{Object, Part, Scene},
    threemf::attrs,
    Result,
};
use glam::{DMat4, DVec3};
use quick_xml::{events::Event, Reader};
use std::{
    collections::HashMap,
    io::{Cursor, Read},
};

const MAX: u64 = 2 << 30;

#[derive(Default)]
struct Raw {
    id: String,
    name: String,
    verts: Vec<DVec3>,
    /// Material y triángulos.
    volumes: Vec<(String, Vec<[u32; 3]>)>,
}

pub fn read(data: &[u8], stem: &str) -> Result<(Scene, Vec<String>)> {
    if data.starts_with(b"PK") {
        let mut zip = zip::ZipArchive::new(Cursor::new(data)).map_err(|_| "El AMF está dañado.")?;
        let f = zip.by_index(0).map_err(|_| "El AMF está dañado.")?;
        let mut out = Vec::new();
        f.take(MAX + 1).read_to_end(&mut out).map_err(|_| "El AMF está dañado.")?;
        if out.len() as u64 > MAX {
            return Err("El AMF ocupa más de 2 GB descomprimido y no se abrirá.".into());
        }
        return parse(&out, stem);
    }
    parse(data, stem)
}

fn parse(xml: &[u8], stem: &str) -> Result<(Scene, Vec<String>)> {
    let bad = |e: &dyn std::fmt::Display| format!("El AMF está dañado: {e}");
    let mut rd = Reader::from_reader(xml);
    let mut buf = Vec::new();
    let (mut path, mut text): (Vec<String>, String) = (vec![], String::new());
    let (mut objects, mut materials): (Vec<Raw>, Vec<String>) = (vec![], vec![]);
    // Copias colocadas: objeto, desplazamiento y giros.
    let mut placed: Vec<(String, [f64; 6])> = Vec::new();
    let (mut scale, mut amf, mut point, mut tri) = (1.0, false, [0.0; 3], [0u32; 3]);
    let mut kind = String::new();
    loop {
        buf.clear();
        let ev = rd.read_event_into(&mut buf).map_err(|e| bad(&e))?;
        let empty = matches!(ev, Event::Empty(_));
        match &ev {
            Event::Start(e) | Event::Empty(e) => {
                let tag = e.local_name().as_ref().to_string();
                let a = attrs(e);
                let get = |k: &str| a.get(k).cloned().unwrap_or_default();
                text.clear();
                match tag.as_str() {
                    "amf" => {
                        amf = true;
                        scale = match get("unit").as_str() { "inch" => 25.4, "foot" | "feet" => 304.8, "meter" => 1000.0, "micron" => 0.001, _ => 1.0 };
                    }
                    "object" => objects.push(Raw { id: get("id"), ..Default::default() }),
                    "volume" => if let Some(o) = objects.last_mut() { o.volumes.push((get("materialid"), vec![])) },
                    "material" => materials.push(get("id")),
                    "instance" => placed.push((get("objectid"), [0.0; 6])),
                    "metadata" => kind = get("type"),
                    _ => {}
                }
                if !empty {
                    path.push(tag);
                }
            }
            Event::Text(t) => text += t.as_ref(),
            Event::GeneralRef(r) => text += match r.as_ref() { "amp" => "&", "lt" => "<", "gt" => ">", "quot" => "\"", "apos" => "'", _ => "" },
            Event::End(_) => {
                let tag = path.pop().unwrap_or_default();
                let parent = path.last().map_or("", String::as_str);
                let num = || text.trim().parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(|| bad(&"número ilegible"));
                let axis = |t: &str| ["x", "y", "z"].iter().position(|a| *a == t);
                match (parent, tag.as_str()) {
                    ("coordinates", "x" | "y" | "z") => point[axis(&tag).unwrap_or(0)] = num()? * scale,
                    (_, "vertex") => if let Some(o) = objects.last_mut() { o.verts.push(DVec3::from_array(point)) },
                    ("triangle", "v1" | "v2" | "v3") => tri[(tag.as_bytes()[1] - b'1') as usize] = text.trim().parse().map_err(|_| bad(&"triángulo ilegible"))?,
                    (_, "triangle") => if let Some(v) = objects.last_mut().and_then(|o| o.volumes.last_mut()) { v.1.push(tri) },
                    ("object", "metadata") if kind == "name" => if let Some(o) = objects.last_mut() { o.name = text.trim().into() },
                    ("instance", t) => {
                        let i = ["deltax", "deltay", "deltaz", "rx", "ry", "rz"].iter().position(|k| *k == t);
                        if let (Some(i), Some(p)) = (i, placed.last_mut()) {
                            p.1[i] = num()? * if i < 3 { scale } else { 1.0 };
                        }
                    }
                    _ => {}
                }
                text.clear();
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !amf {
        return Err("El archivo no es un AMF válido.".into());
    }
    let mut made: HashMap<String, Object> = HashMap::new();
    let mut order = Vec::new();
    for (i, r) in objects.iter().enumerate() {
        let name = if r.name.is_empty() { format!("{stem}{}", if objects.len() > 1 { format!(" {}", i + 1) } else { String::new() }) } else { r.name.clone() };
        let mut parts = Vec::new();
        for (k, (material, tris)) in r.volumes.iter().enumerate() {
            if tris.iter().flatten().any(|v| *v as usize >= r.verts.len()) {
                return Err(bad(&"un triángulo usa un vértice que no existe"));
            }
            let mut m = Mesh::new(r.verts.clone(), tris.clone());
            m.weld(0.0);
            m.drop_unused();
            if !m.is_empty() {
                let filament = materials.iter().position(|x| x == material).map_or(1, |i| (i + 1).min(18) as u8);
                parts.push(Part::new(&if r.volumes.len() > 1 { format!("{name} {}", k + 1) } else { name.clone() }, m, filament));
            }
        }
        if !parts.is_empty() {
            order.push(r.id.clone());
            made.insert(r.id.clone(), Object::new(&name, parts));
        }
    }
    let mut scene = Scene::default();
    if placed.is_empty() {
        scene.objects = order.iter().filter_map(|id| made.remove(id)).collect();
    } else {
        for (id, p) in &placed {
            if let Some(o) = made.get(id) {
                let mut o = o.instance();
                let [rx, ry, rz] = [p[3], p[4], p[5]].map(f64::to_radians);
                o.matrix = DMat4::from_translation(DVec3::new(p[0], p[1], p[2])) * DMat4::from_rotation_z(rz) * DMat4::from_rotation_y(ry) * DMat4::from_rotation_x(rx);
                scene.objects.push(o);
            }
        }
    }
    Ok((scene, vec![]))
}
