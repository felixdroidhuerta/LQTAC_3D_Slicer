//! Laminador FDM: secciones, paredes, sólidos, puentes, relleno, soportes, balsa y adhesión.

pub mod fill;
pub mod multi;
pub mod poly;
pub mod support;
pub mod walls;

use crate::{
    gcode::bead_area,
    mesh::Mesh,
    heights::{self, Profile},
    profile::{FuzzySkin, Ironing, Overrides, Process, SeamPosition, Settings, SupportMode, SupportStyle},
    project::PartKind,
    Result,
};
use fill::{bridge_angle, scanlines, Edges};
use glam::DVec2;
use poly::{contains, difference, distance_to_edges, intersect, offset, open, union, union2, Poly};
use rayon::prelude::*;
use serde::Serialize;
use std::{collections::HashMap, f64::consts::PI};
use support::SupportLayer;
use multi::{Line, Tri};
use walls::Walls;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[repr(u8)]
pub enum Role {
    Skirt = 0,
    Brim,
    Support,
    SupportInterface,
    InnerWall,
    OuterWall,
    Sparse,
    Solid,
    Bottom,
    Top,
    Bridge,
    InternalBridge,
    GapFill,
    Ironing,
    /// Tramo de pared en el aire. Solo para mostrarlo: la trayectoria conserva su tipo.
    Overhang,
    PrimeTower,
}

impl Role {
    /// Etiquetas `;TYPE:` habituales, para que otros visores coloreen el G-code.
    pub fn type_name(self) -> &'static str {
        match self {
            Role::Skirt => "Skirt",
            Role::Brim => "Brim",
            Role::Support => "Support",
            Role::SupportInterface => "Support interface",
            Role::InnerWall => "Inner wall",
            Role::OuterWall => "Outer wall",
            Role::Sparse => "Sparse infill",
            Role::Solid => "Internal solid infill",
            Role::Bottom => "Bottom surface",
            Role::Top => "Top surface",
            Role::Bridge => "Bridge",
            Role::InternalBridge => "Internal Bridge",
            Role::GapFill => "Gap infill",
            Role::Ironing => "Ironing",
            Role::Overhang => "Overhang wall",
            Role::PrimeTower => "Prime tower",
        }
    }
}

/// Datos de un tramo cuando cambian a lo largo de la trayectoria.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seg {
    pub width: f64,
    /// Parte del ancho que queda en el aire: 0 (< 10 %), 1 (10-25), 2 (25-50), 3 (50-75),
    /// 4 (75-100) o 5 (del todo).
    pub overhang: u8,
}

#[derive(Clone, Debug)]
pub struct ToolPath {
    pub role: Role,
    /// En los bucles cerrados el primer punto se repite al final.
    pub pts: Vec<DVec2>,
    pub width: f64,
    /// Un elemento por tramo, o vacío si todos son iguales.
    pub segs: Vec<Seg>,
    /// Sección de plástico en mm², si no es la que corresponde al ancho.
    pub area: Option<f64>,
    /// Grosor de la capa a la que pertenece.
    pub height: f64,
    /// Índice en `Sliced::processes`.
    pub process: u16,
    /// Filamento, desde 1. 0: cualquiera.
    pub tool: u8,
    /// Relleno que se imprime con otro filamento para purgarlo.
    pub flush: bool,
}

impl ToolPath {
    pub fn new(role: Role, pts: Vec<DVec2>, width: f64) -> Self {
        ToolPath { role, pts, width, segs: vec![], area: None, height: 0.0, process: 0, tool: 0, flush: false }
    }

    pub fn seg(&self, i: usize) -> Seg {
        self.segs.get(i).copied().unwrap_or(Seg { width: self.width, overhang: 0 })
    }

    pub fn section(&self, i: usize) -> f64 {
        self.area.unwrap_or_else(|| bead_area(self.seg(i).width, self.height))
    }

    fn closed(&self) -> bool {
        self.pts[0] == self.pts[self.pts.len() - 1]
    }
}

#[derive(Clone, Debug)]
pub struct Layer {
    /// Altura de la boquilla (cara superior de la capa).
    pub z: f64,
    pub height: f64,
    pub paths: Vec<ToolPath>,
}

#[derive(Clone, Debug, Default)]
pub struct Sliced {
    pub layers: Vec<Layer>,
    /// Ajustes de cada trayectoria: el general y los que cambian objetos o modificadores.
    pub processes: Vec<Process>,
    pub warnings: Vec<String>,
}

/// Sección horizontal. Encadena por la arista de malla que cruza cada segmento, de modo que en
/// una malla cerrada los contornos cierran exactamente. Devuelve también los bucles abiertos.
fn section(mesh: &Mesh, tris: &[u32], z: f64) -> (Vec<Poly>, usize) {
    // Varias entradas por arista: dos cuerpos pueden tocarse justo en ella.
    let mut next: HashMap<(u32, u32), Vec<((u32, u32), DVec2)>> = HashMap::with_capacity(tris.len());
    for &ti in tris {
        let t = mesh.tris[ti as usize];
        let (mut start, mut end) = (None, None);
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let (pa, pb) = (mesh.verts[a as usize], mesh.verts[b as usize]);
            let (ua, ub) = (pa.z >= z, pb.z >= z);
            if ua == ub {
                continue;
            }
            let key = (a.min(b), a.max(b));
            // Interpolar siempre en el mismo sentido da el mismo punto en los dos triángulos.
            let (lo, hi) = (mesh.verts[key.0 as usize], mesh.verts[key.1 as usize]);
            let p = lo.lerp(hi, (z - lo.z) / (hi.z - lo.z)).truncate();
            if ua { start = Some((key, p)) } else { end = Some((key, p)) }
        }
        if let (Some((s, p)), Some((e, _))) = (start, end) {
            next.entry(s).or_default().push((e, p));
        }
    }
    let mut polys = Vec::new();
    let mut opened = 0;
    while let Some(&first) = next.keys().next() {
        let mut poly = Vec::new();
        let mut key = first;
        while let Some(list) = next.get_mut(&key) {
            let Some((n, p)) = list.pop() else { break };
            if list.is_empty() {
                next.remove(&key);
            }
            poly.push(p);
            key = n;
            if key == first {
                break;
            }
        }
        if key != first {
            opened += 1;
        }
        if poly.len() >= 3 {
            polys.push(poly);
        }
    }
    (polys, opened)
}

