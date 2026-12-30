//! Proyecto: escena, historial de deshacer y propuestas pendientes de confirmar.
//!
//! Las mallas se comparten con `Arc`, así que guardar una escena por paso del historial es barato.

use crate::{
    amf,
    calib::{self, Test},
    color::{self, ColorAnalysis, PieceReport},
    joint::{self, Interface, JointReport, JointSpec},
    drc, extrude,
    heights::{self, Profile},
    inlay,
    mesh::{self, Bounds, Mesh, MeshReport},
    paint::{self, Channel, Tool},
    obj,
    ops::{self, BoolOp, CutSpec, Keep},
    profile::{Event, Overrides, Process, Scope, Settings},
    slice::{self, poly::Poly, Item, Sliced, Volume},
    step, stl, texture, threemf, Result,
};
use glam::{DMat4, DQuat, DVec3};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

fn new_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Nombre de la propuesta y del paso del historial.
const TEXTURE: &str = "Aplicar textura";

const COLORS: [&str; 8] = ["#23D9D4", "#FA7D70", "#FFAF42", "#A9BCC3", "#7C8CF8", "#7BD65A", "#E46BD0", "#F2F2EE"];

/// Qué hace un volumen dentro de su objeto.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PartKind {
    #[default]
    Solid,
    /// Se resta de las piezas del objeto.
    Negative,
    /// Cambia los ajustes de lo que queda dentro.
    Modifier,
    SupportEnforcer,
    SupportBlocker,
}

#[derive(Clone, Debug)]
pub struct Part {
    /// Cambia siempre que cambia la malla: sirve de clave de caché al visor.
    pub id: u64,
    pub name: String,
    pub mesh: Arc<Mesh>,
    /// Filamento, desde 1.
    pub filament: u8,
    /// Pintura por triángulo, en el formato de `paint.rs`.
    pub paint: Option<Arc<Vec<String>>>,
    /// Soporte, costura, piel rugosa y zona de textura, con el mismo formato.
    pub marks: [Option<Arc<Vec<String>>>; 4],
    pub kind: PartKind,
    /// Ajustes propios.
    pub process: Overrides,
}

impl Part {
    pub fn new(name: &str, mesh: Mesh, filament: u8) -> Self {
        Self { id: new_id(), name: name.into(), mesh: Arc::new(mesh), filament, paint: None, marks: Default::default(), kind: PartKind::Solid, process: Overrides::new() }
    }

    pub fn codes(&self, c: Channel) -> Option<&Arc<Vec<String>>> {
        if c == Channel::Color { self.paint.as_ref() } else { self.marks[c as usize - 1].as_ref() }
    }

    fn codes_mut(&mut self, c: Channel) -> &mut Option<Arc<Vec<String>>> {
        if c == Channel::Color { &mut self.paint } else { &mut self.marks[c as usize - 1] }
    }

    /// Tiene algo pintado, de cualquier tipo. La zona de textura no cuenta: es provisional.
    pub fn painted(&self) -> bool {
        Channel::ALL.iter().any(|c| self.codes(*c).is_some())
    }
}

#[derive(Clone, Debug)]
pub struct Object {
    pub id: u64,
    pub name: String,
    pub parts: Vec<Part>,
    /// Posición en la placa.
    pub matrix: DMat4,
    /// Posición en el modelo montado, si procede de una separación.
    pub assembly: Option<DMat4>,
    /// Cama en la que está. `matrix` es relativa a ella.
    pub plate: usize,
    /// Ajustes propios.
    pub process: Overrides,
    /// Altura de capa variable, desde la base de la pieza; vacío si es constante.
    pub heights: Profile,
}

impl Object {
    pub fn new(name: &str, parts: Vec<Part>) -> Self {
        Self { id: new_id(), name: name.into(), parts, matrix: DMat4::IDENTITY, assembly: None, plate: 0, process: Overrides::new(), heights: vec![] }
    }

    pub fn instance(&self) -> Self {
        Self { id: new_id(), ..self.clone() }
    }

    pub fn solids(&self) -> impl Iterator<Item = &Part> {
        self.parts.iter().filter(|p| p.kind == PartKind::Solid)
    }

    /// Modificadores, forzadores y negativos.
    pub fn helpers(&self) -> impl Iterator<Item = &Part> {
        self.parts.iter().filter(|p| p.kind != PartKind::Solid)
    }

    /// La pieza real: sólidos unidos menos los volúmenes negativos.
    pub fn local_mesh(&self) -> Result<Mesh> {
        let mut m = color::merge_parts(self.solids().map(|p| &*p.mesh))?;
        for p in self.parts.iter().filter(|p| p.kind == PartKind::Negative) {
            m = ops::boolean(&m, &p.mesh, BoolOp::Difference)?;
        }
        Ok(m)
    }

    /// Todos los sólidos en una malla, sin unir los que se solapen.
    pub fn combined(&self) -> Mesh {
        let mut out = Mesh::default();
        self.solids().for_each(|p| out.append(&p.mesh));
        out
    }

    /// Sustituye sólidos y negativos por una sola pieza; conserva modificadores y ajustes.
    fn set_solid(&mut self, m: Mesh) {
        let first = self.solids().next();
        let (f, process) = (first.map_or(1, |p| p.filament), first.map(|p| p.process.clone()).unwrap_or_default());
        self.parts.retain(|p| !matches!(p.kind, PartKind::Solid | PartKind::Negative));
        self.parts.insert(0, Part { process, ..Part::new(&self.name, m, f) });
    }

    /// Copias de los volúmenes auxiliares para un trozo de este objeto.
    pub fn helper_copies(&self) -> Vec<Part> {
        self.helpers().map(|p| Part { id: new_id(), ..p.clone() }).collect()
    }

    fn world_bounds(&self, m: &DMat4) -> Option<(DVec3, DVec3)> {
        let mut it = self.solids().flat_map(|p| &p.mesh.verts).map(|v| m.transform_point3(*v));
        let first = it.next()?;
        Some(it.fold((first, first), |(a, b), v| (a.min(v), b.max(v))))
    }

    fn check(&self) -> Result<()> {
        if self.solids().next().is_some() { Ok(()) } else { Err("El objeto necesita al menos una pieza sólida.".into()) }
    }

    fn mounted(&self) -> DMat4 {
        self.assembly.unwrap_or(self.matrix)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub objects: Vec<Object>,
    /// Color de cada filamento.
    pub palette: Vec<String>,
    /// Vacío equivale a una sola cama sin nombre ni ajustes.
    pub plates: Vec<Plate>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plate {
    pub name: String,
    pub process: Overrides,
    /// Pausas, cambios de bobina y órdenes por altura.
    pub events: Vec<Event>,
    pub test: Option<Test>,
}

/// Dónde se guardan unos ajustes propios.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Target {
    Plate { plate: usize },
    Object { id: u64 },
    Part { id: u64 },
}

/// Cara sobre la que se coloca un relieve, en coordenadas de la cama.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Face {
    pub id: u64,
    pub point: [f64; 3],
    pub normal: [f64; 3],
}

#[derive(Clone, Debug, Deserialize)]
pub struct Relief {
    /// Sin cara, el relieve es un objeto nuevo.
    pub face: Option<Face>,
    pub depth: f64,
    /// Cuánto se mete en la pieza, o cuánto sobresale si resta o modifica.
    pub embed: f64,
    /// Giro sobre la cara, en grados.
    pub turn: f64,
    pub kind: PartKind,
}

/// Resultado de cortar por un plano, sin cortar todavía.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CutPreview {
    pub area_mm2: f64,
    /// Contornos de la sección, en coordenadas de la cama.
    pub outline: Vec<Vec<[f64; 3]>>,
    /// Sitios donde caben conectores.
    pub spots: Vec<[f64; 3]>,
}

/// Máximo de camas de un proyecto.
pub const MAX_PLATES: usize = 36;

/// Origen de la cama `i` de `n` en el espacio común, en rejilla.
pub fn plate_origin(i: usize, n: usize, bed: [f64; 2]) -> DVec3 {
    let cols = (n.max(1) as f64).sqrt().ceil() as usize;
    DVec3::new((i % cols) as f64 * bed[0] * 1.2, (i / cols) as f64 * bed[1] * -1.2, 0.0)
}

impl Scene {
    pub fn plate_count(&self) -> usize {
        self.plates.len().max(1)
    }

    fn add_plate(&mut self, name: &str) -> Result<usize> {
        self.plates.resize(self.plate_count(), Plate::default());
        if self.plates.len() >= MAX_PLATES {
            return Err(format!("Un proyecto admite {MAX_PLATES} camas como máximo."));
        }
        self.plates.push(Plate { name: name.into(), ..Default::default() });
        Ok(self.plates.len() - 1)
    }

    fn check_plate(&self, i: usize) -> Result<()> {
        if i < self.plate_count() { Ok(()) } else { Err("Esa cama ya no existe.".into()) }
    }

    pub fn fill_palette(&mut self, n: usize) {
        while self.palette.len() < n {
            self.palette.push(COLORS[self.palette.len() % COLORS.len()].into());
        }
    }

    fn index(&self, id: u64) -> Result<usize> {
        self.objects.iter().position(|o| o.id == id).ok_or_else(|| "Ese objeto ya no existe.".into())
    }

