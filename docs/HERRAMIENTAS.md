# Herramientas: estado en 3D Slicer

Las funciones propias de Creality salen de los archivos de programa de Creality Print 7.0 instalado y de sus notas de versión.

**Hecho** = funciona en la aplicación. **Parcial** = funciona con los límites indicados.

## Herramientas de edición

| Herramienta | Tecla | Estado | Notas |
| --- | --- | --- | --- |
| Mover | M | Hecho | Manipulador, valores exactos y flechas (10 mm, 1 mm con Mayús) |
| Rotar | R | Hecho | Apoya la pieza en la placa al terminar |
| Escalar | S | Hecho | Por porcentaje o por medida |
| Apoyar cara | F | Hecho | Clic en la cara. No propone caras de la envolvente convexa |
| Cortar | C | Hecho | Plano libre, macho y hembra o pasadores, automáticos o a mano. Faltan la cola de milano y los conectores de clip. No corta piezas pintadas |
| Booleana de malla | B | Hecho | Unión, diferencia e intersección |
| Pintar soportes | L | Hecho | Forzar y bloquear. También puede pintar los voladizos según un ángulo |
| Pintar costura | P | Hecho | Forzar y evitar |
| Piel rugosa | H | Hecho | Pintada, solo por fuera o en todas las paredes. Sin tipos de ruido |
| Pintura multimaterial | N | Hecho | Esfera, círculo, zona, bote y banda. Se guarda en el 3MF. Además, «Líneas en relieve» busca y pinta lo que sobresale o los surcos |
| Texto en relieve | T | Hecho | En relieve, grabado o como modificador, con las fuentes TrueType del equipo. Es plano: no sigue superficies curvas, y el texto no se puede volver a editar. Faltan las fuentes OTF (CFF) |
| SVG | T | Hecho | Trazados, formas, trazos y transformaciones. No lee textos ni imágenes dentro del SVG |
| Medir | U | Hecho | Vértices, aristas, círculos y caras planas: distancias y ángulos |
| Montaje | Y | Parcial | Vista montada y explosionada de piezas separadas |
| Textura (propia) | X | Hecho | 15 dibujos generados por el programa o una imagen tuya en grises, con relieve real en la malla. En toda la pieza, en una parte o solo en la zona pintada; hacia fuera, hacia dentro o a medias; proyección por todas las caras, cilíndrica o plana. La base queda lisa y no toca roscas, encajes, contactos, ranuras estrechas ni paredes finas. Máximo aproximado de 1,2 millones de triángulos por pieza: en piezas grandes baja el detalle y avisa. El resultado no se simplifica solo |
| Simplificar | | Hecho | Por porcentaje y desviación máxima. No simplifica piezas pintadas |
| Orejas de adhesión | E | Pendiente | |

## Objetos y placa

| Función | Estado |
| --- | --- |
| Importar STL y 3MF (de otros laminadores y estándar) | Hecho |
| Importar STEP, OBJ, AMF y DRC | Hecho con lectores propios. Del STEP se leen sólidos, ensamblajes y unidades, sin colores. El DRC admite el formato 2.2, sin nubes de puntos ni archivos secuenciales con normales |
| Orientar (Q), distribuir (A), clonar, reflejar, renombrar | Hecho |
| Deshacer y rehacer | Hecho |
| Cámara: zoom (rueda, Ctrl +/−), desplazamiento (Ctrl+Mayús y ratón) control de ejes y botón de casa | Hecho |
| Cubo, cilindro, esfera, cono, disco y toro | Hecho |
| Varias camas: añadir, duplicar, renombrar, eliminar, mover piezas entre camas, laminar todas | Hecho; hasta 36, guardadas en el 3MF |
| Ajustes propios por cama | Hecho; se guardan en el archivo propio del 3MF, otros programas no los leen |
| Bloquear cama, reordenar camas | Pendiente |
| Marcar la selección: contorno, esquinas y huella | Hecho |
| Dividir en objetos, agrupar, clonar varias veces | Hecho |
| Rellenar la cama con copias, instancias enlazadas | Pendiente |
| Primitivas como modificador, volumen negativo, bloqueador o refuerzo de soportes | Hecho |
| Añadir texto y modelos de ejemplo (3DBenchy, cubo…) | Pendiente |
| Reparar malla | Hecho: suelda, quita aletas, tapa agujeros, rehace los cruces de caras y corrige una malla invertida. Conserva la pintura. No reconstruye zonas grandes que falten |
| Ajustes por objeto y por parte | Hecho |
| Rangos de altura con ajustes propios | Pendiente; se puede usar un modificador que abarque esas alturas, salvo para la altura de capa |
| Seleccionar con un rectángulo, copiar y pegar, reemplazar o recargar del disco | Pendiente |

