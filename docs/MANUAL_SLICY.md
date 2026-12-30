# Manual de herramientas de Slicy

Lo genera el programa con `pruebas/ui/correr.ps1 manual.py` a partir de sus herramientas y ajustes. No se edita a mano: las palabras y los ejemplos se cambian en `ui/vocabulario.md`.

42 herramientas y 154 ajustes.

## Herramientas

### Ver el estado · `slicer_status`

Resumen de lo que hay abierto: archivo, camas, objetos con su id y medidas, selección, ajustes en uso, laminado y cambios sin guardar. Empieza siempre por aquí.

Tipo: solo consulta.

### Leer el manual · `slicer_guide`

Manual del programa por temas: cómo se usa cada herramienta, límites y buenas prácticas de impresión 3D.

Tipo: solo consulta.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `topic` | Tema | `inicio`, `modelos`, `camas`, `cortes`, `uniones`, `colores`, `texturas`, `pintura`, `ajustes`, `perfiles`, `calibracion`, `laminado`, `impresoras`, `procesos`, `seguridad` |

### Ver los detalles del proyecto · `slicer_project`

Árbol completo del proyecto: camas, objetos, partes, filamentos, colores, posición, medidas, volumen, defectos de malla, ajustes propios y eventos.

Tipo: solo consulta.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `object` | Id o nombre del objeto. Sin él: el seleccionado o el único que haya | texto |

### Medir · `slicer_measure`

Medidas exactas de un objeto (caja, centro, volumen, peso aproximado) o distancia entre dos objetos.

Tipo: solo consulta.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `a` | Id o nombre del objeto. Sin él: el seleccionado o el único que haya | texto |
| `b` | Segundo objeto, para medir la separación entre los dos | texto |

### Buscar archivos · `slicer_files`

Busca modelos 3D, G-code, SVG, imágenes y perfiles por nombre en Descargas, Escritorio, Documentos y Modelos 3D, o en la carpeta que se indique. Devuelve rutas completas para las demás herramientas.

Tipo: solo consulta.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `folder` | Carpeta donde buscar | texto |
| `text` | Parte del nombre. Vacío: los más recientes | texto |

### Abrir un archivo · `slicer_open`

Abre o añade modelos STL, 3MF, STEP, OBJ, AMF o DRC a la cama en uso, o muestra un G-code en el visor. No quita lo que ya hay.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `path` | Ruta completa del archivo | texto |
| `paths` | Varias rutas completas | lista |

### Guardar el proyecto · `slicer_save`

Guarda el proyecto entero en un archivo 3MF. Sin ruta, usa la del último guardado. No sustituye un archivo distinto salvo que overwrite sea true.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `overwrite` | true para sustituir un archivo que ya existe | sí o no |
| `path` | Ruta completa terminada en .3mf | texto |

### Empezar un proyecto nuevo · `slicer_new`

Cierra el proyecto y empieza uno vacío. Si hay cambios sin guardar hace falta discard=true, y solo si la persona lo ha pedido.

Tipo: danger.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `discard` | true descarta los cambios sin guardar | sí o no |

### Exportar · `slicer_export`

Exporta STL de los objetos o el G-code de una cama o de todas. Lamina antes si hace falta. Con varios archivos, path es una carpeta.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `kind` (obligatorio) | Qué se exporta | `stl`, `gcode` |
| `objects` | Id, nombre, «seleccionado», «todos» o «cama» (los de la cama en uso). Varios, separados por comas. Sin él: la selección o el único que haya | texto |
| `overwrite` | true para sustituir un archivo que ya existe | sí o no |
| `path` (obligatorio) | Ruta completa del archivo, o carpeta si son varios | texto |
| `plate` | Número de cama o «todas» | texto |

### Deshacer, rehacer, aplicar o cancelar · `slicer_history`

Deshace o rehace pasos, y aplica o cancela la vista previa que esté pendiente (separación, unión o textura).

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `undo`, `redo`, `apply`, `cancel` |
| `times` | Pasos, de 1 a 50 | número entero |

### Seleccionar · `slicer_select`

Selecciona objetos, o una parte de un objeto, en la ventana. El orden cuenta en las uniones: primero el macho.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `objects` (obligatorio) | Id, nombre, «todos», «cama» o «ninguno». Varios, separados por comas | texto |
| `part` | Id o nombre de la parte dentro del objeto | texto |

### Mover, girar o escalar · `slicer_transform`

Mueve, gira, escala, cambia de medida o refleja objetos. Medidas en mm y grados. Con width, depth o height la pieza se escala entera para llegar a esa medida, salvo uniform=false.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `center` | true la lleva al centro de la cama | sí o no |
| `depth` | Fondo final en Y, mm | número |
| `drop` | false permite que quede en el aire | sí o no |
| `fit` | true la ajusta a la cama: la encoge si no cabe y la centra | sí o no |
| `height` | Alto final en Z, mm | número |
| `mirror` | Refleja en un eje | `x`, `y`, `z` |
| `move_x` | Desplazamiento en X, mm | número |
| `move_y` | Desplazamiento en Y, mm | número |
| `move_z` | Desplazamiento en Z, mm | número |
| `objects` | Id, nombre, «seleccionado», «todos» o «cama» (los de la cama en uso). Varios, separados por comas. Sin él: la selección o el único que haya | texto |
| `plate` | Cama de destino, desde 1 | número entero |
| `position` | Centro final [x, y, z] en la cama; z es la altura de la base | lista |
| `rotate_x` | Giro alrededor de X, grados | número |
| `rotate_y` | Giro alrededor de Y, grados | número |
| `rotate_z` | Giro alrededor de Z, grados | número |
| `scale` | Factor: 2 es el doble, 0.5 la mitad | número |
| `uniform` | false deforma solo el eje indicado | sí o no |
| `width` | Ancho final en X, mm | número |

Ejemplos:

