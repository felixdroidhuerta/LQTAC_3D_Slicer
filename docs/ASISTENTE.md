# Slicy y el servidor MCP

Slicy, Claude y Codex manejan 3D Slicer con las mismas 42 herramientas. Todas actúan sobre la ventana abierta, así que cada cambio se ve y se puede deshacer.

## Hablar con Slicy

Se abre con el botón redondo del emblema, en la esquina inferior derecha del visor, o con Ctrl+J. El panel sigue el diseño de Voxi: flota sobre la columna de ajustes, se arrastra por la cabecera y lleva iconos para la voz, los procesos, la memoria, los ajustes, empezar de nuevo y cerrar. La voz usa la de Windows y viene apagada. Con el panel cerrado, los avisos salen unos segundos junto al botón.

- **Órdenes habituales.** «Añade un cubo de 20 mm y lamínalo», «pon el relleno al 30 % con giroide» o «gira la pieza 45 grados en x» se entienden al momento, sin modelo de lenguaje. Las reglas están en `ui/orders.js`. Son estrictas: si algo de la frase no encaja, la frase pasa al modelo.
- **Conceptos.** «¿Qué es la retracción?» también se contesta al momento, con el glosario de `ui/glosario.js`.
- **Frases de quien empieza.** «¿Se puede imprimir?», «arréglalo», «¿qué hago ahora?», «quiero que sea más resistente» o «tiene dos colores y mi impresora solo uno» se contestan al momento con los datos reales de la pieza (`ui/guia.js`), sin modelo.
- **Lo demás.** Lo contesta un modelo de lenguaje. Puede ser local (llama.cpp) o un servidor compatible con OpenAI, que se indica en Slicy → Ajustes.

### Guía para principiantes

`ui/guia.js` parte de una regla: **nadie tiene que saber qué escribir**.

- Cada respuesta termina con botones, y cada botón lleva las llamadas exactas que haría. Si el modelo no entiende algo, también ofrece salidas.
- El saludo y las sugerencias dependen de lo que hay abierto.
- `review` revisa defectos de la malla, tamaño y colores, y lo explica con palabras corrientes. Los clientes MCP lo tienen en `slicer_diagnose`.
- `next` dice cuál es el siguiente paso.
- `foresee` avisa **antes** de actuar: si pintar la pieza entera borraría colores que ya trae, o si al separar por colores muchas zonas son demasiado finas. En ese caso dice a qué tamaño saldrían y ofrece agrandarla. Los clientes MCP no reciben estas preguntas: tienen `check=true`.
- Varias órdenes de color seguidas («píntala en negro, luego las líneas en dorado y sepárala por colores») se enseñan como un plan y se aprueban de una vez.

### Cuando el modelo se equivoca

El modelo local es pequeño y escribe mal muchas llamadas. El programa las corrige antes de ejecutarlas (`mend` en `ui/tools.js`):

- Los objetos se reconocen de cualquier forma en que se nombren: `2 «Groot»`, `Groot.stl`, «el objeto Groot», «la pieza».
- Las casillas rellenas con ceros se quitan, y la medida que ha dicho la persona manda sobre la del modelo.
- Las llamadas escritas como texto se ejecutan; el código no se enseña nunca en el chat.
- Una orden que ya ha fallado no se repite. Slicy dice qué ha pasado y ofrece botones.
- El resumen sale del resultado real, no de lo que cuente el modelo.
- Si lo que elige el modelo no tiene que ver con la petición, Slicy pregunta antes de hacerlo.
- «Haz esto y luego lo otro» se hace paso a paso, y si uno falla se dice cuál.

Las órdenes corrientes se entienden sin modelo (`ui/orders.js` y `ui/guia.js`) y son inmediatas.

### Motor local

**Slicy lleva su propio motor**, en la carpeta `slicy/`: llama.cpp y Qwen3 1.7B (1,9 GB), el mismo modelo que VS Voxi. No depende de ninguna otra aplicación, ni abierta ni instalada.

