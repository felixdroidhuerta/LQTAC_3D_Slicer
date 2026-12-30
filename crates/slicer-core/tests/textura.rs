//! Texturas: la malla sigue cerrada, solo cambia la zona elegida y los encajes no se tocan.

use glam::{DMat4, DVec3};
use slicer_core::{
    joint::{JointKind, JointSpec},
    mesh::Mesh,
    ops::{self, BoolOp},
    paint::{Channel, Tool},
    profile::Settings,
    project::{Object, Part, Project, Scene},
    stl, texture::{self, Image, Projection, Relief, Spec},
    threemf,
};

fn project(shape: &str) -> (Project, u64) {
    let mut p = Project::default();
    p.add_primitive(shape, &Settings::default()).unwrap();
    let id = p.view().objects[0].id;
    (p, id)
}

fn placed(p: &Project, id: u64) -> Mesh {
    let o = p.scene().object(id).unwrap();
    o.combined().transformed(&o.matrix)
}

fn spec() -> Spec {
    Spec { detail: 0.5, ..Default::default() }
}

#[test]
fn todas_las_texturas_dan_solidos_cerrados() {
    use rayon::prelude::*;
    texture::PATTERNS.par_iter().for_each(|(name, _, period, f)| {
        let v: Vec<f64> = (0..4000).map(|i| f(i as f64 * 0.0137, i as f64 * 0.0091)).collect();
        assert!(v.iter().all(|h| (-1e-9..=1.0 + 1e-9).contains(h)), "{name} se sale de 0 a 1");
        let (lo, hi) = v.iter().fold((1.0f64, 0.0f64), |a, h| (a.0.min(*h), a.1.max(*h)));
        assert!(lo < 0.2 && hi > 0.8, "{name} apenas tiene relieve: {lo} a {hi}");
        for i in 0..300 {
            let (x, y) = (i as f64 * 0.173, i as f64 * 0.219);
            assert!((f(x, y) - f(x + period[0], y)).abs() < 1e-6 && (f(x, y) - f(x, y + period[1])).abs() < 1e-6, "{name} no se repite");
        }
        for (shape, projection) in [("cube", Projection::Box), ("cylinder", Projection::Cylinder), ("sphere", Projection::Box)] {
            let (mut p, id) = project(shape);
            let before = placed(&p, id).report();
            let (_, n) = p.propose_texture(id, None, &Spec { pattern: name.to_string(), projection, ..spec() }).unwrap();
            let r = placed(&p, id).report();
            assert!(r.watertight && r.shells == 1, "{name} en {shape}: {r:?}");
            assert_eq!(n, r.triangles);
            let grown = (r.volume_mm3 - before.volume_mm3) / before.area_mm2;
            assert!((0.02..0.6).contains(&grown), "{name} en {shape} crece {grown}");
        }
    });
    assert_eq!(texture::catalog().len(), 15);
}

#[test]
fn sentido_profundidad_y_base() {
    for (relief, lo, hi) in [(Relief::Out, 0.0, 0.8), (Relief::In, -0.8, 0.0), (Relief::Both, -0.4, 0.4)] {
        for invert in [false, true] {
            let (mut p, id) = project("cube");
            let c = placed(&p, id).bounds().unwrap();
            p.propose_texture(id, None, &Spec { depth: 0.8, relief, invert, keep_top: true, ..spec() }).unwrap();
            let m = placed(&p, id);
            let b = m.bounds().unwrap();
            assert!((b.max[0] - c.max[0]) <= hi + 1e-9 && (b.max[0] - c.max[0]) >= lo - 1e-9);
            // La base y la cara de arriba siguen lisas y en su sitio.
            assert!((b.min[2] - c.min[2]).abs() < 1e-9 && (b.max[2] - c.max[2]).abs() < 1e-9);
            let mid = (c.min[0] + c.max[0]) / 2.0;
            for v in m.verts.iter().filter(|v| v.x > mid + 5.0 && (v.y - mid).abs() < 8.0 && v.z > 2.0 && v.z < 18.0) {
                assert!((lo - 1e-9..=hi + 1e-9).contains(&(v.x - c.max[0])), "{relief:?}: {}", v.x - c.max[0]);
            }
        }
    }
    // Sin proteger la base, la pieza vuelve a apoyarse en la cama.
    let (mut p, id) = project("cube");
    p.propose_texture(id, None, &Spec { keep_base: false, ..spec() }).unwrap();
    assert!(placed(&p, id).bounds().unwrap().min[2].abs() < 1e-9);
}