    pub fn object(&self, id: u64) -> Result<&Object> {
        Ok(&self.objects[self.index(id)?])
    }

    /// Una parte y la posición de su objeto.
    fn part_mut(&mut self, id: u64) -> Result<(usize, &mut Part)> {
        self.objects.iter_mut().enumerate().find_map(|(i, o)| o.parts.iter_mut().find(|p| p.id == id).map(|p| (i, p))).ok_or_else(|| "Esa parte ya no existe.".into())
    }

    /// Reparte los objetos de una cama en filas centradas. Lo que no cabe pasa a camas nuevas.
    fn arrange(&mut self, plate: usize, s: &Settings) -> Result<()> {
        let (bx, by) = (s.printer.bed_x, s.printer.bed_y);
        let gap = 6.0 + 2.0 * s.process.brim_width;
        let margin = 2.0 * (4.0 + s.process.brim_width);
        let mut boxes: Vec<(usize, DVec3, DVec3)> = self
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| o.plate == plate)
            .filter_map(|(i, o)| o.world_bounds(&o.matrix).map(|(a, b)| (i, a, b)))
            .collect();
        if let Some((i, ..)) = boxes.iter().find(|(_, a, b)| b.x - a.x > bx || b.y - a.y > by) {
            return Err(format!("«{}» es más grande que la cama. Escálalo, gíralo o usa una impresora mayor.", self.objects[*i].name));
        }
        boxes.sort_by(|a, b| (b.2.y - b.1.y).total_cmp(&(a.2.y - a.1.y)));
        // Se calcula todo antes de tocar la escena: un fallo no la deja a medias.
        let mut moves = Vec::new();
        let mut pages = 0;
        while !boxes.is_empty() {
            let (mut x, mut y, mut row, mut width) = (0.0, 0.0, 0.0f64, 0.0f64);
            let (mut at, mut rest) = (Vec::new(), Vec::new());
            for (i, lo, hi) in boxes {
                let size = hi - lo;
                let wraps = x > 0.0 && x + size.x > bx - margin;
                let (nx, ny) = if wraps { (0.0, y + row + gap) } else { (x, y) };
                if ny > 0.0 && ny + size.y > by - margin {
                    rest.push((i, lo, hi));
                    continue;
                }
                if wraps {
                    row = 0.0;
                }
                (x, y) = (nx, ny);
                at.push((i, DVec3::new(x, y, 0.0) - lo));
                width = width.max(x + size.x);
                x += size.x + gap;
                row = row.max(size.y);
            }
            let origin = DVec3::new((bx - width) / 2.0, (by - y - row) / 2.0, 0.0);
            moves.extend(at.into_iter().map(|(i, d)| (i, d + origin, pages)));
            boxes = rest;
            pages += 1;
        }
        if self.plate_count() + pages > MAX_PLATES + 1 {
            return Err(format!("No cabe todo ni usando {MAX_PLATES} camas."));
        }
        let mut target = vec![plate];
        for _ in 1..pages {
            target.push(self.add_plate("")?);
        }
        for (i, d, page) in moves {
            let o = &mut self.objects[i];
            o.matrix = DMat4::from_translation(d) * o.matrix;
            o.plate = target[page];
        }
        Ok(())
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartView {
    pub id: u64,
    pub name: String,
    pub filament: u8,
    pub report: MeshReport,
    pub kind: PartKind,
    pub process: Overrides,
    /// Versión de la pintura de cada canal; 0 si no hay. Cambia con cada trazo.
    pub paint: [u64; 5],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectView {
    pub id: u64,
    pub name: String,
    pub matrix: [f64; 16],
    pub assembly: Option<[f64; 16]>,
    pub plate: usize,
    pub bounds: Option<Bounds>,
    pub analysis: ColorAnalysis,
    pub parts: Vec<PartView>,
    pub process: Overrides,
    pub heights: Profile,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    pub objects: Vec<ObjectView>,
    pub palette: Vec<String>,
    pub plates: Vec<String>,
    pub plate_process: Vec<Overrides>,
    pub plate_events: Vec<Vec<Event>>,
    /// Nombre de la prueba de calibración de cada cama.
    pub plate_test: Vec<Option<String>>,
    /// Camas cuya prueba no necesita piezas.
    pub plate_drawn: Vec<bool>,
    pub active: usize,
    pub undo: Option<String>,
    pub redo: Option<String>,
    /// Hay una propuesta a la espera de confirmar o cancelar; `objects` la muestra.
    pub pending: Option<String>,
    pub dirty: bool,
}

#[derive(Default)]
pub struct Project {
    scene: Scene,
    /// Cama en uso: recibe lo que se añade y es la que se lamina. No entra en el historial.
    active: usize,
    undo: Vec<(String, Scene)>,
    redo: Vec<(String, Scene)>,
    pending: Option<(String, Scene)>,
    dirty: bool,
    /// Trazo en curso: sus pasos comparten una entrada del historial.
    stroke: u64,
    /// Vecinos de cada triángulo de la última malla pintada, por id de parte.
    near: Option<(u64, Arc<Vec<[u32; 3]>>)>,
    /// Diagnósticos ya calculados, por id de parte.
    reports: std::collections::HashMap<u64, MeshReport>,
}

impl Project {
    pub fn scene(&self) -> &Scene {
        self.pending.as_ref().map_or(&self.scene, |(_, s)| s)
    }

    /// Hace el cambio sobre una copia: si falla, la escena queda como estaba.
    fn edit<T>(&mut self, label: &str, f: impl FnOnce(&mut Scene) -> Result<T>) -> Result<T> {
        if self.pending.is_some() {
            return Err("Hay una vista previa pendiente: confírmala o cancélala antes.".into());
        }
        let mut next = self.scene.clone();
        let out = f(&mut next)?;
        // Una zona de textura marcada sobre otra malla ya no vale.
        for p in next.objects.iter_mut().flat_map(|o| &mut o.parts) {
            if p.codes(Channel::Texture).is_some_and(|c| c.len() != p.mesh.tris.len()) {
                *p.codes_mut(Channel::Texture) = None;
            }
        }
        self.push(label.into(), next);
        Ok(out)
    }

    fn push(&mut self, label: String, next: Scene) {
        self.stroke = 0;
        self.undo.push((label, std::mem::replace(&mut self.scene, next)));
        if self.undo.len() > 60 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }

    fn propose(&mut self, label: &str, next: Scene) {
        self.pending = Some((label.into(), next));
    }

    /// Confirma la propuesta y reparte las piezas en la placa, todo en un solo paso del
    /// historial. Devuelve `false` si no caben: entonces se quedan en su posición montada.
    pub fn commit(&mut self, s: &Settings) -> Result<bool> {
        let (label, mut next) = self.pending.take().ok_or("No hay ninguna vista previa que confirmar.")?;
        // Solo se recolocan las camas con piezas nuevas o modificadas.
        let old: std::collections::HashSet<u64> = self.scene.objects.iter().flat_map(|o| &o.parts).map(|p| p.id).collect();
        let mut plates: Vec<usize> = next.objects.iter().filter(|o| o.parts.iter().any(|p| !old.contains(&p.id))).map(|o| o.plate).collect();
        plates.sort_unstable();
        plates.dedup();
        let mut fits = true;
        // Una textura no cambia la pieza de sitio.
        for p in plates.into_iter().filter(|_| label != TEXTURE) {
            fits &= next.arrange(p, s).is_ok();
        }
        self.push(label, next);
        Ok(fits)
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    pub fn undo(&mut self) -> Result<()> {
        self.pending = None;
        self.stroke = 0;
        let (label, prev) = self.undo.pop().ok_or("No hay nada que deshacer.")?;
        self.redo.push((label, std::mem::replace(&mut self.scene, prev)));
        self.dirty = true;
        Ok(())
    }

    pub fn redo(&mut self) -> Result<()> {
        self.pending = None;
        self.stroke = 0;
        let (label, next) = self.redo.pop().ok_or("No hay nada que rehacer.")?;
        self.undo.push((label, std::mem::replace(&mut self.scene, next)));
        self.dirty = true;
        Ok(())
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    pub fn view(&mut self) -> ProjectView {
        let scene = self.scene().clone();
        self.active = self.active.min(scene.plate_count() - 1);
        let objects = scene
            .objects
            .iter()
            .map(|o| ObjectView {
                id: o.id,
                name: o.name.clone(),
                plate: o.plate,
                matrix: o.matrix.to_cols_array(),
                assembly: o.assembly.map(|m| m.to_cols_array()),
                bounds: o.world_bounds(&o.matrix).map(|(a, b)| Bounds { min: a.into(), max: b.into() }),
                analysis: color::analyze(o),
                process: o.process.clone(),
                heights: o.heights.clone(),
                parts: o
                    .parts
                    .iter()
                    .map(|p| PartView {
                        id: p.id,
                        name: p.name.clone(),
                        filament: p.filament,
                        kind: p.kind,
                        process: p.process.clone(),
                        paint: [Channel::Color, Channel::Support, Channel::Seam, Channel::Fuzzy, Channel::Texture].map(|c| p.codes(c).map_or(0, |a| Arc::as_ptr(a) as u64)),
                        report: self.reports.entry(p.id).or_insert_with(|| p.mesh.report()).clone(),
                    })
                    .collect(),
            })
            .collect();
        ProjectView {
            objects,
            plates: (0..scene.plate_count()).map(|i| scene.plates.get(i).map(|p| p.name.clone()).unwrap_or_default()).collect(),
            plate_process: (0..scene.plate_count()).map(|i| scene.plates.get(i).map(|p| p.process.clone()).unwrap_or_default()).collect(),
            plate_events: (0..scene.plate_count()).map(|i| scene.plates.get(i).map(|p| p.events.clone()).unwrap_or_default()).collect(),
            plate_test: (0..scene.plate_count()).map(|i| scene.plates.get(i).and_then(|p| Some(p.test.as_ref()?.name.clone()))).collect(),
            plate_drawn: (0..scene.plate_count()).map(|i| scene.plates.get(i).is_some_and(|p| p.test.as_ref().is_some_and(|t| t.drawing.is_some()))).collect(),
            active: self.active,
            palette: scene.palette,
            undo: self.undo.last().map(|u| u.0.clone()),
            redo: self.redo.last().map(|u| u.0.clone()),
            pending: self.pending.as_ref().map(|p| p.0.clone()),
            dirty: self.dirty,
        }
    }

    pub fn part(&self, id: u64) -> Result<Part> {
        self.scene().objects.iter().flat_map(|o| &o.parts).find(|p| p.id == id).cloned().ok_or_else(|| "Esa malla ya no existe.".into())
    }

    /// Añade un STL o 3MF. El resultado se centra; un 3MF conserva la posición relativa.
    pub fn import(&mut self, name: &str, data: &[u8], s: &Settings) -> Result<Vec<String>> {
        let lower = name.to_lowercase();
        let stem = name.rsplit_once('.').map_or(name, |x| x.0).to_string();
        let single = |m: Mesh| (Scene { objects: vec![Object::new(&stem, vec![Part::new(&stem, m, 1)])], ..Default::default() }, vec![]);
        let (mut add, warnings) = match lower.rsplit_once('.').map_or("", |x| x.1) {
            "stl" => single(stl::read(data)?),
            "3mf" => threemf::read(data)?,
            "obj" => single(obj::read(data)?),
            "drc" => single(drc::read(data)?),
            "amf" => amf::read(data, &stem)?,
            "step" | "stp" => step::read(data, &stem)?,
            _ => return Err(format!("«{name}»: se admiten archivos STL, 3MF, STEP, OBJ, AMF y DRC.")),
        };
        let active = self.active;
        self.edit(&format!("Importar {name}"), |scene| {
            let own = scene.objects.is_empty();
            let used = add.objects.iter().flat_map(|o| &o.parts).flat_map(color::part_filaments).max().unwrap_or(1);
            if own {
                scene.palette = std::mem::take(&mut add.palette);
            }
            scene.fill_palette(used as usize);
            if !add.objects.iter().any(|o| o.world_bounds(&o.matrix).is_some()) {
                return Err("El archivo no contiene geometría.".into());
            }
            let many = add.plate_count() > 1;
            for p in 0..add.plate_count() {
                let boxes = add.objects.iter().filter(|o| o.plate == p).filter_map(|o| o.world_bounds(&o.matrix));
                let Some((lo, hi)) = boxes.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) else { continue };
                let fits = lo.x >= 0.0 && lo.y >= 0.0 && hi.x <= s.printer.bed_x && hi.y <= s.printer.bed_y;
                if !((own || many) && fits) {
                    let c = (lo + hi) / 2.0;
                    let d = DVec3::new(s.printer.bed_x / 2.0 - c.x, s.printer.bed_y / 2.0 - c.y, 0.0);
                    add.objects.iter_mut().filter(|o| o.plate == p).for_each(|o| o.matrix = DMat4::from_translation(d) * o.matrix);
                }
            }
            // Un proyecto con varias camas las trae consigo; lo demás va a la cama en uso.
            if own && scene.plate_count() == 1 {
                scene.plates = std::mem::take(&mut add.plates);
            } else if many {
                let base = scene.plate_count();
                for plate in std::mem::take(&mut add.plates) {
                    let i = scene.add_plate("")?;
                    scene.plates[i] = plate;
                }
                add.objects.iter_mut().for_each(|o| o.plate += base);
            } else {
                add.objects.iter_mut().for_each(|o| o.plate = active);
            }
            for o in &mut add.objects {
                drop_to_bed(o);
            }
            scene.objects.append(&mut add.objects);
            // Con más objetos en la cama se recolocan todos; si alguno es mayor que ella, se deja centrado.
            if !own && !many {
                let _ = scene.arrange(active, s);
            }
            Ok(())
        })?;
        Ok(warnings)
    }

    pub fn save(&self, s: &Settings) -> Result<Vec<u8>> {
        if self.scene.objects.is_empty() {
            return Err("El proyecto está vacío.".into());
        }
        threemf::write(&self.scene, [s.printer.bed_x, s.printer.bed_y])
    }

    /// STL de un objeto, en su orientación actual y apoyado en Z = 0.
    pub fn export_stl(&self, id: u64) -> Result<Vec<u8>> {
        let o = self.scene().object(id)?;
        // Si la unión exacta no es posible, los cuerpos se exportan juntos: los laminadores lo admiten.
        let m = o.local_mesh().unwrap_or_else(|_| o.combined());
        Ok(stl::write(&m.transformed(&o.matrix)))
    }

    pub fn set_matrices(&mut self, items: &[(u64, [f64; 16])], drop: bool) -> Result<()> {
        self.edit("Transformar", |s| {
            for (id, m) in items {
                let i = s.index(*id)?;
                let m = DMat4::from_cols_array(m);
                let o = &mut s.objects[i];
                if !m.is_finite() || m.determinant().abs() < 1e-9 {
                    return Err("La transformación no es válida: revisa la escala.".into());
                }
                if o.assembly.is_some_and(|a| (a.determinant() / m.determinant() - 1.0).abs() > 1e-4) {
                    return Err("Las piezas separadas deben conservar la escala para encajar. Escala el modelo antes de separarlo.".into());
                }
                let height = |o: &Object| o.world_bounds(&o.matrix).map_or(0.0, |(a, b)| b.z - a.z);
                let before = height(o);
                o.matrix = m;
                // El perfil de alturas solo vale para la postura con la que se hizo.
                if (height(o) - before).abs() > 0.01 {
                    o.heights.clear();
                }
                if drop {
                    drop_to_bed(o);
                }
            }
            Ok(())
        })
    }

    pub fn delete(&mut self, ids: &[u64]) -> Result<()> {
        self.edit("Eliminar", |s| {
            s.objects.retain(|o| !ids.contains(&o.id));
            Ok(())
        })
    }

    /// Lleva objetos a otra cama, en la posición local indicada; con `arrange` se recoloca la cama.
    pub fn move_to_plate(&mut self, items: &[(u64, [f64; 16])], plate: usize, arrange: Option<&Settings>) -> Result<()> {
        self.edit("Mover a otra cama", |s| {
            s.check_plate(plate)?;
            for (id, m) in items {
                let i = s.index(*id)?;
                let m = DMat4::from_cols_array(m);
                if !m.is_finite() {
                    return Err("La posición no es válida.".into());
                }
                s.objects[i].matrix = m;
                s.objects[i].plate = plate;
            }
            arrange.map_or(Ok(()), |set| s.arrange(plate, set))
        })?;
        self.active = plate;
        Ok(())
    }

    pub fn select_plate(&mut self, i: usize) -> Result<()> {
        self.scene().check_plate(i)?;
        self.active = i;
        Ok(())
    }

    pub fn add_plate(&mut self) -> Result<()> {
        self.active = self.edit("Añadir cama", |s| s.add_plate(""))?;
        Ok(())
    }

    /// Quita una cama y las piezas que tenga.
    pub fn delete_plate(&mut self, i: usize) -> Result<()> {
        self.edit("Eliminar cama", |s| {
            s.check_plate(i)?;
            if s.plate_count() == 1 {
                return Err("El proyecto necesita al menos una cama.".into());
            }
            s.plates.remove(i);
            s.objects.retain(|o| o.plate != i);
            s.objects.iter_mut().filter(|o| o.plate > i).for_each(|o| o.plate -= 1);
            Ok(())
        })?;
        if self.active >= i {
            self.active = self.active.saturating_sub(1);
        }
        Ok(())
    }

    pub fn duplicate_plate(&mut self, i: usize) -> Result<()> {
        self.active = self.edit("Duplicar cama", |s| {
            s.check_plate(i)?;
            let copy = s.plates.get(i).cloned().unwrap_or_default();
            let n = s.add_plate("")?;
            s.plates[n] = copy;
            let copies: Vec<Object> = s.objects.iter().filter(|o| o.plate == i).map(|o| Object { plate: n, ..o.instance() }).collect();
            s.objects.extend(copies);
            Ok(n)
        })?;
        Ok(())
    }

    pub fn rename_plate(&mut self, i: usize, name: &str) -> Result<()> {
        self.edit("Renombrar cama", |s| {
            s.check_plate(i)?;
            s.plates.resize(s.plate_count(), Plate::default());
            s.plates[i].name = name.trim().chars().take(60).collect();
            Ok(())
        })
    }

    /// Separa un objeto en sus partes o, si solo tiene una, en sus cuerpos sueltos.
    pub fn split(&mut self, id: u64) -> Result<()> {
        self.edit("Dividir en objetos", |s| {
            let i = s.index(id)?;
            let o = s.objects[i].clone();
            let parts: Vec<Part> = if o.solids().count() > 1 {
                o.solids().cloned().collect()
            } else {
                let p = o.solids().next().ok_or("El objeto está vacío.")?;
                let bodies = p.mesh.split();
                if bodies.len() < 2 {
                    return Err("Es un único cuerpo: no hay nada que dividir.".into());
                }
                if p.painted() {
                    return Err("Dividir un objeto pintado perdería la pintura: esta versión no lo admite.".into());
                }
                if bodies.len() > 500 {
                    return Err(format!("Tiene {} cuerpos sueltos: son demasiados para dividirlo. Prueba antes a repararlo.", bodies.len()));
                }
                bodies.into_iter().enumerate().map(|(k, m)| Part::new(&format!("{} {}", p.name, k + 1), m, p.filament)).map(|n| Part { process: p.process.clone(), ..n }).collect()
            };
            let made: Vec<Object> = parts
                .into_iter()
                .map(|p| {
                    let name = p.name.clone();
                    let parts = std::iter::once(p).chain(o.helper_copies()).collect();
                    let mut n = Object { matrix: o.matrix, assembly: Some(o.mounted()), plate: o.plate, process: o.process.clone(), ..Object::new(&name, parts) };
                    drop_to_bed(&mut n);
                    n
                })
                .collect();
            s.objects.splice(i..=i, made);
            Ok(())
        })
    }

    /// Reúne varios objetos en uno con varias partes, sin moverlos.
    pub fn group(&mut self, ids: &[u64]) -> Result<()> {
        self.edit("Agrupar", |s| {
            let list: Vec<Object> = ids.iter().map(|id| s.object(*id).cloned()).collect::<Result<_>>()?;
            if list.len() < 2 {
                return Err("Selecciona al menos dos objetos.".into());
            }
            if list.iter().any(|o| o.plate != list[0].plate) {
                return Err("Los objetos deben estar en la misma cama.".into());
            }
            let inv = list[0].matrix.inverse();
            let parts = list
                .iter()
                .flat_map(|o| {
                    // Los ajustes de los demás objetos pasan a sus partes, en lo que estas admiten.
                    let extra: Overrides = if o.id == list[0].id { Overrides::new() } else { o.process.clone().into_iter().filter(|(k, _)| Process::allows(k, Scope::Part)).collect() };
                    o.parts.iter().map(move |p| {
                        let mut process = if p.kind == PartKind::Solid { extra.clone() } else { Overrides::new() };
                        process.extend(p.process.clone());
                        Part { id: new_id(), mesh: Arc::new(p.mesh.transformed(&(inv * o.matrix))), process, ..p.clone() }
                    })
                })
                .collect();
            let i = s.index(ids[0])?;
            s.objects[i].parts = parts;
            s.objects[i].assembly = None;
            s.objects[i].heights.clear();
            s.objects.retain(|o| o.id == ids[0] || !ids.contains(&o.id));
            Ok(())
        })
    }

    pub fn duplicate(&mut self, id: u64, copies: usize, set: &Settings) -> Result<()> {
        if !(1..=200).contains(&copies) {
            return Err("El número de copias debe estar entre 1 y 200.".into());
        }
        self.edit("Clonar", |s| {
            let o = s.object(id)?.clone();
            s.objects.extend((0..copies).map(|_| o.instance()));
            s.arrange(o.plate, set)
        })
    }

    pub fn rename(&mut self, id: u64, name: &str) -> Result<()> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err("El nombre no puede estar vacío.".into());
        }
        self.edit("Renombrar", |s| {
            let i = s.index(id)?;
            s.objects[i].name = name;
            Ok(())
        })
    }

    /// Asigna filamento a una parte, o a todo el objeto si `part` es `None`.
    pub fn set_filament(&mut self, id: u64, part: Option<u64>, filament: u8) -> Result<()> {
        if !(1..=18).contains(&filament) {
            return Err("El filamento debe estar entre 1 y 18.".into());
        }
        self.edit("Cambiar filamento", |s| {
            s.fill_palette(filament as usize);
            let i = s.index(id)?;
            for p in s.objects[i].parts.iter_mut().filter(|p| part.is_none_or(|q| q == p.id)) {
                p.filament = filament;
                p.id = new_id();
            }
            Ok(())
        })
    }

    pub fn arrange(&mut self, set: &Settings) -> Result<()> {
        let active = self.active;
        self.edit("Distribuir en la cama", |s| s.arrange(active, set))
    }

    /// Prueba a apoyar las caras mayores y elige la que deja menos voladizo.
    pub fn auto_orient(&mut self, id: u64) -> Result<()> {
        self.edit("Orientar", |s| {
            let i = s.index(id)?;
            let o = &mut s.objects[i];
            let world = o.combined().transformed(&o.matrix);
            let q = best_orientation(&world);
            let (lo, hi) = o.world_bounds(&o.matrix).ok_or("El objeto está vacío.")?;
            let c = (lo + hi) / 2.0;
            o.matrix = DMat4::from_translation(c) * DMat4::from_quat(q) * DMat4::from_translation(-c) * o.matrix;
            o.heights.clear();
            drop_to_bed(o);
            Ok(())
        })
    }

    pub fn repair(&mut self, id: u64) -> Result<(MeshReport, MeshReport)> {
        self.edit("Reparar malla", |s| {
            let i = s.index(id)?;
            let (mut before, mut after) = (MeshReport::default(), MeshReport::default());
            for p in &mut s.objects[i].parts {
                let mesh::Repaired { mesh: fixed, from, caps, flipped } = p.mesh.repaired_from();
                for c in [Channel::Color, Channel::Support, Channel::Seam, Channel::Fuzzy, Channel::Texture] {
                    if let Some(codes) = p.codes_mut(c) {
                        *codes = Arc::new(from.iter().enumerate().map(|(k, f)| {
                            let code = codes.get(*f).map_or("", |c| c.as_str());
                            // En una tapa o una cara invertida los trozos no coincidirían: queda el color que más ocupa.
                            if flipped || k >= caps { paint::encode_solid(paint::dominant(code)) } else { code.to_string() }
                        }).collect());
                    }
                }
                for (sum, r) in [(&mut before, p.mesh.report()), (&mut after, fixed.report())] {
                    sum.triangles += r.triangles;
                    sum.open_edges += r.open_edges;
                    sum.non_manifold_edges += r.non_manifold_edges;
                    sum.flipped_edges += r.flipped_edges;
                }
                (p.id, p.mesh) = (new_id(), Arc::new(fixed));
            }
            Ok((before, after))
        })
    }

    /// Corte horizontal a la altura `z` de la placa.
    pub fn cut(&mut self, id: u64, z: f64, set: &Settings) -> Result<()> {
        self.cut_plane(id, &CutSpec { point: [0.0, 0.0, z], ..Default::default() }, set).map(|_| ())
    }

    /// Sección por un plano y hasta `count` sitios donde caben los conectores.
    pub fn preview_cut(&self, id: u64, spec: &CutSpec, count: usize) -> Result<CutPreview> {
        let o = self.scene().object(id)?;
        let frame = spec.frame()?;
        let local = o.combined().transformed(&(frame.inverse() * o.matrix));
        let face = slice::cross_section(&local, 0.0);
        // En un corte inclinado el conector puede salirse por un lado aunque quepa en la sección.
        let c = &spec.connector;
        let depths = [c.depth / 2.0, c.depth + 0.8, -c.depth / 2.0, -c.depth - 0.8];
        let room = depths[..if c.is_plug() { 2 } else { 4 }].iter().fold(face.clone(), |a, z| slice::poly::intersect(&a, &slice::cross_section(&local, *z)));
        let out = |p: &glam::DVec2| frame.transform_point3(p.extend(0.0)).to_array();
        Ok(CutPreview {
            area_mm2: slice::poly::total_area(&face),
            spots: c.spots(&room, count).iter().map(out).collect(),
            outline: face.iter().map(|p| p.iter().chain(p.first()).map(out).collect()).collect(),
        })
    }

    /// Corta por un plano cualquiera, con conectores opcionales. Devuelve avisos.
    pub fn cut_plane(&mut self, id: u64, spec: &CutSpec, set: &Settings) -> Result<Vec<String>> {
        self.edit("Cortar", |s| {
            let i = s.index(id)?;
            let o = s.objects[i].clone();
            let frame = spec.frame()?;
            let to_local = o.matrix.inverse() * frame;
            let p = to_local.transform_point3(DVec3::ZERO);
            // Las normales se transforman con la traspuesta de la matriz (inversa de la inversa).
            let n = o.matrix.transpose().transform_vector3(frame.z_axis.truncate());
            let (mut up, mut down) = (Vec::new(), Vec::new());
            for part in o.solids() {
                if part.painted() {
                    return Err("Cortar un objeto pintado perdería la pintura: esta versión no lo admite.".into());
                }
                let (a, b) = ops::cut(&part.mesh, p, n)?;
                for (m, list) in [(a, &mut up), (b, &mut down)] {
                    if m.volume() > 1e-6 {
                        list.push(Part { process: part.process.clone(), ..Part::new(&part.name, m, part.filament) });
                    }
                }
            }
            if up.is_empty() || down.is_empty() {
                return Err("El plano de corte no atraviesa el objeto.".into());
            }
            let mut warnings = Vec::new();
            let mut dowels = Vec::new();
            if !spec.connectors.is_empty() {
                let mut face = slice::cross_section(&o.combined().transformed(&(frame.inverse() * o.matrix)), 0.0);
                face = slice::poly::offset(&face, -spec.connector.reach());
                for (k, at) in spec.connectors.iter().enumerate() {
                    let at = frame.inverse().transform_point3(DVec3::from(*at)).truncate();
                    if !slice::poly::contains(&face, at) {
                        return Err(format!("El conector {} queda demasiado cerca del borde. Muévelo o usa uno más pequeño.", k + 1));
                    }
                    let m = to_local * DMat4::from_translation(at.extend(0.0));
                    let c = spec.connector.meshes(&m)?;
                    let mut through = false;
                    for (list, sockets) in [(&mut up, &c.upper), (&mut down, &c.lower)] {
                        let Some((socket, inner)) = sockets else { continue };
                        let mut left = inner.clone();
                        for part in list.iter_mut() {
                            left = ops::boolean(&left, &part.mesh, BoolOp::Difference)?;
                            part.mesh = Arc::new(ops::boolean(&part.mesh, socket, BoolOp::Difference)?);
                        }
                        through |= left.volume() > inner.volume() * 0.005;
                    }
                    if through {
                        warnings.push(format!("El hueco del conector {} atraviesa la pieza. Prueba con menos profundidad.", k + 1));
                    }
                    if let Some(plug) = c.plug {
                        // El macho nace de la parte que hay justo debajo.
                        let root = m.transform_point3(DVec3::new(0.0, 0.0, -0.1));
                        let owner = down.iter().position(|d| d.mesh.contains(root)).unwrap_or(0);
                        down[owner].mesh = Arc::new(ops::boolean(&down[owner].mesh, &plug, BoolOp::Union)?);
                    }
                    if let Some(d) = c.dowel {
                        dowels.push(Part::new(&format!("Pasador {}", k + 1), d, down[0].filament));
                    }
                }
            }
            let turn = |q: DQuat| DMat4::from_quat(q) * o.matrix;
            let normal = frame.z_axis.truncate();
            let mut made = Vec::new();
            for (word, parts, keep, face) in [("superior", up, Keep::Upper, DVec3::Z), ("inferior", down, Keep::Lower, DVec3::NEG_Z)] {
                if spec.keep != Keep::Both && spec.keep != keep {
                    continue;
                }
                let parts = parts.into_iter().chain(o.helper_copies()).collect();
                let mut n = Object { assembly: Some(o.mounted()), plate: o.plate, process: o.process.clone(), ..Object::new(&format!("{} · {word}", o.name), parts) };
                // Un macho impide apoyar esa cara.
                let lay = spec.lay && (keep == Keep::Upper || !spec.connector.is_plug() || spec.connectors.is_empty());
                n.matrix = if lay { turn(DQuat::from_rotation_arc(normal, face)) } else { o.matrix };
                drop_to_bed(&mut n);
                made.push(n);
            }
            if spec.keep == Keep::Both {
                for d in dowels {
                    let mut n = Object { assembly: Some(o.mounted()), plate: o.plate, matrix: turn(DQuat::from_rotation_arc(normal, DVec3::Z)), ..Object::new(&d.name.clone(), vec![d]) };
                    drop_to_bed(&mut n);
                    made.push(n);
                }
            }
            s.objects.splice(i..=i, made);
            s.arrange(o.plate, set)?;
            Ok(warnings)
        })
    }

    /// Reduce los triángulos a una parte del total. Devuelve los de antes y los de después.
    pub fn simplify(&mut self, id: u64, keep: f64, max_error: f64) -> Result<(usize, usize)> {
        if !(0.001..=1.0).contains(&keep) || !(0.0001..=5.0).contains(&max_error) {
            return Err("La reducción o la desviación máxima no son válidas.".into());
        }
        self.edit("Simplificar malla", |s| {
            let i = s.index(id)?;
            let o = &mut s.objects[i];
            // La desviación se mide sobre la placa.
            let scale = o.matrix.determinant().abs().cbrt();
            let (mut before, mut after) = (0, 0);
            for p in o.parts.iter_mut().filter(|p| p.kind == PartKind::Solid) {
                if p.painted() {
                    return Err("Simplificar un objeto pintado perdería la pintura: esta versión no lo admite.".into());
                }
                let n = p.mesh.tris.len();
                let m = crate::simplify::simplify(&p.mesh, ((n as f64 * keep) as usize).max(4), max_error / scale);
                before += n;
                after += m.tris.len();
                (p.id, p.mesh) = (new_id(), Arc::new(m));
            }
            if after == before {
                return Err("No se puede quitar ningún triángulo sin pasar de la desviación indicada.".into());
            }
            Ok((before, after))
        })
    }

    /// Cambia los ajustes propios de una cama, un objeto o una parte.
    pub fn set_process(&mut self, target: Target, process: Overrides, set: &Settings) -> Result<()> {
        let (scope, plate) = match target {
            Target::Plate { plate } => (Scope::Plate, Some(plate)),
            Target::Object { .. } => (Scope::Object, None),
            Target::Part { .. } => (Scope::Part, None),
        };
        if let Some(k) = process.keys().find(|k| !Process::allows(k, scope)) {
            return Err(format!("«{k}» no se puede cambiar ahí."));
        }
        // Se comprueba con todo lo que tiene por encima.
        let mut base = set.clone();
        let mut apply = |o: &Overrides| -> Result<()> { base.process = base.process.with(o)?; Ok(()) };
        if let Some(o) = self.scene.objects.iter().find(|o| match target {
            Target::Object { id } => o.id == id,
            Target::Part { id } => o.parts.iter().any(|p| p.id == id),
            _ => false,
        }) {
            self.scene.plates.get(o.plate).map_or(Ok(()), |p| apply(&p.process))?;
            if scope == Scope::Part {
                apply(&o.process)?;
            }
        }
        apply(&process)?;
        base.validate()?;
        self.edit("Cambiar ajustes propios", |s| {
            if let Some(i) = plate {
                s.check_plate(i)?;
                s.plates.resize(s.plate_count(), Plate::default());
                s.plates[i].process = process;
                return Ok(());
            }
            match target {
                Target::Object { id } => {
                    let i = s.index(id)?;
                    s.objects[i].process = process;
                }
                Target::Part { id } => s.part_mut(id)?.1.process = process,
                Target::Plate { .. } => unreachable!(),
            }
            Ok(())
        })
    }

    pub fn set_part_kind(&mut self, id: u64, kind: PartKind) -> Result<()> {
        self.edit("Cambiar tipo de parte", |s| {
            let (o, p) = s.part_mut(id)?;
            p.kind = kind;
            if !matches!(kind, PartKind::Solid | PartKind::Modifier) {
                p.process.clear();
            }
            s.objects[o].check()
        })
    }

    pub fn delete_part(&mut self, id: u64) -> Result<()> {
        self.edit("Eliminar parte", |s| {
            let o = s.part_mut(id)?.0;
            s.objects[o].parts.retain(|p| p.id != id);
            s.objects[o].check()
        })
    }

    /// Mueve una parte dentro de su objeto. `m` se aplica en coordenadas del objeto.
    pub fn transform_part(&mut self, id: u64, m: [f64; 16]) -> Result<u64> {
        let m = DMat4::from_cols_array(&m);
        if !m.is_finite() || m.determinant().abs() < 1e-9 {
            return Err("La transformación no es válida: revisa la escala.".into());
        }
        self.edit("Mover parte", |s| {
            let (o, p) = s.part_mut(id)?;
            p.mesh = Arc::new(p.mesh.transformed(&m));
            p.id = new_id();
            let made = p.id;
            if p.kind == PartKind::Solid {
                s.objects[o].heights.clear();
                drop_to_bed(&mut s.objects[o]);
            }
            Ok(made)
        })
    }

    /// Añade una forma básica dentro de un objeto. Devuelve la parte nueva.
    pub fn add_part(&mut self, id: u64, shape: &str, kind: PartKind) -> Result<u64> {
        let (name, m) = primitive(shape)?;
        self.edit(&format!("Añadir {name}"), |s| {
            let i = s.index(id)?;
            let o = &mut s.objects[i];
            let (lo, hi) = o.world_bounds(&o.matrix).ok_or("El objeto está vacío.")?;
            let b = m.bounds().ok_or("La forma está vacía.")?;
            let (a, c) = (DVec3::from(b.min), DVec3::from(b.max));
            let k = ((hi - lo).min_element() * 0.6).clamp(4.0, 60.0) / (c - a).max_element();
            let place = DMat4::from_translation((lo + hi) / 2.0) * DMat4::from_scale(DVec3::splat(k)) * DMat4::from_translation(-(a + c) / 2.0);
            let f = o.solids().next().map_or(1, |p| p.filament);
            let p = Part { kind, ..Part::new(name, m.transformed(&(o.matrix.inverse() * place)), f) };
            let made = p.id;
            o.parts.push(p);
            Ok(made)
        })
    }

    /// Añade un texto o dibujo extruido, sobre una cara o como objeto nuevo.
    pub fn add_relief(&mut self, name: &str, polys: &[Poly], r: &Relief, set: &Settings) -> Result<()> {
        if !(0.05..=200.0).contains(&r.depth) || !(0.0..=50.0).contains(&r.embed) {
            return Err("El relieve debe medir entre 0,05 y 200 mm.".into());
        }
        let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).take(60).collect();
        let plate = self.active;
        self.edit("Añadir relieve", |s| {
            let Some(f) = r.face else {
                s.fill_palette(1);
                s.objects.push(Object { plate, ..Object::new(&name, vec![Part::new(&name, extrude::extrude(polys, 0.0, r.depth), 1)]) });
                return s.arrange(plate, set);
            };
            let i = s.index(f.id)?;
            let o = &mut s.objects[i];
            let (z0, z1) = if r.kind == PartKind::Solid { (-r.embed, r.depth) } else { (-r.depth, r.embed) };
            let m = o.matrix.inverse() * extrude::on_face(f.point.into(), f.normal.into(), r.turn);
            let color = o.solids().next().map_or(1, |p| p.filament);
            o.parts.push(Part { kind: r.kind, ..Part::new(&name, extrude::extrude(polys, z0, z1).transformed(&m), color) });
            if r.kind == PartKind::Solid {
                o.heights.clear();
                drop_to_bed(o);
            }
            Ok(())
        })
    }