/// Ordena por cercanía, invirtiendo líneas si conviene. Los bucles cerrados no se invierten.
fn order(mut items: Vec<ToolPath>, pos: &mut DVec2) -> Vec<ToolPath> {
    let mut out = Vec::with_capacity(items.len());
    while !items.is_empty() {
        let mut best = (0, false, f64::MAX);
        for (i, p) in items.iter().enumerate() {
            let (s, e) = (p.pts[0], p.pts[p.pts.len() - 1]);
            let ds = pos.distance_squared(s);
            if ds < best.2 {
                best = (i, false, ds);
            }
            let de = pos.distance_squared(e);
            if de < best.2 {
                best = (i, true, de);
            }
        }
        let mut p = items.swap_remove(best.0);
        if best.1 && !p.closed() {
            p.pts.reverse();
            p.segs.reverse();
        }
        *pos = p.pts[p.pts.len() - 1];
        out.push(p);
    }
    out
}

fn close_loop(mut p: Poly, start: usize) -> Poly {
    p.rotate_left(start);
    p.push(p[0]);
    p
}

/// Límites de la zona sostenida por la capa inferior según la parte en el aire que se admite.
struct Ground([Edges; 5]);

impl Ground {
    const PARTS: [f64; 5] = [0.1, 0.25, 0.5, 0.75, 0.999];

    fn new(lower: &[Poly], w: f64) -> Self {
        Ground(Self::PARTS.map(|f| Edges::new(&offset(lower, (f - 0.5) * w))))
    }

    /// Divide la trayectoria donde cambia su apoyo.
    fn grade(&self, p: ToolPath) -> ToolPath {
        let mut out = ToolPath { pts: vec![p.pts[0]], segs: vec![], ..p.clone() };
        let mut cuts = Vec::new();
        for (i, w) in p.pts.windows(2).enumerate() {
            cuts.clear();
            self.0.iter().for_each(|e| e.hits(w[0], w[1], &mut cuts));
            cuts.push(1.0);
            cuts.sort_by(f64::total_cmp);
            let len = w[0].distance(w[1]);
            let mut from = 0.0;
            for &t in &cuts {
                // Los trozos minúsculos se suman al siguiente.
                if (t - from) * len < 0.05 && t < 1.0 {
                    continue;
                }
                let mid = w[0].lerp(w[1], (from + t) / 2.0);
                let overhang = self.0.iter().position(|e| e.contains(mid)).unwrap_or(5) as u8;
                out.pts.push(if t == 1.0 { w[1] } else { w[0].lerp(w[1], t) });
                out.segs.push(Seg { overhang, ..p.seg(i) });
                from = t;
            }
        }
        out
    }
}

#[derive(Clone, Copy)]
struct Ctx<'a> {
    q: &'a Process,
    process: u16,
    nozzle: f64,
    height: f64,
    /// Altura media de la capa.
    z: f64,
    first: bool,
    tool: u8,
    /// Pintura de esta capa.
    marks: Option<&'a Marks>,
}

/// Pintura de costura y piel rugosa en una capa.
#[derive(Clone, Debug, Default)]
struct Marks {
    seam: Vec<Line>,
    no_seam: Vec<Line>,
    fuzzy: Vec<Line>,
}

/// Zonas de una isla antes de trazar el relleno.
struct Island {
    /// Un punto del contorno, para elegir la isla más cercana.
    at: DVec2,
    walls: Walls,
    /// Ajustes de las paredes.
    process: u16,
    tool: u8,
    fills: Vec<Fill>,
}

/// Interior de una isla con unos mismos ajustes.
#[derive(Default)]
struct Fill {
    process: u16,
    tool: u8,
    sparse: Vec<Poly>,
    solid: Vec<Poly>,
    top: Vec<Poly>,
    bottom: Vec<Poly>,
    /// Zonas sobre el aire, con la dirección de sus líneas.
    bridges: Vec<(Vec<Poly>, f64)>,
}