- Orden de búsqueda: la carpeta elegida en Ajustes, `slicy/` junto al programa (o en la raíz del proyecto, al compilar) y `slicy/` en la carpeta de datos.
- La carpeta tiene un `slicy.json` que indica el motor y el modelo. En Ajustes también se puede elegir la de otra aplicación LQTAC (`voxi.json`, `qbit.json`): se usa donde está, sin copiarla ni modificarla.
- Antes de distribuirlo hay que añadir la licencia de llama.cpp (MIT) a `slicy/licenses/`: la copia de VS Voxi no la trae.
- `slicy/runtime/` y `slicy/models/` no van al repositorio por su tamaño.
- El motor se cierra con la aplicación, aunque esta se cierre de golpe.
- Lo que escribe el motor queda en `motor.log`, en la carpeta de datos.

### La IA de Slicy como componente

Sigue el esquema de la IA de Voxi en VS Voxi:

| Paso | Archivo |
| --- | --- |
| Preparar la carpeta `slicy/` | `build/prepare-slicy-module.ps1`: desde otra aplicación LQTAC, o con un GGUF y el ZIP de llama.cpp |
| Empaquetarla en partes de 1 GB con su `components.json` | `build/build-components.ps1`. No empaqueta si falta alguna licencia |
| Instalar, actualizar y quitar | Slicy → Ajustes → «IA de Slicy» (`src-tauri/src/component.rs`) |

La aplicación busca la última publicación `components-vX.Y.Z` en `github.com/felixdroidhuerta/LQTAC_3D_Slicer`, comprueba el SHA-256 de cada parte y del total, descomprime aparte y solo entonces cambia la carpeta. Solo puede quitar lo que ha instalado ella.

El instalador la ofrece como opción y usa `"3D Slicer.exe" --components-cli=slicy [--components-from=<carpeta>]`, que instala sin ventana y escribe su avance en JSON. La carpeta puede ser un paquete de `build-components.ps1` o la IA de VS Voxi, que se copia: cada aplicación sigue llevando su propio motor. Si se cierra su entrada, para y recoge lo que dejó a medias.

El componente se publica con la etiqueta `components-v1.0.0`. El repositorio tiene que ser público: la aplicación y el instalador lo leen sin iniciar sesión.

## Animaciones

Slicy tiene 31 animaciones en `ui/assets/slicy/`: nueve estados y 22 de acción (abrir, guardar, laminar, imprimir, cortar, unir, mover, pintar, grabar, textura, reparar, ajustar, calibrar, medir, buscar, recordar, borrar, deshacer, ordenar, enviar, escuchar y hablar). `ui/sprite.js` elige la que toca, tanto si actúa la persona como Slicy o un cliente MCP. Quien pide menos movimiento en Windows ve las imágenes fijas de `quieto/`.

Se generan con `identidad/slicy-sprites/build_actions.py` a partir de los dibujos aprobados, sin redibujar al personaje: la acción se cuenta con un holograma sobre su mano.

## Conectar Claude o Codex

1. Slicy → Ajustes → activar «Permitir que Claude, Codex y otros clientes manejen la aplicación». Está apagado al instalar.
2. Si no se conectaron desde el instalador, copiar de ahí la configuración de Claude Code, Codex o Claude Desktop.

El servidor es el propio ejecutable con `--mcp`. Si la aplicación está cerrada, la abre. Habla con ella por `127.0.0.1` con una clave nueva en cada arranque. El uso de impresoras tiene un permiso aparte.

`slicer_ui_read` y `slicer_ui_do` leen y manejan los controles de la ventana para lo que no tiene herramienta propia. No pueden tocar el panel de Slicy, sus preguntas ni los envíos a la impresora.

## Memoria

- **Notas:** «recuerda que…».
- **Costumbres:** los ajustes que la persona repite a mano. Lo que cambian Slicy o un cliente MCP no cuenta.