- «que mida 8 cm de alto» → `{"height":80}`
- «quiero que tenga 40 mm de ancho» → `{"width":40}`
- «hazlo un poco más pequeño, al 80 %» → `{"scale":0.8}`
- «agrándalo una vez y media» → `{"scale":1.5}`
- «muévelo 10 mm a la izquierda» → `{"move_x":-10}`
- «llévalo 3 cm a la derecha» → `{"move_x":30}`
- «échalo 2 cm hacia atrás» → `{"move_y":20}`
- «tráelo 2 cm hacia delante» → `{"move_y":-20}`
- «gíralo 45 grados» → `{"rotate_z":45}`
- «túmbalo, acuéstalo» → `{"rotate_x":90}`
- «refléjalo de izquierda a derecha» → `{"mirror":"x"}`
- «ponlo en el centro de la cama» → `{"center":true}`

### Operar con objetos · `slicer_object`

Elimina, copia, renombra, divide en piezas sueltas, agrupa, repara la malla, simplifica, orienta para usar menos soporte o asigna filamento.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `delete`, `duplicate`, `rename`, `split`, `group`, `repair`, `simplify`, `orient`, `filament` |
| `copies` | Copias nuevas, de 1 a 200 | número entero |
| `filament` | Número de filamento, desde 1 | número entero |
| `keep` | Al simplificar: triángulos que se conservan, en % | número |
| `max_error` | Al simplificar: desviación máxima, mm | número |
| `name` | Nombre nuevo | texto |
| `objects` | Id, nombre, «seleccionado», «todos» o «cama» (los de la cama en uso). Varios, separados por comas. Sin él: la selección o el único que haya | texto |
| `part` | Id o nombre de la parte dentro del objeto | texto |

Ejemplos:

- «necesito tres más como este» → `{"action":"duplicate","copies":3}`
- «bórralo, ya no me sirve» → `{"action":"delete"}`
- «llámalo Dragón» → `{"action":"rename","name":"Dragón"}`
- «arregla los agujeros de la malla» → `{"action":"repair"}`

### Añadir una forma · `slicer_add_shape`

Añade un cubo, cilindro, esfera, cono, disco o toro, con las medidas que se indiquen.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `depth` | Fondo en Y, mm | número |
| `height` | Alto en Z, mm | número |
| `name` | Nombre | texto |
| `shape` (obligatorio) | Forma | `cube`, `cylinder`, `sphere`, `cone`, `disc`, `torus` |
| `width` | Ancho en X, mm | número |

### Añadir texto o dibujo · `slicer_add_text`

Crea texto o un dibujo SVG en relieve o grabado sobre la cara de un objeto, o como objeto suelto si no se da object.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `depth` | Lo que sobresale o se hunde, mm | número |
| `effect` | En relieve, grabado o modificador | `raised`, `engraved`, `modifier` |
| `face` | Cara del objeto | `top`, `front`, `back`, `left`, `right`, `bottom` |
| `font` | Nombre o ruta de una fuente instalada | texto |
| `object` | Id o nombre del objeto. Sin él: el seleccionado o el único que haya | texto |
| `offset_x` | Desplazamiento horizontal sobre la cara, mm | número |
| `offset_y` | Desplazamiento vertical sobre la cara, mm | número |
| `size` | Alto de letra o ancho del dibujo, mm | número |
| `spacing` | Espacio entre letras, mm | número |
| `svg` | Ruta de un dibujo SVG, en lugar de texto | texto |
| `text` | Texto. Admite varias líneas | texto |
| `turn` | Giro sobre la cara, grados | número |

Ejemplos:

- «pon ANA en relieve por delante» → `{"text":"ANA","face":"front","effect":"raised"}`
- «talla 2026 en la parte de abajo» → `{"text":"2026","face":"bottom","effect":"engraved"}`

### Partes y modificadores · `slicer_part`

Añade una forma dentro de un objeto como pieza, hueco (negative), modificador de ajustes o zona que fuerza o impide soportes; cambia su tipo, su medida y su sitio, o la quita.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `add`, `kind`, `transform`, `delete` |
| `kind` | Tipo | `solid`, `negative`, `modifier`, `supportEnforcer`, `supportBlocker` |
| `object` | Id o nombre del objeto. Sin él: el seleccionado o el único que haya | texto |
| `part` | Id o nombre de la parte dentro del objeto | texto |
| `position` | Centro [x, y, z] en la cama, mm | lista |
| `shape` | Forma | `cube`, `cylinder`, `sphere`, `cone`, `disc`, `torus` |
| `size` | Medidas [x, y, z], mm | lista |

### Cortar · `slicer_cut`

Corta un objeto por un plano y, si se pide, añade conectores para volver a encajarlo.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `at` | Distancia en mm desde la base (o desde el lado menor). Sin él: por la mitad | número |
| `axis` | Eje perpendicular al corte. Por defecto z: corte horizontal | `x`, `y`, `z` |
| `clearance` | Holgura por lado, mm. Sin ella: la calibrada | número |
| `connector_kind` | Macho y hembra, o pasador suelto | `plug`, `dowel` |
| `connector_shape` | Forma | `circle`, `square`, `hexagon`, `triangle` |
| `connectors` | Número de conectores, de 0 a 50 | número entero |
| `depth` | Profundidad en cada mitad, mm | número |
| `diameter` | Diámetro del conector, mm | número |
| `keep` | Qué se conserva | `both`, `upper`, `lower` |
| `lay` | Apoya cada mitad por el corte. Por defecto true | sí o no |
| `normal` | Dirección del corte si es inclinado | lista |
| `object` | Id o nombre del objeto. Sin él: el seleccionado o el único que haya | texto |
| `point` | Punto por el que pasa un corte inclinado | lista |

Ejemplos:

- «pártelo por la mitad con dos pasadores» → `{"connectors":2}`

### Combinar dos objetos · `slicer_boolean`