impl Ctx<'_> {
    fn width(&self, role: Role) -> f64 {
        let q = self.q;
        let own = match role {
            _ if self.first && q.first_layer_line_width > 0.0 => q.first_layer_line_width,
            Role::OuterWall => q.outer_wall_line_width,
            Role::InnerWall | Role::GapFill => q.inner_wall_line_width,
            Role::Sparse => q.infill_line_width,
            Role::Solid | Role::Bottom | Role::InternalBridge => q.solid_line_width,
            Role::Top => q.top_line_width,
            Role::Support | Role::SupportInterface => q.support_line_width,
            _ => 0.0,
        };
        if own > 0.0 { own } else { q.line_width }
    }

    /// Lo que se solapan dos cordones contiguos para que sus bordes redondeados no dejen hueco.
    fn delta(&self) -> f64 {
        self.height * (1.0 - PI / 4.0)
    }

    fn spacing(&self, role: Role) -> f64 {
        self.width(role) - self.delta()
    }

    fn path(&self, role: Role, pts: Vec<DVec2>) -> ToolPath {
        ToolPath::new(role, pts, self.width(role))
    }

    fn lines(&self, area: &[Poly], angle: f64, step: f64, role: Role, pos: &mut DVec2) -> Vec<ToolPath> {
        order(scanlines(area, angle, step, 0.0).into_iter().map(|l| self.path(role, l.to_vec())).collect(), pos)
    }

    /// Relleno de una zona, solapado con lo que la rodea.
    fn fill(&self, area: &[Poly], role: Role, layer: usize, pos: &mut DVec2) -> Vec<ToolPath> {
        let q = self.q;
        let s = self.spacing(role);
        let area = offset(area, -s / 2.0 + self.width(role) * q.infill_overlap / 100.0);
        if area.is_empty() {
            return vec![];
        }
        let angle = q.infill_angle.to_radians();
        if role == Role::Sparse {
            let density = q.infill_density / 100.0;
            if density <= 0.0 {
                return vec![];
            }
            return fill::sparse(&area, q.infill_pattern, s / density, angle, layer, self.z)
                .into_iter()
                .flat_map(|group| order(group.into_iter().map(|l| self.path(role, l)).collect(), pos))
                .collect();
        }
        if q.concentric_surfaces && matches!(role, Role::Top | Role::Bottom) {
            return order(fill::concentric(&area, s).into_iter().map(|l| self.path(role, l)).collect(), pos);
        }
        self.lines(&area, angle + if layer % 2 == 0 { 0.0 } else { PI / 2.0 }, s, role, pos)
    }

    /// Bucles con la costura en su sitio, junto a las líneas sueltas de ancho variable.
    fn loops(&self, ps: Vec<(Poly, Role, f64)>, beads: Vec<ToolPath>, layer: usize, pos: &mut DVec2) -> Vec<ToolPath> {
        let seam = self.q.seam;
        let items = ps
            .into_iter()
            .enumerate()
            .map(|(k, (mut p, role, width))| {
                let marks = self.marks.filter(|m| role == Role::OuterWall && !(m.seam.is_empty() && m.no_seam.is_empty()));
                if let Some(start) = marks.and_then(|m| painted_seam(&mut p, m, width)) {
                    return ToolPath::new(role, close_loop(p, start), width);
                }
                let start = match (role, seam) {
                    (Role::OuterWall, SeamPosition::Aligned) => {
                        (0..p.len()).max_by(|&a, &b| (p[a].y + p[a].x * 1e-3).total_cmp(&(p[b].y + p[b].x * 1e-3))).unwrap()
                    }
                    (Role::OuterWall, SeamPosition::Random) => {
                        // Pseudoaleatorio determinista: el mismo modelo da el mismo G-code.
                        let h = (layer as u64 * 1_000_003 + k as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                        (h >> 33) as usize % p.len()
                    }
                    _ => (0..p.len()).min_by(|&a, &b| pos.distance_squared(p[a]).total_cmp(&pos.distance_squared(p[b]))).unwrap(),
                };
                ToolPath::new(role, close_loop(p, start), width)
            })
            .chain(beads)
            .collect();
        order(items, pos)
    }

    fn tag(&self, paths: &mut [ToolPath]) {
        for p in paths {
            (p.height, p.process) = (self.height, self.process);
            let q = self.q;
            let own = match p.role {
                Role::Support => (q.support_filament, 0),
                Role::SupportInterface => (q.support_interface_filament, q.support_filament),
                Role::InnerWall | Role::OuterWall | Role::GapFill => (q.wall_filament, self.tool),
                Role::Sparse => (q.infill_filament, self.tool),
                Role::Solid | Role::InternalBridge => (q.solid_filament, self.tool),
                _ => (0, self.tool),
            };
            p.tool = if own.0 > 0 { own.0 } else { own.1 };
        }
    }

    fn walls(&self, isl: &[Poly]) -> Island {
        let q = self.q;
        let walls = walls::walls(isl, q.wall_loops, self.width(Role::OuterWall), self.width(Role::InnerWall), self.delta(), q.variable_walls);
        Island { at: isl[0][0], walls, process: self.process, tool: self.tool, fills: vec![] }
    }

    /// Reparte el interior de una isla en sólidos, puentes y relleno.
    fn inside(&self, region: Vec<Poly>, slices: &[Vec<Poly>], i: usize) -> Fill {
        let q = self.q;
        let w = self.width(Role::InnerWall);
        let mut out = Fill { process: self.process, tool: self.tool, ..Default::default() };
        if region.is_empty() {
            return out;
        }
        let neighbour = |j: i64| -> &[Poly] { usize::try_from(j).ok().and_then(|j| slices.get(j)).map_or(&[], |v| v) };
        let mut sparse = if q.infill_density >= 100.0 { vec![] } else { region.clone() };
        for k in 1..=q.top_shell_layers as i64 {
            sparse = intersect(&sparse, neighbour(i as i64 + k));
        }
        for k in 1..=q.bottom_shell_layers as i64 {
            sparse = intersect(&sparse, neighbour(i as i64 - k));
        }
        // Los sólidos se amplían un poco para apoyarse en el relleno y se ignoran astillas.
        let solid = open(&difference(&region, &sparse), w * 0.3);
        let solid = intersect(&offset(&solid, w * 2.0), &region);
        out.sparse = open(&difference(&region, &solid), w * 0.5);
        let exposed = |j: i64, n: u32| {
            if n == 0 { vec![] } else { intersect(&open(&difference(&region, neighbour(j)), w * 0.3), &solid) }
        };
        out.top = exposed(i as i64 + 1, q.top_shell_layers);
        out.bottom = difference(&exposed(i as i64 - 1, q.bottom_shell_layers), &out.top);
        out.solid = difference(&difference(&solid, &out.top), &out.bottom);
        if i > 0 {
            // Lo que queda sobre el aire se tiende como un puente, apoyado un poco a cada lado.
            let below = &slices[i - 1];
            for air in poly::islands(&open(&difference(&region, below), w)) {
                let area = intersect(&offset(&air, 1.2), &region);
                let angle = bridge_angle(&area, below);
                for a in [&mut out.sparse, &mut out.solid, &mut out.top, &mut out.bottom] {
                    *a = difference(a, &area);
                }
                out.bridges.push((area, angle));
            }
        }
        out
    }

    /// Paredes de una isla.
    fn contour(&self, walls: Walls, i: usize, ground: Option<&Ground>, pos: &mut DVec2) -> Vec<ToolPath> {
        let q = self.q;
        let (outer, inner): (Vec<_>, Vec<_>) = walls.loops.into_iter().partition(|l| l.1 == Role::OuterWall);
        let (outer_beads, inner_beads): (Vec<_>, Vec<_>) = walls.beads.into_iter().partition(|b| b.role == Role::OuterWall);
        let mut groups = [(inner, inner_beads), (outer, outer_beads)];
        if q.outer_wall_first {
            groups.reverse();
        }
        let mut out = Vec::new();
        for (loops, beads) in groups {
            out.extend(self.loops(loops, beads, i, pos).into_iter().map(|p| match ground {
                Some(g) if q.slow_overhangs => g.grade(p),
                _ => p,
            }));
        }
        let all = q.fuzzy_skin;
        let marks = self.marks.map(|m| &m.fuzzy[..]).unwrap_or_default();
        if (all != FuzzySkin::None || !marks.is_empty()) && (q.fuzzy_first_layer || i > 0) {
            for (k, p) in out.iter_mut().enumerate().filter(|(_, p)| p.role == Role::OuterWall && p.closed() && p.segs.windows(2).all(|s| s[0].width == s[1].width)) {
                let hole = poly::area(&p.pts) < 0.0;
                let whole = all == FuzzySkin::All || (all == FuzzySkin::External && !hole);
                let reach = p.width * 0.5 + 0.15;
                if whole || p.pts.windows(2).any(|w| marks.iter().any(|m| multi::near(&[(w[0], w[1])], (m.0 + m.1) / 2.0, reach))) {
                    p.pts = multi::roughen(&p.pts, q.fuzzy_thickness, q.fuzzy_point_distance, (i * 7919 + k + 1) as u64, |v| whole || multi::near(marks, v, reach));
                    // Con la forma cambiada, el apoyo calculado ya no corresponde a cada tramo.
                    p.segs.clear();
                }
            }
        }
        self.tag(&mut out);
        out
    }

    /// Trayectorias del interior. `hollow` es el relleno disperso de la capa inferior.
    fn paths(&self, isl: Fill, i: usize, hollow: &[Poly], last: bool, pos: &mut DVec2) -> Vec<ToolPath> {
        let q = self.q;
        let mut out = Vec::new();
        // El primer sólido sobre relleno disperso cuelga entre sus líneas.
        let hanging = if hollow.is_empty() { vec![] } else { open(&intersect(&isl.solid, hollow), self.width(Role::Solid)) };
        let solid = if hanging.is_empty() { isl.solid } else { difference(&isl.solid, &hanging) };
        out.extend(self.fill(&isl.sparse, Role::Sparse, i, pos));
        let flow = q.bridge_flow / 100.0;
        for mut p in self.fill(&hanging, Role::InternalBridge, i, pos) {
            p.area = Some(bead_area(p.width, self.height) * flow);
            out.push(p);
        }
        out.extend(self.fill(&solid, Role::Solid, i, pos));
        out.extend(self.fill(&isl.bottom, Role::Bottom, i, pos));
        for (area, angle) in &isl.bridges {
            // Un hilo grueso es redondo, con el diámetro de la boquilla; si no, un cordón normal.
            let d = self.nozzle;
            let (step, width, section) = if q.thick_bridges {
                (d + 0.05, d * flow.sqrt(), PI / 4.0 * d * d * flow)
            } else {
                let w = self.width(Role::Bridge);
                (self.spacing(Role::Bridge), w, bead_area(w, self.height) * flow)
            };
            let area = offset(area, -step / 2.0 + width * q.infill_overlap / 100.0);
            for p in self.lines(&area, *angle, step, Role::Bridge, pos) {
                out.push(ToolPath { width, area: Some(section), ..p });
            }
        }
        out.extend(self.fill(&isl.top, Role::Top, i, pos));
        if q.ironing == Ironing::Top || (q.ironing == Ironing::Topmost && last) {
            // Pasadas muy juntas con poco plástico, en la misma dirección que la superficie.
            let area = offset(&isl.top, -self.width(Role::Top) / 2.0);
            let angle = q.infill_angle.to_radians() + if i % 2 == 0 { 0.0 } else { PI / 2.0 };
            for p in self.lines(&area, angle, q.ironing_spacing, Role::Ironing, pos) {
                out.push(ToolPath { width: q.ironing_spacing, area: Some(q.ironing_spacing * self.height * q.ironing_flow / 100.0), ..p });
            }
        }
        self.tag(&mut out);
        out
    }

    fn support(&self, l: &SupportLayer, pos: &mut DVec2) -> Vec<ToolPath> {
        let q = self.q;
        let (w, s) = (self.width(Role::Support), self.spacing(Role::Support));
        let mut out = Vec::new();
        if !l.tree.is_empty() {
            let mut loops = offset(&l.tree, -w / 2.0);
            loops.extend(offset(&l.tree, -w / 2.0 - s));
            out.extend(self.loops(loops.into_iter().map(|p| (p, Role::Support, w)).collect(), vec![], 0, pos));
            if self.first {
                out.extend(self.lines(&offset(&l.tree, -w - s), 0.0, s / 0.7, Role::Support, pos));
            }
        }
        // Dirección constante: las líneas se apilan y forman paredes.
        for (a, role, density, angle) in [
            (&l.base, Role::Support, q.support_density, 0.0),
            (&l.interface, Role::SupportInterface, q.support_interface_density, PI / 2.0),
        ] {
            if density > 0.0 {
                out.extend(self.lines(&offset(a, -w / 2.0), angle, s / (density / 100.0), role, pos));
            }
        }
        self.tag(&mut out);
        out
    }
}