#[test]
fn propuesta_deshacer_y_escala() {
    let (mut p, id) = project("cube");
    let before = placed(&p, id);
    p.propose_texture(id, None, &spec()).unwrap();
    p.cancel();
    assert_eq!(placed(&p, id), before);
    // Repetir con otros valores no acumula relieve.
    p.propose_texture(id, None, &spec()).unwrap();
    let once = placed(&p, id);
    p.propose_texture(id, None, &Spec { depth: 2.0, ..spec() }).unwrap();
    p.propose_texture(id, None, &spec()).unwrap();
    assert_eq!(placed(&p, id), once);
    let at = p.scene().object(id).unwrap().matrix;
    p.commit(&Settings::default()).unwrap();
    assert_eq!(p.scene().object(id).unwrap().matrix, at);
    assert_eq!(p.view().undo.as_deref(), Some("Aplicar textura"));
    p.undo().unwrap();
    assert_eq!(placed(&p, id), before);
    // Con otra escala, girada o reflejada, la profundidad sigue siendo la pedida.
    for m in [DMat4::from_scale(DVec3::new(3.0, 0.5, 1.0)), DMat4::from_scale(DVec3::new(-1.0, 1.0, 1.0)), DMat4::from_rotation_z(0.5)] {
        let (mut p, id) = project("cube");
        let at = p.scene().object(id).unwrap().matrix * m;
        p.set_matrices(&[(id, at.to_cols_array())], true).unwrap();
        let a = placed(&p, id);
        p.propose_texture(id, None, &Spec { depth: 0.6, ..spec() }).unwrap();
        let b = placed(&p, id);
        assert!(b.report().watertight);
        let (a, b) = (a.bounds().unwrap(), b.bounds().unwrap());
        let d = b.max[2] - a.max[2];
        assert!((0.4..=0.601).contains(&d), "{d}");
        assert!(b.max[0] > a.max[0]);
    }
}