    /// Altura de capa variable: capas finas en las curvas suaves y gruesas en lo vertical.
    pub fn adapt_heights(&mut self, id: u64, coarse: f64, set: &Settings) -> Result<()> {
        self.edit("Adaptar altura de capa", |s| {
            let i = s.index(id)?;
            let o = &mut s.objects[i];
            o.heights = heights::adaptive(&o.combined().transformed(&o.matrix), set.printer.nozzle_diameter, coarse);
            // El fabricante puede admitir menos que lo que da la boquilla.
            let (lo, hi) = (set.printer.min_layer_height.max(0.03), set.printer.max_layer_height);
            if lo < hi {
                o.heights.iter_mut().for_each(|p| p[1] = p[1].clamp(lo, hi));
            }
            Ok(())
        })
    }

    /// Fija el perfil de alturas; vacío vuelve a la altura constante.
    pub fn set_heights(&mut self, id: u64, profile: Profile, set: &Settings) -> Result<()> {
        let max = set.printer.nozzle_diameter * 0.8;
        if profile.len() > 20_000 || profile.iter().any(|p| !p[0].is_finite() || !(0.03..=max).contains(&p[1])) || profile.windows(2).any(|w| w[1][0] < w[0][0]) {
            return Err("El perfil de alturas no es válido.".into());
        }
        self.edit("Altura de capa variable", |s| {
            let i = s.index(id)?;
            s.objects[i].heights = profile;
            Ok(())
        })
    }

