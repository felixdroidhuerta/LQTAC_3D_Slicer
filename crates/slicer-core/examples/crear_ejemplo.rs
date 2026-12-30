//! Crea `ejemplos/cilindro_bicolor.3mf`: el caso de prueba de `Motor_Color_Split_3D.md`.

use slicer_core::{
    mesh::Mesh,
    project::{Object, Part, Scene},
    threemf,
};

fn main() {
    let parts = vec![
        Part::new("Base coral", Mesh::cylinder(20.0, 0.0, 20.0, 96), 2),
        Part::new("Tapa turquesa", Mesh::cylinder(20.0, 20.0, 40.0, 96), 1),
    ];
    let scene = Scene {
        objects: vec![Object::new("Cilindro bicolor", parts)],
        palette: vec!["#23D9D4".into(), "#FA7D70".into()],
        ..Default::default()
    };
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../ejemplos/cilindro_bicolor.3mf");
    std::fs::write(path, threemf::write(&scene, [220.0, 220.0]).expect("3MF")).expect("escribir el ejemplo");
}