Todo se ve y se borra en Slicy → Memoria, y se guarda en este equipo. El modelo recibe esas notas; si se configura un servidor externo, también le llegan.

## Procesos

Un proceso guarda instrucciones de **1000 caracteres como mínimo** y, si se quiere, las órdenes exactas para repetirlas sin modelo. Hay siete incluidos. Se crean desde el panel, desde una conversación («Guardar como proceso») o por MCP, y se programan por hora y día. **La aplicación tiene que estar abierta** a esa hora.

## Archivos

| Archivo | Contenido |
| --- | --- |
| `ui/tools.json`, `ui/tools.js` | Catálogo de herramientas y su ejecución. El catálogo se genera con `build/catalogo.py` |
| `pruebas/ui/` | Pruebas de interfaz, con 73 frases de principiante. Se explican en `pruebas/README.md` |
| `ui/orders.js` | Órdenes habituales sin modelo |
| `ui/guia.js` | Guía para principiantes: revisión, siguiente paso, avisos y colores |
| `ui/slicy.js`, `ui/mind.js` | Panel, conversación, memoria, procesos y horarios |
| `ui/sprite.js` | Qué animación corresponde a cada estado y acción |
| `ui/procesos.json` | Procesos incluidos |
| `src-tauri/src/bridge.rs` | Servidor MCP y puente con la ventana |
| `src-tauri/src/brain.rs` | Motor local y servidores compatibles |
| `src-tauri/src/memory.rs` | Archivos de memoria y procesos |

## Manual y vocabulario

Un modelo pequeño no puede leer el manual entero en cada petición: no le cabe y tardaría minutos. Slicy busca y le pasa solo lo que toca.

- `ui/vocabulario.md` es el vocabulario de serie: expresiones, nombres de ajustes, opciones, palabras de cada herramienta y ejemplos con su llamada exacta. Va dentro del ejecutable, así que al cambiarlo hay que compilar.
- `VOCABULARIO.md`, en la carpeta de datos, es el de la persona. Se abre desde Slicy → Ajustes → «Abrir mi vocabulario», manda sobre el de serie y se vuelve a leer al regresar a la ventana. Las líneas mal escritas se saltan y se enseñan en Ajustes.
- `ui/manual.js` junta esas palabras con las fichas de herramientas y ajustes, que lee del propio programa. Si la frase queda clara, se ejecuta sin modelo. Si no, el modelo recibe la frase dicha de otra forma, hasta tres ajustes con sus opciones y los dos ejemplos más parecidos.
- `docs/MANUAL_SLICY.md` es el manual completo para leerlo. Lo genera `pruebas/ui/correr.ps1 manual.py`.

Una pregunta, una negación o dos opciones a la vez nunca cambian un ajuste por el camino rápido.

Ante una petición, el modelo pequeño tiene que responder con una llamada. Para lo que no lo es, como un saludo, tiene la herramienta `contestar`, que solo existe para él.

### Comparación de modelos (24/12/2026)

i5-8265U, 16 GB, sin tarjeta gráfica. Doce frases por ronda: una diferencia de una o dos puede ser casualidad.

| | Sin ajustar | Ajustado | Con manual, sin atajos | Slicy completo, frases nuevas |
| --- | --- | --- | --- | --- |
| Qwen3 1.7B Q8 | 8 · 31 s | 8 · 34 s | 11 · 31 s | 10 · 17 s |
| Qwen3 4B Q4_K_M | 9 · 42 s | 8 · 44 s | 11 · 46 s | 8 · 25 s |
| LFM3 1.7B Q8 | 4 · 29 s | 8 · 29 s | 7 · 36 s | 10 · 16 s |

Se queda Qwen3 1.7B. Los resultados, frase por frase, están en `pruebas/comparativa/resultados`; se ven con `python pruebas/comparativa/panel.py` en `http://localhost:4517`.
