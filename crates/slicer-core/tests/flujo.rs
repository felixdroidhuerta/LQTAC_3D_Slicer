//! Pruebas del flujo completo con geometría de volumen conocido.

use glam::DVec3;
use slicer_core::{
    color::{analyze, SeparationClass},
    gcode, gview,
    paint::{Channel, Tool},
    joint::{self, JointKind, JointSpec},
    mesh::Mesh,
    ops::{self, BoolOp, Connector, ConnectorKind, ConnectorShape, CutSpec, Keep},
    extrude, font, heights, simplify, svg,
    profile::{InfillPattern, Ironing, Overrides, Settings, SupportMode, SupportStyle},
    project::{Face, Object, Part, PartKind, Project, Relief, Scene, Target},
    slice::{self, poly, Role},
    stl, threemf,
};

fn v(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

const BED: [f64; 2] = [220.0, 220.0];

fn close(a: f64, b: f64, rel: f64) {
    assert!((a - b).abs() <= rel * b.abs().max(1e-9), "{a} no se acerca a {b}");
}

/// Cilindro bicolor del MD: base coral de 20 mm y tapa turquesa de 20 mm, en contacto en z = 20.
fn bicolor() -> Vec<u8> {
    let parts = vec![
        Part::new("Base", Mesh::cylinder(20.0, 0.0, 20.0, 64), 2),
        Part::new("Tapa", Mesh::cylinder(20.0, 20.0, 40.0, 64), 1),
    ];
    let mut o = Object::new("Cilindro", parts);
    o.matrix = glam::DMat4::from_translation(v(100.0, 100.0, 0.0));
    threemf::write(&Scene { objects: vec![o], palette: vec!["#23D9D4".into(), "#FA7D70".into()], ..Default::default() }, BED).unwrap()
}

fn bicolor_project() -> (Project, u64) {
    let mut p = Project::default();
    p.import("cilindro.3mf", &bicolor(), &Settings::default()).unwrap();
    let id = p.view().objects[0].id;
    (p, id)
}

fn ids(p: &mut Project) -> Vec<u64> {
    p.view().objects.iter().map(|o| o.id).collect()
}

#[test]
fn solidos_base_cerrados() {
    let c = Mesh::cuboid(v(0., 0., 0.), v(10., 20., 30.));
    let r = c.report();
    assert!(r.watertight && r.shells == 1);
    close(r.volume_mm3, 6000.0, 1e-12);
    close(r.area_mm2, 2200.0, 1e-12);
    assert!(Mesh::cylinder(5.0, 0.0, 10.0, 64).report().watertight);
}

#[test]
fn stl_ida_y_vuelta_y_basura() {
    let c = Mesh::cylinder(5.0, 0.0, 10.0, 32);
    let back = stl::read(&stl::write(&c)).unwrap();
    assert!(back.report().watertight);
    close(back.volume(), c.volume(), 1e-5);
    for bad in [&b""[..], b"hola", b"solid x", &[0u8; 84], &[255u8; 200]] {
        assert!(stl::read(bad).is_err());
    }
}

#[test]
fn malla_abierta_se_detecta_y_se_repara() {
    let mut c = Mesh::cuboid(v(0., 0., 0.), v(10., 10., 10.));
    c.tris.truncate(10);
    let r = c.report();
    assert!(!r.watertight && r.open_edges == 4);
    let f = c.repaired().report();
    assert!(f.watertight);
    close(f.volume_mm3, 1000.0, 1e-9);
    c.flip();
    assert!(c.repaired().report().watertight);
}

#[test]
fn booleanas_y_corte() {
    let a = Mesh::cuboid(v(0., 0., 0.), v(10., 10., 10.));
    let b = Mesh::cuboid(v(5., 5., 5.), v(15., 15., 15.));
    close(ops::boolean(&a, &b, BoolOp::Union).unwrap().volume(), 1875.0, 1e-9);
    close(ops::boolean(&a, &b, BoolOp::Difference).unwrap().volume(), 875.0, 1e-9);
    close(ops::boolean(&a, &b, BoolOp::Intersection).unwrap().volume(), 125.0, 1e-9);
    let (up, down) = ops::cut(&a, v(0., 0., 3.), DVec3::Z).unwrap();
    close(up.volume(), 700.0, 1e-9);
    close(down.volume(), 300.0, 1e-9);
    // Una malla abierta da error, no un pánico.
    let mut open = a.clone();
    open.tris.pop();
    assert!(ops::boolean(&open, &b, BoolOp::Union).is_err());
}

#[test]
fn separacion_es_una_transaccion() {
    let (mut p, id) = bicolor_project();
    let before = p.view();
    assert_eq!(before.objects[0].analysis.class, SeparationClass::DiscreteColorVolumes);

    p.propose_separation(id, true).unwrap();
    assert_eq!(p.view().objects.len(), 2);
    assert!(p.slice(&Settings::default()).is_err(), "no se lamina una propuesta");
    p.cancel();
    assert_eq!(p.view().objects.len(), 1);
    assert_eq!(p.view().objects[0].parts[0].id, before.objects[0].parts[0].id);

    let reports = p.propose_separation(id, true).unwrap();
    assert!(reports.iter().all(|r| r.report.watertight && r.warnings.is_empty()));
    let total: f64 = reports.iter().map(|r| r.report.volume_mm3).sum();
    close(total, Mesh::cylinder(20.0, 0.0, 40.0, 64).volume(), 1e-9);
    assert!(p.commit(&Settings::default()).unwrap());
    let after = p.view();
    assert_eq!(after.objects.len(), 2);
    assert!(after.objects.iter().all(|o| o.bounds.unwrap().min[2].abs() < 1e-9), "ambas apoyadas en la placa");
    // Cada pieza conserva su filamento y su posición montada.
    assert_eq!(after.objects.iter().map(|o| o.parts[0].filament).collect::<Vec<_>>(), vec![1, 2]);
    assert!(after.objects.iter().all(|o| o.assembly == Some(before.objects[0].matrix)));
    p.undo().unwrap();
    assert_eq!(p.view().objects.len(), 1);
}

#[test]
fn solapes_gana_el_ultimo() {
    let parts = vec![
        Part::new("Bloque", Mesh::cuboid(v(0., 0., 0.), v(10., 10., 10.)), 1),
        Part::new("Inserto", Mesh::cuboid(v(3., 3., 5.), v(7., 7., 12.)), 2),
    ];
    let (objs, rep) = slicer_core::color::separate(&Object::new("x", parts), true).unwrap();
    close(rep[0].trimmed_mm3, 80.0, 1e-9);
    close(objs[0].local_mesh().unwrap().volume(), 920.0, 1e-9);
    close(objs[1].local_mesh().unwrap().volume(), 112.0, 1e-9);
}

#[test]
fn pintado_no_promete_separacion() {
    let mut part = Part::new("Pintado", Mesh::cuboid(v(0., 0., 0.), v(10., 10., 10.)), 1);
    let mut codes = vec![String::new(); 12];
    codes[3] = "8".into();
    part.paint = Some(std::sync::Arc::new(codes));
    let o = Object::new("p", vec![part]);
    assert_eq!(analyze(&o).class, SeparationClass::PaintedSurface);
    assert_eq!(analyze(&o).filaments, vec![1, 2]);
    assert!(slicer_core::color::separate(&o, true).is_err());
    // La pintura sobrevive a guardar y abrir.
    let (s, _) = threemf::read(&threemf::write(&Scene { objects: vec![o], palette: vec!["#111111".into(), "#222222".into()], ..Default::default() }, BED).unwrap()).unwrap();
    assert_eq!(analyze(&s.objects[0]).class, SeparationClass::PaintedSurface);
    assert_eq!(s.palette[1], "#222222");
}

#[test]
fn tresmf_conserva_todo() {
    let (mut p, id) = bicolor_project();
    p.propose_separation(id, true).unwrap();
    assert!(p.commit(&Settings::default()).unwrap());
    p.arrange(&Settings::default()).unwrap();
    let a = p.view();
    let mut q = Project::default();
    q.import("x.3mf", &p.save(&Settings::default()).unwrap(), &Settings::default()).unwrap();
    let b = q.view();
    assert_eq!(a.palette, b.palette);
    for (x, y) in a.objects.iter().zip(&b.objects) {
        assert_eq!((&x.name, x.parts[0].filament), (&y.name, y.parts[0].filament));
        for (m, n) in x.matrix.iter().zip(&y.matrix).chain(x.assembly.unwrap().iter().zip(&y.assembly.unwrap())) {
            assert!((m - n).abs() < 1e-9);
        }
        close(y.parts[0].report.volume_mm3, x.parts[0].report.volume_mm3, 1e-9);
    }
    assert!(threemf::read(b"PK\x03\x04basura").is_err());
}

#[test]
fn rosca_indexada_formulas() {
    let t = joint::indexed_thread(2.0, 9.0, 90.0, 1).unwrap();
    assert_eq!((t.lead_mm, t.turns, t.start_phase_degrees), (2.0, 4.5, 270.0));
    assert!(joint::indexed_thread(0.0, 1.0, 0.0, 1).is_err());
    assert!(joint::indexed_thread(1.0, 1.0, 0.0, 0).is_err());
}

const KINDS: [JointKind; 5] =
    [JointKind::ThreadIso, JointKind::ThreadAcme, JointKind::ThreadTrapezoidal, JointKind::Pin, JointKind::PinKeyed];

/// Macho y hembra no se tocan al montar, y sin holgura el hilo sí interfiere al desplazarlo.
#[test]
fn uniones_encajan_sin_interferencia() {
    let block = Mesh::cylinder(14.0, 0.0, 16.0, 64);
    for kind in KINDS {
        let spec = JointSpec { kind, ..Default::default() };
        let male = spec.male(0.0);
        let female = ops::boolean(&block, &spec.socket(), BoolOp::Difference).unwrap();
        assert!(male.report().watertight, "{kind:?}");
        assert!(female.report().watertight, "{kind:?}");
        let hit = ops::boolean(&male, &female, BoolOp::Intersection).unwrap().volume();
        // El flanco de carga apoya a propósito: solo se admite el error del facetado.
        assert!(hit / male.volume() < 0.004, "{kind:?}: interfieren {hit} mm³");
        if kind.is_thread() {
            // Medio paso más allá los filetes chocan de verdad: hay retención axial.
            let pulled = male.transformed(&glam::DMat4::from_translation(v(0., 0., 0.5 * spec.pitch_mm)));
            let grip = ops::boolean(&pulled, &female, BoolOp::Intersection).unwrap().volume();
            assert!(grip > 20.0 * hit.max(1.0), "{kind:?}: no retiene ({grip} frente a {hit})");
        }
    }
}

/// Girar una vuelta avanza exactamente un paso, también con varias entradas.
#[test]
fn la_rosca_avanza_un_paso_por_vuelta() {
    for starts in [1u32, 2] {
        let spec = JointSpec { starts, length_mm: 12.0, ..Default::default() };
        let block = Mesh::cylinder(14.0, 0.0, 30.0, 64);
        let female = ops::boolean(&block, &spec.socket(), BoolOp::Difference).unwrap();
        // Un cuarto de vuelta fuera, a derechas: sube un cuarto del avance (hacia −Z sale).
        let lead = spec.pitch_mm * starts as f64;
        let m = glam::DMat4::from_translation(v(0., 0., -lead / 4.0)) * glam::DMat4::from_rotation_z(-std::f64::consts::FRAC_PI_2);
        let male = spec.male(0.0).transformed(&m);
        let hit = ops::boolean(&male, &female, BoolOp::Intersection).unwrap().volume();
        assert!(hit / male.volume() < 0.004, "{starts} entradas: {hit} mm³");
    }
}

#[test]
fn union_completa_en_proyecto() {
    for kind in KINDS {
        let (mut p, id) = bicolor_project();
        p.propose_separation(id, true).unwrap();
        assert!(p.commit(&Settings::default()).unwrap());
        let o = ids(&mut p);
        let (cap, base) = (o[0], o[1]);
        let at = p.find_interface(base, cap).unwrap();
        assert!((at.center[2] - 20.0).abs() < 1e-6 && at.normal[2] > 0.999);
        assert!(at.max_radius_mm > 19.5 && at.max_radius_mm <= 20.0);
        let before = p.view();
        let spec = JointSpec { kind, ..Default::default() };
        p.propose_joint(base, cap, &spec, 0.2).unwrap();
        assert!(p.commit(&Settings::default()).unwrap());
        let after = p.view();
        assert!(after.objects.iter().all(|o| o.parts[0].report.watertight));
        assert!(after.objects[1].parts[0].report.volume_mm3 > before.objects[1].parts[0].report.volume_mm3 + 500.0);
        assert!(after.objects[0].parts[0].report.volume_mm3 < before.objects[0].parts[0].report.volume_mm3 - 500.0);
        p.undo().unwrap();
        assert_eq!(p.view().objects[0].parts[0].id, before.objects[0].parts[0].id);
    }
}

#[test]
fn uniones_imposibles_dan_error_y_no_cambian_nada() {
    let (mut p, id) = bicolor_project();
    p.propose_separation(id, true).unwrap();
    assert!(p.commit(&Settings::default()).unwrap());
    let o = ids(&mut p);
    let wide = JointSpec { diameter_mm: 39.0, ..Default::default() };
    let long = JointSpec { length_mm: 19.5, ..Default::default() };
    let loose = JointSpec { kind: JointKind::ThreadIso, pitch_mm: 1.0, clearance_mm: 0.5, ..Default::default() };
    for bad in [wide, long, loose] {
        assert!(p.propose_joint(o[1], o[0], &bad, 0.2).is_err());
    }
    assert!(p.view().pending.is_none());
    // Piezas que no se tocan.
    let mut q = Project::default();
    q.add_primitive("cube", &Settings::default()).unwrap();
    q.add_primitive("cube", &Settings::default()).unwrap();
    let o = ids(&mut q);
    assert!(q.find_interface(o[0], o[1]).is_err());
}

#[test]
fn kit_de_calibracion() {
    let kit = joint::calibration_kit([0.15, 0.20, 0.25]).unwrap();
    assert_eq!(kit.len(), 4);
    assert!(kit.iter().all(|(_, m)| m.report().watertight && m.report().shells == 1));
    // Más holgura, menos material.
    assert!(kit[1].1.volume() > kit[2].1.volume() && kit[2].1.volume() > kit[3].1.volume());
    let mut p = Project::default();
    p.add_calibration_kit([0.15, 0.2, 0.25], &Settings::default()).unwrap();
    assert!(p.slice(&Settings::default()).is_ok());
}

fn at_bed(m: Mesh) -> Vec<(String, Mesh)> {
    vec![("pieza".into(), m.transformed(&glam::DMat4::from_translation(v(100., 100., 0.))))]
}

fn bare() -> Settings {
    let mut s = Settings::default();
    s.process.skirt_loops = 0;
    s.process.elephant_foot = 0.0;
    s.filament.flow_ratio = 1.0;
    s
}

/// El plástico extruido de una pieza maciza coincide con su volumen.
#[test]
fn volumen_extruido_correcto() {
    for m in [Mesh::cuboid(v(0., 0., 0.), v(20., 20., 10.)), Mesh::cylinder(12.0, 0.0, 10.0, 96)] {
        let mut s = bare();
        s.process.infill_density = 100.0;
        let want = m.volume();
        let r = slice::slice(&at_bed(m), &s).unwrap();
        assert_eq!(r.layers.len(), 50);
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let (_, st) = gcode::generate(&r, &s).unwrap();
        close(st.volume_mm3, want, 0.04);
    }
}

#[test]
fn relleno_paredes_y_solidos() {
    let s = bare();
    let r = slice::slice(&at_bed(Mesh::cuboid(v(0., 0., 0.), v(20., 20., 10.))), &s).unwrap();
    let has = |i: usize, role| r.layers[i].paths.iter().any(|p| p.role == role);
    assert!(has(0, Role::Bottom) && !has(0, Role::Sparse));
    assert!(has(1, Role::Solid) && !has(1, Role::Bottom));
    assert!(has(25, Role::Sparse) && !has(25, Role::Solid) && !has(25, Role::Top));
    assert!(has(49, Role::Top) && !has(49, Role::Sparse));
    let walls = r.layers[25].paths.iter().filter(|p| matches!(p.role, Role::InnerWall | Role::OuterWall)).count();
    assert_eq!(walls, 3);
    // La pared exterior queda a media línea del borde: la pieza mide lo que debe.
    let outer = r.layers[25].paths.iter().find(|p| p.role == Role::OuterWall).unwrap();
    let max = outer.pts.iter().map(|p| p.x).fold(f64::MIN, f64::max);
    close(max + s.process.line_width / 2.0, 120.0, 1e-5);

    // La densidad pedida es la que sale, en todos los patrones.
    let grams = |pattern, density| {
        let mut s = bare();
        s.process.infill_pattern = pattern;
        s.process.infill_density = density;
        s.process.top_shell_layers = 0;
        s.process.bottom_shell_layers = 0;
        let r = slice::slice(&at_bed(Mesh::cuboid(v(0., 0., 0.), v(60., 60., 4.))), &s).unwrap();
        gcode::generate(&r, &s).unwrap().1.by_role_mm3["Sparse infill"]
    };
    for p in [InfillPattern::Rectilinear, InfillPattern::Grid, InfillPattern::Triangles, InfillPattern::Cubic, InfillPattern::Concentric, InfillPattern::Gyroid, InfillPattern::AlignedRectilinear, InfillPattern::TriHexagon, InfillPattern::Honeycomb, InfillPattern::TpmsD, InfillPattern::Hilbert] {
        close(grams(p, 20.0), 0.2 * 57.4 * 57.4 * 4.0, 0.08);
    }
}

#[test]
fn agujeros_y_soportes() {
    // Una mesa: pata central y tablero ancho.
    let table = ops::boolean(
        &Mesh::cuboid(v(8., 8., 0.), v(12., 12., 10.5)),
        &Mesh::cuboid(v(0., 0., 10.), v(20., 20., 12.)),
        BoolOp::Union,
    )
    .unwrap();
    let mut s = bare();
    let has_support = |r: &slice::Sliced, i: usize| r.layers[i].paths.iter().any(|p| matches!(p.role, Role::Support | Role::SupportInterface));
    assert!(!has_support(&slice::slice(&at_bed(table.clone()), &s).unwrap(), 10));
    s.process.support = SupportMode::BuildPlate;
    let r = slice::slice(&at_bed(table), &s).unwrap();
    assert!(has_support(&r, 0) && has_support(&r, 48));
    assert!(!has_support(&r, 49) && !has_support(&r, 52), "debe quedar una capa de aire");

    let ring = ops::boolean(&Mesh::cylinder(10.0, 0.0, 5.0, 64), &Mesh::cylinder(5.0, -1.0, 6.0, 64), BoolOp::Difference).unwrap();
    let r = slice::slice(&at_bed(ring), &bare()).unwrap();
    assert_eq!(r.layers[12].paths.iter().filter(|p| p.role == Role::OuterWall).count(), 2);
    let inside = r.layers[12].paths.iter().flat_map(|p| &p.pts).any(|p| p.distance(glam::DVec2::splat(100.0)) < 4.9);
    assert!(!inside, "hay trayectorias dentro del agujero");
}

#[test]
fn gcode_seguro() {
    let mut s = bare();
    s.process.brim_width = 4.0;
    let r = slice::slice(&at_bed(Mesh::cuboid(v(0., 0., 0.), v(20., 20., 10.))), &s).unwrap();
    let (g, st) = gcode::generate(&r, &s).unwrap();
    assert!(g.contains("M109 S215") && g.contains("M190 S60") && g.contains(";TYPE:Outer wall"));
    assert!(!g.contains('{'));
    let (mut e, mut z, mut retracted) = (0.0f64, 0.0f64, 0.0f64);
    let body = &g[g.find(";LAYER_CHANGE").unwrap()..g.find(";END").unwrap()];
    for l in body.lines().filter(|l| l.starts_with("G1")) {
        assert!(!l.contains("NaN") && !l.contains("inf"), "{l}");
        let get = |c: char| l.split(' ').find_map(|w| w.strip_prefix(c)).map(|v| v.parse::<f64>().unwrap());
        if let Some(v) = get('Z') { z = v }
        if let Some(v) = get('E') {
            e += v;
            if get('X').is_none() { retracted += v } else {
                assert!(retracted.abs() < 1e-9, "extruye con el filamento retraído");
                assert!(z <= 10.0 + 1e-9);
            }
        }
        for (c, max) in [('X', 220.0), ('Y', 220.0)] {
            assert!(get(c).is_none_or(|v| (0.0..=max).contains(&v)));
        }
    }
    close(e, st.filament_mm, 1e-3);
    assert!(st.time_s > 300.0 && st.time_s < 3600.0, "{} s", st.time_s);
}

/// Volúmenes que se solapan o se tocan en una arista se laminan sin unirlos en 3D.
#[test]
fn volumenes_en_contacto() {
    let mut s = bare();
    s.process.infill_density = 100.0;
    let volume = |other: Mesh, weld: bool| {
        let mut m = Mesh::cuboid(v(0., 0., 0.), v(20., 20., 10.));
        m.append(&other);
        if weld {
            m.weld(0.0);
        }
        let r = slice::slice(&at_bed(m), &s).unwrap();
        assert!(!r.warnings.iter().any(|w| w.contains("abiertos")), "{:?}", r.warnings);
        gcode::generate(&r, &s).unwrap().1.volume_mm3
    };
    close(volume(Mesh::cuboid(v(10., 0., 0.), v(30., 20., 10.)), false), 6000.0, 0.04);
    for weld in [false, true] {
        close(volume(Mesh::cuboid(v(20., 20., 0.), v(40., 40., 10.)), weld), 8000.0, 0.04);
    }
}

#[test]
fn errores_de_placa() {
    let s = Settings::default();
    let cube = Mesh::cuboid(v(0., 0., 0.), v(10., 10., 10.));
    let shift = |x, z| vec![("c".to_string(), cube.transformed(&glam::DMat4::from_translation(v(x, 50.0, z))))];
    assert!(slice::slice(&[], &s).is_err());
    assert!(slice::slice(&shift(215.0, 0.0), &s).unwrap_err().contains("se sale"));
    assert!(slice::slice(&shift(50.0, 5.0), &s).unwrap_err().contains("flota"));
    // Pegado al borde: se prescinde de la falda, pero no del brim.
    let edge = slice::slice(&shift(0.5, 0.0), &s).unwrap();
    assert!(edge.warnings.iter().any(|w| w.contains("falda")));
    assert!(edge.layers[0].paths.iter().all(|p| p.role != Role::Skirt));
    let mut brim = s.clone();
    brim.process.brim_width = 5.0;
    assert!(slice::slice(&shift(0.5, 0.0), &brim).unwrap_err().contains("brim"));
    let mut bad = s.clone();
    bad.process.layer_height = f64::NAN;
    assert!(slice::slice(&shift(50.0, 0.0), &bad).is_err());
}

#[test]
fn poligonos_con_agujeros() {
    let sq = |a: f64, b: f64| vec![glam::DVec2::new(a, a), glam::DVec2::new(b, a), glam::DVec2::new(b, b), glam::DVec2::new(a, b)];
    let ring = poly::difference(&[sq(0., 10.)], &[sq(3., 7.)]);
    close(poly::total_area(&ring), 84.0, 1e-9);
    assert_eq!(poly::islands(&ring).len(), 1);
    assert!(poly::contains(&ring, glam::DVec2::new(1., 5.)) && !poly::contains(&ring, glam::DVec2::new(5., 5.)));
    close(poly::total_area(&poly::offset(&ring, -1.0)), 64.0 - 36.0, 1e-6);
}

#[test]
fn transformaciones() {
    let mut p = Project::default();
    p.add_primitive("cube", &Settings::default()).unwrap();
    let id = ids(&mut p)[0];
    let half_turn = glam::DMat4::from_translation(v(50., 50., 30.)) * glam::DMat4::from_rotation_x(0.6);
    p.set_matrices(&[(id, half_turn.to_cols_array())], true).unwrap();
    assert!(p.view().objects[0].bounds.unwrap().min[2].abs() < 1e-9);
    p.auto_orient(id).unwrap();
    let b = p.view().objects[0].bounds.unwrap();
    close(b.max[2] - b.min[2], 20.0, 1e-6);
    // Un espejo no vuelve la pieza del revés.
    p.set_matrices(&[(id, (glam::DMat4::from_translation(v(50., 50., 0.)) * glam::DMat4::from_scale(v(-1., 1., 1.))).to_cols_array())], true).unwrap();
    close(p.plate(0).unwrap()[0].mesh.volume(), 8000.0, 1e-9);
    assert!(p.set_matrices(&[(id, [0.0; 16])], true).is_err());
    p.cut(id, 5.0, &Settings::default()).unwrap();
    assert_eq!(p.view().objects.len(), 2);
}

#[test]
fn varias_camas() {
    let s = Settings::default();
    let mut p = Project::default();
    p.add_primitive("cube", &s).unwrap();
    p.add_plate().unwrap();
    p.add_primitive("cone", &s).unwrap();
    p.rename_plate(1, "Conos").unwrap();
    let w = p.view();
    assert_eq!((w.plates.len(), w.active, w.objects[0].plate, w.objects[1].plate), (2, 1, 0, 1));
    // Cada cama se lamina por separado.
    assert_eq!((p.plate(0).unwrap().len(), p.plate(1).unwrap().len()), (1, 1));
    close(p.plate(0).unwrap()[0].mesh.volume(), 8000.0, 1e-9);
    assert!(p.plate(2).is_err());
    let cone = p.view().objects[1].id;
    assert!(p.move_to_plate(&[(cone, w.objects[1].matrix)], 9, None).is_err());

    // Guardar y abrir conserva camas, nombres y posiciones; en el archivo no se pisan.
    let data = p.save(&s).unwrap();
    let mut q = Project::default();
    q.import("x.3mf", &data, &s).unwrap();
    let r = q.view();
    assert_eq!(r.plates, ["", "Conos"]);
    for (a, b) in w.objects.iter().zip(&r.objects) {
        assert_eq!(a.plate, b.plate);
        for k in 0..3 {
            assert!((a.bounds.unwrap().min[k] - b.bounds.unwrap().min[k]).abs() < 1e-6);
        }
    }
    // Un proyecto de varias camas se añade detrás de las que ya hay.
    q.import("x.3mf", &data, &s).unwrap();
    assert_eq!(q.view().objects.iter().map(|o| o.plate).collect::<Vec<_>>(), [0, 1, 2, 3]);

    // Mover entre camas: la posición es local y se puede recolocar a la vez.
    p.move_to_plate(&[(cone, w.objects[1].matrix)], 0, Some(&s)).unwrap();
    let m = p.view();
    assert_eq!((m.active, m.objects[1].plate), (0, 0));
    let (a, b) = (m.objects[0].bounds.unwrap(), m.objects[1].bounds.unwrap());
    assert!((0..2).any(|k| a.max[k] < b.min[k] || b.max[k] < a.min[k]));
    p.undo().unwrap();

    p.duplicate_plate(1).unwrap();
    assert_eq!(p.view().plates.len(), 3);
    p.delete_plate(0).unwrap();
    assert_eq!(p.view().objects.iter().map(|o| o.plate).collect::<Vec<_>>(), [0, 1]);
    p.undo().unwrap();
    assert_eq!(p.view().objects.len(), 3);

    // Lo que no cabe pasa a camas nuevas y nada se solapa ni se sale.
    let mut p = Project::default();
    p.add_primitive("cube", &s).unwrap();
    let id = ids(&mut p)[0];
    p.duplicate(id, 99, &s).unwrap();
    let w = p.view();
    assert_eq!(w.objects.len(), 100);
    assert!(w.plates.len() > 1);
    for (i, a) in w.objects.iter().enumerate() {
        let x = a.bounds.unwrap();
        assert!(x.min[0] >= 0.0 && x.min[1] >= 0.0 && x.max[0] <= 220.0 && x.max[1] <= 220.0);
        for b in w.objects[i + 1..].iter().filter(|b| b.plate == a.plate) {
            let y = b.bounds.unwrap();
            assert!((0..2).any(|k| x.max[k] < y.min[k] || y.max[k] < x.min[k]), "se solapan");
        }
    }
}

#[test]
fn primitivas_dividir_y_agrupar() {
    use std::f64::consts::PI;
    let s = Settings::default();
    for (kind, vol) in [("sphere", 4.0 / 3.0 * PI * 1e3), ("cone", PI * 100.0 * 20.0 / 3.0), ("torus", 2.0 * PI * PI * 14.0 * 25.0), ("disc", PI * 400.0 * 2.0)] {
        let mut p = Project::default();
        p.add_primitive(kind, &s).unwrap();
        let r = &p.view().objects[0].parts[0].report;
        assert!(r.watertight, "{kind}");
        close(r.volume_mm3, vol, 0.01);
        assert!(p.slice(&s).is_ok(), "{kind}");
    }
    let mut p = Project::default();
    p.add_primitive("cube", &s).unwrap();
    p.add_primitive("sphere", &s).unwrap();
    let before = p.view();
    let list = ids(&mut p);
    assert!(p.split(list[0]).unwrap_err().contains("único cuerpo"));
    p.group(&list).unwrap();
    let g = p.view();
    assert_eq!((g.objects.len(), g.objects[0].parts.len()), (1, 2));
    p.split(g.objects[0].id).unwrap();
    let after = p.view();
    for (a, b) in before.objects.iter().zip(&after.objects) {
        for k in 0..3 {
            assert!((a.bounds.unwrap().min[k] - b.bounds.unwrap().min[k]).abs() < 1e-9, "agrupar y dividir no mueve nada");
        }
    }
    let mut two = Mesh::cuboid(v(0., 0., 0.), v(5., 5., 5.));
    two.append(&Mesh::cuboid(v(8., 0., 0.), v(9., 5., 5.)));
    assert_eq!(two.split().iter().map(|m| m.volume().round() as i64).collect::<Vec<_>>(), [125, 25]);
}

#[test]
fn tiempo_segun_la_forma() {
    let d = glam::DVec2::new;
    // Recta: 100 mm a 100 mm/s con a = 1000. Rampas de 8 a 100 mm/s y crucero.
    let ramp = (100.0f64.powi(2) - 64.0) / 1000.0;
    close(gcode::path_time(&[d(0., 0.), d(100., 0.)], 100.0, 1000.0, 8.0), 2.0 * 92.0 / 1000.0 + (100.0 - ramp) / 100.0, 1e-9);
    // Partir una recta no la alarga; doblarla en ángulo recto, sí.
    let whole = gcode::path_time(&[d(0., 0.), d(100., 0.)], 100.0, 1000.0, 8.0);
    let split: Vec<_> = (0..=100).map(|x| d(x as f64, 0.0)).collect();
    close(gcode::path_time(&split, 100.0, 1000.0, 8.0), whole, 1e-9);
    assert!(gcode::path_time(&[d(0., 0.), d(50., 0.), d(50., 50.)], 100.0, 1000.0, 8.0) > whole + 0.05);
    // Un círculo fino se recorre casi a velocidad constante, tenga los tramos que tenga.
    let circle = |n: usize| (0..=n).map(|k| glam::DVec2::from_angle(std::f64::consts::TAU * k as f64 / n as f64) * 20.0).collect::<Vec<_>>();
    let time = gcode::path_time(&circle(128), 60.0, 1000.0, 8.0);
    close(time, std::f64::consts::TAU * 20.0 / 60.0, 0.05);
    close(gcode::path_time(&circle(512), 60.0, 1000.0, 8.0), time, 0.01);
}

fn volume(m: Mesh, s: &Settings) -> f64 {
    let r = slice::slice(&at_bed(m), s).unwrap();
    gcode::generate(&r, s).unwrap().1.volume_mm3
}

/// Una pared recta de cualquier grosor recibe el plástico que le toca, sin huecos ni exceso.
#[test]
fn paredes_de_ancho_variable() {
    let mut s = bare();
    s.process.infill_density = 100.0;
    let wall = |t: f64| Mesh::cuboid(v(0., 0., 0.), v(30., t, 5.));
    for t in [0.3, 0.44, 0.55, 0.7, 0.8, 0.95, 1.1, 1.3, 1.5, 1.8, 2.1, 2.5, 3.0] {
        let got = volume(wall(t), &s) / (30.0 * t * 5.0);
        // Un cordón suelto tiene los bordes redondos: cuanto más fino, más se nota.
        assert!((0.93 - 0.03 / t..1.07).contains(&got), "pared de {t} mm: {got:.3}");
    }
    // En un anillo, igual, y la línea se cierra.
    for t in [0.5, 0.75, 1.2, 1.7] {
        let ring = ops::boolean(&Mesh::cylinder(10.0, 0.0, 5.0, 128), &Mesh::cylinder(10.0 - t, -1.0, 6.0, 128), BoolOp::Difference).unwrap();
        let want = ring.volume();
        let r = slice::slice(&at_bed(ring), &s).unwrap();
        let got = gcode::generate(&r, &s).unwrap().1.volume_mm3 / want;
        assert!((0.93 - 0.03 / t..1.07).contains(&got), "anillo de {t} mm: {got:.3}");
        assert!(r.layers[10].paths.iter().filter(|p| p.role == Role::OuterWall).all(|p| p.pts[0] == p.pts[p.pts.len() - 1]), "{t}");
    }
    // Una cuña pasa por todos los grosores.
    let wedge = Mesh::polar(&[0.0, 5.0], 3, |_, _| 12.0);
    close(volume(wedge.clone(), &s), wedge.volume(), 0.05);
    // El modo clásico pierde lo que es más fino que una línea.
    s.process.variable_walls = false;
    assert!(slice::slice(&at_bed(wall(0.3)), &s).is_err());
}

/// Dos pilares y un tablero: el vano se cubre con líneas que van de pilar a pilar.
#[test]
fn puentes_y_voladizos() {
    let mut table = Mesh::cuboid(v(0., 0., 0.), v(5., 20., 10.));
    table.append(&Mesh::cuboid(v(25., 0., 0.), v(30., 20., 10.)));
    table.append(&Mesh::cuboid(v(0., 0., 10.), v(30., 20., 13.)));
    let s = bare();
    let r = slice::slice(&at_bed(table.clone()), &s).unwrap();
    let bridges: Vec<_> = r.layers.iter().enumerate().flat_map(|(i, l)| l.paths.iter().filter(|p| p.role == Role::Bridge).map(move |p| (i, p))).collect();
    assert!(bridges.len() > 20 && bridges.iter().all(|(i, _)| *i == 50));
    for (_, p) in &bridges {
        let d = p.pts[1] - p.pts[0];
        assert!(d.y.abs() < 1e-6 && d.x.abs() > 20.0, "cruza el vano y se apoya a los dos lados: {d}");
    }
    let near = |a: f64, b: f64| (a - b).abs() < 0.1;
    let g = gcode::generate(&r, &s).unwrap().0;
    assert!(g.contains(";TYPE:Bridge"));
    // El primer sólido sobre el relleno disperso se trata como puente interno.
    let cube = slice::slice(&at_bed(Mesh::cuboid(v(0., 0., 0.), v(20., 20., 10.))), &s).unwrap();
    let inner: Vec<usize> = (0..50).filter(|&i| cube.layers[i].paths.iter().any(|p| p.role == Role::InternalBridge)).collect();
    assert_eq!(inner, [45]);
    // Las paredes que cruzan el vano van en el aire; las que pisan los pilares, no.
    for p in r.layers[50].paths.iter().filter(|p| p.role == Role::OuterWall) {
        for (i, w) in p.pts.windows(2).enumerate() {
            let x = (w[0].x + w[1].x) / 2.0;
            let air = x > 105.3 && x < 124.7;
            assert_eq!(p.seg(i).overhang == 5, air, "x = {x}");
        }
        assert!(near(p.pts.iter().map(|q| q.x).fold(f64::MIN, f64::max), 130.0 - 0.22));
    }
    // Un cono invertido sobresale una parte de la línea en cada capa.
    let cone = Mesh::lathe(&[(0.0, 0.0), (5.0, 0.0), (15.0, 10.0), (0.0, 10.0)], false, 96);
    let r = slice::slice(&at_bed(cone), &s).unwrap();
    let levels: Vec<u8> = r.layers[25].paths.iter().filter(|p| p.role == Role::OuterWall).flat_map(|p| p.segs.iter().map(|s| s.overhang)).collect();
    // 45°: 0,2 mm de 0,44 mm, un 45 %.
    assert!(!levels.is_empty() && levels.iter().all(|&l| l == 2), "{levels:?}");
}

#[test]
fn planchado_balsa_anchos_y_aceleraciones() {
    let cube = || at_bed(Mesh::cuboid(v(0., 0., 0.), v(20., 20., 4.)));
    let mut s = bare();
    let plain = gcode::generate(&slice::slice(&cube(), &s).unwrap(), &s).unwrap();
    assert!(!plain.0.contains("M204"));
    s.process.ironing = Ironing::Top;
    let r = slice::slice(&cube(), &s).unwrap();
    let ironed: Vec<usize> = (0..r.layers.len()).filter(|&i| r.layers[i].paths.iter().any(|p| p.role == Role::Ironing)).collect();
    assert_eq!(ironed, [19]);
    let st = gcode::generate(&r, &s).unwrap().1;
    // Un 10 % de una capa sobre unos 19 × 19 mm.
    close(st.by_role_mm3["Ironing"], 0.1 * 0.2 * 17.0 * 17.0, 0.15);

    let mut s = bare();
    s.process.raft_layers = 3;
    let r = slice::slice(&cube(), &s).unwrap();
    assert_eq!(r.layers.len(), 23);
    close(r.layers[2].z, 0.6, 1e-9);
    close(r.layers[3].z, 0.6 + 0.1 + 0.2, 1e-9);
    assert!(r.layers.windows(2).all(|w| w[1].z > w[0].z));
    assert!(r.layers[..3].iter().all(|l| l.paths.iter().all(|p| matches!(p.role, Role::Support | Role::SupportInterface))));

    let mut s = bare();
    s.process.outer_wall_line_width = 0.5;
    s.process.outer_wall_acceleration = 500.0;
    s.process.outer_wall_first = true;
    let r = slice::slice(&cube(), &s).unwrap();
    let paths = &r.layers[5].paths;
    let outer = paths.iter().position(|p| p.role == Role::OuterWall).unwrap();
    assert!(outer < paths.iter().position(|p| p.role == Role::InnerWall).unwrap());
    close(paths[outer].pts.iter().map(|p| p.x).fold(f64::MIN, f64::max) + 0.25, 120.0, 1e-6);
    let (g, slow) = gcode::generate(&r, &s).unwrap();
    assert!(g.contains("M204 S500") && g.contains("M204 S1000"));
    s.process.outer_wall_acceleration = 0.0;
    let r = slice::slice(&cube(), &s).unwrap();
    assert!(slow.time_s > gcode::generate(&r, &s).unwrap().1.time_s);
}

#[test]
fn soportes_de_arbol() {
    // Un hongo: pie estrecho y sombrero ancho.
    let table = Mesh::lathe(&[(0.0, 0.0), (4.0, 0.0), (4.0, 30.0), (20.0, 30.0), (20.0, 33.0), (0.0, 33.0)], false, 64);
    let mut s = bare();
    s.process.support = SupportMode::BuildPlate;
    let used = |s: &Settings| {
        let r = slice::slice(&at_bed(table.clone()), s).unwrap();
        let st = gcode::generate(&r, s).unwrap().1;
        (r, st.by_role_mm3["Support"])
    };
    let normal = used(&s).1;
    s.process.support_style = SupportStyle::Tree;
    let (r, tree) = used(&s);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert!(tree < normal * 0.7, "árbol {tree:.0} mm³, normal {normal:.0} mm³");
    let center = glam::DVec2::splat(100.0);
    let mut below: Vec<glam::DVec2> = Vec::new();
    for (i, l) in r.layers.iter().enumerate() {
        let pts: Vec<glam::DVec2> = l.paths.iter().filter(|p| p.role == Role::Support).flat_map(|p| p.pts.iter().copied()).collect();
        // No toca la pieza y cada rama se apoya en la capa de abajo.
        assert!(i >= 150 || pts.iter().all(|p| p.distance(center) > 4.4), "capa {i}");
        if i > 1 {
            for p in &pts {
                assert!(below.iter().any(|q| q.distance(*p) < 1.2), "rama en el aire en la capa {i}");
            }
        }
        if i < 140 {
            assert!(!pts.is_empty(), "capa {i} sin ramas");
        }
        below = pts;
    }
    // El techo queda justo debajo, con una capa de aire.
    assert!(r.layers[148].paths.iter().any(|p| p.role == Role::SupportInterface));
    assert!(!r.layers[149].paths.iter().any(|p| matches!(p.role, Role::Support | Role::SupportInterface)));
}

fn over(list: &[(&str, serde_json::Value)]) -> Overrides {
    list.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

/// Un cubo de 20 mm en la placa.
fn cube_project() -> (Project, u64) {
    let mut p = Project::default();
    p.add_primitive("cube", &bare()).unwrap();
    let id = ids(&mut p)[0];
    (p, id)
}

fn at(p: &Project, id: u64) -> (DVec3, DVec3) {
    let o = p.scene().object(id).unwrap();
    let b = o.combined().transformed(&o.matrix).bounds().unwrap();
    (b.min.into(), b.max.into())
}

#[test]
fn ajustes_por_objeto_cama_y_modificador() {
    let s = bare();
    let (mut p, a) = cube_project();
    p.duplicate(a, 1, &s).unwrap();
    let b = ids(&mut p)[1];
    let base = p.slice(&s).unwrap();
    assert_eq!((base.layers.len(), base.processes.len()), (100, 1));

    // Un objeto con capas de 0,3 y otro de 0,2: se intercalan y ninguno pierde material.
    p.set_process(Target::Object { id: b }, over(&[("layerHeight", 0.3.into()), ("wallLoops", 5.into())]), &s).unwrap();
    let r = p.slice(&s).unwrap();
    assert!(r.layers.windows(2).all(|w| w[1].z > w[0].z + 1e-4));
    assert_eq!(r.processes.len(), 2);
    let split = (at(&p, a).1.x + at(&p, b).0.x) / 2.0;
    let of = |r: &slice::Sliced, left: bool| -> Vec<(f64, f64, usize)> {
        r.layers.iter().filter_map(|l| {
            let mine: Vec<_> = l.paths.iter().filter(|q| q.role != Role::Skirt && (q.pts[0].x < split) == left).collect();
            Some((l.z, mine.first()?.height, mine.iter().filter(|q| matches!(q.role, Role::InnerWall | Role::OuterWall)).count()))
        }).collect()
    };
    let (left, right) = (of(&r, true), of(&r, false));
    assert_eq!((left.len(), right.len()), (100, 67));
    assert!(left.iter().all(|l| (l.1 - 0.2).abs() < 1e-9 && l.2 == 3) && right[1..].iter().all(|l| (l.1 - 0.3).abs() < 1e-9 && l.2 == 5));
    let (g, st) = gcode::generate(&r, &s).unwrap();
    assert!(g.contains(";HEIGHT:0.300"));
    close(st.volume_mm3, gcode::generate(&base, &s).unwrap().1.volume_mm3, 0.35);

    // Lo que no toca a ese ámbito se rechaza, y los valores imposibles también.
    assert!(p.set_process(Target::Object { id: b }, over(&[("skirtLoops", 3.into())]), &s).is_err());
    assert!(p.set_process(Target::Object { id: b }, over(&[("layerHeight", 9.into())]), &s).is_err());
    assert!(p.set_process(Target::Object { id: b }, over(&[("infillPattern", "nada".into())]), &s).is_err());
    p.undo().unwrap();

    // Ajustes de cama.
    p.set_process(Target::Plate { plate: 0 }, over(&[("layerHeight", 0.1.into())]), &s).unwrap();
    assert_eq!(p.slice(&s).unwrap().layers.len(), 199);
    p.undo().unwrap();

    // Un modificador de relleno macizo en el centro: más plástico, sin paredes nuevas.
    let m = p.add_part(a, "cube", PartKind::Modifier).unwrap();
    p.set_process(Target::Part { id: m }, over(&[("infillDensity", 100.into())]), &s).unwrap();
    assert!(p.set_process(Target::Part { id: m }, over(&[("layerHeight", 0.1.into())]), &s).is_err());
    let r = p.slice(&s).unwrap();
    let walls = |r: &slice::Sliced, i: usize| r.layers[i].paths.iter().filter(|q| matches!(q.role, Role::InnerWall | Role::OuterWall)).count();
    assert_eq!(walls(&r, 50), walls(&base, 50));
    let used = |r: &slice::Sliced| gcode::generate(r, &s).unwrap().1.volume_mm3;
    // Cubo de 12 mm con el 80 % que faltaba.
    close(used(&r) - used(&base), 12f64.powi(3) * 0.8, 0.12);
    // Si cambia las paredes, la zona tiene las suyas.
    p.set_process(Target::Part { id: m }, over(&[("wallLoops", 1.into())]), &s).unwrap();
    assert!(walls(&p.slice(&s).unwrap(), 50) > walls(&base, 50));
}

#[test]
fn volumenes_negativos_y_de_soporte() {
    let s = bare();
    let (mut p, id) = cube_project();
    let solid = p.slice(&s).unwrap();
    let part = p.add_part(id, "cube", PartKind::Negative).unwrap();
    close(p.scene().object(id).unwrap().local_mesh().unwrap().volume(), 8000.0 - 1728.0, 1e-6);
    let r = p.slice(&s).unwrap();
    let outer = |r: &slice::Sliced| r.layers[50].paths.iter().filter(|q| q.role == Role::OuterWall).count();
    assert_eq!((outer(&solid), outer(&r)), (1, 2));
    // Con un solo sólido no se puede quedar en nada.
    let body = p.scene().object(id).unwrap().parts[0].id;
    assert!(p.set_part_kind(body, PartKind::Modifier).is_err() && p.delete_part(body).is_err());
    // Mover una parte no mueve el objeto.
    let before = at(&p, id);
    let moved = p.transform_part(part, glam::DMat4::from_translation(v(3.0, 0.0, 0.0)).to_cols_array()).unwrap();
    assert_eq!(before, at(&p, id));
    p.delete_part(moved).unwrap();
    close(p.scene().object(id).unwrap().local_mesh().unwrap().volume(), 8000.0, 1e-9);

    // Una mesa: el forzador activa el soporte solo donde está; el bloqueador lo quita.
    let mut table = Mesh::cuboid(v(-3., -10., 0.), v(3., 10., 10.));
    table.append(&Mesh::cuboid(v(-20., -10., 10.), v(20., 10., 12.)));
    let zone = |kind, x0: f64, x1: f64| Part { kind, ..Part::new("zona", Mesh::cuboid(v(x0, -11., 5.), v(x1, 11., 11.)), 1) };
    let sides = |parts: Vec<Part>, s: &Settings| {
        let mut o = Object::new("Mesa", vec![Part::new("Mesa", table.clone(), 1)]);
        o.parts.extend(parts);
        o.matrix = glam::DMat4::from_translation(v(100.0, 100.0, 0.0));
        let mut p = Project::default();
        p.import("mesa.3mf", &threemf::write(&Scene { objects: vec![o], ..Default::default() }, BED).unwrap(), s).unwrap();
        let r = p.slice(s).unwrap();
        let xs: Vec<f64> = r.layers[20].paths.iter().filter(|q| q.role == Role::Support).flat_map(|q| q.pts.iter().map(|p| p.x)).collect();
        (xs.iter().any(|x| *x < 95.0), xs.iter().any(|x| *x > 105.0))
    };
    assert_eq!(sides(vec![], &s), (false, false));
    assert_eq!(sides(vec![zone(PartKind::SupportEnforcer, 0.0, 21.0)], &s), (false, true));
    let mut on = s.clone();
    on.process.support = SupportMode::Everywhere;
    assert_eq!(sides(vec![], &on), (true, true));
    assert_eq!(sides(vec![zone(PartKind::SupportBlocker, 0.0, 21.0)], &on), (true, false));
}

#[test]
fn ajustes_en_3mf() {
    let s = bare();
    let (mut p, id) = cube_project();
    let m = p.add_part(id, "cylinder", PartKind::Modifier).unwrap();
    p.set_process(Target::Part { id: m }, over(&[("infillDensity", 60.into()), ("infillPattern", "gyroid".into())]), &s).unwrap();
    p.set_process(Target::Object { id }, over(&[("wallLoops", 4.into()), ("support", "buildPlate".into()), ("bridgeFlow", 90.into()), ("outerWallFirst", true.into())]), &s).unwrap();
    p.set_process(Target::Plate { plate: 0 }, over(&[("skirtLoops", 2.into())]), &s).unwrap();
    p.adapt_heights(id, 0.5, &s).unwrap();
    let data = p.save(&s).unwrap();
    let check = |data: &[u8], plate: bool| {
        let (scene, w) = threemf::read(data).unwrap();
        assert!(w.is_empty(), "{w:?}");
        let (new, old) = (&scene.objects[0], &p.scene().objects[0]);
        assert_eq!((&new.process, new.parts[1].kind), (&old.process, PartKind::Modifier));
        assert_eq!(new.parts[1].process, old.parts[1].process);
        assert_eq!(new.heights.len(), old.heights.len());
        assert_eq!(scene.plates[0].process.len(), plate as usize);
    };
    check(&data, true);
    // Sin nuestro archivo propio, lo mismo sale de los metadatos comunes.
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&data)).unwrap();
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for i in 0..zip.len() {
        let f = zip.by_index_raw(i).unwrap();
        if !f.name().unwrap().contains("lqtac") {
            out.raw_copy_file(f).unwrap();
        }
    }
    check(&out.finish().unwrap().into_inner(), false);
    // Un valor por extrusor, como guardan algunos programas.
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        if name.contains("lqtac") {
            continue;
        }
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut f, &mut data).unwrap();
        if name.ends_with("model_settings.config") {
            let text = String::from_utf8(data).unwrap();
            assert!(text.contains("key=\"wall_loops\" value=\"4\""));
            data = text.replace("key=\"wall_loops\" value=\"4\"", "key=\"wall_loops\" value=\"nil,4,nil\"").into_bytes();
        }
        out.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut out, &data).unwrap();
    }
    check(&out.finish().unwrap().into_inner(), false);
}