#[test]
fn solo_la_zona_pintada_y_sin_perder_el_color() {
    let (mut p, id) = project("cube");
    let part = p.scene().object(id).unwrap().parts[0].id;
    assert!(p.propose_texture(id, None, &Spec { painted: true, ..spec() }).is_err());
    p.paint(part, Channel::Texture, &Tool::Height { from: 5.0, to: 10.0 }, 1, 1).unwrap();
    p.paint(part, Channel::Color, &Tool::Height { from: 0.0, to: 7.0 }, 2, 2).unwrap();
    let before = placed(&p, id).bounds().unwrap();
    let painted = |p: &Project| -> f64 {
        let o = p.scene().object(id).unwrap();
        slicer_core::paint::facets(&o.parts[0].mesh, o.parts[0].codes(Channel::Color).unwrap()).iter().map(|(_, t)| (t[1] - t[0]).cross(t[2] - t[0]).length() / 2.0).sum()
    };
    let color = painted(&p);
    p.propose_texture(id, None, &Spec { painted: true, detail: 0.3, ..spec() }).unwrap();
    let m = placed(&p, id);
    assert!(m.report().watertight);
    let out = |v: &DVec3| v.x > before.max[0] + 1e-6 || v.x < before.min[0] - 1e-6 || v.y > before.max[1] + 1e-6 || v.y < before.min[1] - 1e-6;
    let moved: Vec<f64> = m.verts.iter().filter(|v| out(v)).map(|v| v.z).collect();
    assert!(moved.len() > 1000 && moved.iter().all(|z| (4.9..=10.1).contains(z)));
    // El color crece algo porque la superficie con relieve es mayor.
    let after = painted(&p);
    assert!(after > color * 0.97 && after < color * 1.4, "{color} → {after}");
    // La marca de trabajo ni se guarda ni bloquea otras operaciones.
    p.commit(&Settings::default()).unwrap();
    assert!(p.scene().object(id).unwrap().parts[0].codes(Channel::Texture).is_none());
    let (mut p, id) = project("cube");
    let part = p.scene().object(id).unwrap().parts[0].id;
    p.paint(part, Channel::Texture, &Tool::All, 1, 1).unwrap();
    let plain = { let (q, _) = project("cube"); q.save(&Settings::default()).unwrap().len() };
    assert!((p.save(&Settings::default()).unwrap().len() as i64 - plain as i64).abs() < 20);
    p.repair(id).unwrap();
    // Proyección plana: solo la cara elegida.
    let (mut p, id) = project("cube");
    let part = p.scene().object(id).unwrap().parts[0].clone();
    let side = (0..part.mesh.tris.len()).find(|i| { let t = part.mesh.tri(part.mesh.tris[*i]); (t[1] - t[0]).cross(t[2] - t[0]).normalize().x > 0.9 }).unwrap();
    p.paint(part.id, Channel::Texture, &Tool::Smart { tri: side, angle: 20.0 }, 1, 1).unwrap();
    p.propose_texture(id, None, &Spec { painted: true, projection: Projection::Flat, ..spec() }).unwrap();
    let b = placed(&p, id).bounds().unwrap();
    assert!(b.max[0] > before.max[0] + 0.3 && b.min == before.min && b.max[1] == before.max[1]);
}

/// Cilindro de dos colores: lo que tapa la otra pieza no puede cambiar.
#[test]
fn los_encajes_quedan_protegidos() {
    let set = Settings::default();
    let make = || {
        let parts = vec![Part::new("Base", Mesh::cylinder(20.0, 0.0, 20.0, 64), 2), Part::new("Tapa", Mesh::cylinder(20.0, 20.0, 40.0, 64), 1)];
        let mut o = Object::new("Cilindro", parts);
        o.matrix = DMat4::from_translation(DVec3::new(100.0, 100.0, 0.0));
        let mut p = Project::default();
        p.import("a.3mf", &threemf::write(&Scene { objects: vec![o], palette: vec!["#23D9D4".into(), "#FA7D70".into()], ..Default::default() }, [220.0, 220.0]).unwrap(), &set).unwrap();
        let id = p.view().objects[0].id;
        (p, id)
    };
    // En un solo objeto, las partes siguen compartiendo el plano de contacto.
    let (mut p, id) = make();
    p.propose_texture(id, None, &spec()).unwrap();
    let o = p.scene().object(id).unwrap();
    let common = ops::boolean(&o.parts[0].mesh, &o.parts[1].mesh, BoolOp::Intersection).map_or(0.0, |m| m.volume());
    assert!(common.abs() < 1e-3, "se pisan {common} mm³");
    assert!((o.parts[0].mesh.bounds().unwrap().max[2] - 20.0).abs() < 1e-6);

    // Separadas y unidas con rosca.
    p.cancel();
    p.propose_separation(id, true).unwrap();
    p.commit(&set).unwrap();
    let ids: Vec<u64> = p.view().objects.iter().map(|o| o.id).collect();
    let joint = JointSpec { kind: JointKind::ThreadAcme, diameter_mm: 16.0, length_mm: 10.0, pitch_mm: 2.5, clearance_mm: 0.2, ..Default::default() };
    p.propose_joint(ids[0], ids[1], &joint, 0.2).unwrap();
    p.commit(&set).unwrap();
    let mounted = |p: &Project, id: u64| { let o = p.scene().object(id).unwrap(); o.combined().transformed(&o.assembly.unwrap()) };
    let old = ids.iter().map(|i| mounted(&p, *i)).collect::<Vec<_>>();
    for id in &ids {
        p.propose_texture(*id, None, &Spec { projection: Projection::Cylinder, ..spec() }).unwrap();
        p.commit(&set).unwrap();
    }
    let new = ids.iter().map(|i| mounted(&p, *i)).collect::<Vec<_>>();
    let axis = |m: &Mesh| { let b = m.bounds().unwrap(); DVec3::new((b.min[0] + b.max[0]) / 2.0, (b.min[1] + b.max[1]) / 2.0, 0.0) };
    let c = axis(&old[0]);
    let core = Mesh::cylinder(15.0, 5.0, 35.0, 64).transformed(&DMat4::from_translation(c));
    for (a, b) in old.iter().zip(&new) {
        assert!(b.report().watertight);
        assert!(b.volume() > a.volume() * 1.002, "la textura no se ha aplicado");
        // Por dentro (rosca, tope y agujero) nada ha cambiado.
        let (a, b) = (ops::boolean(a, &core, BoolOp::Intersection).unwrap(), ops::boolean(b, &core, BoolOp::Intersection).unwrap());
        assert!((a.volume() - b.volume()).abs() < 0.5, "{} → {}", a.volume(), b.volume());
    }
    let hit = ops::boolean(&new[0], &new[1], BoolOp::Intersection).map_or(0.0, |m| m.volume());
    assert!(hit.abs() < 0.05, "las piezas se pisan {hit} mm³");
}