    pub fn boolean(&mut self, a: u64, b: u64, op: BoolOp) -> Result<()> {
        if a == b {
            return Err("Selecciona dos objetos distintos.".into());
        }
        self.edit("Booleana", |s| {
            let (oa, ob) = (s.object(a)?.clone(), s.object(b)?.clone());
            if oa.plate != ob.plate {
                return Err("Los dos objetos deben estar en la misma cama.".into());
            }
            let ma = oa.local_mesh()?;
            let mb = ob.local_mesh()?.transformed(&(oa.matrix.inverse() * ob.matrix));
            let m = ops::boolean(&ma, &mb, op)?;
            if m.volume() < 1e-6 {
                return Err("El resultado está vacío: comprueba que los objetos se solapan.".into());
            }
            let i = s.index(a)?;
            s.objects[i].set_solid(m);
            s.objects[i].heights.clear();
            s.objects.retain(|o| o.id != b);
            Ok(())
        })
    }

    /// Propone la separación por color. No cambia nada hasta `commit`.
    pub fn propose_separation(&mut self, id: u64, resolve_overlaps: bool) -> Result<Vec<PieceReport>> {
        self.cancel();
        let i = self.scene.index(id)?;
        let (mut pieces, reports) = color::separate(&self.scene.objects[i], resolve_overlaps)?;
        pieces.iter_mut().for_each(|o| o.plate = self.scene.objects[i].plate);
        let mut next = self.scene.clone();
        next.objects.splice(i..=i, pieces);
        self.propose("Separar por color", next);
        Ok(reports)
    }