/// Volumen de un objeto que no es una pieza normal, o que tiene ajustes propios.
#[derive(Clone, Debug)]
pub struct Volume {
    pub kind: PartKind,
    pub mesh: Mesh,
    pub process: Overrides,
    pub filament: u8,
}

/// Objeto listo para laminar, en coordenadas de máquina.
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub name: String,
    /// Todas las piezas sólidas. Puede contener cuerpos que se solapan: se unen capa a capa.
    pub mesh: Mesh,
    pub process: Overrides,
    /// Altura de capa variable; vacío si es constante.
    pub heights: Profile,
    pub volumes: Vec<Volume>,
    /// Filamento de la pieza; 0 equivale a 1.
    pub filament: u8,
    /// Caras pintadas por canal, en el orden de `paint::Channel`: estado y triángulo.
    pub paint: [Vec<(u8, Tri)>; 4],
}

/// Lamina mallas sueltas con los mismos ajustes.
pub fn slice(objects: &[(String, Mesh)], s: &Settings) -> Result<Sliced> {
    let items: Vec<Item> = objects.iter().map(|(n, m)| Item { name: n.clone(), mesh: m.clone(), ..Default::default() }).collect();
    slice_items(&items, s)
}

/// Contornos de una malla a cada altura y número de bucles que no cerraban.
fn sections(m: &Mesh, mids: &[f64]) -> Vec<(Vec<Poly>, usize)> {
    let mut buckets: Vec<Vec<u32>> = vec![vec![]; mids.len()];
    for (ti, t) in m.tris.iter().enumerate() {
        let zs = m.tri(*t).map(|v| v.z);
        let (lo, hi) = (zs[0].min(zs[1]).min(zs[2]), zs[0].max(zs[1]).max(zs[2]));
        let from = mids.partition_point(|&z| z <= lo);
        for (_, bucket) in mids.iter().zip(&mut buckets).skip(from).take_while(|(z, _)| **z <= hi) {
            bucket.push(ti as u32);
        }
    }
    buckets.par_iter().zip(mids).map(|(tris, &z)| {
        let (polys, opened) = section(m, tris, z);
        (union(&polys), opened)
    }).collect()
}

/// Sección de una malla por el plano Z = `z`.
pub fn cross_section(m: &Mesh, z: f64) -> Vec<Poly> {
    sections(m, &[z]).remove(0).0
}

/// Ajustes en uso, sin repetir.
struct Table(Vec<Process>);

impl Table {
    fn add(&mut self, p: Process) -> u16 {
        let i = self.0.iter().position(|q| *q == p).unwrap_or_else(|| {
            self.0.push(p);
            self.0.len() - 1
        });
        i as u16
    }
}

/// Objetos con la misma rejilla de capas, soportes y adhesión.
struct Group<'a> {
    items: Vec<(&'a Item, u16)>,
}