#[test]
fn imagen_propia() {
    // Mitad izquierda negra y derecha blanca, 64 × 32, sin repetir.
    let bytes: Vec<u8> = (0..64 * 32).map(|i| if i % 64 < 32 { 0 } else { 255 }).collect();
    let image = |w: usize, h: usize, data: &[u8]| Some(Image { width: w, height: h, data: base64(data) });
    let (mut p, id) = project("disc");
    let s = Spec { image: image(64, 32, &bytes), repeat: false, size: 20.0, depth: 1.0, projection: Projection::Flat, detail: 0.3, ..spec() };
    let c = placed(&p, id).bounds().unwrap();
    p.propose_texture(id, None, &s).unwrap();
    let m = placed(&p, id);
    let (x, y) = ((c.min[0] + c.max[0]) / 2.0, (c.min[1] + c.max[1]) / 2.0);
    let top = |dx: f64, dy: f64| m.verts.iter().filter(|v| (v.x - x - dx).hypot(v.y - y - dy) < 0.6).map(|v| v.z).fold(f64::MIN, f64::max);
    assert!((top(5.0, 0.0) - 3.0).abs() < 1e-6 && (top(-5.0, 0.0) - 2.0).abs() < 1e-6, "{} {}", top(5.0, 0.0), top(-5.0, 0.0));
    // Fuera de la imagen (20 × 10 mm) no hay relieve.
    assert!((top(5.0, 9.0) - 2.0).abs() < 1e-6 && (top(14.0, 0.0) - 2.0).abs() < 1e-6);
    for bad in [image(64, 31, &bytes), image(0, 0, &[]), Some(Image { width: 2, height: 2, data: "¿?".into() })] {
        assert!(p.propose_texture(id, None, &Spec { image: bad, ..s.clone() }).is_err());
    }
}