    /// Convierte lo pintado en piezas para pegar: el cuerpo en una cama y cada color en la suya.
    /// Con `check` solo dice qué se puede separar, sin cambiar nada.
    pub fn propose_inlay(&mut self, id: u64, spec: &inlay::Spec, check: bool) -> Result<inlay::Report> {
        if check {
            if self.pending.is_some() {
                return Err("Hay una vista previa pendiente: confírmala o cancélala antes.".into());
            }
        } else {
            self.cancel();
        }
        let i = self.scene.index(id)?;
        let o = &self.scene.objects[i];
        let mirrored = o.matrix.determinant() < 0.0;
        let mut soup = Vec::new();
        for p in o.solids() {
            let codes = p.codes(Channel::Color);
            // Las piezas con agujeros se cierran antes; si no se puede, se trabaja con lo que hay.
            let mesh::Repaired { mesh, from, caps, flipped } = p.mesh.repaired_from();
            let world = Mesh { verts: mesh.verts.iter().map(|v| o.matrix.transform_point3(*v)).collect(), tris: mesh.tris };
            for (k, t) in world.tris.iter().enumerate() {
                let t = world.tri(*t);
                let code = codes.and_then(|c| c.get(from[k])).map_or("", |c| c.as_str());
                let list = if k >= caps || flipped { vec![(paint::dominant(code), t)] } else { paint::coarse_facets(t, code, spec.fine() * 1.5) };
                soup.extend(list.into_iter().map(|(s, [a, b, c])| (if mirrored { [a, c, b] } else { [a, b, c] }, if s == 0 { p.filament } else { s })));
            }
        }
        let out = inlay::build(soup, spec, check)?;
        if check || out.pieces.is_empty() {
            return if check { Ok(out.report) } else { Err("Lo pintado es demasiado fino o pequeño para sacarlo en piezas. Agranda la figura o imprímela en varios colores.".into()) };
        }
        let back = o.mounted() * o.matrix.inverse();
        let mut next = self.scene.clone();
        let first = if spec.keep_original { next.add_plate("Cuerpo")? } else { o.plate };
        let piece = |name: String, parts: Vec<Part>, turn: DMat4, plate: usize| {
            let mut x = Object::new(&name, parts);
            (x.matrix, x.assembly, x.plate, x.process) = (turn, Some(back), plate, o.process.clone());
            x
        };
        let mut parts = vec![Part::new(&o.name, out.body, out.base)];
        parts.extend(out.holes.into_iter().map(|h| Part { kind: PartKind::Negative, ..Part::new("Hueco del pasador", h, out.base) }));
        let mut made = vec![piece(format!("{} · cuerpo", o.name), parts, DMat4::IDENTITY, first)];
        let mut plates = std::collections::BTreeMap::new();
        for p in out.pieces {
            let (plate, n) = match plates.entry(p.filament) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => e.insert((next.add_plate(&format!("Color {}", p.filament))?, 0)),
            };
            *n += 1;
            let name = format!("Color {} · {n}", p.filament);
            let parts = std::iter::once(p.mesh).chain(p.pin).map(|m| Part::new(&name, m, p.filament)).collect();
            made.push(piece(name, parts, DMat4::from_quat(DQuat::from_rotation_arc(p.up, DVec3::Z)), *plate));
        }
        if spec.keep_original {
            next.objects.extend(made);
        } else {
            next.objects.splice(i..=i, made);
        }
        self.propose("Separar lo pintado", next);
        Ok(out.report)
    }

    /// Propone una textura sobre las piezas sólidas de un objeto o sobre una sola. Devuelve
    /// avisos y triángulos. Se puede repetir con otros valores: siempre parte de la pieza original.
    pub fn propose_texture(&mut self, id: u64, part: Option<usize>, spec: &texture::Spec) -> Result<(Vec<String>, usize)> {
        self.cancel();
        let i = self.scene.index(id)?;
        let o = &self.scene.objects[i];
        let bounds = o.world_bounds(&o.matrix).ok_or("El objeto está vacío.")?;
        let world = |p: &Part, m: DMat4| -> Vec<[DVec3; 3]> {
            let p = p.mesh.transformed(&m);
            p.tris.iter().map(|t| p.tri(*t)).collect()
        };
        // Las piezas montadas se protegen con 0,6 mm, que cubre la holgura de las roscas, y mirando 8 mm de frente, que cubre su fondo.
        let mounted: Vec<[DVec3; 3]> = o.assembly.map_or(vec![], |a| {
            let others = self.scene.objects.iter().filter(|x| x.id != id);
            others.filter_map(|x| Some((x, x.assembly?))).flat_map(|(x, b)| x.solids().flat_map(move |p| world(p, o.matrix * a.inverse() * b)).collect::<Vec<_>>()).collect()
        });
        let list: Vec<usize> = match part {
            Some(k) if o.parts.get(k).is_some_and(|p| p.kind == PartKind::Solid) => vec![k],
            Some(_) => return Err("Solo las piezas sólidas pueden llevar textura.".into()),
            None => (0..o.parts.len()).filter(|k| o.parts[*k].kind == PartKind::Solid && (!spec.painted || o.parts[*k].codes(Channel::Texture).is_some())).collect(),
        };
        if list.is_empty() {
            return Err("Pinta antes la zona que llevará la textura.".into());
        }
        let mounted = texture::Contact::new(mounted, 0.6, 8.0);
        let mut contacts = vec![mounted];
        let mut next = self.scene.clone();
        let (mut warnings, mut count) = (Vec::new(), 0);
        for k in list {
            let p = &o.parts[k];
            let near = o.parts.iter().enumerate().filter(|(j, x)| *j != k && x.kind == PartKind::Solid).flat_map(|(_, x)| world(x, o.matrix)).collect();
            contacts.truncate(1);
            contacts.push(texture::Contact::new(near, 0.02, 0.0));
            // En una ranura más estrecha que el relieve, las dos paredes se cerrarían.
            let own = texture::Contact::new(world(p, o.matrix), 0.0, (2.0 * spec.depth).max(if o.assembly.is_some() { 2.0 } else { 0.0 }));
            let used: Vec<Channel> = Channel::ALL.into_iter().filter(|c| p.codes(*c).is_some()).collect();
            let out = texture::apply(&texture::Input {
                mesh: &p.mesh,
                matrix: o.matrix,
                mask: p.codes(Channel::Texture).map(|c| &c[..]),
                codes: used.iter().filter_map(|c| p.codes(*c)).map(|c| &c[..]).collect(),
                contacts: &contacts,
                own,
                bounds,
            }, spec)?;
            count += out.mesh.tris.len();
            if !p.mesh.report().watertight {
                warnings.push(format!("«{}» no es un sólido cerrado: repárala antes para que la textura no abra más las grietas.", p.name));
            }
            warnings.extend(out.warnings);
            let q = &mut next.objects[i].parts[k];
            (q.id, q.mesh, q.paint, q.marks) = (new_id(), Arc::new(out.mesh), None, Default::default());
            for (c, codes) in used.into_iter().zip(out.codes) {
                *q.codes_mut(c) = Some(Arc::new(codes));
            }
        }
        warnings.sort();
        warnings.dedup();
        let n = &mut next.objects[i];
        // Con otra altura, la altura de capa variable ya no corresponde.
        if n.world_bounds(&n.matrix).is_some_and(|b| (b.1.z - b.0.z - bounds.1.z + bounds.0.z).abs() > 1e-3) {
            n.heights.clear();
        }
        if !spec.keep_base {
            drop_to_bed(n);
        }
        self.propose(TEXTURE, next);
        Ok((warnings, count))
    }

    pub fn find_interface(&self, a: u64, b: u64) -> Result<Interface> {
        let (ma, mb, _) = self.mounted_pair(a, b)?;
        // Una pieza hueca o convexa puede tocarse con algo de juego: 0,3 mm como máximo.
        joint::find_interface(&ma, &mb, 0.3)
    }

    fn mounted_pair(&self, a: u64, b: u64) -> Result<(Mesh, Mesh, [DMat4; 2])> {
        if a == b {
            return Err("Selecciona dos piezas distintas.".into());
        }
        let (oa, ob) = (self.scene.object(a)?, self.scene.object(b)?);
        if [oa, ob].iter().any(|o| o.parts.iter().any(|p| p.painted())) {
            return Err("Las piezas pintadas perderían la pintura al añadir una unión: esta versión no lo admite.".into());
        }
        let (ta, tb) = (oa.mounted(), ob.mounted());
        Ok((oa.local_mesh()?.transformed(&ta), ob.local_mesh()?.transformed(&tb), [ta, tb]))
    }

    /// Propone una unión: macho en `a`, hembra en `b`.
    pub fn propose_joint(&mut self, a: u64, b: u64, spec: &JointSpec, layer_height: f64) -> Result<(Interface, JointReport)> {
        self.cancel();
        let (ma, mb, [ta, tb]) = self.mounted_pair(a, b)?;
        let at = joint::find_interface(&ma, &mb, 0.3)?;
        let (na, nb, report) = joint::apply(&ma, &mb, &at, spec, layer_height)?;
        let mut next = self.scene.clone();
        for (id, m, t) in [(a, na, ta), (b, nb, tb)] {
            let i = next.index(id)?;
            let o = &mut next.objects[i];
            o.set_solid(m.transformed(&t.inverse()));
            o.heights.clear();
            o.assembly = Some(t);
            drop_to_bed(o);
        }
        self.propose("Añadir unión", next);
        Ok((at, report))
    }

    pub fn add_calibration_kit(&mut self, clearances: [f64; 3], set: &Settings) -> Result<()> {
        let kit = joint::calibration_kit(clearances)?;
        let plate = self.active;
        self.edit("Kit de calibración", |s| {
            s.fill_palette(1);
            s.objects.extend(kit.into_iter().map(|(n, m)| Object { plate, ..Object::new(&n, vec![Part::new(&n, m, 1)]) }));
            s.arrange(plate, set)
        })
    }

    pub fn add_primitive(&mut self, kind: &str, set: &Settings) -> Result<()> {
        let (name, m) = primitive(kind)?;
        let plate = self.active;
        self.edit(&format!("Añadir {name}"), |s| {
            s.fill_palette(1);
            s.objects.push(Object { plate, ..Object::new(name, vec![Part::new(name, m, 1)]) });
            s.arrange(plate, set)
        })
    }

    /// Coloca una prueba de calibración en una cama vacía, o en una nueva.
    pub fn add_test(&mut self, spec: &calib::Spec, font: &crate::font::Font, set: &Settings) -> Result<()> {
        let built = calib::build(spec, set, font)?;
        let active = self.active;
        let plate = self.edit(&built.test.name.clone(), |s| {
            s.fill_palette(1);
            let free = |s: &Scene, i: usize| s.objects.iter().all(|o| o.plate != i) && s.plates.get(i).is_none_or(|p| p.test.is_none());
            let plate = if free(s, active) { active } else { s.add_plate("")? };
            s.plates.resize(s.plate_count(), Plate::default());
            s.objects.extend(built.objects.into_iter().map(|(n, m, process)| Object { plate, process, ..Object::new(&n, vec![Part::new(&n, m, 1)]) }));
            s.plates[plate] = Plate { name: built.test.name.clone(), test: Some(built.test), ..Default::default() };
            if s.objects.iter().any(|o| o.plate == plate) {
                let before = s.plate_count();
                s.arrange(plate, set)?;
                if s.plate_count() > before {
                    return Err("La prueba no cabe en la placa. Usa menos pasos.".into());
                }
            }
            Ok(plate)
        })?;
        self.active = plate;
        Ok(())
    }

    /// Deja de tratar una cama como prueba; las piezas se quedan.
    pub fn drop_test(&mut self, plate: usize) -> Result<()> {
        self.edit("Quitar prueba", |s| {
            s.check_plate(plate)?;
            s.plates.get_mut(plate).ok_or("Esa cama no tiene prueba.")?.test = None;
            Ok(())
        })
    }

    pub fn set_events(&mut self, plate: usize, mut events: Vec<Event>) -> Result<()> {
        if events.iter().any(|e| !(0.0..=5000.0).contains(&e.z)) || events.len() > 1000 {
            return Err("La altura de la pausa no es válida.".into());
        }
        events.sort_by(|a, b| a.z.total_cmp(&b.z));
        self.edit("Pausas y cambios por altura", |s| {
            s.check_plate(plate)?;
            s.plates.resize(s.plate_count(), Plate::default());
            s.plates[plate].events = events;
            Ok(())
        })
    }

    /// Cambia el color de un filamento o añade uno nuevo al final.
    pub fn set_color(&mut self, filament: usize, color: &str) -> Result<()> {
        let hex = color.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit())).ok_or("Color no válido.")?;
        if filament == 0 || filament > 16 {
            return Err("Se admiten 16 filamentos como máximo.".into());
        }
        self.edit("Color de filamento", |s| {
            s.fill_palette(filament);
            s.palette[filament - 1] = format!("#{}", hex.to_uppercase());
            Ok(())
        })
    }

    /// Quita el último filamento si nada lo usa.
    pub fn drop_filament(&mut self) -> Result<()> {
        self.edit("Quitar filamento", |s| {
            let n = s.palette.len() as u8;
            let used = |p: &Part| p.filament == n || p.paint.as_ref().is_some_and(|c| c.iter().any(|c| paint::leaves(c).contains(&n)));
            if n < 2 || s.objects.iter().flat_map(|o| &o.parts).any(used) {
                return Err(format!("El filamento {n} está en uso."));
            }
            s.palette.pop();
            Ok(())
        })
    }

    /// Trozos pintados de una parte en un canal: 9 `f32` por triángulo y, detrás, un byte de estado de cada uno.
    pub fn paint_mesh(&self, id: u64, channel: Channel) -> Result<Vec<u8>> {
        let part = self.part(id)?;
        let list = part.codes(channel).map(|c| paint::facets(&part.mesh, c)).unwrap_or_default();
        let mut out = Vec::with_capacity(list.len() * 37);
        for v in list.iter().flat_map(|f| &f.1).flat_map(|v| v.to_array()) {
            out.extend((v as f32).to_le_bytes());
        }
        out.extend(list.iter().map(|f| f.0));
        Ok(out)
    }

    /// Pinta una parte. Los pasos con el mismo `stroke` se deshacen juntos.
    pub fn paint(&mut self, id: u64, channel: Channel, tool: &Tool, state: u8, stroke: u64) -> Result<()> {
        if self.pending.is_some() {
            return Err("Hay una vista previa pendiente: confírmala o cancélala antes.".into());
        }
        let (i, matrix, k) = self.scene.objects.iter().enumerate()
            .find_map(|(i, o)| o.parts.iter().position(|p| p.id == id && p.kind == PartKind::Solid).map(|k| (i, o.matrix, k)))
            .ok_or("Solo se pueden pintar las piezas sólidas.")?;
        let mesh = self.scene.objects[i].parts[k].mesh.clone();
        let near = match &self.near {
            Some((n, a)) if *n == id => a.clone(),
            _ => Arc::new(paint::neighbours(&mesh)),
        };
        self.near = Some((id, near.clone()));
        let fresh = stroke == 0 || stroke != self.stroke;
        let before = fresh.then(|| self.scene.clone());
        if channel == Channel::Color {
            self.scene.fill_palette(state as usize);
        }
        let part = &mut self.scene.objects[i].parts[k];
        let old = part.codes(channel).cloned();
        let mut codes = part.codes_mut(channel).take().unwrap_or_else(|| Arc::new(vec![String::new(); mesh.tris.len()]));
        // Pintar con el filamento de la propia pieza es borrar.
        let state = if channel == Channel::Color && state == part.filament { 0 } else { state };
        let done = paint::apply(&mesh, &matrix, &near, Arc::make_mut(&mut codes).as_mut_slice(), channel, tool, state);
        if let Err(e) = done {
            *part.codes_mut(channel) = old;
            return Err(e);
        }
        *part.codes_mut(channel) = codes.iter().any(|c| !c.is_empty()).then_some(codes);
        self.stroke = stroke;
        if let Some(b) = before {
            self.undo.push(("Pintar".into(), b));
            if self.undo.len() > 60 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        self.dirty = true;
        Ok(())
    }

    /// Mallas listas para laminar. Se extraen aparte para no bloquear el proyecto mientras tanto.
    pub fn plate(&self, i: usize) -> Result<Vec<Item>> {
        if self.pending.is_some() {
            return Err("Confirma o cancela la vista previa antes de laminar.".into());
        }
        self.scene.check_plate(i)?;
        Ok(self.scene.objects.iter().filter(|o| o.plate == i).map(|o| Item {
            name: o.name.clone(),
            mesh: o.combined().transformed(&o.matrix),
            process: o.process.clone(),
            heights: o.heights.clone(),
            // Un sólido sin ajustes propios ya va en la malla.
            volumes: o.parts.iter().filter(|p| p.kind != PartKind::Solid || !p.process.is_empty() || o.solids().any(|q| q.filament != p.filament))
                .map(|p| Volume { kind: p.kind, mesh: p.mesh.transformed(&o.matrix), process: p.process.clone(), filament: p.filament }).collect(),
            filament: o.solids().next().map_or(1, |p| p.filament),
            paint: Channel::ALL.map(|c| {
                let flip = o.matrix.determinant() < 0.0;
                o.solids().filter_map(|p| p.codes(c).map(|codes| (p, codes))).flat_map(|(p, codes)| paint::facets(&p.mesh, codes)).map(|(s, t)| {
                    let [a, b, c] = t.map(|v| o.matrix.transform_point3(v));
                    (s, if flip { [a, c, b] } else { [a, b, c] })
                }).collect()
            }),
        }).collect())
    }

    /// Los ajustes generales con los propios de una cama.
    pub fn plate_settings(&self, i: usize, s: &Settings) -> Result<Settings> {
        let process = match self.scene.plates.get(i) {
            Some(p) => s.process.with(&p.process)?,
            None => s.process.clone(),
        };
        let out = Settings {
            process,
            colors: self.scene.palette.clone(),
            events: self.scene.plates.get(i).map(|p| p.events.clone()).unwrap_or_default(),
            test: self.scene.plates.get(i).and_then(|p| p.test.clone()),
            ..s.clone()
        };
        out.validate().map_err(|e| format!("Ajustes de la cama {}: {e}", i + 1))?;
        Ok(out)
    }

    /// Avisos sobre color si la impresora no cambia de filamento.
    pub fn color_warnings(&self, plate: usize, s: &Settings) -> Vec<String> {
        self.scene
            .objects
            .iter()
            .filter(|o| !s.printer.multi_material && o.plate == plate && color::analyze(o).filaments.len() > 1)
            .map(|o| format!("«{}» tiene varios colores y se laminará en uno solo. Sepáralo por color o activa «Varios filamentos» en la impresora.", o.name))
            .collect()
    }

    pub fn slice(&self, s: &Settings) -> Result<Sliced> {
        let mut r = crate::calib::slice(&self.plate(self.active)?, &self.plate_settings(self.active, s)?)?;
        r.warnings.extend(self.color_warnings(self.active, s));
        Ok(r)
    }
}

