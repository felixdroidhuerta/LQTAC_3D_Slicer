// Conceptos de impresión 3D que Slicy explica al momento. Un modelo pequeño se inventa estas definiciones.
const TERMS = [
  ['avance de presion|pressure advance|linear advance|avance lineal', 'El avance de presión compensa el retraso del plástico dentro de la boquilla: empuja un poco más al acelerar y afloja antes de frenar. Bien ajustado, deja las esquinas limpias, sin bultos. Se mide en Calibración y se guarda en el filamento; 0 no lo cambia.'],
  ['retraccion|retracciones', 'La retracción tira del filamento hacia atrás antes de un desplazamiento en vacío, para que la boquilla no gotee. Poca deja hilos; demasiada puede causar atascos. Hay una prueba en Calibración.'],
  ['relleno|densidad de relleno', 'El relleno es la estructura interior de la pieza. Entre 10 y 20 % basta para piezas de adorno; entre 25 y 40 %, para piezas con carga. Para ganar resistencia suele rendir más añadir paredes que subir el relleno.'],
  ['giroide|gyroid', 'El giroide es un relleno de curvas que reparte la fuerza de forma parecida en todas las direcciones y no cruza líneas en la misma capa.'],
  ['paredes|perimetros|pared', 'Las paredes son las vueltas exteriores de cada capa. Dos o tres sirven para casi todo; cuatro o cinco dan piezas claramente más resistentes.'],
  ['altura de capa|capa', 'La altura de capa es el grosor de cada pasada. Más fina da más detalle y tarda más. Con boquilla de 0,4 mm, lo normal va de 0,08 a 0,28 mm.'],
  ['soporte|soportes', 'Los soportes son estructuras que sujetan las zonas que quedarían en el aire y se retiran al terminar. Los de árbol gastan menos y se quitan mejor en formas orgánicas; los normales van mejor bajo zonas planas.'],
  ['voladizo|voladizos', 'Un voladizo es una zona que sobresale sin nada debajo. Hasta unos 45 grados suele salir bien sin soportes.'],
  ['puente|puentes', 'Un puente es un tramo recto que se imprime en el aire entre dos apoyos. Sale mejor con velocidad moderada y mucha ventilación.'],
  ['borde|brim', 'El borde (brim) es una lámina fina alrededor de la primera capa. Ayuda a que la pieza no se despegue y se recorta al terminar.'],
  ['falda|skirt', 'La falda es una línea alrededor de la pieza, sin tocarla. Sirve para cebar la boquilla antes de empezar.'],
  ['balsa|raft', 'La balsa es una base que se imprime debajo de la pieza. Ayuda con materiales que se despegan, pero gasta más y deja peor la cara inferior.'],
  ['costura', 'La costura es la marca que queda donde empieza y termina cada vuelta. Se puede alinear, esconder en una esquina o pintar dónde la quieres.'],
  ['planchado', 'El planchado repasa la capa superior con muy poco plástico para dejarla lisa. Alarga la impresión y solo sirve en caras planas horizontales.'],
  ['piel rugosa|fuzzy skin', 'La piel rugosa hace temblar la pared exterior para darle un acabado áspero. Disimula las capas y mejora el agarre.'],
  ['flujo|relacion de flujo', 'El flujo corrige cuánto plástico sale. Si es alto, las superficies quedan abultadas; si es bajo, aparecen huecos. Hay una prueba en Calibración.'],
  ['caudal maximo|caudal|velocidad volumetrica', 'El caudal máximo es cuánto plástico por segundo puede fundir la impresora con ese filamento. Limita la velocidad real: por encima, las capas salen débiles.'],
  ['holgura|tolerancia', 'La holgura es el hueco que se deja entre dos piezas que encajan. Depende de la impresora y del material: imprime el kit de holguras y guarda la tuerca que mejor gire.'],
  ['torre de purga', 'La torre de purga es un bloque donde se limpia la boquilla en cada cambio de filamento, para que no se mezclen los colores.'],
  ['malla abierta|malla|mallas abiertas|solido cerrado|solidos cerrados|arista abierta|aristas abiertas|arista|aristas|defecto|defectos', 'La pieza es como una cáscara hecha de triángulos pegados. Si esa cáscara está completa, el programa sabe qué es dentro y qué es fuera (un «sólido cerrado»). Si en algún punto falta un triángulo o está despegado, hay un agujero (una «malla abierta») y ahí la impresión puede salir con huecos. Puedo arreglarla: tapo los agujeros sin cambiar la forma.'],
  ['arista no multiple|aristas no multiples|no multiple|no multiples', 'Es un punto de la superficie donde se juntan más triángulos de la cuenta, como si dos paredes compartieran el mismo canto. El programa no sabe cuál es la de fuera. Puedo arreglarlo quitando lo que sobra.'],
  ['normales|normal incoherente|normales incoherentes|normales invertidas|cara invertida|caras invertidas', 'Cada triángulo tiene una cara que mira hacia fuera. Si alguno está del revés, el programa puede confundir el interior con el exterior. Suele arreglarse al reparar la pieza.'],
  ['relieve', 'El relieve son las zonas que sobresalen de la superficie, como los ribetes de un traje. Puedo encontrarlas y pintarlas de otro color.'],
  ['ams|cfs|multifilamento|multimaterial', 'Es un accesorio que lleva varias bobinas y cambia de filamento solo. Con él se imprimen piezas de varios colores de una vez. Sin él, se puede imprimir cada color aparte y pegarlo.'],
  ['gcode|g-code', 'El G-code son las instrucciones que sigue la impresora: movimientos, temperaturas y cantidad de plástico. Se genera al laminar.'],
  ['laminar|laminado|laminador|slicer|preparar la impresion', 'Laminar es preparar la impresión: el programa corta el modelo en capas finas y calcula por dónde pasará la boquilla en cada una. El resultado es el archivo que entiende la impresora (G-code).'],
  ['mcp', 'MCP es la forma de que Claude, Codex y otros asistentes manejen este programa. Se activa en Slicy → Ajustes.'],
  ['pla', 'El PLA es el filamento más fácil: se imprime a unos 200–220 °C y no necesita cerramiento. Se ablanda hacia los 55–60 °C.'],
  ['petg', 'El PETG aguanta mejor los golpes, la humedad y el calor que el PLA. Se imprime a unos 230–250 °C y tiende a dejar hilos.'],
  ['abs', 'El ABS resiste más calor que el PLA y el PETG, pero se contrae al enfriar: conviene una impresora cerrada y buena ventilación de la habitación.'],
  ['tpu', 'El TPU es un filamento flexible. Imprímelo despacio y con poca retracción.'],
];
const ASK = /^(?:slicy[,: ]+)?(?:y )?(?:que (?:es|son|significa)|para que (?:sirve|sirven|vale|valen)|explicame(?: que (?:es|son))?|a que se refiere)\s+(?:(?:el|la|los|las|un|una|eso de|lo de)\s+)*(.+?)$/;

/** Explicación de un concepto, o null si no se pregunta por uno conocido. */
export function explain(original, flat) {
  const m = ASK.exec(flat(original).replace(/[¿?¡!.]/g, ' ').replace(/\s+/g, ' ').trim());
  return m ? TERMS.find(([names]) => names.split('|').includes(m[1]))?.[1] ?? null : null;
}
