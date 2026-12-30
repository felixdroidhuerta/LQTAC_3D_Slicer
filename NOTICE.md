# Procedencia y licencias

3D Slicer by LQTAC se distribuye con la licencia AGPL-3.0 o posterior (`LICENSE`).

Está escrito en Rust y no incorpora el código C++ de otros laminadores. Estas partes siguen formatos, fórmulas o comportamientos de [OrcaSlicer](https://github.com/OrcaSlicer/OrcaSlicer) (AGPL-3.0), que a su vez deriva de Bambu Studio, PrusaSlicer y Slic3r:

- `crates/slicer-core/src/slice/multi.rs`: fórmula del volumen de purga entre colores.
- `crates/slicer-core/src/paint.rs`: codificación de la pintura por triángulo en 3MF.
- `crates/slicer-core/src/threemf.rs`, `project.rs`, `profile.rs`, `template.rs` y `vendor.rs`: nombres de ajustes, rejilla de camas, plantillas de G-code y formato de los perfiles.
- `crates/slicer-core/src/gcode.rs` y `slice/mod.rs`: etiquetas y comportamiento del G-code.
- `crates/printer-link/`: forma de hablar con cada tipo de impresora.

Otros componentes: Three.js (MIT, `ui/vendor/LICENSE`), `boolmesh` (MPL-2.0) y la tipografía Oxanium (OFL). Las licencias de la IA de Slicy están en `slicy/licenses`.