fn primitive(kind: &str) -> Result<(&'static str, Mesh)> {
    Ok(match kind {
        "cube" => ("Cubo", Mesh::cuboid(DVec3::new(-10.0, -10.0, 0.0), DVec3::new(10.0, 10.0, 20.0))),
        "cylinder" => ("Cilindro", Mesh::cylinder(10.0, 0.0, 20.0, 96)),
        "disc" => ("Disco", Mesh::cylinder(20.0, 0.0, 2.0, 128)),
        "cone" => ("Cono", Mesh::lathe(&[(0.0, 0.0), (10.0, 0.0), (0.0, 20.0)], false, 96)),
        "sphere" => {
            let arc = |k: usize| std::f64::consts::PI * k as f64 / 48.0;
            let p: Vec<_> = (0..=48).map(|k| (if k % 48 == 0 { 0.0 } else { 10.0 * arc(k).sin() }, 10.0 - 10.0 * arc(k).cos())).collect();
            ("Esfera", Mesh::lathe(&p, false, 96))
        }
        "torus" => {
            let arc = |k: usize| std::f64::consts::TAU * k as f64 / 48.0;
            let p: Vec<_> = (0..48).map(|k| (14.0 + 5.0 * arc(k).cos(), 5.0 + 5.0 * arc(k).sin())).collect();
            ("Toro", Mesh::lathe(&p, true, 96))
        }
        _ => return Err("Forma desconocida.".into()),
    })
}