/// Contorno de un objeto en cada capa y las zonas con ajustes propios; ganan las últimas.
struct Body {
    slices: Vec<Vec<Poly>>,
    process: u16,
    zones: Vec<(u16, Vec<Vec<Poly>>)>,
    tool: u8,
    /// Reparto por filamento.
    tools: Vec<(u8, Vec<Vec<Poly>>)>,
    marks: Vec<Marks>,
}

/// Reparte un área entre zonas; ganan las últimas y lo que sobra es de `base`.
fn split_zones<T: Copy + PartialEq>(area: &[Poly], base: T, zones: &[(T, Vec<Vec<Poly>>)], i: usize) -> Vec<(T, Vec<Poly>)> {
    let mut rest = area.to_vec();
    let mut out: Vec<(T, Vec<Poly>)> = Vec::new();
    let mut add = |k: T, p: Vec<Poly>| match out.iter_mut().find(|o| o.0 == k) {
        Some(o) => o.1 = union2(&o.1, &p),
        None => out.push((k, p)),
    };
    for (k, z) in zones.iter().rev() {
        let own = intersect(&rest, &z[i]);
        if poly::total_area(&own) >= 0.01 {
            rest = difference(&rest, &z[i]);
            add(*k, own);
        }
    }
    if !rest.is_empty() {
        add(base, rest);
    }
    out
}

impl Body {
    /// Reparto de la capa `i` por ajustes y filamento.
    fn zones_at(&self, i: usize) -> Vec<(u16, u8, Vec<Poly>)> {
        split_zones(&self.slices[i], self.process, &self.zones, i)
            .into_iter()
            .flat_map(|(p, area)| {
                let mut list = split_zones(&area, self.tool, &self.tools, i);
                // Una esquirla sin color en la que no cabe una línea no justifica un cambio de filamento.
                if list.len() > 1 {
                    if let Some(k) = list.iter().position(|x| x.0 == self.tool && open(&x.1, 0.2).is_empty()) {
                        let scrap = list.swap_remove(k).1;
                        let big = list.iter_mut().max_by(|a, b| poly::total_area(&a.1).total_cmp(&poly::total_area(&b.1)));
                        big.into_iter().for_each(|b| b.1 = union2(&b.1, &scrap));
                    }
                }
                list.into_iter().map(move |(t, a)| (p, t, a))
            })
            .collect()
    }
}

/// Costura pintada: elige el punto de inicio y, si hace falta, lo añade al contorno.
fn painted_seam(p: &mut Poly, m: &Marks, w: f64) -> Option<usize> {
    let n = p.len();
    let on = |a: DVec2, b: DVec2, q: DVec2| {
        let v = b - a;
        a + v * ((q - a).dot(v) / v.length_squared().max(1e-18)).clamp(0.0, 1.0)
    };
    let nearest = |q: DVec2| (0..n).map(|k| (k, on(p[k], p[(k + 1) % n], q))).min_by(|x, y| x.1.distance_squared(q).total_cmp(&y.1.distance_squared(q)));
    // Los tramos pintados que pertenecen a este contorno, con su longitud.
    let mine: Vec<(DVec2, f64)> = m.seam.iter().map(|l| ((l.0 + l.1) / 2.0, l.0.distance(l.1))).filter(|c| nearest(c.0).is_some_and(|x| x.1.distance(c.0) < w)).collect();
    if !mine.is_empty() {
        let total: f64 = mine.iter().map(|c| c.1).sum();
        let mean = mine.iter().map(|c| c.0 * c.1).sum::<DVec2>() / total;
        // El tramo más cercano al centro de lo pintado: la costura queda en medio.
        let best = mine.iter().min_by(|a, b| a.0.distance_squared(mean).total_cmp(&b.0.distance_squared(mean)))?.0;
        let (k, q) = nearest(best)?;
        p.insert(k + 1, q);
        return Some(k + 1);
    }
    if m.no_seam.is_empty() {
        return None;
    }
    // Lo más atrás posible fuera de la zona prohibida.
    let mut spots = Vec::new();
    for k in 0..n {
        let (a, b) = (p[k], p[(k + 1) % n]);
        let steps = a.distance(b).ceil().max(1.0) as usize;
        spots.extend((0..steps).map(|j| (k, j, a.lerp(b, j as f64 / steps as f64))).filter(|s| !multi::near(&m.no_seam, s.2, w)));
    }
    let (k, j, q) = spots.into_iter().max_by(|a, b| (a.2.y + a.2.x * 1e-3).total_cmp(&(b.2.y + b.2.x * 1e-3)))?;
    if j == 0 {
        return Some(k);
    }
    p.insert(k + 1, q);
    Some(k + 1)
}