## Laminado

| Función | Estado |
| --- | --- |
| Paredes, macizos, relleno, falda, brim, costura | Hecho |
| Patrones de relleno | Once: rectilíneo, rectilíneo alineado, rejilla, triángulos, trihexágono, panal, cúbico, giroide, TPMS-D, Hilbert y concéntrico. Faltan relámpago, cúbico adaptativo, crosshatch, panal 3D y otros |
| Soportes | Hecho: normales y de árbol, con techo, separación y densidad. También pintados. Falta el suelo del soporte |
| Balsa | Hecho |
| Vista previa por capas y por tipo de línea | Hecho |
| Vista previa por filamento, velocidad, caudal, temperatura, ventilador, ancho, altura y tiempo de capa; costuras, retracciones y viajes | Hecho |
| Pausa, cambio de bobina y G-code propio en una altura | Hecho; se guardan en el 3MF |
| Visor de G-code de otros programas | Hecho |
| Orden de impresión por objeto, modo vaso, timelapse | Pendiente |
| Anchos, velocidades y aceleraciones por tipo de línea | Hecho |
| Puentes con dirección automática, puentes internos, voladizos graduados, planchado | Hecho |
| Paredes de ancho variable y relleno de huecos | Hecho con un método propio de eje medio; no es el algoritmo Arachne completo |
| Altura de capa variable | Hecho: adaptada a la forma o dibujada a mano |
| Costura en bisel, relleno en varias capas | Pendiente |
| Multimaterial, torre de purga | Hecho: varios filamentos, volúmenes de purga y purga dentro del relleno. Con varias boquillas, todas del mismo diámetro |
| Perfiles de fabricantes | Hecho: se leen de otros laminadores instalados, o de una carpeta. Lo que aquí no existe (como Arachne o el relleno relámpago) se sustituye por lo más parecido |
| Perfiles propios: guardar como, comparar, importar, exportar, eliminar | Hecho |
| G-code propio con variables y condiciones | Hecho para las que usan los perfiles comprobados |

## Funciones LQTAC

| Función | Estado |
| --- | --- |
| Análisis multicolor (M1) | Hecho |
| Separación por color con vista previa (M2) | Volúmenes discretos: hecho. No permite unir o excluir regiones |
| Pintura convertida en piezas para pegar | Hecho (`inlay.rs`). Cada zona pintada recibe grosor y el cuerpo queda con su hueco, que hace de anclaje; pasador donde cabe. Descarta lo que sea más estrecho que el ancho mínimo y dice cuánto habría que agrandar. Parte las zonas que dan la vuelta a la pieza para que se puedan meter. Sin imprimir todavía |
| Pin y pin con llave (M3) | Hecho sobre contactos planos |
| Rosca indexada ISO, ACME y trapezoidal (M4) | Hecho sobre contactos planos |
| Buttress y bayoneta | Pendiente |
| Elegir a mano la posición de la unión | Pendiente: se usa el centro de la zona de contacto |
| Kit de calibración de holgura | Hecho |

## Calibración y conexión