fn drop_to_bed(o: &mut Object) {
    if let Some((lo, _)) = o.world_bounds(&o.matrix) {
        o.matrix = DMat4::from_translation(DVec3::new(0.0, 0.0, -lo.z)) * o.matrix;
    }
}

fn best_orientation(m: &Mesh) -> DQuat {
    let faces: Vec<(DVec3, f64, [DVec3; 3])> = m
        .tris
        .iter()
        .filter_map(|t| {
            let p = m.tri(*t);
            let c = (p[1] - p[0]).cross(p[2] - p[0]);
            let a = c.length();
            (a > 1e-9).then(|| (c / a, a / 2.0, p))
        })
        .collect();
    let mut groups: Vec<(DVec3, f64)> = Vec::new();
    for (n, a, _) in &faces {
        let room = groups.len() < 2000;
        match groups.iter_mut().find(|g| g.0.dot(*n) > 0.999) {
            Some(g) => g.1 += a,
            None if room => groups.push((*n, *a)),
            None => {}
        }
    }
    groups.sort_by(|a, b| b.1.total_cmp(&a.1));
    groups.truncate(24);
    // La orientación actual va primero: en caso de empate no se mueve.
    let mut candidates = vec![DVec3::NEG_Z];
    candidates.extend(groups.iter().map(|g| g.0));
    candidates.extend([DVec3::Z, DVec3::X, DVec3::NEG_X, DVec3::Y, DVec3::NEG_Y]);
    let cost = |down: DVec3| {
        let floor = m.verts.iter().map(|v| v.dot(down)).fold(f64::MIN, f64::max);
        let top = m.verts.iter().map(|v| v.dot(down)).fold(f64::MAX, f64::min);
        let (mut contact, mut over) = (0.0, 0.0);
        for (n, a, p) in &faces {
            let d = n.dot(down);
            if d > 0.999 && p.iter().all(|v| floor - v.dot(down) < 0.05) {
                contact += a;
            } else if d > 0.72 {
                over += a * d;
            }
        }
        // Sin base de apoyo la pieza no se sostiene, por poco voladizo que tenga.
        over + 0.15 * (floor - top) * 10.0 - 0.3 * contact + if contact < 5.0 { 1e6 } else { 0.0 }
    };
    let mut best = (candidates[0], cost(candidates[0]));
    for c in candidates.into_iter().skip(1) {
        let k = cost(c);
        if k < best.1 - 1e-6 {
            best = (c, k);
        }
    }
    DQuat::from_rotation_arc(best.0.normalize(), DVec3::NEG_Z)
}