Une dos objetos, resta el segundo al primero o deja solo lo que tienen en común.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `a` (obligatorio) | Id o nombre del objeto. Sin él: el seleccionado o el único que haya | texto |
| `b` (obligatorio) | Segundo objeto | texto |
| `op` (obligatorio) | Operación | `union`, `difference`, `intersection` |

### Separar por colores · `slicer_split_colors`

Separa un modelo por colores, para imprimir cada uno aparte y pegarlos. Si los colores son volúmenes, da una pieza por filamento. Si están pintados, cada zona pintada se convierte en una pieza con grosor y el cuerpo queda con su hueco, que hace de anclaje. Con check=true solo dice qué saldría y cuánto habría que agrandar.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `apply` | false deja solo la vista previa, pendiente de aplicar. Por defecto true | sí o no |
| `check` | Solo mide qué se puede separar, sin cambiar nada | sí o no |
| `clearance` | Pintado: hueco para el pegamento por lado, mm. Por defecto 0.15 | número |
| `depth` | Pintado: grosor de las piezas, mm. Por defecto 2 | número |
| `keep_original` | Pintado: conserva el original y crea las piezas aparte. Por defecto true | sí o no |
| `min_width` | Pintado: ancho mínimo de una pieza, mm. Por defecto 1.6 | número |
| `object` | Id o nombre del objeto. Sin él: el seleccionado o el único que haya | texto |
| `pins` | Pintado: pasador donde quepa. Por defecto true | sí o no |
| `resolve_overlaps` | Volúmenes: recorta los solapes entre colores. Por defecto true | sí o no |

### Revisar la pieza · `slicer_diagnose`

Revisa lo que hay abierto y lo explica con palabras sencillas: defectos de la malla, si cabe en la impresora, colores que no se pueden imprimir y qué hacer en cada caso.

Tipo: solo consulta.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `object` | Id o nombre del objeto. Sin él: el seleccionado o el único que haya | texto |

### Unir con rosca o pin · `slicer_joint`

Crea una rosca o un pin entre dos piezas que se tocan en un plano: macho en a y hembra en b. Con check=true solo mide el contacto y dice qué cabe.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `a` (obligatorio) | Pieza que lleva el macho | texto |
| `apply` | false deja solo la vista previa, pendiente de aplicar. Por defecto true | sí o no |
| `b` (obligatorio) | Pieza que lleva la hembra | texto |
| `check` | true solo comprueba el contacto | sí o no |
| `clearance` | Holgura, mm. Sin ella: la calibrada | número |
| `diameter` | Diámetro, mm. Sin él: el mayor razonable | número |
| `kind` | Tipo | `threadAcme`, `threadTrapezoidal`, `threadIso`, `pin`, `pinKeyed` |
| `lead_in` | Chaflán de entrada, mm | número |
| `length` | Longitud, mm | número |
| `min_wall` | Pared mínima, mm | número |
| `pitch` | Paso de la rosca, mm | número |
| `starts` | Entradas de la rosca | número entero |

### Aplicar una textura · `slicer_texture`

Da relieve real a la superficie con un patrón o una imagen. Respeta roscas y encajes.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `apply` | false deja solo la vista previa, pendiente de aplicar. Por defecto true | sí o no |
| `depth` | Profundidad, mm | número |
| `detail` | Tamaño de triángulo, mm: 0.6 rápido, 0.35 normal, 0.2 fino | número |
| `direction` | Sentido | `out`, `in`, `both` |
| `image` | Ruta de una imagen, en lugar de un patrón: lo claro sobresale | texto |
| `invert` | Invierte el relieve | sí o no |
| `keep_base` | Base lisa. Por defecto true | sí o no |
| `keep_top` | Cara superior lisa | sí o no |
| `object` | Id o nombre del objeto. Sin él: el seleccionado o el único que haya | texto |
| `painted` | Solo en la zona pintada con el canal texture | sí o no |
| `part` | Id o nombre de la parte dentro del objeto | texto |
| `pattern` | Patrón | `knurl`, `pyramids`, `ribs`, `waves`, `dots`, `hex`, `bricks`, `scales`, `weave`, `carbon`, `wood`, `leather` |
| `projection` | Proyección | `box`, `cylinder`, `flat` |
| `repeat` | false pone la imagen una sola vez | sí o no |
| `size` | Ancho de cada repetición, mm | número |
| `turn` | Giro, grados | número |

Ejemplos:

- «que tenga agarre como un mango» → `{"pattern":"knurl"}`

### Pintar zonas · `slicer_paint`

Pinta sobre la malla: color de filamento, soportes forzados o bloqueados, costura, piel rugosa o zona de textura. La zona puede ser todo, los voladizos, una banda de altura, una cara o las líneas en relieve.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `angle` | Voladizo: ángulo límite. Cara: ángulo que detiene el relleno | número |
| `channel` (obligatorio) | Qué se pinta | `color`, `support`, `seam`, `fuzzy`, `texture` |
| `face` | Cara | `top`, `front`, `back`, `left`, `right`, `bottom` |
| `from_z` | Banda: desde esta altura, mm | número |
| `line_width` | Relieve: ancho de las líneas, mm. Sin él se deduce del tamaño | número |
| `objects` | Id, nombre, «seleccionado», «todos» o «cama» (los de la cama en uso). Varios, separados por comas. Sin él: la selección o el único que haya | texto |
| `part` | Id o nombre de la parte dentro del objeto | texto |
| `sensitivity` | Relieve: de 0, solo lo muy marcado, a 100, todo lo que asome. Por defecto 50 | número |
| `sunken` | Relieve: busca surcos en vez de líneas que sobresalen | sí o no |
| `to_z` | Banda: hasta esta altura, mm | número |
| `value` | Filamento si es color. En soportes y costura: 1 fuerza, 2 evita. 0 borra. Por defecto 1 | número entero |
| `zone` (obligatorio) | Dónde | `all`, `overhang`, `height`, `face`, `relief` |