| Función | Estado |
| --- | --- |
| Temperatura, flujo, avance de presión, caudal máximo, retracción, VFA, resonancias, esquinas | Hecho: el resultado se aplica al perfil, salvo los que van en el firmware |
| Enviar trabajos a Moonraker, OctoPrint, PrusaLink, Duet, Repetier, MKS, ESP3D, Flashforge, Obico, SimplyPrint, Elegoo y Creality | Escrito, **sin probar con ninguna impresora real**. Moonraker está comprobado en la aplicación con un servidor simulado. No hay simulación de Elegoo, Flashforge en modo LAN ni SimplyPrint |
| Estado, pausar, reanudar, cancelar, cámara y búsqueda en la red | Escrito, con el mismo límite; la búsqueda no se ha probado en una red real |
| Servidor MCP | Hecho: 42 herramientas, procesos como `prompts` y recursos `slicer://…`. Ver `docs/ASISTENTE.md` |
| Conversación con Slicy | Hecho: las órdenes habituales se entienden sin modelo; el resto usa un modelo local o un servidor compatible con OpenAI |
| Memoria de decisiones y procesos | Hecho: notas, ajustes que se repiten, procesos de 1000 caracteres o más y programación por hora y día. Solo se ejecutan con la aplicación abierta |

## Lo que añade Creality Print

Esto es lo que tiene de más.

| Función | Estado |
| --- | --- |
| Límite de velocidad y aceleración según la altura de la pieza (`speed_limit_to_height`) | Pendiente |
| Límite de aceleración según el peso (`acceleration_limit_mess`) | Pendiente |
| Temperatura según el caudal (`material_flow_temp_graph`) | Pendiente |
| Área mínima de soporte, altura límite del soporte en cruz, ramas de doble pared | Pendiente |
| Refuerzo y posición predefinida de la torre de purga | Pendiente |
| Ventilador adicional para zonas especiales y ventilador CDS por altura | Pendiente |
| Rellenos TPMS graduales y adaptativos | Pendiente |
| Purga dentro del relleno | Hecho |
| Purga dentro del esqueleto de la pieza | Pendiente |
| Distribución en damero, taladrar agujeros | Pendiente |
| Calibraciones: torres de velocidad y aceleración, límites, desaceleración, sacudida, ventilador, arcos, velocidad de retracción | Hecho |
| CFS: leer las bobinas y asignar colores | Escrito, sin probar con un CFS real |
| CFS: reserva de filamento | Pendiente |
| Dispositivos en red local: buscar, estado, cámara y enviar | Escrito, sin probar con una impresora real |
| Ver los archivos de la impresora, enviar a varias a la vez | Pendiente |
| Soportes, costura y relleno recomendados por IA en la nube | No previsto: envía el modelo a servidores de Creality |
| Cuenta, modelos en línea y nube | No previsto: son servicios de Creality |
| Impresoras de cinta y de resina (SLA) | No previsto en las fases actuales |

## Fases

Ordenadas por lo que más cambia una impresión real. Cada fase termina con pruebas del núcleo y comprobación en la aplicación.

1. **Calidad de laminado. Hecha.** Quedan para más adelante el relleno relámpago y el algoritmo Arachne completo.
2. **Edición por objeto. Hecha.** Quedan para más adelante los rangos de altura, la cola de milano, el relieve sobre superficies curvas y volver a editar un texto.
3. **Pintura y multimaterial. Hecha.** Pintar soportes, costura, piel rugosa y color; varios extrusores, torre de purga, volúmenes de purga.
4. **Perfiles. Hecha.** Perfiles de fabricantes y perfiles propios. No están todas las opciones de impresora y filamento: la lista completa dice cuáles faltan.
5. **Calibración y vista previa. Hecha.** Todas las pruebas previstas, y las vistas por velocidad, caudal, temperatura y tiempo.
6. **Conexión. Escrita, falta probarla con impresoras reales.** Envío por red, estado de la impresora, cámara y CFS.
7. **Formatos. Hecha.** STEP, OBJ, AMF y DRC; visor de G-code.