#[test]
fn altura_de_capa_variable() {
    let s = bare();
    let mut p = Project::default();
    p.add_primitive("sphere", &s).unwrap();
    let id = ids(&mut p)[0];
    let flat = p.slice(&s).unwrap();
    p.adapt_heights(id, 0.5, &s).unwrap();
    let r = p.slice(&s).unwrap();
    let h: Vec<f64> = r.layers.iter().map(|l| l.height).collect();
    let n = h.len();
    assert!(h.iter().all(|h| (0.079..0.301).contains(h)));
    // Finas arriba, gruesas en el ecuador.
    assert!(h[n - 3] < 0.2 && h[n / 2] > 0.25, "{} {}", h[n - 3], h[n / 2]);
    close(r.layers[n - 1].z, 20.0, 0.01);
    close(h.iter().sum::<f64>(), r.layers[n - 1].z, 1e-9);
    close(gcode::generate(&r, &s).unwrap().1.volume_mm3, gcode::generate(&flat, &s).unwrap().1.volume_mm3, 0.25);
    // Con soportes de los dos tipos también funciona.
    for style in ["normal", "tree"] {
        p.set_process(Target::Object { id }, over(&[("support", "everywhere".into()), ("supportStyle", style.into()), ("supportAngle", 50.into())]), &s).unwrap();
        assert!(p.slice(&s).unwrap().layers.iter().any(|l| l.paths.iter().any(|q| q.role == Role::Support)), "{style}");
    }
    // Escalar cambia la altura: el perfil deja de valer.
    let m = p.scene().object(id).unwrap().matrix * glam::DMat4::from_scale(v(2.0, 2.0, 2.0));
    p.set_matrices(&[(id, m.to_cols_array())], true).unwrap();
    assert!(p.scene().object(id).unwrap().heights.is_empty());
    assert!(p.set_heights(id, vec![[0.0, 5.0]], &s).is_err());
    assert_eq!(heights::grid(20.0, 0.2, 0.2, &[]).len(), 100);
}