### Camas · `slicer_plate`

Añade, elimina, duplica, renombra o elige camas, distribuye las piezas o mueve objetos a otra cama.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `add`, `delete`, `duplicate`, `rename`, `select`, `arrange`, `move` |
| `name` | Nombre | texto |
| `objects` | Id, nombre, «seleccionado», «todos» o «cama» (los de la cama en uso). Varios, separados por comas. Sin él: la selección o el único que haya | texto |
| `plate` | Número de cama, desde 1. Sin él: la cama en uso | número entero |

Ejemplos:

- «necesito otra cama» → `{"action":"add"}`

### Altura de capa variable · `slicer_layers`

Adapta la altura de capa a la forma del objeto, la fija por tramos o la vuelve constante.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `adapt`, `set`, `clear` |
| `coarse` | 0 da más detalle y 100 más rapidez | número |
| `object` | Id o nombre del objeto. Sin él: el seleccionado o el único que haya | texto |
| `profile` | Tramos [altura desde la base, altura de capa], mm | lista |

### Pausas y cambios · `slicer_events`

Pausas, cambios de bobina o G-code propio antes de la capa que empieza a una altura.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `list`, `add`, `remove`, `clear` |
| `gcode` | Órdenes, si es custom | texto |
| `kind` | Tipo | `pause`, `change`, `custom` |
| `plate` | Número de cama, desde 1. Sin él: la cama en uso | número entero |
| `z` | Altura, mm | número |

Ejemplos:

- «haz una pausa a los 25 mm para meter una tuerca» → `{"action":"add","kind":"pause","z":25}`
- «cambia de color a los 8 mm de altura» → `{"action":"add","kind":"change","z":8}`

### Ver ajustes · `slicer_settings_get`

Lee los ajustes en uso con su nombre, valor, unidad y opciones. Con search filtra por nombre.

Tipo: solo consulta.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `object` | Id o nombre del objeto. Sin él: el seleccionado o el único que haya | texto |
| `part` | Id o nombre de la parte dentro del objeto | texto |
| `plate` | Número de cama, desde 1. Sin él: la cama en uso | número entero |
| `scope` | Nivel | `global`, `plate`, `object`, `part` |
| `search` | Texto del nombre: relleno, soporte, capa, retracción… | texto |
| `section` | Grupo | `process`, `filament`, `printer` |

### Cambiar ajustes · `slicer_settings_set`

Cambia ajustes por su clave o por su nombre en español. Ejemplos de values: {"infillDensity": 20}, {"wallLoops": 4}, {"layerHeight": 0.2}, {"support": "buildPlate"}, {"brimWidth": 5}, {"nozzleTemp": 230}. Un valor "0.5*nozzle" se calcula con la boquilla. Con scope solo afecta a una cama, objeto o parte.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `object` | Id o nombre del objeto. Sin él: el seleccionado o el único que haya | texto |
| `part` | Id o nombre de la parte dentro del objeto | texto |
| `plate` | Número de cama, desde 1. Sin él: la cama en uso | número entero |
| `reset` | Ajustes propios que vuelven al valor general | lista |
| `scope` | Nivel. Por defecto global | `global`, `plate`, `object`, `part` |
| `section` | Grupo. Sin él se busca en los tres | `process`, `filament`, `printer` |
| `values` (obligatorio) | Pares ajuste: valor | lista de pares |

Ejemplos:

- «más macizo por dentro, al 40» → `{"values":{"infillDensity":40}}`
- «el dibujo del relleno en cúbico» → `{"values":{"infillPattern":"cubic"}}`
- «ponle cuatro paredes» → `{"values":{"wallLoops":4}}`
- «seis capas en la tapa de arriba» → `{"values":{"topShellLayers":6}}`
- «que la pared exterior vaya a 40» → `{"values":{"outerWallSpeed":40}}`
- «ponle soportes donde haga falta» → `{"values":{"support":"everywhere"}}`

### Perfiles · `slicer_profile`

Lista, usa, guarda, borra, compara, importa y exporta perfiles de impresora, filamento y proceso, y añade impresoras de los fabricantes instalados con otros laminadores. use busca por nombre o por material: «PETG».

Tipo: mixed.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `list`, `use`, `save`, `delete`, `compare`, `import`, `export`, `vendors`, `models`, `add_printer` |
| `folder` | Carpeta de perfiles; sin ella, la primera encontrada | texto |
| `kind` | Tipo | `printer`, `filament`, `process` |
| `name` | Nombre del perfil, material o modelo | texto |
| `other` | Segundo perfil, para comparar | texto |
| `overwrite` | true para sustituir un archivo que ya existe | sí o no |
| `path` | Ruta completa del archivo | texto |
| `vendor` | Fabricante | texto |

### Filamentos del proyecto · `slicer_filaments`

Colores y perfiles de los filamentos del proyecto: añadir, cambiar color o perfil, quitar el último y activar la impresión con varios.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `list`, `color`, `profile`, `add`, `remove_last`, `multi` |
| `color` | Color #RRGGBB | texto |
| `number` | Número de filamento, desde 1 | número entero |
| `on` | Para multi: activar o no | sí o no |
| `profile` | Nombre del perfil o material | texto |

### Calibración · `slicer_calibration`

Crea las pruebas de calibración (temperatura, flujo, avance de presión, retracción, velocidad…), el kit de holguras, y guarda el mejor resultado en el perfil.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `list`, `create`, `result`, `clearance_kit`, `clearance_result`, `drop` |
| `end` | Último valor | número |
| `id` | Prueba, según list | texto |
| `plate` | Número de cama, desde 1. Sin él: la cama en uso | número entero |
| `start` | Primer valor | número |
| `step` | Paso | número |
| `value` | Mejor resultado | número |

### Laminar · `slicer_slice`