pub fn slice_items(items: &[Item], s: &Settings) -> Result<Sliced> {
    s.validate()?;
    if items.is_empty() {
        return Err("No hay nada que laminar: la placa está vacía.".into());
    }
    let mut table = Table(vec![s.process.clone()]);
    let own = |base: &Process, o: &Overrides, name: &str| -> Result<Process> {
        let p = base.with(o)?;
        let set = Settings { process: p, ..s.clone() };
        set.validate().map_err(|e| format!("«{name}»: {e}"))?;
        Ok(set.process)
    };
    let mut warnings = Vec::new();
    let mut groups: Vec<(Process, &Profile, Group)> = Vec::new();
    for it in items {
        let name = &it.name;
        let q = own(&s.process, &it.process, name)?;
        let b = it.mesh.bounds().ok_or_else(|| format!("«{name}» está vacío."))?;
        if b.min[0] < -1e-6 || b.min[1] < -1e-6 || b.max[0] > s.printer.bed_x + 1e-6 || b.max[1] > s.printer.bed_y + 1e-6 {
            return Err(format!("«{name}» se sale de la placa ({:.0} × {:.0} mm).", s.printer.bed_x, s.printer.bed_y));
        }
        if b.max[2] + raft_height(&q) > s.printer.max_z {
            return Err(format!("«{name}» necesita {:.1} mm de alto y la impresora admite {:.1} mm.", b.max[2] + raft_height(&q), s.printer.max_z));
        }
        if b.min[2] > 0.05 {
            return Err(format!("«{name}» flota a {:.2} mm de la placa. Usa «Distribuir en placa» o apóyalo en una cara.", b.min[2]));
        }
        if !it.mesh.report().watertight {
            warnings.push(format!("«{name}» no es un sólido cerrado: el resultado puede tener defectos."));
        }
        let key = q.object_part();
        let p = table.add(q);
        match groups.iter_mut().find(|g| g.0 == key && *g.1 == it.heights) {
            Some(g) => g.2.items.push((it, p)),
            None => groups.push((key, &it.heights, Group { items: vec![(it, p)] })),
        }
    }
    let mut layers: Vec<Layer> = Vec::new();
    for g in 0..groups.len() {
        let others: Vec<&Mesh> = groups.iter().enumerate().filter(|(k, _)| *k != g).flat_map(|(_, o)| o.2.items.iter().map(|i| &i.0.mesh)).collect();
        layers.extend(slice_group(&groups[g].2, &others, &mut table, &own, s, &mut warnings)?);
    }
    // Con alturas distintas las capas se intercalan: siempre se imprime de abajo arriba.
    layers.sort_by(|a, b| a.z.total_cmp(&b.z));
    let mut merged: Vec<Layer> = Vec::with_capacity(layers.len());
    for l in layers {
        match merged.last_mut().filter(|m| l.z - m.z < 1e-4) {
            Some(m) => {
                m.height = m.height.max(l.height);
                m.paths.extend(l.paths);
            }
            None => merged.push(l),
        }
    }
    let mut layers = merged;
    if layers.iter().all(|l| l.paths.is_empty()) {
        return Err("El modelo es demasiado fino para esta boquilla: no ha salido ninguna trayectoria.".into());
    }
    let area = |pts: &[[f64; 2]]| -> Vec<Poly> { if pts.len() > 2 { vec![pts.iter().map(|p| DVec2::from_array(*p)).collect()] } else { vec![] } };
    let (shape, excluded) = (area(&s.printer.bed_shape), area(&s.printer.excluded));
    let outside = |p: &ToolPath| {
        let off = |q: DVec2| q.x < 0.0 || q.y < 0.0 || q.x > s.printer.bed_x || q.y > s.printer.bed_y
            || !shape.is_empty() && !contains(&shape, q) && distance_to_edges(&shape, q) > 0.05 || !excluded.is_empty() && contains(&excluded, q);
        // Una línea larga puede cruzar la zona reservada sin tener ningún extremo dentro.
        p.pts.iter().any(|q| off(*q)) || !excluded.is_empty() && p.pts.windows(2).any(|w| { let n = (w[0].distance(w[1]) / 2.0) as usize; (1..=n).any(|i| off(w[0].lerp(w[1], i as f64 / (n + 1) as f64))) })
    };
    // La falda es prescindible; el brim y los soportes, no.
    let skirt = skirt(&Ctx { q: &s.process, process: 0, nozzle: s.printer.nozzle_diameter, height: s.process.first_layer_height, z: 0.0, first: true, tool: 0, marks: None }, &layers[0]);
    if skirt.iter().any(outside) {
        warnings.push("La falda no cabe en la placa y se ha omitido.".into());
    } else {
        layers[0].paths.splice(0..0, skirt);
    }
    if layers.par_iter().any(|l| l.paths.iter().any(outside)) {
        return Err("Una pieza, el brim, la balsa o los soportes se salen de la placa o pisan su zona reservada. Mueve las piezas o redúcelos.".into());
    }
    multi::arrange(&mut layers, s, &mut warnings)?;
    warnings.dedup();
    Ok(Sliced { layers, processes: table.0, warnings })
}

type Own<'a> = dyn Fn(&Process, &Overrides, &str) -> Result<Process> + 'a;