fn base64(d: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    d.chunks(3).flat_map(|c| {
        let n = (0..3).fold(0u32, |a, i| a << 8 | *c.get(i).unwrap_or(&0) as u32);
        (0..4).map(move |i| if i <= c.len() { T[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' })
    }).collect()
}

#[test]
fn valores_no_validos_y_tamano_limitado() {
    let (mut p, id) = project("cube");
    for bad in [Spec { size: 0.0, ..spec() }, Spec { depth: f64::NAN, ..spec() }, Spec { depth: 9.0, ..spec() }, Spec { detail: 0.0, ..spec() }, Spec { pattern: "nada".into(), ..spec() }] {
        assert!(p.propose_texture(id, None, &bad).is_err());
    }
    assert!(p.propose_texture(id, Some(9), &spec()).is_err());
    // Una pieza de 20 cm con el detalle más fino no pasa del límite.
    let at = p.scene().object(id).unwrap().matrix * DMat4::from_scale(DVec3::splat(10.0));
    p.set_matrices(&[(id, at.to_cols_array())], true).unwrap();
    let t = std::time::Instant::now();
    let (warnings, n) = p.propose_texture(id, None, &Spec { detail: 0.2, size: 10.0, ..spec() }).unwrap();
    println!("20 cm: {n} triángulos en {:?} · {warnings:?}", t.elapsed());
    assert!(n < 1_300_000 && warnings.iter().any(|w| w.contains("detalle baja")));
    let data = stl::write(&placed(&p, id));
    assert!(stl::read(&data).is_ok());
}

/// Hundir la textura no pliega las aristas ni atraviesa una pared fina.
#[test]
fn hacia_dentro_no_se_pisa() {
    for shape in ["cube", "cylinder"] {
        for name in ["hex", "bricks", "knurl"] {
            let (mut p, id) = project(shape);
            let before = placed(&p, id);
            let (w, _) = p.propose_texture(id, None, &Spec { pattern: name.into(), depth: 1.0, relief: Relief::In, ..Default::default() }).unwrap();
            assert!(w.is_empty(), "{shape} {name}: {w:?}");
            let m = placed(&p, id);
            assert!(m.volume() < before.volume() * 0.98);
            // Lo que queda está dentro de la pieza original.
            let out = ops::boolean(&m, &before, BoolOp::Difference).map_or(0.0, |m| m.volume());
            assert!(out.abs() < 0.05, "{shape} {name}: {out}");
        }
    }
    // Una esfera pequeña con mucho hundimiento sí avisa.
    let (mut p, id) = project("sphere");
    let at = p.scene().object(id).unwrap().matrix * DMat4::from_scale(DVec3::splat(0.4));
    p.set_matrices(&[(id, at.to_cols_array())], true).unwrap();
    let (w, _) = p.propose_texture(id, None, &Spec { depth: 5.0, size: 3.0, relief: Relief::Both, ..spec() }).unwrap_or_else(|e| (vec![e], 0));
    assert!(!w.is_empty());
    let plate = |h: f64| {
        let (mut p, id) = project("cube");
        let at = p.scene().object(id).unwrap().matrix * DMat4::from_scale(DVec3::new(1.0, h / 20.0, 1.0));
        p.set_matrices(&[(id, at.to_cols_array())], true).unwrap();
        (p, id)
    };
    let (mut p, id) = plate(1.2);
    let s = Spec { depth: 1.0, relief: Relief::In, ..spec() };
    let (w, _) = p.propose_texture(id, None, &s).unwrap();
    assert!(w.iter().any(|w| w.contains("lisas")), "{w:?}");
    assert!(placed(&p, id).report().watertight);
    let (mut p, id) = plate(5.0);
    assert!(p.propose_texture(id, None, &s).unwrap().0.is_empty());
}

#[test]
fn se_lamina_con_relieve() {
    let (mut p, id) = project("cylinder");
    let set = Settings::default();
    let plain = p.slice(&set).unwrap();
    p.propose_texture(id, None, &Spec { projection: Projection::Cylinder, pattern: "ribs".into(), depth: 1.0, ..spec() }).unwrap();
    p.commit(&set).unwrap();
    let r = p.slice(&set).unwrap();
    let wall = |s: &slicer_core::slice::Sliced| -> f64 { s.layers[50].paths.iter().filter(|p| p.role == slicer_core::slice::Role::OuterWall).flat_map(|p| p.pts.windows(2)).map(|w| w[0].distance(w[1])).sum() };
    assert!(wall(&r) > wall(&plain) * 1.03, "{} {}", wall(&plain), wall(&r));
    // El número de estrías es entero: el radio se repite sin salto en la costura.
    let m = placed(&p, id);
    assert!(m.report().watertight);
}