Lamina una cama o todas y devuelve tiempo, material, capas, coste y avisos.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `plate` | Número de cama o «todas». Sin él: la cama en uso | texto |

Ejemplos:

- «cuánto tardará en imprimirse» → `{}`

### Vista previa por capas · `slicer_preview`

Abre la vista previa del laminado en una capa, coloreada por tipo de línea, velocidad, temperatura…

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `color_by` | Colorear por | `type`, `filament`, `layer_height`, `line_width`, `speed`, `flow`, `fan`, `temperature`, `layer_time` |
| `layer` | Número de capa, desde 1 | número entero |
| `single` | Solo esa capa | sí o no |
| `travels` | Mostrar los viajes | sí o no |
| `z` | O altura, mm | número |

### Leer el G-code · `slicer_gcode`

Lee líneas del G-code laminado o abierto, desde una línea o buscando un texto.

Tipo: solo consulta.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `count` | Líneas, hasta 400 | número entero |
| `from` | Primera línea, desde 0 | número entero |
| `plate` | Número de cama, desde 1. Sin él: la cama en uso | número entero |
| `search` | Texto que buscar | texto |

### Impresoras conectadas · `slicer_printer`

Busca impresoras en la red, muestra su estado y bobinas, envía la cama laminada, y pausa, reanuda o cancela. Enviar y controlar mueve una máquina real: solo si la persona lo pide en ese momento. Las claves las escribe la persona en la página Conexión.

Tipo: mixed.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `list`, `discover`, `test`, `status`, `spools`, `select`, `add`, `remove`, `send`, `pause`, `resume`, `cancel` |
| `address` | Dirección, para add | texto |
| `file` | Nombre del trabajo | texto |
| `kind` | Tipo de conexión, según list, para add | texto |
| `name` | Impresora. Sin ella: la elegida | texto |
| `plate` | Número de cama, desde 1. Sin él: la cama en uso | número entero |
| `start` | Empezar a imprimir al terminar el envío. Por defecto false | sí o no |

### Ver la escena · `slicer_view`

Coloca la cámara y devuelve una imagen de la vista 3D para comprobar el resultado.

Tipo: solo consulta.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `angle` | Cámara | `current`, `default`, `top`, `bottom`, `front`, `back`, `left`, `right`, `fit` |
| `explode` | En piezas con montaje, separación en mm | número |
| `width` | Ancho de la imagen, de 256 a 1600 | número entero |

### Cambiar de página · `slicer_tab`

Abre una de las páginas del programa.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `tab` (obligatorio) | Página | `prepare`, `preview`, `printer`, `calib`, `link` |

### Leer la interfaz · `slicer_ui_read`

Lista los botones, campos y textos visibles, con una referencia para slicer_ui_do. Úsalo solo si ninguna otra herramienta sirve.

Tipo: solo consulta.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `text` | Filtra por texto | texto |

### Usar la interfaz · `slicer_ui_do`

Pulsa un botón, escribe en un campo o envía una tecla en la ventana. No puede tocar los permisos de Slicy ni los envíos a impresoras. Los cuadros de elegir archivo son del sistema: usa open, save y export.

Tipo: mixed.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `click`, `set`, `key` |
| `ref` | Referencia de slicer_ui_read | texto |
| `value` | Texto, opción o tecla: ctrl+z, m, escape | texto |

### Memoria · `slicer_memory`

Preferencias de la persona, aprendidas de sus decisiones o dictadas. Consúltala antes de elegir valores y guarda lo que decida para otras veces.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `list`, `remember`, `forget` |
| `id` | Lo que hay que olvidar, según list | texto |
| `text` | Lo que hay que recordar, en una frase completa | texto |

### Procesos guardados · `slicer_process`

Procesos predefinidos: órdenes completas que se guardan y se repiten. Las instrucciones (prompt) deben tener al menos 1000 caracteres: objetivo, pasos con valores, comprobaciones y qué hacer si algo falla. steps, opcional, son llamadas exactas que se repiten sin modelo.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `list`, `get`, `run`, `save`, `delete` |
| `description` | Para qué sirve, en una frase | texto |
| `details` | Al ejecutar: lo que cambia esta vez | texto |
| `name` | Nombre o id | texto |
| `prompt` | Instrucciones completas, de 1000 a 30000 caracteres | texto |
| `steps` | Llamadas exactas, en orden | lista |

### Programar procesos · `slicer_schedule`

Programa un proceso guardado: a una hora, algunos días, o al abrir un modelo, al terminar de laminar o al abrir el programa. Solo se ejecuta con el programa abierto.

Tipo: cambia el proyecto y se puede deshacer.

| Dato | Qué es | Valores |
| --- | --- | --- |
| `action` (obligatorio) | Qué hacer | `list`, `add`, `remove`, `on`, `off` |
| `date` | Una sola vez: AAAA-MM-DD | texto |
| `days` | Días de 1 (lunes) a 7. Sin él: todos | lista |
| `id` | Programación, según list | texto |
| `process` | Nombre o id del proceso | texto |
| `time` | Hora HH:MM | texto |
| `when` | Cuándo | `time`, `import`, `slice`, `start` |

## Ajustes

Se cambian con `slicer_settings_set`.

### Proceso

