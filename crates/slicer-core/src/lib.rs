//! Núcleo de 3D Slicer by LQTAC. No depende de la interfaz: todo se puede probar en consola.
//!
//! Unidades: milímetros y grados. Matrices 4×4 en orden de columnas, igual que Three.js.

pub mod amf;
pub mod calib;
pub mod color;
pub mod drc;
pub mod extrude;
pub mod font;
pub mod gcode;
pub mod gview;
pub mod heights;
pub mod inlay;
pub mod joint;
pub mod mesh;
pub mod obj;
pub mod ops;
pub mod paint;
pub mod profile;
pub mod project;
pub mod ridge;
pub mod simplify;
pub mod slice;
pub mod step;
pub mod stl;
pub mod svg;
pub mod template;
pub mod texture;
pub mod threemf;
pub mod vendor;

/// Los errores son mensajes pensados para mostrarse tal cual a la persona usuaria.
pub type Result<T> = std::result::Result<T, String>;