fn slice_group(g: &Group, others: &[&Mesh], table: &mut Table, own: &Own, s: &Settings, warnings: &mut Vec<String>) -> Result<Vec<Layer>> {
    // Lo común a todo el grupo sale de cualquiera de sus objetos.
    let common = table.0[g.items[0].1 as usize].clone();
    let q = &common;
    let top = g.items.iter().filter_map(|i| i.0.mesh.bounds()).map(|b| b.max[2]).fold(0.0, f64::max);
    let grid = heights::grid(top, q.first_layer_height, q.layer_height, &g.items[0].0.heights);
    let count = grid.len();
    if count == 0 {
        return Err("Las piezas son más finas que la primera capa.".into());
    }
    if count > 20_000 {
        return Err("Son más de 20 000 capas. Revisa la escala del modelo o la altura de capa.".into());
    }
    let mids: Vec<f64> = grid.iter().map(|(z, h)| z - h / 2.0).collect();
    let join = |a: &mut Vec<Vec<Poly>>, m: &Mesh| {
        let add = sections(m, &mids);
        if a.is_empty() {
            *a = add.into_iter().map(|x| x.0).collect();
        } else {
            a.par_iter_mut().zip(add).for_each(|(a, b)| *a = union2(a, &b.0));
        }
    };

    let mut bodies: Vec<Body> = Vec::new();
    let (mut enforce, mut block) = (Vec::new(), Vec::new());
    for (it, process) in &g.items {
        let res = sections(&it.mesh, &mids);
        if res.iter().any(|(_, o)| *o > 0) {
            warnings.push(format!("«{}»: hay contornos abiertos que se han cerrado en línea recta.", it.name));
        }
        let mut hole = Vec::new();
        it.volumes.iter().filter(|v| v.kind == PartKind::Negative).for_each(|v| join(&mut hole, &v.mesh));
        let foot = if q.raft_layers > 0 { 0.0 } else { q.elephant_foot };
        let slices: Vec<Vec<Poly>> = res.into_par_iter().enumerate().map(|(i, (p, _))| {
            let p = hole.get(i).map_or(p.clone(), |h| difference(&p, h));
            let p = poly::simplify(&p, 0.005);
            if i == 0 { offset(&p, -foot) } else { p }
        }).collect();
        let base = table.0[*process as usize].clone();
        let mut zones = Vec::new();
        for kind in [PartKind::Solid, PartKind::Modifier] {
            for v in it.volumes.iter().filter(|v| v.kind == kind && !v.process.is_empty()) {
                let mut z = Vec::new();
                join(&mut z, &v.mesh);
                zones.push((table.add(own(&base, &v.process, &it.name)?), z));
            }
        }
        for v in &it.volumes {
            match v.kind {
                PartKind::SupportEnforcer => join(&mut enforce, &v.mesh),
                PartKind::SupportBlocker => join(&mut block, &v.mesh),
                _ => {}
            }
        }
        // Los colores solo cuentan si la impresora puede cambiar de filamento.
        let mut tools = Vec::new();
        let tool = it.filament.max(1);
        if s.printer.multi_material {
            let solids: Vec<&Volume> = it.volumes.iter().filter(|v| v.kind == PartKind::Solid).collect();
            if solids.iter().any(|v| v.filament != tool) {
                for v in solids {
                    let mut z = Vec::new();
                    join(&mut z, &v.mesh);
                    tools.push((v.filament, z));
                }
            }
            if !it.paint[0].is_empty() {
                tools.extend(multi::color_zones(&slices, &it.paint[0], &mids, [base.top_shell_layers as usize, base.bottom_shell_layers as usize], base.color_depth, base.line_width));
            }
        }
        for (state, list) in [(1, &mut enforce), (2, &mut block)] {
            if it.paint[1].iter().any(|f| f.0 == state) {
                let add = multi::under(&it.paint[1], state, &mids);
                if list.is_empty() {
                    *list = vec![vec![]; count];
                }
                list.par_iter_mut().zip(add).for_each(|(a, b)| *a = union2(a, &offset(&b, 0.2)));
            }
        }
        let mut marks = Vec::new();
        if !(it.paint[2].is_empty() && it.paint[3].is_empty()) {
            let lines = |k: usize, state: u8| multi::cuts(&it.paint[k], &mids).into_iter().map(move |l| l.into_iter().filter(|x| x.0 == state).map(|x| x.1).collect::<Vec<Line>>());
            marks = lines(2, 1).zip(lines(2, 2)).zip(lines(3, 1)).map(|((seam, no_seam), fuzzy)| Marks { seam, no_seam, fuzzy }).collect();
        }
        bodies.push(Body { slices, process: *process, zones, tool, tools, marks });
    }
    let table = &table.0;
    let plate: Vec<Vec<Poly>> = (0..count).into_par_iter().map(|i| union(&bodies.iter().flat_map(|o| o.slices[i].iter().cloned()).collect::<Vec<_>>())).collect();
    // Los objetos con otra rejilla también ocupan sitio.
    let mut rest: Vec<Vec<Poly>> = Vec::new();
    others.iter().for_each(|m| join(&mut rest, m));
    let overlap = (0..count).any(|i| {
        let own = poly::total_area(&plate[i]);
        bodies.iter().map(|o| poly::total_area(&o.slices[i])).sum::<f64>() - own > 0.5
            || rest.get(i).is_some_and(|r| poly::total_area(&intersect(r, &plate[i])) > 0.5)
    });
    if overlap {
        warnings.push("Hay objetos que se solapan en la placa.".into());
    }
    let solid: Vec<Vec<Poly>> = if rest.is_empty() { plate.clone() } else { plate.iter().zip(&rest).map(|(a, b)| union2(a, b)).collect() };

    // Voladizos: lo que sobresale de la capa inferior más de lo que permite el ángulo.
    let w = q.line_width;
    let auto = q.support != SupportMode::None;
    let overhang: Vec<Vec<Poly>> = (0..count)
        .into_par_iter()
        .map(|i| {
            if i == 0 {
                return vec![];
            }
            let reach = grid[i].1 / q.support_angle.max(1.0).to_radians().tan();
            let mut o = if auto { difference(&plate[i], &offset(&plate[i - 1], reach)) } else { vec![] };
            if let Some(e) = enforce.get(i) {
                // Dentro de un forzador se sostiene cualquier voladizo.
                o = union2(&o, &intersect(&difference(&plate[i], &plate[i - 1]), e));
            }
            if let Some(b) = block.get(i) {
                o = difference(&o, b);
            }
            // Con capas finas cada una sobresale muy poco: el umbral va con su altura.
            open(&o, (grid[i].1 * 0.25).min(0.1))
        })
        .collect();
    let supports: Vec<SupportLayer> = if !auto && enforce.is_empty() {
        // Una isla que nace en el aire no se puede imprimir sin soporte.
        let floating = (1..count).find(|&i| {
            poly::islands(&plate[i]).iter().any(|isl| {
                poly::area(&isl[0]) > 0.5 && intersect(isl, &plate[i - 1]).is_empty()
            })
        });
        if let Some(i) = floating {
            warnings.push(format!("A {:.1} mm de altura empieza una zona en el aire. Activa los soportes o cambia la orientación.", grid[i].0));
        }
        vec![]
    } else {
        match q.support_style {
            SupportStyle::Normal => support::normal(&solid, &overhang, q, &grid),
            SupportStyle::Tree => {
                let (l, lost) = support::tree(&solid, &overhang, q, &grid);
                if lost > 0 {
                    warnings.push("Hay voladizos a los que las ramas no llegan desde la placa. Usa soportes «En todas partes» o normales.".into());
                }
                l
            }
        }
    };

    let ctx = |i: usize, process: u16, tool: u8| Ctx {
        tool,
        marks: None,
        q: &table[process as usize],
        process,
        nozzle: s.printer.nozzle_diameter,
        height: grid[i].1,
        z: mids[i],
        first: i == 0 && q.raft_layers == 0,
    };
    let wall_parts: Vec<Process> = table.iter().map(Process::wall_part).collect();
    // Primero las zonas de cada capa: los puentes internos dependen de la inferior.
    let mut islands: Vec<Vec<(usize, Island)>> = (0..count)
        .into_par_iter()
        .map(|i| {
            let mut out = Vec::new();
            for (o, body) in bodies.iter().enumerate() {
                // Las zonas que solo cambian el relleno comparten las paredes del objeto.
                let mut contours: Vec<Vec<(u16, u8, Vec<Poly>)>> = Vec::new();
                for z in body.zones_at(i) {
                    match contours.iter_mut().find(|c| c[0].1 == z.1 && wall_parts[c[0].0 as usize] == wall_parts[z.0 as usize]) {
                        Some(c) => c.push(z),
                        None => contours.push(vec![z]),
                    }
                }
                let whole = contours.len() == 1;
                for c in contours {
                    let area = if whole { body.slices[i].clone() } else { c.iter().fold(vec![], |a, z| union2(&a, &z.2)) };
                    for isl in poly::islands(&area) {
                        let mut made = ctx(i, c[0].0, c[0].1).walls(&isl);
                        let region = std::mem::take(&mut made.walls.region);
                        for (p, t, z) in &c {
                            let part = if c.len() == 1 { region.clone() } else { intersect(&region, z) };
                            made.fills.push(ctx(i, *p, *t).inside(part, &body.slices, i));
                        }
                        out.push((o, made));
                    }
                }
            }
            out
        })
        .collect();
    let hollow: Vec<Vec<Poly>> = islands.iter().map(|l| l.iter().flat_map(|(_, p)| p.fills.iter().flat_map(|f| f.sparse.iter().cloned())).collect()).collect();
    let last: Vec<usize> = bodies.iter().map(|b| b.slices.iter().rposition(|l| !l.is_empty()).unwrap_or(0)).collect();
    let base = g.items[0].1;
    let mut layers: Vec<Layer> = islands
        .par_iter_mut()
        .enumerate()
        .map(|(i, todo)| {
            let c = ctx(i, base, bodies[0].tool);
            let mut pos = DVec2::ZERO;
            let mut paths = Vec::new();
            if i == 0 && q.raft_layers == 0 {
                paths.extend(brim(&c, &plate[0], &mut pos));
            }
            if let Some(l) = supports.get(i) {
                paths.extend(c.support(l, &mut pos));
            }
            let outer = c.width(Role::OuterWall);
            // Con paredes verticales no hay nada que graduar.
            let slow = todo.iter().any(|t| table[t.1.process as usize].slow_overhangs);
            let ground = (slow && i > 0 && !difference(&plate[i], &offset(&plate[i - 1], outer * 0.1)).is_empty())
                .then(|| Ground::new(&plate[i - 1], outer));
            let mut todo = std::mem::take(todo);
            while !todo.is_empty() {
                let near = (0..todo.len())
                    .min_by(|&a, &b| pos.distance_squared(todo[a].1.at).total_cmp(&pos.distance_squared(todo[b].1.at)))
                    .unwrap();
                let (o, isl) = todo.swap_remove(near);
                paths.extend(Ctx { marks: bodies[o].marks.get(i), ..ctx(i, isl.process, isl.tool) }.contour(isl.walls, i, ground.as_ref(), &mut pos));
                for f in isl.fills {
                    paths.extend(ctx(i, f.process, f.tool).paths(f, i, if i > 0 { &hollow[i - 1] } else { &[] }, last[o] == i, &mut pos));
                }
            }
            Layer { z: grid[i].0, height: c.height, paths }
        })
        .collect();

    let variable = q.variable_walls;
    let thin: f64 = (0..count).map(|i| poly::total_area(&difference(&plate[i], &open(&plate[i], if variable { w * 0.12 } else { w * 0.49 }))).max(0.0)).sum::<f64>()
        / plate.iter().map(|p| poly::total_area(p)).sum::<f64>().max(1e-9);
    if thin > 0.02 {
        warnings.push(format!("Un {:.0} % de la sección es más fino de lo que se puede imprimir ({:.2} mm) y se perderá.", thin * 100.0, if variable { w * 0.25 } else { w }));
    }
    if q.raft_layers > 0 {
        let foot = union2(&plate[0], &supports.first().map(|l| l.all()).unwrap_or_default());
        let lift = raft_height(q);
        layers.iter_mut().for_each(|l| l.z += lift);
        layers.splice(0..0, raft(&ctx(0, base, bodies[0].tool), &foot));
    }
    Ok(layers)
}