| Clave | Nombre | Valores | También se dice |
| --- | --- | --- | --- |
| `layerHeight` | Calidad · Altura de capa | número (mm) | capa, altura de capa, altura de la capa, grosor de capa, grosor de la capa |
| `firstLayerHeight` | Calidad · Primera capa | número (mm) | primera capa, capa de abajo del todo |
| `seam` | Calidad · Costura | `nearest` (Más cercana), `aligned` (Alineada), `random` (Aleatoria) | costura, cicatriz, línea de unión |
| `elephantFoot` | Calidad · Pata de elefante | número (mm) |  |
| `lineWidth` | Calidad · Ancho de línea · General | número (mm) |  |
| `firstLayerLineWidth` | Calidad · Ancho de línea · Primera capa. 0 usa el valor general | número (mm) |  |
| `outerWallLineWidth` | Calidad · Ancho de línea · Pared exterior. 0 usa el valor general | número (mm) |  |
| `innerWallLineWidth` | Calidad · Ancho de línea · Pared interior. 0 usa el valor general | número (mm) |  |
| `infillLineWidth` | Calidad · Ancho de línea · Relleno. 0 usa el valor general | número (mm) |  |
| `solidLineWidth` | Calidad · Ancho de línea · Relleno macizo. 0 usa el valor general | número (mm) |  |
| `topLineWidth` | Calidad · Ancho de línea · Superficie superior. 0 usa el valor general | número (mm) |  |
| `supportLineWidth` | Calidad · Ancho de línea · Soportes. 0 usa el valor general | número (mm) |  |
| `bridgeFlow` | Calidad · Puentes · Flujo | número (%) |  |
| `thickBridges` | Calidad · Puentes · Hilo grueso. Usa un cordón redondo del diámetro de la boquilla | sí o no |  |
| `ironing` | Calidad · Planchado · Planchar | `none` (No), `top` (Superficies superiores), `topmost` (Solo la última capa) | planchado, planchar |
| `ironingFlow` | Calidad · Planchado · Flujo | número (%) |  |
| `ironingSpacing` | Calidad · Planchado · Separación | número (mm) |  |
| `fuzzySkin` | Calidad · Piel rugosa · Dónde | `none` (Solo donde la pintes), `external` (Contorno exterior), `all` (Todos los contornos) | piel rugosa |
| `fuzzyThickness` | Calidad · Piel rugosa · Grosor | número (mm) |  |
| `fuzzyPointDistance` | Calidad · Piel rugosa · Distancia entre puntos | número (mm) |  |
| `fuzzyFirstLayer` | Calidad · Piel rugosa · También en la primera capa | sí o no |  |
| `wallLoops` | Resistencia · Paredes | número | paredes, perímetros, contornos, vueltas de pared, grosor de las paredes |
| `variableWalls` | Resistencia · Ancho variable y huecos. Imprime zonas más finas que dos líneas y rellena los huecos entre paredes | sí o no |  |
| `outerWallFirst` | Resistencia · Exterior primero | sí o no |  |
| `topShellLayers` | Resistencia · Capas superiores | número | capas superiores, capas de arriba, tapa de arriba, tapa superior, techo |
| `bottomShellLayers` | Resistencia · Capas inferiores | número | capas inferiores, capas de abajo, tapa de abajo, tapa inferior, suelo |
| `concentricSurfaces` | Resistencia · Superficies concéntricas | sí o no |  |
| `infillDensity` | Resistencia · Relleno · Densidad | número (%) | relleno, por dentro, hueco, hueca, macizo, maciza, densidad, cantidad de relleno, material por dentro |
| `infillPattern` | Resistencia · Relleno · Patrón | `rectilinear` (Rectilíneo), `alignedRectilinear` (Rectilíneo alineado), `grid` (Rejilla), `triangles` (Triángulos), `triHexagon` (Trihexágono), `honeycomb` (Panal), `cubic` (Cúbico), `gyroid` (Giroide), `tpmsD` (TPMS-D), `hilbert` (Curva de Hilbert), `concentric` (Concéntrico) | relleno, por dentro, dibujo de dentro, dibujo del relleno, forma del relleno, patrón de relleno, patrón, trama |
| `infillAngle` | Resistencia · Relleno · Ángulo | número (°) |  |
| `infillOverlap` | Resistencia · Relleno · Solape con paredes | número (%) |  |
| `firstLayerSpeed` | Velocidad · Primera capa | número (mm/s) | velocidad de la primera capa |
| `outerWallSpeed` | Velocidad · Pared exterior | número (mm/s) | velocidad de la pared exterior, velocidad de la pared de fuera, despacio en la pared de fuera, despacio en la pared exterior, rápido en la pared de fuera, pared de fuera, pared exterior |
| `innerWallSpeed` | Velocidad · Pared interior | número (mm/s) | velocidad de la pared interior, pared de dentro, pared interior |
| `gapFillSpeed` | Velocidad · Relleno de huecos | número (mm/s) |  |
| `infillSpeed` | Velocidad · Relleno | número (mm/s) | velocidad del relleno, velocidad de relleno |
| `solidSpeed` | Velocidad · Relleno macizo | número (mm/s) |  |
| `topSpeed` | Velocidad · Superficie superior | número (mm/s) |  |
| `ironingSpeed` | Velocidad · Planchado | número (mm/s) |  |
| `supportSpeed` | Velocidad · Soportes | número (mm/s) |  |
| `supportInterfaceSpeed` | Velocidad · Techo del soporte | número (mm/s) |  |
| `travelSpeed` | Velocidad · Desplazamiento | número (mm/s) | velocidad de desplazamiento, velocidad en vacío |
| `bridgeSpeed` | Velocidad · Puentes y voladizos · Puente | número (mm/s) |  |
| `internalBridgeSpeed` | Velocidad · Puentes y voladizos · Puente interno | número (mm/s) |  |
| `slowOverhangs` | Velocidad · Puentes y voladizos · Frenar en voladizos | sí o no |  |
| `overhangSpeeds.0` | Velocidad · Puentes y voladizos · 10-25 % en el aire. 0 no frena | número (mm/s) |  |
| `overhangSpeeds.1` | Velocidad · Puentes y voladizos · 25-50 % en el aire. 0 no frena | número (mm/s) |  |
| `overhangSpeeds.2` | Velocidad · Puentes y voladizos · 50-75 % en el aire. 0 no frena | número (mm/s) |  |
| `overhangSpeeds.3` | Velocidad · Puentes y voladizos · 75-100 % en el aire. 0 no frena | número (mm/s) |  |
| `firstLayerAcceleration` | Velocidad · Aceleración · Primera capa. 0 usa la de la impresora | número (mm/s²) |  |
| `outerWallAcceleration` | Velocidad · Aceleración · Pared exterior. 0 usa la de la impresora | número (mm/s²) |  |
| `innerWallAcceleration` | Velocidad · Aceleración · Pared interior. 0 usa la de la impresora | número (mm/s²) |  |
| `infillAcceleration` | Velocidad · Aceleración · Relleno. 0 usa la de la impresora | número (mm/s²) |  |
| `topAcceleration` | Velocidad · Aceleración · Superficie superior. 0 usa la de la impresora | número (mm/s²) |  |
| `bridgeAcceleration` | Velocidad · Aceleración · Puentes. 0 usa la de la impresora | número (mm/s²) |  |
| `travelAcceleration` | Velocidad · Aceleración · Desplazamiento. 0 usa la de la impresora | número (mm/s²) |  |
| `support` | Soporte · Soportes | `none` (No), `buildPlate` (Solo desde la placa), `everywhere` (En todas partes) | soportes, soporte |
| `supportStyle` | Soporte · Tipo | `normal` (Normal), `tree` (Árbol) | soportes, soporte |
| `supportAngle` | Soporte · Ángulo límite | número (°) |  |
| `supportXy` | Soporte · Separación XY | número (mm) |  |
| `supportZGap` | Soporte · Separación Z. Se redondea a capas enteras | número (mm) |  |
| `supportDensity` | Soporte · Densidad | número (%) |  |
| `supportInterfaceLayers` | Soporte · Capas de techo | número |  |
| `supportInterfaceDensity` | Soporte · Densidad del techo | número (%) |  |
| `treeBranchAngle` | Soporte · Ángulo de las ramas | número (°) |  |
| `treeBranchDiameter` | Soporte · Diámetro de las ramas | número (mm) |  |
| `treeTipDiameter` | Soporte · Diámetro de la punta | número (mm) |  |
| `treeDiameterAngle` | Soporte · Ensanche | número (°) |  |
| `skirtLoops` | Soporte · Adhesión a la placa · Vueltas de falda | número | falda |
| `brimWidth` | Soporte · Adhesión a la placa · Brim | número (mm) | borde, brim, ala, reborde |
| `raftLayers` | Soporte · Adhesión a la placa · Capas de balsa | número | balsa |
| `raftGap` | Soporte · Adhesión a la placa · Separación de la balsa | número (mm) |  |
| `raftExpansion` | Soporte · Adhesión a la placa · Margen de la balsa | número (mm) |  |
| `wallFilament` | Colores · Filamento de cada línea · Paredes. 0 usa el de la pieza | número (n.º) |  |
| `infillFilament` | Colores · Filamento de cada línea · Relleno. 0 usa el de la pieza | número (n.º) |  |
| `solidFilament` | Colores · Filamento de cada línea · Relleno macizo. 0 usa el de la pieza | número (n.º) |  |
| `supportFilament` | Colores · Filamento de cada línea · Soportes. 0 usa el de la pieza | número (n.º) |  |
| `supportInterfaceFilament` | Colores · Filamento de cada línea · Techo del soporte. 0 usa el de la pieza | número (n.º) |  |
| `colorDepth` | Colores · Filamento de cada línea · Profundidad de la pintura. 0 llega hasta el centro de la pieza | número (mm) |  |
| `primeTower` | Colores · Torre de purga · Usar torre | sí o no | torre de purga, torre |
| `primeTowerWidth` | Colores · Torre de purga · Ancho | número (mm) |  |
| `primeTowerBrim` | Colores · Torre de purga · Borde | número (mm) |  |
| `primeTowerX` | Colores · Torre de purga · Posición X. Negativo la coloca sola | número (mm) |  |
| `primeTowerY` | Colores · Torre de purga · Posición Y. Negativo la coloca sola | número (mm) |  |
| `primeVolume` | Colores · Purga · Mínima por cambio | número (mm³) |  |
| `flushMultiplier` | Colores · Purga · Factor. Multiplica la purga calculada con los colores | número (×) |  |
| `flushIntoInfill` | Colores · Purga · Purgar en el relleno | sí o no |  |