#[test]
fn corte_inclinado_con_conectores() {
    let s = bare();
    let (_, id) = cube_project();
    let n = v(0.4, 0.0, 1.0).normalize();
    let mut spec = CutSpec { normal: n.to_array(), lay: true, ..Default::default() };
    for (kind, shape) in [(ConnectorKind::Plug, ConnectorShape::Circle), (ConnectorKind::Dowel, ConnectorShape::Square), (ConnectorKind::Plug, ConnectorShape::Hexagon), (ConnectorKind::Dowel, ConnectorShape::Triangle)] {
        let (mut p, id2) = cube_project();
        let (lo, hi) = at(&p, id2);
        spec.point = ((lo + hi) / 2.0).to_array();
        spec.connector = Connector { kind, shape, diameter: 4.0, depth: 4.0, clearance: 0.2, taper: false };
        let view = p.preview_cut(id2, &spec, 2).unwrap();
        close(view.area_mm2, 400.0 / n.z, 1e-6);
        assert_eq!(view.spots.len(), 2);
        spec.connectors = view.spots.clone();
        let warn = p.cut_plane(id2, &spec, &s).unwrap();
        assert!(warn.is_empty(), "{warn:?}");
        let objs = &p.scene().objects;
        assert_eq!(objs.len(), if kind == ConnectorKind::Plug { 2 } else { 4 });
        for o in objs {
            let m = o.local_mesh().unwrap();
            assert!(m.report().watertight, "{kind:?} {shape:?} {}", o.name);
            close(m.transformed(&o.matrix).bounds().unwrap().min[2] + 1.0, 1.0, 1e-6);
        }
        // El macho cabe en su hueco: en la posición montada no se cortan.
        let mounted = |o: &Object| o.local_mesh().unwrap().transformed(&o.assembly.unwrap());
        for i in 0..objs.len() {
            for j in 0..i {
                let c = ops::boolean(&mounted(&objs[i]), &mounted(&objs[j]), BoolOp::Intersection).unwrap();
                assert!(c.volume() < 1e-3, "{kind:?} {shape:?}: {} {}", i, j);
            }
        }
        // Y lo ocupa casi entero.
        let total: f64 = objs.iter().map(|o| o.local_mesh().unwrap().volume()).sum();
        assert!(total < 8000.0 && total > 7850.0, "{kind:?} {shape:?} {total}");
        // La mitad superior descansa sobre el corte.
        let up = objs[0].combined().transformed(&objs[0].matrix);
        let floor: f64 = up.tris.iter().map(|t| up.tri(*t)).filter(|t| t.iter().all(|v| v.z.abs() < 1e-6)).map(|t| (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0).sum();
        assert!(floor > 350.0, "{floor}");
    }
    let (mut p, id3) = cube_project();
    // Un conector fuera de la pieza, o demasiado hondo.
    spec.connectors = vec![at(&p, id3).0.to_array()];
    assert!(p.cut_plane(id3, &spec, &s).unwrap_err().contains("borde"));
    spec.connectors = vec![spec.point];
    spec.connector.depth = 30.0;
    assert!(p.cut_plane(id3, &spec, &s).unwrap()[0].contains("atraviesa"));
    p.undo().unwrap();
    let only = CutSpec { point: spec.point, keep: Keep::Lower, ..Default::default() };
    p.cut_plane(id3, &only, &s).unwrap();
    close(p.scene().objects[0].combined().volume(), 4000.0, 1e-6);
    let _ = id;
}

#[test]
fn simplificar_malla() {
    let mut p = Project::default();
    p.add_primitive("sphere", &bare()).unwrap();
    let ball = p.scene().objects[0].combined();
    let m = simplify::simplify(&ball, ball.tris.len() / 10, 0.2);
    assert!(m.tris.len() <= ball.tris.len() / 10 + 2, "{} de {}", m.tris.len(), ball.tris.len());
    assert!(m.report().watertight);
    close(m.volume(), ball.volume(), 0.02);
    // Un cubo muy dividido vuelve a sus 12 triángulos sin cambiar de forma.
    let zs: Vec<f64> = (0..=20).map(|k| k as f64).collect();
    let tower = Mesh::polar(&zs, 4, |_, _| 10.0);
    let m = simplify::simplify(&tower, 4, 1e-4);
    assert!(m.tris.len() <= 16 && m.report().watertight, "{}", m.tris.len());
    close(m.volume(), tower.volume(), 1e-6);
    let id = ids(&mut p)[0];
    let (a, b) = p.simplify(id, 0.5, 0.1).unwrap();
    assert!(b <= a / 2 + 2);
}

const OXANIUM: &[u8] = include_bytes!("../../../ui/assets/fonts/Oxanium-VariableFont_wght.ttf");

#[test]
fn texto_en_relieve() {
    let f = font::Font::parse(OXANIUM.to_vec()).unwrap();
    assert!(f.name().unwrap().contains("Oxanium"));
    let h = f.text("H", 10.0, 0.0).unwrap();
    let ys: Vec<f64> = h.iter().flatten().map(|p| p.y).collect();
    close(ys.iter().cloned().fold(f64::MIN, f64::max), 10.0, 1e-3);
    // Todos los caracteres habituales dan sólidos cerrados del volumen que toca.
    let mut polys = f.text("ABCDEFGHIJKLM\nNÑOPQRSTUVWXYZ\nabcdefghijklmn\nñopqrstuvwxyz\n0123456789\náéíóúü¿?¡!@&%$#€", 10.0, 0.0).unwrap();
    let area = poly::total_area(&polys);
    extrude::fit(&mut polys, None);
    let m = extrude::extrude(&polys, 0.0, 2.0);
    assert!(m.report().watertight, "{:?}", m.report());
    close(m.volume(), area * 2.0, 1e-9);
    let flat: f64 = m.tris.iter().map(|t| m.tri(*t)).filter(|t| t.iter().all(|v| v.z == 2.0)).map(|t| (t[1] - t[0]).cross(t[2] - t[0]).z / 2.0).sum();
    close(flat, area, 1e-9);
    assert!(f.text("漢", 10.0, 0.0).unwrap_err().contains("漢"));
    assert!(f.text("  ", 10.0, 0.0).is_err());
    assert!(font::Font::parse(vec![0; 400]).is_err());
    for n in [13, 500, 5000, 20000] {
        // Un archivo cortado da error, no un fallo del programa.
        let _ = font::Font::parse(OXANIUM[..n].to_vec()).map(|f| f.text("Hola", 5.0, 0.0));
    }

    // Grabado y en relieve sobre la cara lateral de un cubo.
    let s = bare();
    let mut polys = f.text("LQ", 6.0, 0.0).unwrap();
    extrude::fit(&mut polys, None);
    let area = poly::total_area(&polys);
    for (kind, sign) in [(PartKind::Solid, 1.0), (PartKind::Negative, -1.0)] {
        let (mut p, id) = cube_project();
        let (lo, hi) = at(&p, id);
        let c = (lo + hi) / 2.0;
        let face = Face { id, point: [c.x, lo.y, c.z], normal: [0.0, -1.0, 0.0] };
        p.add_relief("LQ", &polys, &Relief { face: Some(face), depth: 1.0, embed: 0.5, turn: 0.0, kind }, &s).unwrap();
        close(p.scene().object(id).unwrap().local_mesh().unwrap().volume(), 8000.0 + sign * area, 1e-4);
        p.slice(&s).unwrap();
        if kind == PartKind::Solid {
            close(at(&p, id).0.y, lo.y - 1.0, 1e-9);
        }
    }
}

#[test]
fn dibujos_svg() {
    let read = |body: &str| svg::read(format!("<svg xmlns='http://www.w3.org/2000/svg' width='100mm' height='100mm' viewBox='0 0 100 100'>{body}</svg>").as_bytes());
    let area = |body: &str| poly::total_area(&read(body).unwrap().0);
    close(area("<rect x='10' y='10' width='20' height='30'/>"), 600.0, 1e-3);
    close(area("<circle cx='50' cy='50' r='10'/>"), 314.16, 2e-3);
    close(area("<path d='M10 10h20v20h-20z'/>"), 400.0, 1e-3);
    close(area("<path d='m10,10 20,0 0,20 -20,0zM15 15v10h10v-10z'/>"), 300.0, 1e-3);
    close(area("<path fill-rule='evenodd' d='M0 0H30V30H0zM10 10H20V20H10z'/>"), 800.0, 1e-3);
    close(area("<path d='M40 50a10 10 0 1020 0a10 10 0 10-20 0z'/>"), 314.16, 3e-3);
    close(area("<path d='M0 0C0 40 40 40 40 0z'/>"), 960.0, 3e-3);
    close(area("<g transform='translate(10 10) scale(2)'><rect width='10' height='10' rx='0'/></g>"), 400.0, 1e-3);
    close(area("<g transform='rotate(30)'><polygon points='0,0 10,0 10,10 0,10'/></g>"), 100.0, 1e-3);
    // Trazos sin relleno, y clases de una hoja de estilo.
    close(area("<line x1='0' y1='0' x2='20' y2='0' stroke='black' stroke-width='2'/>"), 40.0 + 3.1416, 1e-2);
    close(area("<style>.a{fill:none;stroke:#000;stroke-width:1}</style><circle class='a' cx='50' cy='50' r='10'/>"), 62.83, 1e-2);
    close(area("<rect width='10' height='10' style='fill:none'/><rect width='5' height='5'/>"), 25.0, 1e-3);
    // Y hacia arriba: lo de abajo en el dibujo queda más bajo.
    assert!(read("<rect y='90' width='5' height='5'/>").unwrap().0[0][0].y < -89.0);
    assert_eq!(read("<rect width='5' height='5'/><text>hola</text>").unwrap().1.len(), 1);
    assert!(read("<defs><rect width='5' height='5'/></defs>").is_err());
    assert!(svg::read(b"no soy un svg").is_err());
    let m = extrude::extrude(&read("<path fill-rule='evenodd' d='M0 0H30V30H0zM5 5H12V12H5zM18 18H25V25H18zM18 5H25V12H18z'/>").unwrap().0, 0.0, 1.0);
    assert!(m.report().watertight);
    close(m.volume(), 900.0 - 147.0, 1e-3);
}

/// Impresora con varios filamentos: rojo, blanco y negro.
fn multi() -> Settings {
    let mut s = bare();
    s.printer.multi_material = true;
    s.process.layer_height = 0.2;
    s.process.first_layer_height = 0.2;
    s
}

fn paint_part(p: &mut Project, id: u64, c: Channel, t: &Tool, state: u8) {
    let part = p.scene().object(id).unwrap().parts[0].id;
    p.paint(part, c, t, state, 0).unwrap();
}

fn volume_by_tool(r: &slice::Sliced, skip_tower: bool) -> std::collections::BTreeMap<u8, f64> {
    let mut out = std::collections::BTreeMap::new();
    for p in r.layers.iter().flat_map(|l| &l.paths).filter(|p| !(skip_tower && p.role == Role::PrimeTower)) {
        *out.entry(p.tool).or_default() += p.pts.windows(2).enumerate().map(|(k, w)| w[0].distance(w[1]) * p.section(k)).sum::<f64>();
    }
    out
}

#[test]
fn pintura_en_el_proyecto_y_3mf() {
    let (mut p, id) = cube_project();
    let part = p.scene().object(id).unwrap().parts[0].id;
    let z = |a, b| Tool::Height { from: a, to: b };
    p.paint(part, Channel::Color, &z(5.0, 8.0), 2, 7).unwrap();
    p.paint(part, Channel::Color, &z(8.0, 10.0), 2, 7).unwrap();
    paint_part(&mut p, id, Channel::Support, &z(0.0, 5.0), 1);
    paint_part(&mut p, id, Channel::Seam, &z(3.0, 5.0), 2);
    paint_part(&mut p, id, Channel::Fuzzy, &z(1.0, 5.0), 1);
    assert!(p.paint(part, Channel::Fuzzy, &Tool::All, 2, 0).is_err());
    let codes = |p: &Project| {
        let o = &p.scene().objects[0].parts[0];
        Channel::ALL.map(|c| o.codes(c).map(|x| x.to_vec()))
    };
    let want = codes(&p);
    assert!(want.iter().all(|c| c.is_some()));
    let mut q = Project::default();
    q.import("a.3mf", &threemf::write(p.scene(), BED).unwrap(), &bare()).unwrap();
    assert_eq!(codes(&q), want);
    // Los dos pasos del mismo trazo se deshacen a la vez.
    for _ in 0..4 {
        p.undo().unwrap();
    }
    assert!(codes(&p).iter().all(|c| c.is_none()));
    p.redo().unwrap();
    assert!(codes(&p)[0] == want[0] && codes(&p)[1].is_none());
    // Borrarlo todo no deja restos.
    paint_part(&mut p, id, Channel::Color, &Tool::All, 0);
    assert!(!p.scene().objects[0].parts[0].painted());
}

#[test]
fn color_pintado_por_capas() {
    let (mut p, id) = cube_project();
    let mut s = multi();
    s.process.prime_tower = false;
    // Una franja alrededor: a esa altura toda la sección es del color 2, porque llega al centro.
    paint_part(&mut p, id, Channel::Color, &Tool::Height { from: 5.0, to: 10.0 }, 2);
    let r = p.slice(&s).unwrap();
    let mid = &r.layers[37];
    assert!(mid.paths.iter().all(|x| x.tool == 2), "{:?}", mid.paths.iter().map(|x| (x.tool, x.role)).collect::<Vec<_>>());
    assert!(r.layers[10].paths.iter().chain(&r.layers[80].paths).all(|x| x.tool == 1));
    // Una sola cara: un triángulo hasta el centro, la cuarta parte.
    paint_part(&mut p, id, Channel::Color, &Tool::All, 0);
    let m = p.scene().objects[0].parts[0].mesh.clone();
    let side = (0..12).find(|i| { let n = facing(&m, *i); n.x > 0.9 }).unwrap();
    paint_part(&mut p, id, Channel::Color, &Tool::Smart { tri: side, angle: 20.0 }, 3);
    s.process.infill_density = 100.0;
    let r = p.slice(&s).unwrap();
    let v = volume_by_tool(&r, true);
    close(v[&1] + v[&3], 8000.0, 0.06);
    // En la punta de 90° se pierde lo que no cabe en una línea.
    close(v[&3], 2000.0, 0.08);
    // Con profundidad limitada entra solo eso.
    s.process.color_depth = 2.0;
    let v = volume_by_tool(&p.slice(&s).unwrap(), true);
    close(v[&3], (20.0 * 2.0 - 4.0) * 20.0, 0.08);
    // La cara de arriba tiñe las capas macizas superiores.
    paint_part(&mut p, id, Channel::Color, &Tool::All, 0);
    let top = (0..12).find(|i| facing(&m, *i).z > 0.9).unwrap();
    paint_part(&mut p, id, Channel::Color, &Tool::Smart { tri: top, angle: 20.0 }, 2);
    let r = p.slice(&s).unwrap();
    let n = s.process.top_shell_layers as usize;
    assert!(r.layers[100 - n..].iter().all(|l| l.paths.iter().all(|x| x.tool == 2)));
    assert!(r.layers[..100 - n].iter().all(|l| l.paths.iter().all(|x| x.tool == 1)));
    // Sin cambio de filamento todo sale con el primero.
    s.printer.multi_material = false;
    assert!(volume_by_tool(&p.slice(&s).unwrap(), false).keys().eq([&1]));
}

#[test]
fn torre_de_purga_y_cambios() {
    let (mut p, _) = bicolor_project();
    let s = multi();
    // Uno sobre otro: un único cambio, y la torre termina ahí.
    let r = p.slice(&s).unwrap();
    let (text, st) = gcode::generate(&r, &p.plate_settings(0, &s).unwrap()).unwrap();
    assert_eq!(st.changes, 1);
    assert!(text.contains("\nT0\n") && text.contains(";TYPE:Prime tower"));
    assert_eq!(st.by_filament_g.len(), 2);
    close(st.by_filament_g.values().sum::<f64>(), st.filament_g, 1e-9);
    let tower = |r: &slice::Sliced| r.layers.iter().enumerate().filter(|(_, l)| l.paths.iter().any(|p| p.role == Role::PrimeTower)).map(|x| x.0).max();
    assert!(tower(&r).unwrap() <= 101);
    // Con dos colores en cada capa hay un cambio por capa, no dos.
    let o = ids(&mut p)[0];
    paint_part(&mut p, o, Channel::Color, &Tool::All, 0);
    let m = p.scene().objects[0].parts[0].mesh.clone();
    let i = (0..m.tris.len()).find(|i| facing(&m, *i).x > 0.9).unwrap();
    paint_part(&mut p, o, Channel::Color, &Tool::Smart { tri: i, angle: 8.0 }, 3);
    paint_part(&mut p, o, Channel::Color, &Tool::Height { from: 0.0, to: 10.0 }, 3);
    let at = p.scene().objects[0].matrix.transform_point3(m.tri(m.tris[i])[0]).to_array();
    let half = Tool::Brush { hits: vec![(i, at)], radius: 9.0, dir: None };
    paint_part(&mut p, o, Channel::Color, &half, 4);
    let set = p.plate_settings(0, &s).unwrap();
    let r = p.slice(&s).unwrap();
    let (_, st) = gcode::generate(&r, &set).unwrap();
    let colors = r.layers.iter().map(|l| l.paths.iter().map(|p| p.tool).collect::<std::collections::BTreeSet<_>>().len() - 1).sum::<usize>();
    let sets: Vec<std::collections::BTreeSet<u8>> = r.layers.iter().map(|l| l.paths.iter().map(|p| p.tool).collect()).collect();
    let turns = sets.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(st.changes >= colors && st.changes <= colors + turns, "{} {colors} {turns}", st.changes);
    // La torre no pisa la pieza y cada cambio purga lo pedido.
    let (mut lo, mut hi) = (glam::DVec2::MAX, glam::DVec2::MIN);
    for q in r.layers.iter().flat_map(|l| &l.paths).filter(|p| p.role == Role::PrimeTower).flat_map(|p| &p.pts) {
        (lo, hi) = (lo.min(*q), hi.max(*q));
    }
    assert!(lo.min_element() >= 0.0 && hi.max_element() <= 220.0);
    for q in r.layers.iter().flat_map(|l| &l.paths).filter(|p| p.role != Role::PrimeTower).flat_map(|p| &p.pts) {
        assert!(q.x < lo.x || q.x > hi.x || q.y < lo.y || q.y > hi.y);
    }
    assert!(st.purged_g > 0.0);
    // Una posición ocupada se rechaza.
    let mut bad = s.clone();
    (bad.process.prime_tower_x, bad.process.prime_tower_y) = (90.0, 90.0);
    assert!(p.slice(&bad).is_err());
    // Purgar en el relleno gasta menos torre.
    let mut inside = s.clone();
    inside.process.flush_into_infill = true;
    inside.process.flush_multiplier = 1.0;
    let mut outside = inside.clone();
    outside.process.flush_into_infill = false;
    let grams = |s: &Settings| gcode::generate(&p.slice(s).unwrap(), &p.plate_settings(0, s).unwrap()).unwrap().1.purged_g;
    assert!(grams(&inside) <= grams(&outside));
}

#[test]
fn filamento_por_tipo_de_linea() {
    let (p, _) = cube_project();
    let mut s = multi();
    (s.process.wall_filament, s.process.infill_filament, s.process.prime_tower) = (2, 3, false);
    let r = p.slice(&s).unwrap();
    for q in r.layers.iter().flat_map(|l| &l.paths) {
        match q.role {
            Role::OuterWall | Role::InnerWall => assert_eq!(q.tool, 2),
            Role::Sparse => assert_eq!(q.tool, 3),
            Role::Top | Role::Bottom => assert_eq!(q.tool, 1),
            _ => {}
        }
    }
}

#[test]
fn soporte_costura_y_piel_pintados() {
    // Mesa: tapa ancha sobre un pie.
    let mut m = Mesh::cuboid(v(108., 108., 0.), v(112., 112., 10.));
    m.append(&Mesh::cuboid(v(100., 100., 10.), v(120., 120., 13.)));
    let mut p = Project::default();
    p.import("mesa.stl", &stl::write(&m), &bare()).unwrap();
    let id = ids(&mut p)[0];
    let s = bare();
    let has = |r: &slice::Sliced| r.layers.iter().flat_map(|l| &l.paths).any(|p| p.role == Role::Support || p.role == Role::SupportInterface);
    assert!(!has(&p.slice(&s).unwrap()));
    paint_part(&mut p, id, Channel::Support, &Tool::Overhang { angle: 45.0 }, 1);
    assert!(has(&p.slice(&s).unwrap()));
    let mut on = bare();
    on.process.support = SupportMode::Everywhere;
    paint_part(&mut p, id, Channel::Support, &Tool::Overhang { angle: 45.0 }, 2);
    assert!(!has(&p.slice(&on).unwrap()));

    // Costura en el centro de la cara x+, donde no hay ningún vértice.
    let (mut p, id) = cube_project();
    let mesh = p.scene().objects[0].parts[0].mesh.transformed(&p.scene().objects[0].matrix);
    let side = (0..12).find(|i| facing(&mesh, *i).x > 0.9).unwrap();
    let sides: Vec<usize> = (0..12).filter(|i| facing(&mesh, *i).x > 0.9).collect();
    let mid = mesh.tri(mesh.tris[side]).iter().fold(DVec3::ZERO, |a, b| a + *b / 3.0);
    let c = { let b = mesh.bounds().unwrap(); (DVec3::from(b.min) + DVec3::from(b.max)) / 2.0 };
    let strip = Tool::Brush { hits: (0..=20).flat_map(|k| sides.iter().map(move |t| (*t, [mid.x, c.y, c.z - 10.0 + k as f64]))).collect(), radius: 1.0, dir: None };
    paint_part(&mut p, id, Channel::Seam, &strip, 1);
    let (lo, hi) = at(&p, id);
    let outer = |r: &slice::Sliced| -> Vec<glam::DVec2> { r.layers.iter().flat_map(|l| &l.paths).filter(|p| p.role == Role::OuterWall).map(|p| p.pts[0]).collect() };
    for (i, q) in outer(&p.slice(&s).unwrap()).into_iter().enumerate() {
        assert!((q.y - (lo.y + hi.y) / 2.0).abs() < 0.6 && q.x > hi.x - 1.0, "{i} {q}");
    }
    // Vetar toda la cara trasera la aleja de ahí.
    paint_part(&mut p, id, Channel::Seam, &Tool::All, 0);
    let back = (0..12).find(|i| facing(&mesh, *i).y > 0.9).unwrap();
    paint_part(&mut p, id, Channel::Seam, &Tool::Smart { tri: back, angle: 20.0 }, 2);
    assert!(outer(&p.slice(&s).unwrap()).iter().all(|q| q.y < hi.y - 0.6));

    // Piel rugosa solo entre 5 y 10 mm, sin salirse del grosor pedido.
    paint_part(&mut p, id, Channel::Fuzzy, &Tool::Height { from: 5.0, to: 10.0 }, 1);
    let r = p.slice(&s).unwrap();
    for (i, l) in r.layers.iter().enumerate() {
        let w = l.paths.iter().find(|p| p.role == Role::OuterWall).unwrap();
        let rough = (26..48).contains(&i);
        if rough { assert!(w.pts.len() > 60, "{i} {}", w.pts.len()) } else if !(24..51).contains(&i) { assert!(w.pts.len() < 10, "{i}") }
        assert!(w.pts.iter().all(|q| q.x > lo.x - 0.15 && q.x < hi.x + 0.15));
    }
    let mut all = bare();
    all.process.fuzzy_skin = slicer_core::profile::FuzzySkin::External;
    assert!(p.slice(&all).unwrap().layers[80].paths.iter().any(|w| w.role == Role::OuterWall && w.pts.len() > 60));
}

#[test]
fn lector_de_gcode() {
    let (p, _) = cube_project();
    let s = bare();
    let (text, st) = gcode::generate(&p.slice(&s).unwrap(), &s).unwrap();
    let v = gview::read(&text, s.filament.diameter).unwrap();
    assert_eq!(v.layers.len(), st.layers);
    close(v.filament_mm.values().sum::<f64>(), st.filament_mm, 0.01);
    close(v.time_s, st.time_s, 0.12);
    close(v.layers.last().unwrap().z, 20.0, 1e-6);
    // Arcos, unidades relativas y archivo sin comentarios.
    let v = gview::read("G21\nG90\nM82\nG1 Z0.2 F600\nG1 X10 Y0\nG3 X-10 Y0 I-10 J0 E2 F1200\nG92 E0\nG1 Z0.4\nG2 X10 Y0 R10 E2\nT1\nG91\nG1 X5 E1\n", 1.75).unwrap();
    assert_eq!(v.layers.len(), 2);
    let len: f64 = v.segments.chunks(gview::FIELDS).map(|q| ((q[3] - q[0]) as f64).hypot((q[4] - q[1]) as f64)).sum();
    close(len, 20.0 * std::f64::consts::PI + 5.0, 0.01);
    let tops = v.segments.chunks(gview::FIELDS).map(|q| q[1]).fold(f32::MIN, f32::max);
    assert!(tops > 9.9);
    assert_eq!(v.filament_mm.len(), 2);
    for bad in ["", "hola", "G1 X1 Y1", "G28\nM104 S200"] {
        assert!(gview::read(bad, 1.75).is_err());
    }
}

fn facing(m: &Mesh, i: usize) -> DVec3 {
    let [a, b, c] = m.tri(m.tris[i]);
    (b - a).cross(c - a).normalize_or_zero()
}

#[test]
fn todas_las_pruebas_de_calibracion() {
    use slicer_core::{calib, font::Font, gview, profile::Flavor};
    let font = Font::parse(include_bytes!("../../../ui/assets/fonts/Oxanium-VariableFont_wght.ttf").to_vec()).unwrap();
    let mut s = Settings::default();
    s.printer.max_z = 300.0;
    for t in calib::catalog(&s) {
        s.printer.flavor = if t.id == "deceleration" { Flavor::Klipper } else { Flavor::Marlin };
        // Menos escalones que en la realidad: basta para comprobar cada tipo.
        let step = if t.step * 3.0 < (t.end - t.start).abs() && t.height > 0.0 { (t.end - t.start).abs() / 3.0 } else { t.step };
        let spec = calib::Spec { id: t.id.into(), start: t.start, end: t.end, step };
        let n = calib::steps(&spec).unwrap().len();
        let mut p = Project::default();
        p.add_test(&spec, &font, &s).unwrap_or_else(|e| panic!("{}: {e}", t.id));
        let set = p.plate_settings(0, &s).unwrap();
        let r = p.slice(&s).unwrap_or_else(|e| panic!("{}: {e}", t.id));
        let (g, st) = gcode::generate(&r, &set).unwrap();
        assert!(st.filament_g > 0.1, "{}", t.id);
        let v = gview::read(&g, 1.75).unwrap();
        let count = |m: &str| g.lines().filter(|l| l.starts_with(m)).collect::<std::collections::BTreeSet<_>>().len();
        match t.id {
            "temp" => assert!(count("M104 S") >= n - 1 && g.contains("M104 S215")),
            "advanceLine" | "advancePattern" | "advanceTower" => assert_eq!(count("M900 K"), n, "{}", t.id),
            "jerk" => assert_eq!(count("M205 X"), n),
            "junction" => assert_eq!(count("M205 J"), n),
            "shaperX" => assert_eq!(count("M593 X F"), n),
            "deceleration" => assert_eq!(count("SET_VELOCITY_LIMIT ACCEL_TO_DECEL="), n),
            "acceleration" => assert!(count("M204 S") >= n),
            "fan" => assert!(g.contains("M106 S255")),
            "retraction" => assert!(g.contains("G1 E-2.0000")),
            "retractionSpeed" => assert!(g.contains("F4800")),
            "flowRate" => {
                // El caudal real del archivo llega al que se pide.
                let top = v.segments.chunks(gview::FIELDS).filter(|x| (x[0] - x[3]).hypot(x[1] - x[4]) > 0.2).map(|x| x[11]).fold(0.0, f32::max) as f64;
                assert!((top - t.end).abs() < 0.6, "{top} {}", t.end);
            }
            "vfa" | "speed" | "arcs" => assert!(g.contains(&format!("F{:.0}", t.end * 60.0)), "{}", t.id),
            _ => {}
        }
        if t.id.starts_with("flow") && t.id != "flowRate" {
            assert_eq!(p.view().objects.len(), n);
        }
        // Se guarda y se recupera con el proyecto.
        if !p.view().objects.is_empty() {
            let mut q = Project::default();
            q.import("x.3mf", &p.save(&s).unwrap(), &s).unwrap();
            assert_eq!(q.view().plate_test, p.view().plate_test);
        }
    }
    s.printer.flavor = Flavor::Marlin;
    let bad = |id: &str, start, end, step| Project::default().add_test(&calib::Spec { id: id.into(), start, end, step }, &font, &s).unwrap_err();
    assert!(bad("temp", 0.0, 10.0, 0.0).contains("paso"));
    assert!(bad("temp", 20.0, 100.0, 40.0).contains("entre 150"));
    assert!(bad("deceleration", 500.0, 900.0, 100.0).contains("firmware"));
    assert!(bad("temp", 200.0, 400.0, 1.0).contains("alto"));
}

#[test]
fn pausas_y_plantillas_en_el_gcode() {
    use slicer_core::profile::{Event, EventKind};
    let mut s = Settings::default();
    s.printer.layer_gcode = "; capa [layer_num] a {layer_z}".into();
    s.printer.pause_gcode = "PARA".into();
    let mut p = Project::default();
    p.add_primitive("cube", &s).unwrap();
    p.set_events(0, vec![Event { z: 10.0, kind: EventKind::Change }, Event { z: 5.0, kind: EventKind::Pause }, Event { z: 12.0, kind: EventKind::Custom { gcode: "M117 {layer_num}".into() } }]).unwrap();
    let text = |s: &Settings| gcode::generate(&p.slice(s).unwrap(), &p.plate_settings(0, s).unwrap()).map(|g| g.0);
    let g = text(&s).unwrap();
    let at = |t: &str| g.find(t).unwrap_or_else(|| panic!("falta {t}"));
    assert!(at("PARA") < at("M600") && at("M600") < at("M117 "));
    assert!(at("; capa 0 a 0.2") < at("; capa 1 a 0.4"));
    // La pausa va antes de imprimir la capa que llega a esa altura.
    assert!(at(";Z:5.000") < at("PARA") && at("PARA") < at(";Z:5.200"));
    s.printer.layer_gcode = "{nada}".into();
    assert!(text(&s).unwrap_err().contains("nada"));
}

#[test]
fn perfiles_de_fabricantes_json() {
    use slicer_core::{profile::{Flavor, Library}, vendor::{self, Vendor}};
    // Una carpeta pequeña con el formato de los fabricantes.
    let dir = std::env::temp_dir().join(format!("lqtac-perfiles-{}", std::process::id()));
    let put = |p: &str, t: &str| { let f = dir.join(p); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, t).unwrap(); };
    put("Acme.json", r#"{"machine_list":[{"name":"base","sub_path":"machine/base.json"},{"name":"Acme Uno 0.4","sub_path":"machine/uno.json"}],
        "filament_list":[{"name":"Acme PLA","sub_path":"filament/pla.json"},{"name":"Otro","sub_path":"filament/otro.json"}],"process_list":[{"name":"0.20 Acme","sub_path":"process/p.json"}]}"#);
    put("Acme/machine/base.json", r#"{"name":"base","gcode_flavor":"klipper","printable_area":["-100x-100","100x-100","100x100","-100x100"],"printable_height":"180","nozzle_diameter":["0.4"],"machine_max_speed_x":["500"],"machine_max_speed_y":["400"],"machine_max_acceleration_extruding":["8000"],"mi_dato":"7"}"#);
    put("Acme/machine/uno.json", r#"{"name":"Acme Uno 0.4","inherits":"base","instantiation":"true","printer_model":"Acme Uno","printer_variant":"0.4","default_print_profile":"0.20 Acme","retraction_length":["0.6"],
        "machine_start_gcode":"START T={nozzle_temperature_initial_layer[0]} X={first_layer_print_min[0]} D=[mi_dato]\nM104 S[nozzle_temperature_initial_layer]\nM140 S{bed_temperature_initial_layer_single}"}"#);
    put("Acme/filament/pla.json", r#"{"name":"Acme PLA","instantiation":"true","compatible_printers_condition":"nozzle_diameter[0]==0.4","filament_type":["PLA"],"nozzle_temperature":["222"],"hot_plate_temp":["58"],"filament_max_volumetric_speed":["21"],"filament_retraction_length":["nil"],"filament_flow_ratio":["0.95"]}"#);
    put("Acme/filament/otro.json", r#"{"name":"Otro","instantiation":"true","compatible_printers":["Nadie"],"filament_type":["PLA"]}"#);
    put("Acme/process/p.json", r#"{"name":"0.20 Acme","instantiation":"true","compatible_printers":["Acme Uno 0.4"],"layer_height":"0.2","outer_wall_line_width":"110%","outer_wall_speed":"200","overhang_2_4_speed":"50%","default_acceleration":"8000","bridge_acceleration":"50%","sparse_infill_density":"15%","sparse_infill_pattern":"gyroid"}"#);
    let root = vendor::locate(&dir).unwrap();
    assert_eq!(vendor::vendors(&root), ["Acme"]);
    let v = Vendor::open(&root, "Acme").unwrap();
    assert_eq!(v.printers().len(), 1);
    let (lib, _) = v.import("Acme Uno 0.4").unwrap();
    let (p, f, q) = (&lib.printers[0], &lib.filaments[0], &lib.processes[0]);
    assert_eq!((lib.filaments.len(), p.flavor, p.bed_x, p.origin_x, p.max_speed[0], p.retraction_length), (1, Flavor::Klipper, 200.0, -100.0, 400.0, 0.6));
    assert_eq!((f.nozzle_temp, f.nozzle_temp_first, f.bed_temp, f.flow_ratio, f.retraction_length), (222, 222, 58, 0.95, -1.0));
    close(q.outer_wall_line_width, 0.44, 1e-9);
    assert_eq!((q.overhang_speeds[1], q.bridge_acceleration, q.infill_density), (100.0, 4000.0, 15.0));
    // El origen en el centro llega al G-code y a las plantillas.
    let s = Settings { printer: p.clone(), filament: f.clone(), process: q.clone(), ..Default::default() };
    let mut j = Project::default();
    j.add_primitive("cube", &s).unwrap();
    let g = gcode::generate(&j.slice(&s).unwrap(), &s).unwrap().0;
    assert!(g.contains("START T=222 X=-9.68 D=7") && g.contains("M140 S58"), "{}", &g[..900]);
    // Exportar, volver a leer y comparar.
    let text = vendor::export(&lib).unwrap();
    let (back, _) = vendor::read("a.json", text.as_bytes(), &[], p).unwrap();
    assert_eq!(back.printers, lib.printers);
    assert_eq!(vendor::compare(&serde_json::to_value(f).unwrap(), &serde_json::to_value(slicer_core::profile::Filament::default()).unwrap()).get("nozzleTemp").map(|d| d.0.clone()), Some(222.into()));
    // Un perfil suelto que hereda de uno de la carpeta.
    let own = r#"{"type":"filament","name":"Mi PLA","inherits":"Acme PLA","nozzle_temperature":["230"]}"#;
    let (mine, w) = vendor::read("mi.json", own.as_bytes(), &[root], p).unwrap();
    assert_eq!((mine.filaments[0].nozzle_temp, mine.filaments[0].flow_ratio, w.len()), (230, 0.95, 0));
    assert!(vendor::read("x.json", b"{}", &[], p).is_err() && vendor::read("x.json", b"no", &[], p).is_err());
    let mut all = Library::default();
    let n = all.printers.len();
    all.merge(lib.clone());
    all.merge(lib);
    assert_eq!(all.printers.len(), n + 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Archivo STEP escrito a mano: `body` son sus entidades a partir de `#100`.
fn step(unit: &str, body: &str) -> Vec<u8> {
    format!("ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\n#1=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNIT_ASSIGNED_CONTEXT((#2,#3))REPRESENTATION_CONTEXT('',''));\n#2={unit};\n#3=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));\n\
        #10=CARTESIAN_POINT('',(0.,0.,0.));\n#11=DIRECTION('',(0.,0.,1.));\n#12=DIRECTION('',(1.,0.,0.));\n#13=AXIS2_PLACEMENT_3D('',#10,#11,#12);\n#14=DIRECTION('',(0.,0.,-1.));\n#15=VECTOR('',#11,1.);\n{body}\nENDSEC;\nEND-ISO-10303-21;\n").into_bytes()
}
const MM: &str = "(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))";

/// Sólido de revolución sin costuras: cada cara curva va entre dos circunferencias.
/// `rings` son radio y altura; `faces`, la superficie entre cada anillo y el siguiente.
fn turned(rings: &[(f64, f64)], faces: &[String]) -> String {
    let mut t = String::new();
    for (i, (r, z)) in rings.iter().enumerate() {
        let n = 100 + i * 20;
        t += &format!("#{n}=CARTESIAN_POINT('',({r:?},0.,{z:?}));\n#{}=VERTEX_POINT('',#{n});\n#{}=CARTESIAN_POINT('',(0.,0.,{z:?}));\n#{}=AXIS2_PLACEMENT_3D('',#{},#11,#12);\n#{}=CIRCLE('',#{},{r:?});\n#{}=EDGE_CURVE('',#{},#{},#{},.T.);\n", n + 1, n + 2, n + 3, n + 2, n + 4, n + 3, n + 5, n + 1, n + 1, n + 4);
        t += &format!("#{}=ORIENTED_EDGE('',*,*,#{},.T.);\n#{}=EDGE_LOOP('',(#{}));\n#{}=FACE_BOUND('',#{},.T.);\n#{}=FACE_BOUND('',#{},.F.);\n", n + 6, n + 5, n + 7, n + 6, n + 8, n + 7, n + 9, n + 7);
    }
    let last = rings.len() - 1;
    let top = 100 + last * 20;
    // Tapas planas y caras curvas.
    t += &format!("#900=PLANE('',#103);\n#901=ADVANCED_FACE('',(#109),#900,.F.);\n#902=PLANE('',#{});\n#903=ADVANCED_FACE('',(#{}),#902,.T.);\n", top + 3, top + 8);
    let mut list = vec!["#901".to_string(), "#903".into()];
    for (i, f) in faces.iter().enumerate() {
        let (n, a, b) = (910 + i * 3, 100 + i * 20, 120 + i * 20);
        t += &format!("#{n}={f};\n#{}=ADVANCED_FACE('',(#{},#{}),#{n},.T.);\n", n + 1, a + 8, b + 9);
        list.push(format!("#{}", n + 1));
    }
    t + &format!("#990=CLOSED_SHELL('',({}));\n#991=MANIFOLD_SOLID_BREP('Pieza',#990);\n", list.join(","))
}

fn read_step(data: &[u8]) -> Project {
    let mut p = Project::default();
    let w = p.import("x.step", data, &Settings::default()).unwrap();
    assert!(w.is_empty(), "{w:?}");
    p
}

#[test]
fn step_de_superficies_curvas() {
    use std::f64::consts::PI;
    let check = |name: &str, body: String, volume: f64, area: f64| {
        let p = read_step(&step(MM, &body));
        let r = p.scene().objects[0].parts[0].mesh.report();
        assert!(r.watertight, "{name}: {r:?}");
        assert!((r.volume_mm3 / volume - 1.0).abs() < 0.004 && (r.area_mm2 / area - 1.0).abs() < 0.004, "{name}: {} {volume} {} {area}", r.volume_mm3, r.area_mm2);
        r.triangles
    };
    let caps = |a: f64, b: f64| PI * (a * a + b * b);
    check("cilindro", turned(&[(10.0, 0.0), (10.0, 30.0)], &["CYLINDRICAL_SURFACE('',#13,10.)".into()]), PI * 3000.0, caps(10.0, 10.0) + 600.0 * PI);
    let slant = 5.0 * 2f64.sqrt();
    check("cono", turned(&[(10.0, 0.0), (5.0, 5.0)], &[format!("CONICAL_SURFACE('',#13,10.,{:?})", -PI / 4.0)]), PI * 5.0 / 3.0 * 175.0, caps(10.0, 5.0) + PI * 15.0 * slant);
    // Zona esférica entre dos paralelos.
    let (r, h) = (10.0f64, 6.0f64);
    let c = (r * r - h * h).sqrt();
    check("esfera", turned(&[(c, -h), (c, h)], &["SPHERICAL_SURFACE('',#13,10.)".into()]), PI * 2.0 * h / 6.0 * (6.0 * c * c + 4.0 * h * h), caps(c, c) + 2.0 * PI * r * 2.0 * h);
    // Medio toro exterior: entre las dos circunferencias hay dos bandas, y solo vale una.
    let (major, minor) = (20.0, 5.0);
    check("toro", turned(&[(major, -minor), (major, minor)], &["TOROIDAL_SURFACE('',#13,20.,5.)".into()]), PI * major * major * 10.0 + PI * PI * minor * minor * major + 4.0 / 3.0 * PI * minor.powi(3), caps(major, major) + 2.0 * PI * PI * major * minor + 4.0 * PI * minor * minor);
    // Lo mismo como curva girada y como círculo desplazado.
    let profile = "#800=CARTESIAN_POINT('',(10.,0.,0.));\n#801=CARTESIAN_POINT('',(14.,0.,10.));\n#802=CARTESIAN_POINT('',(6.,0.,20.));\n#803=CARTESIAN_POINT('',(10.,0.,30.));\n#804=B_SPLINE_CURVE_WITH_KNOTS('',3,(#800,#801,#802,#803),.UNSPECIFIED.,.F.,.F.,(4,4),(0.,1.),.UNSPECIFIED.);\n#805=AXIS1_PLACEMENT('',#10,#11);\n";
    let (mut vol, mut side, n) = (0.0, 0.0, 4000);
    let at = |t: f64| { let u = 1.0 - t; (10.0 * u * u * u + 42.0 * u * u * t + 18.0 * u * t * t + 10.0 * t * t * t, 30.0 * u * u * t + 60.0 * u * t * t + 30.0 * t * t * t) };
    for i in 0..n {
        let ((r0, z0), (r1, z1)) = (at(i as f64 / n as f64), at((i + 1) as f64 / n as f64));
        vol += PI * (z1 - z0) * (r0 * r0 + r0 * r1 + r1 * r1) / 3.0;
        side += PI * (r0 + r1) * (r1 - r0).hypot(z1 - z0);
    }
    let body = turned(&[(10.0, 0.0), (10.0, 30.0)], &["SURFACE_OF_REVOLUTION('',#804,#805)".into()]);
    check("giro", format!("{profile}{body}"), vol, caps(10.0, 10.0) + side);
    let body = turned(&[(10.0, 0.0), (10.0, 30.0)], &["SURFACE_OF_LINEAR_EXTRUSION('',#104,#15)".into()]);
    let t = check("desplazamiento", body, PI * 3000.0, caps(10.0, 10.0) + 600.0 * PI);
    assert!(t < 1000, "{t}");
    // Esfera entera, sin ningún contorno útil, y en pulgadas.
    let ball = "#100=SPHERICAL_SURFACE('',#13,0.5);\n#101=CARTESIAN_POINT('',(0.,0.,0.5));\n#102=VERTEX_POINT('',#101);\n#103=VERTEX_LOOP('',#102);\n#104=FACE_BOUND('',#103,.T.);\n#105=ADVANCED_FACE('',(#104),#100,.T.);\n#106=CLOSED_SHELL('',(#105));\n#107=MANIFOLD_SOLID_BREP('',#106);\n#108=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#109);\n#109=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));";
    let p = read_step(&step("(CONVERSION_BASED_UNIT('INCH',#108)LENGTH_UNIT()NAMED_UNIT(*))", ball));
    let r = p.scene().objects[0].parts[0].mesh.report();
    assert!(r.watertight && (r.volume_mm3 / (4.0 / 3.0 * PI * 12.7f64.powi(3)) - 1.0).abs() < 0.005, "{r:?}");
}

#[test]
fn step_con_ensamblaje() {
    // Un cubo facetado colocado dos veces: girado 90° y a 50 mm.
    let mut b = String::new();
    let v = |i: usize| [(i & 1) * 10, (i >> 1 & 1) * 20, (i >> 2) * 30];
    (0..8).for_each(|i| { let [x, y, z] = v(i); b += &format!("#{}=CARTESIAN_POINT('',({x}.,{y}.,{z}.));\n", 100 + i); });
    let mut faces = vec![];
    for (i, f) in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]].iter().enumerate() {
        let n = 200 + i * 3;
        b += &format!("#{n}=POLY_LOOP('',({}));\n#{}=FACE_OUTER_BOUND('',#{n},.T.);\n#{}=FACE('',(#{}));\n", f.map(|k| format!("#{}", 100 + k)).join(","), n + 1, n + 2, n + 1);
        faces.push(format!("#{}", n + 2));
    }
    b += &format!("#300=CLOSED_SHELL('',({}));\n#301=FACETED_BREP('',#300);\n#302=FACETED_BREP_SHAPE_REPRESENTATION('',(#301,#13),#1);\n", faces.join(","));
    b += "#310=SHAPE_REPRESENTATION('',(#13),#1);\n#311=SHAPE_REPRESENTATION_RELATIONSHIP('','',#310,#302);\n#320=SHAPE_REPRESENTATION('',(#13,#331,#332),#1);\n#330=CARTESIAN_POINT('',(50.,0.,0.));\n#331=AXIS2_PLACEMENT_3D('',#330,#11,#12);\n#333=DIRECTION('',(0.,1.,0.));\n#332=AXIS2_PLACEMENT_3D('',#10,#11,#333);\n";
    for (n, place) in [(340, 331), (350, 332)] {
        b += &format!("#{n}=ITEM_DEFINED_TRANSFORMATION('','',#13,#{place});\n#{}=(REPRESENTATION_RELATIONSHIP('','',#310,#320)REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#{n})SHAPE_REPRESENTATION_RELATIONSHIP());\n", n + 1);
    }
    b += "#400=PRODUCT('Bloque','Bloque','',());\n#401=PRODUCT_DEFINITION_FORMATION('','',#400);\n#402=PRODUCT_DEFINITION('','',#401,$);\n#403=PRODUCT_DEFINITION_SHAPE('','',#402);\n#404=SHAPE_DEFINITION_REPRESENTATION(#403,#310);";
    let p = read_step(&step(MM, &b));
    let parts = &p.scene().objects[0].parts;
    assert_eq!(parts.len(), 2);
    let mut boxes: Vec<_> = parts.iter().map(|x| {
        assert!(x.name == "Bloque" && x.mesh.report().watertight);
        close(x.mesh.volume(), 6000.0, 1e-6);
        let b = x.mesh.bounds().unwrap();
        (b.min[0].round(), b.max[0].round(), b.max[1].round())
    }).collect();
    boxes.sort_by(|a, b| a.partial_cmp(b).unwrap());
    assert_eq!(boxes, [(-20.0, 0.0, 10.0), (50.0, 60.0, 20.0)]);
}

#[test]
fn step_reales_drc_obj_y_amf() {
    let s = Settings::default();
    let load = |name: &str, d: &[u8]| { let mut p = Project::default(); p.import(name, d, &s).map(|_| p) };
    let cube = "v 0 0 0\nv 10 0 0\nv 10 10 0\nv 0 10 0\nv 0 0 10\nv 10 0 10\nv 10 10 10\nv 0 10 10\n";
    let quads = format!("{cube}f 4//1 3 2 1\nf 5 6 7 8\nf 1/1 2 6 5\nf 2 3 7 6\nf -6 -5 -1 -2\nf 4 1 5 8\n");
    let p = load("a.OBJ", quads.as_bytes()).unwrap();
    let m = &p.scene().objects[0].parts[0].mesh;
    assert!(m.report().watertight);
    close(m.volume(), 1000.0, 1e-9);
    // Una cara cóncava no se sale de su contorno.
    let l = load("l.obj", b"v 0 0 0\nv 4 0 0\nv 1 1 0\nv 0 4 0\nf 1 2 3 4\n").unwrap();
    close(l.scene().objects[0].parts[0].mesh.area(), 4.0, 1e-9);
    assert!(load("x.obj", b"v 0 0 0\nf 1 2 3\n").err().unwrap().contains("no existen"));
    assert!(load("x.obj", b"v 0 a 0\n").err().unwrap().contains("línea 1"));
    let xml = |unit: &str, tail: &str| {
        let v: String = m.verts.iter().map(|v| format!("<vertex><coordinates><x>{}</x><y>{}</y><z>{}</z></coordinates></vertex>", v.x, v.y, v.z)).collect();
        let t: String = m.tris.iter().map(|t| format!("<triangle><v1>{}</v1><v2>{}</v2><v3>{}</v3></triangle>", t[0], t[1], t[2])).collect();
        format!("<?xml version=\"1.0\"?><amf unit=\"{unit}\"><material id=\"1\"/><material id=\"2\"/><object id=\"0\"><metadata type=\"name\">A &amp; B</metadata><mesh><vertices>{v}</vertices><volume materialid=\"2\">{t}</volume></mesh></object>{tail}</amf>")
    };
    let p = load("a.amf", xml("inch", "<constellation id=\"1\"><instance objectid=\"0\"><deltax>1</deltax><rz>90</rz></instance><instance objectid=\"0\"><deltax>9</deltax></instance></constellation>").as_bytes()).unwrap();
    let o = &p.scene().objects;
    assert_eq!((o.len(), o[0].name.as_str(), o[0].parts[0].filament), (2, "A & B", 2));
    close(o[0].parts[0].mesh.volume(), 1000.0 * 25.4f64.powi(3), 1e-3);
    assert!(load("a.amf", b"<x/>").is_err() && load("a.drc", b"DRACO").is_err() && load("a.step", b"x").is_err() && load("a.txt", b"x").err().unwrap().contains("STEP"));
    // Piezas de muestra externas: LQTAC_MUESTRAS es la carpeta `resources` que las contiene. Sin ella no se prueban.
    let samples = std::env::var("LQTAC_MUESTRAS").unwrap_or_default();
    if let Ok(d) = std::fs::read(format!("{samples}/calib/volumetric_speed/SpeedTestStructure.step")) {
        let p = load("a.step", &d).unwrap();
        let r = p.scene().objects[0].parts[0].mesh.report();
        assert!(r.watertight && (r.volume_mm3 / 3_187_547.0 - 1.0).abs() < 1e-3, "{r:?}");
    }
    for (f, volume) in [("handy_models/calicat", 12501.38), ("calib/pressure_advance/tower_with_seam", 219975.0), ("handy_models/OrcaPlug_v2", 1281.65)] {
        if let Ok(d) = std::fs::read(format!("{samples}/{f}.drc")) {
            let p = load("a.drc", &d).unwrap();
            let r = p.scene().objects[0].parts[0].mesh.report();
            assert!(r.watertight && (r.volume_mm3 - volume).abs() < 0.01, "{f} {r:?}");
            // Un archivo dañado da error, no un fallo del programa.
            for i in (0..d.len()).step_by(d.len() / 60 + 1) {
                let mut bad = d.clone();
                bad[i] ^= 0x55;
                let _ = load("a.drc", &bad);
                let _ = load("a.drc", &d[..i]);
            }
        }
    }
}

#[test]
fn encogimiento_y_forma_de_la_placa() {
    let mut p = Project::default();
    let mut s = Settings::default();
    p.add_primitive("cube", &s).unwrap();
    let width = |s: &Settings| {
        let r = slicer_core::calib::slice(&p.plate(0).unwrap(), s)?;
        let x = r.layers[5].paths.iter().filter(|p| p.role == slicer_core::slice::Role::OuterWall).flat_map(|p| p.pts.iter().map(|q| q.x)).fold((f64::MAX, f64::MIN), |a, x| (a.0.min(x), a.1.max(x)));
        Ok::<_, String>((x.1 - x.0, r.layers.last().unwrap().z))
    };
    let (w, z) = width(&s).unwrap();
    s.filament.shrink_xy = 98.0;
    s.filament.shrink_z = 99.0;
    let (w2, z2) = width(&s).unwrap();
    assert!((w2 - w - 20.0 * (1.0 / 0.98 - 1.0)).abs() < 0.02 && z2 > z + 0.15, "{w} {w2} {z} {z2}");
    // Placa redonda y zona reservada en el centro.
    let mut s = Settings::default();
    s.process.skirt_loops = 0;
    let round = |r: f64| (0..72).map(|i| { let a = i as f64 * std::f64::consts::TAU / 72.0; [110.0 + r * a.cos(), 110.0 + r * a.sin()] }).collect::<Vec<_>>();
    s.printer.bed_shape = round(110.0);
    assert!(width(&s).is_ok());
    s.printer.bed_shape = round(12.0);
    assert!(width(&s).unwrap_err().contains("se salen de la placa"));
    s.printer.bed_shape = vec![];
    s.printer.excluded = vec![[108.0, 108.0], [112.0, 108.0], [112.0, 112.0], [108.0, 112.0]];
    assert!(width(&s).unwrap_err().contains("zona reservada"));
}

#[test]
fn reparar_conserva_la_pintura() {
    let mut p = Project::default();
    let mut m = Mesh::cuboid(v(0.0, 0.0, 0.0), v(20.0, 20.0, 20.0));
    m.tris.remove(4);
    // Una aleta suelta que cruza la malla.
    m.verts.push(v(10.0, 10.0, 25.0));
    m.tris.push([6, 7, 8]);
    p.import("roto.stl", &slicer_core::stl::write(&m), &Settings::default()).unwrap();
    let id = ids(&mut p)[0];
    let part = |p: &mut Project| p.view().objects[0].parts[0].id;
    let first = part(&mut p);
    p.paint(first, Channel::Color, &Tool::Height { from: 0.0, to: 5.0 }, 2, 1).unwrap();
    let area = |p: &Project, id: u64| { let q = p.part(id).unwrap(); let c = q.codes(Channel::Color).unwrap().clone(); assert_eq!(c.len(), q.mesh.tris.len()); slicer_core::paint::facets(&q.mesh, &c).iter().map(|(_, t)| (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0).sum::<f64>() };
    let before = area(&p, first);
    let (a, b) = p.repair(id).unwrap();
    assert!(a.open_edges > 0 && b.open_edges + b.non_manifold_edges + b.flipped_edges == 0, "{b:?}");
    let q = part(&mut p);
    assert!((p.part(q).unwrap().mesh.volume() - 8000.0).abs() < 1.0);
    // La tapa (200 mm²) toma entero el color de su vecina.
    assert!((area(&p, q) - before).abs() <= 200.0 + 1e-6, "{} {before}", area(&p, q));
}

#[test]
fn la_pintura_se_convierte_en_piezas() {
    let mut p = Project::default();
    let set = Settings::default();
    p.import("caja.stl", &slicer_core::stl::write(&Mesh::cuboid(v(0.0, 0.0, 0.0), v(40.0, 40.0, 20.0))), &set).unwrap();
    let id = ids(&mut p)[0];
    let part = p.view().objects[0].parts[0].id;
    assert!(p.propose_inlay(id, &Default::default(), true).is_err(), "sin pintar no hay nada que separar");
    let top = { let m = p.part(part).unwrap().mesh; (0..12).find(|i| m.tri(m.tris[*i]).iter().all(|q| q.z > 19.0)).unwrap() };
    let at = p.view().objects[0].bounds.unwrap();
    let c = [(at.min[0] + at.max[0]) / 2.0, (at.min[1] + at.max[1]) / 2.0, 20.0];
    p.paint(part, Channel::Color, &Tool::Brush { hits: vec![(top, c)], radius: 9.0, dir: None }, 2, 1).unwrap();
    let r = p.propose_inlay(id, &Default::default(), true).unwrap();
    assert!(r.pieces == 1 && r.kept_mm2 > 240.0 && p.view().pending.is_none());
    p.propose_inlay(id, &Default::default(), false).unwrap();
    assert_eq!(p.commit(&set), Ok(true));
    let v = p.view();
    assert_eq!((v.objects.len(), v.plates.len()), (3, 3));
    assert!(v.objects[0].id == id && v.objects[0].parts[0].paint[0] != 0, "el original no se toca");
    assert_eq!((v.objects[1].plate, v.objects[2].plate, v.objects[2].parts[0].filament), (1, 2, 2));
    // El cuerpo lleva el hueco del pasador y los dos se laminan sin avisos de malla.
    assert_eq!(v.objects[1].parts.len(), 2);
    for i in 1..3 {
        p.select_plate(i).unwrap();
        assert!(!p.slice(&set).unwrap().warnings.iter().any(|w| w.contains("cerrad")));
    }
    p.undo().unwrap();
    assert_eq!(p.view().objects.len(), 1);
    // Sin conservar el original, lo sustituye.
    p.propose_inlay(id, &slicer_core::inlay::Spec { keep_original: false, ..Default::default() }, false).unwrap();
    p.commit(&set).unwrap();
    assert_eq!(p.view().objects.len(), 2);
}