/// Altura a la que queda apoyada la pieza cuando hay balsa.
fn raft_height(q: &Process) -> f64 {
    if q.raft_layers == 0 { 0.0 } else { q.first_layer_height + (q.raft_layers - 1) as f64 * q.layer_height + q.raft_gap }
}

/// Capas de la balsa: una primera muy cerrada, un cuerpo abierto y la última maciza.
fn raft(base: &Ctx, foot: &[Poly]) -> Vec<Layer> {
    let q = base.q;
    let area = poly::simplify(&offset(&offset(foot, q.raft_expansion + 1.0), -1.0), 0.05);
    let n = q.raft_layers as usize;
    (0..n)
        .map(|i| {
            let c = Ctx { height: if i == 0 { q.first_layer_height } else { q.layer_height }, first: i == 0, ..*base };
            let mut pos = DVec2::ZERO;
            let top = i + 1 == n && n > 1;
            let (role, density) = if top { (Role::SupportInterface, 1.0) } else { (Role::Support, if i == 0 { 0.9 } else { 0.5 }) };
            let w = c.width(role);
            let mut paths = c.loops(offset(&area, -w / 2.0).into_iter().map(|p| (p, role, w)).collect(), vec![], i, &mut pos);
            let angle = if i % 2 == 0 { 0.0 } else { PI / 2.0 };
            paths.extend(c.lines(&offset(&area, -w), angle, c.spacing(role) / density, role, &mut pos));
            c.tag(&mut paths);
            Layer { z: q.first_layer_height + i as f64 * q.layer_height, height: c.height, paths }
        })
        .collect()
}

/// Anillos exteriores de unos contornos.
fn rings(ctx: &Ctx, ps: Vec<Poly>, role: Role, pos: &mut DVec2) -> Vec<ToolPath> {
    let w = ctx.width(role);
    let mut out = ctx.loops(ps.into_iter().filter(|p| poly::area(p) > 0.0).map(|p| (p, role, w)).collect(), vec![], 0, pos);
    ctx.tag(&mut out);
    out
}

fn brim(ctx: &Ctx, model: &[Poly], pos: &mut DVec2) -> Vec<ToolPath> {
    let q = ctx.q;
    let (w, s) = (ctx.width(Role::Brim), ctx.spacing(Role::Brim));
    let base: Vec<Poly> = model.iter().filter(|p| poly::area(p) > 0.0).cloned().collect();
    let loops = (q.brim_width / s).round() as usize;
    (0..loops).rev().flat_map(|k| rings(ctx, offset(&base, w / 2.0 + q.elephant_foot + k as f64 * s), Role::Brim, pos)).collect()
}

/// Falda alrededor de todo lo que toca la cama.
fn skirt(ctx: &Ctx, first: &Layer) -> Vec<ToolPath> {
    let hull = [convex_hull(first.paths.iter().flat_map(|p| p.pts.iter().copied()).collect())];
    let (w, s) = (ctx.width(Role::Skirt), ctx.spacing(Role::Skirt));
    let mut pos = DVec2::ZERO;
    (0..ctx.q.skirt_loops).flat_map(|k| rings(ctx, offset(&hull, w / 2.0 + 3.0 + k as f64 * s), Role::Skirt, &mut pos)).collect()
}

fn convex_hull(mut pts: Vec<DVec2>) -> Poly {
    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let half = |it: &mut dyn Iterator<Item = DVec2>| {
        let mut h: Poly = vec![];
        for p in it {
            while h.len() >= 2 && (h[h.len() - 1] - h[h.len() - 2]).perp_dot(p - h[h.len() - 1]) <= 0.0 {
                h.pop();
            }
            h.push(p);
        }
        h.pop();
        h
    };
    let mut hull = half(&mut pts.iter().copied());
    hull.extend(half(&mut pts.iter().rev().copied()));
    hull
}