### Filamento

| Clave | Nombre | Valores | También se dice |
| --- | --- | --- | --- |
| `material` | General · Material | texto |  |
| `diameter` | General · Diámetro | número (mm) |  |
| `density` | General · Densidad | número (g/cm³) |  |
| `cost` | General · Precio por kilo | número |  |
| `flowRatio` | General · Flujo | número | flujo, caudal |
| `maxVolumetricSpeed` | General · Caudal máximo | número (mm³/s) |  |
| `pressureAdvance` | General · Avance de presión. 0 no lo cambia | número (K) |  |
| `nozzleTemp` | General · Temperaturas · Boquilla | número (°C) | temperatura, temperatura de la boquilla, temperatura de boquilla, boquilla, calor de la punta |
| `nozzleTempFirst` | General · Temperaturas · Boquilla, primera capa | número (°C) |  |
| `bedTemp` | General · Temperaturas · Placa | número (°C) | temperatura de la cama, temperatura de cama, temperatura de la placa, calor de la cama, cama caliente |
| `bedTempFirst` | General · Temperaturas · Placa, primera capa. 0 usa la general | número (°C) |  |
| `chamberTemp` | General · Temperaturas · Cámara. 0 no la controla | número (°C) |  |
| `fanPercent` | Enfriamiento · Ventilador | número (%) | ventilador, ventilación, aire |
| `fanMin` | Enfriamiento · Mínimo | número (%) |  |
| `fanLayerTime` | Enfriamiento · Mínimo si la capa dura más de | número (s) |  |
| `noFanLayers` | Enfriamiento · Primeras capas sin ventilador | número |  |
| `fullFanLayer` | Enfriamiento · A tope desde la capa | número |  |
| `bridgeFanPercent` | Enfriamiento · Puentes y voladizos | número (%) |  |
| `interfaceFan` | Enfriamiento · Techo de soportes. −1 usa el normal | número (%) |  |
| `auxiliaryFan` | Enfriamiento · Ventilador auxiliar | número (%) |  |
| `minLayerTime` | Enfriamiento · Capas rápidas · Mínimo por capa | número (s) |  |
| `minSpeed` | Enfriamiento · Capas rápidas · No frenar por debajo de | número (mm/s) |  |
| `retractionLength` | Avanzado · Sustituye a la impresora. −1 usa la suya · Retracción | número (mm) |  |
| `retractionSpeed` | Avanzado · Sustituye a la impresora. −1 usa la suya · Velocidad de retracción | número (mm/s) |  |
| `zHop` | Avanzado · Sustituye a la impresora. −1 usa la suya · Elevación en Z | número (mm) |  |
| `shrinkXy` | Avanzado · Encogimiento: 100 no compensa · En X e Y | número (%) |  |
| `shrinkZ` | Avanzado · Encogimiento: 100 no compensa · En Z | número (%) |  |
| `defaultClearance` | Avanzado · Uniones · Holgura de partida | número (mm) |  |
| `startGcode` | G-code · G-code al empezar | texto |  |
| `endGcode` | G-code · G-code al terminar | texto |  |

