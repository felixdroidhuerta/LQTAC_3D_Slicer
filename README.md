# 3D Slicer by LQTAC (Rust + Tauri 2)

Laminador 3D nativo para Windows, con su propio núcleo en Rust.

## Estructura

| Ruta | Contenido |
| --- | --- |
| `crates/slicer-core/` | Núcleo en Rust, sin interfaz: mallas, STL, 3MF, STEP, OBJ, AMF, DRC, color, uniones, perfiles, calibración, laminado y G-code |
| `crates/printer-link/` | Conexión con impresoras: envío, estado, control, cámara y búsqueda en la red |
| `src-tauri/` | Aplicación Tauri 2: órdenes, archivos y ajustes |
| `ui/` | Interfaz en HTML, CSS y JavaScript con Three.js incluido. No necesita Node.js |
| `docs/HERRAMIENTAS.md` | Herramientas: qué está hecho, qué falta y fases |
| `slicy/` | Motor y modelo de lenguaje de Slicy (1,9 GB, fuera del repositorio) |
| `build/` | Preparar y empaquetar la IA de Slicy |
| `docs/ASISTENTE.md` | Slicy, servidor MCP, memoria y procesos |
| `ejemplos/cilindro_bicolor.3mf` | Modelo de prueba: dos colores en dos volúmenes |
| `identidad/` | Logotipos y recursos de Slicy |

## Uso en desarrollo

Requisitos: Rust estable con MSVC, Visual Studio Build Tools y WebView2.

```powershell
cargo run --release -p lqtac-3d-slicer
```

```powershell
cargo test -p slicer-core -p printer-link
```

Diagnóstico de un modelo por consola:

```powershell
cargo run --release -p slicer-core --example inspeccionar -- modelo.3mf
```

Estado de la malla de cualquier formato admitido:

```powershell
cargo run --release -p slicer-core --example leer -- pieza.step
```

## Instalador

```powershell
.\build\build-installer.ps1
```

Crea `output\instalador\3D-Slicer-<versión>-instalador.exe`, un solo archivo de unos 29 MB. Está en `installer/` y sigue el de VS Voxi: Slicy guía los pasos, se instala solo para el usuario, sin permisos de administrador, y sirve también para actualizar y desinstalar.

| Parte | Tamaño | |
| --- | --- | --- |
| Programa | 60 MB instalado | Siempre |
| IA de Slicy | 1,9 GB | Opcional, sin marcar. Se toma de un paquete junto al instalador, de VS Voxi si está en el equipo, o de GitHub (publicación `components-v1.0.0`) |
| Conexión con Claude y Codex | | Opcional. Marcada si se detectan. El permiso se da después en Slicy → Ajustes |

Para llevar la IA a otro equipo sin internet, crea su paquete y copia la carpeta junto al instalador:

```powershell
.\build\build-components.ps1 -Version 1.0.0 -OutputDirectory "$PWD\output\instalador\slicy-1.0.0"
```

El instalador no lleva firma digital: Windows SmartScreen puede avisar al abrirlo. `pruebas/instalador/probar.py` lo recorre entero en una carpeta de prueba.

## Qué está comprobado

- Las 76 pruebas del núcleo: sólidos cerrados, macho y hembra sin interferencia, avance de la rosca, volumen extruido, paredes finas, puentes, soportes de árbol, balsa, ajustes por objeto y modificadores, altura variable, cortes con conectores, simplificación, texto, SVG, texturas, pintura, varios filamentos, perfiles de fabricantes, calibraciones, formatos y G-code dentro de la placa.
- El recorrido completo en la aplicación: abrir, separar, unir, laminar, guardar, reabrir y exportar.
- Las pruebas de interfaz de `pruebas/ui`: 73 frases de principiante sin modelo de lenguaje, el recorrido con botones, las líneas en relieve y la pintura convertida en piezas.
- La importación de cuatro 3MF reales.
- Los perfiles de fabricantes, laminando dos cubos con cada impresora. De una colección con muchas marcas, hasta tres por fabricante: funcionan 173 de 174; falla la Bambu Lab H2D 0.6 al cambiar de filamento. De Creality Print, 326 de 358: a 28 les faltan perfiles de impresión en la propia instalación, y las cuatro restantes son dos Flashforge Adventurer 3, la Creality CR-30 (de cinta) y una Folgertech i3.
- La conexión, con 8 pruebas y servidores simulados en este equipo.

**Con una Ender-3 V3 KE real** funcionan la búsqueda, la prueba de conexión y la lectura de estado. **Falta probar el envío de trabajos y las demás marcas.** Las claves de conexión se guardan sin cifrar en la carpeta de datos del programa.

**Falta la prueba física.** Ningún G-code se ha impreso todavía. Antes del primero, revisa el G-code
de inicio y las medidas de tu impresora. Las holguras son de partida: calíbralas con el kit.

## Decisiones de diseño

- **Nada cambia sin confirmar.** Separar y unir crean una propuesta; «Aplicar» la convierte en un único paso que se puede deshacer.
- **Pintura no es volumen.** Un 3MF pintado se identifica como tal y no se ofrece separarlo.
- **Solapes entre colores.** Gana el último volumen de la lista.
- **Tope mecánico.** El plano de contacto es el tope de la rosca. Macho y hembra se generan con la misma fase, así que al hacer tope la pieza recupera su orientación.
- **Holgura.** Es perpendicular a la superficie y se aplica entera en la hembra, igual que en el kit de calibración.
- **Paredes de ancho variable.** Donde no caben dos líneas se sigue el eje medio de la zona, con una o dos líneas ajustadas al grosor.
- **Ajustes propios.** Cama, objeto y parte guardan solo lo que cambian; lo demás sigue al nivel superior.
- **Camas.** La posición de cada pieza es relativa a su cama. Solo al guardar se pasan a una rejilla común, para que otros programas vean las mismas camas.
- **3MF compatible.** Nombres, filamentos y camas usan los metadatos habituales de otros laminadores. La posición montada va en `Metadata/lqtac_assembly.json`, que otros programas ignoran.

## Licencias

AGPL-3.0 o posterior: el texto está en `LICENSE` y la procedencia de formatos y fórmulas, en `NOTICE.md`.
Three.js es MIT, `boolmesh` es MPL-2.0 y la tipografía Oxanium es OFL.