### Impresora

| Clave | Nombre | Valores | También se dice |
| --- | --- | --- | --- |
| `flavor` | General · Firmware | `marlin` (Marlin), `klipper` (Klipper), `reprap` (RepRapFirmware) |  |
| `nozzleDiameter` | General · Boquilla | número (mm) |  |
| `bedX` | General · Volumen de impresión · Ancho | número (mm) |  |
| `bedY` | General · Volumen de impresión · Fondo | número (mm) |  |
| `maxZ` | General · Volumen de impresión · Alto | número (mm) |  |
| `originX` | General · Volumen de impresión · Origen X. Coordenada de la esquina delantera izquierda. Negativa si el cero está en el centro | número (mm) |  |
| `originY` | General · Volumen de impresión · Origen Y. Coordenada de la esquina delantera izquierda. Negativa si el cero está en el centro | número (mm) |  |
| `minLayerHeight` | General · Altura de capa variable · Mínima | número (mm) |  |
| `maxLayerHeight` | General · Altura de capa variable · Máxima | número (mm) |  |
| `auxiliaryFan` | General · Equipamiento · Ventilador auxiliar | sí o no |  |
| `chamberControl` | General · Equipamiento · Cámara calefactada | sí o no |  |
| `hourCost` | General · Equipamiento · Coste por hora | número |  |
| `retractionLength` | Retracción · Longitud | número (mm) |  |
| `retractionSpeed` | Retracción · Velocidad | número (mm/s) |  |
| `deretractionSpeed` | Retracción · Velocidad de reposición. 0 usa la de retracción | número (mm/s) |  |
| `retractExtra` | Retracción · Extra al reponer | número (mm) |  |
| `minTravel` | Retracción · Viaje mínimo. Los viajes más cortos no retraen | número (mm) |  |
| `retractOnLayerChange` | Retracción · Al cambiar de capa | sí o no |  |
| `firmwareRetraction` | Retracción · La hace el firmware. Usa G10 y G11 | sí o no |  |
| `zHop` | Retracción · Elevación · Altura | número (mm) |  |
| `hopType` | Retracción · Elevación · Tipo | `normal` (Vertical), `slope` (En rampa), `spiral` (En espiral) |  |
| `wipe` | Retracción · Limpieza · Limpiar al retraer | sí o no |  |
| `wipeDistance` | Retracción · Limpieza · Recorrido | número (mm) |  |
| `retractBeforeWipe` | Retracción · Limpieza · Retracción previa | número (%) |  |
| `acceleration` | Movimiento · Aceleración | número (mm/s²) |  |
| `jerk` | Movimiento · Velocidad en esquinas | número (mm/s) |  |
| `maxSpeed.0` | Movimiento · Límites de la máquina. 0 no limita · Velocidad X e Y | número (mm/s) |  |
| `maxSpeed.1` | Movimiento · Límites de la máquina. 0 no limita · Velocidad Z | número (mm/s) |  |
| `maxSpeed.2` | Movimiento · Límites de la máquina. 0 no limita · Velocidad del extrusor | número (mm/s) |  |
| `maxAcceleration.0` | Movimiento · Límites de la máquina. 0 no limita · Aceleración X e Y | número (mm/s²) |  |
| `maxAcceleration.1` | Movimiento · Límites de la máquina. 0 no limita · Aceleración Z | número (mm/s²) |  |
| `maxAcceleration.2` | Movimiento · Límites de la máquina. 0 no limita · Aceleración del extrusor | número (mm/s²) |  |
| `emitLimits` | Movimiento · Límites de la máquina. 0 no limita · Escribirlos en el G-code | sí o no |  |
| `multiMaterial` | Multifilamento · Cambia de filamento sola. AMS, CFS, MMU o varias herramientas | sí o no |  |
| `singleNozzle` | Multifilamento · Una sola boquilla | sí o no |  |
| `changeTime` | Multifilamento · Tiempo de cada cambio | número (s) |  |
| `changeRetraction` | Multifilamento · Retracción antes de cambiar | número (mm) |  |
| `startGcode` | G-code · G-code de inicio | texto |  |
| `endGcode` | G-code · G-code final | texto |  |
| `beforeLayerGcode` | G-code · G-code antes de cambiar de capa | texto |  |
| `layerGcode` | G-code · G-code al cambiar de capa | texto |  |
| `pauseGcode` | G-code · G-code de pausa | texto |  |
| `changeGcode` | G-code · G-code de cambio de filamento | texto |  |

