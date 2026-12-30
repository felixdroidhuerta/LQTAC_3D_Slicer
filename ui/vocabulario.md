# Vocabulario de Slicy

Aquí se le enseña a Slicy cómo habla la gente. Cada línea empieza por un guion:

    - lo que entiende Slicy = una forma de decirlo, otra forma, otra más

No importan las mayúsculas ni los acentos. Las líneas que no empiezan por guion son explicaciones y no cuentan.

## Expresiones

A la izquierda, la orden que Slicy conoce; a la derecha, otras maneras de decirla. Slicy cambia una por la otra antes de leer la frase. Vale también con «lo», «la» o «le» detrás: «encoge» sirve para «encógelo».

- escala = encoge, achica, empequeñece, amplía, redimensiona
- mueve = corre, empuja, arrima, aparta, traslada
- gira = voltea
- borra = tira a la basura, suprime, quita de en medio, bórrame
- duplica = clona, replica
- graba = hunde, talla, esculpe
- escribe = rotula
- llámalo = a partir de ahora se llama, ahora se llama, desde ahora se llama, quiero que se llame, que se llame, cámbiale el nombre a, cambia el nombre a, ponle de nombre, ponle por nombre, renómbralo a, renómbralo como, renómbralo, bautízalo como, bautízalo
- refléjalo = dale la vuelta como si lo vieras en un espejo, dale la vuelta como en un espejo, hazle el espejo, ponlo en espejo, haz la imagen de espejo
- gira 180 grados = dale media vuelta, da media vuelta, ponlo de espaldas, dale la vuelta entera al otro lado
- gira 90 grados = dale un cuarto de vuelta, da un cuarto de vuelta
- al 75 % = hasta que se quede en tres cuartos de su tamaño, a tres cuartos de su tamaño, a tres cuartos
- al 50 % = a la mitad de su tamaño, hasta que se quede en la mitad
- al 25 % = a un cuarto de su tamaño
- al 33,3 % = a un tercio de su tamaño
- haz = me hacen falta, me faltan
- 2 copias más = otras dos copias, un par de copias, un par de copias más
- haz una pausa = haz una parada, haz un alto, detén la impresión, para de imprimir
- lamina = prepárala para imprimir, genera las capas, calcula la impresión

## Ajustes

A la izquierda, la clave del ajuste; a la derecha, cómo se le suele llamar.

- infillDensity = relleno, por dentro, hueco, hueca, macizo, maciza, densidad, cantidad de relleno, material por dentro
- infillPattern = relleno, por dentro, dibujo de dentro, dibujo del relleno, forma del relleno, patrón de relleno, patrón, trama
- wallLoops = paredes, perímetros, contornos, vueltas de pared, grosor de las paredes
- layerHeight = capa, altura de capa, altura de la capa, grosor de capa, grosor de la capa
- firstLayerHeight = primera capa, capa de abajo del todo
- topShellLayers = capas superiores, capas de arriba, tapa de arriba, tapa superior, techo
- bottomShellLayers = capas inferiores, capas de abajo, tapa de abajo, tapa inferior, suelo
- brimWidth = borde, brim, ala, reborde
- skirtLoops = falda
- raftLayers = balsa
- support = soportes, soporte
- supportStyle = soportes, soporte
- seam = costura, cicatriz, línea de unión
- ironing = planchado, planchar
- nozzleTemp = temperatura, temperatura de la boquilla, temperatura de boquilla, boquilla, calor de la punta
- bedTemp = temperatura de la cama, temperatura de cama, temperatura de la placa, calor de la cama, cama caliente
- fanPercent = ventilador, ventilación, aire
- outerWallSpeed = velocidad de la pared exterior, velocidad de la pared de fuera, despacio en la pared de fuera, despacio en la pared exterior, rápido en la pared de fuera, pared de fuera, pared exterior
- innerWallSpeed = velocidad de la pared interior, pared de dentro, pared interior
- infillSpeed = velocidad del relleno, velocidad de relleno
- firstLayerSpeed = velocidad de la primera capa
- travelSpeed = velocidad de desplazamiento, velocidad en vacío
- flowRatio = flujo, caudal
- fuzzySkin = piel rugosa
- primeTower = torre de purga, torre

## Opciones

A la izquierda, el ajuste y su opción; a la derecha, cómo se le suele llamar. Solo cuentan si la frase también nombra el ajuste.

- infillPattern: triangles = triángulos, triangular, triangulitos
- infillPattern: honeycomb = panal, panal de abejas, abejas, hexágonos, hexagonal, colmena
- infillPattern: gyroid = giroide, gyroid, ondulado
- infillPattern: grid = rejilla, cuadrícula, cuadros, cuadraditos
- infillPattern: cubic = cúbico, cubos
- infillPattern: rectilinear = rectilíneo, líneas, líneas rectas
- infillPattern: concentric = concéntrico, círculos, anillos
- infillPattern: hilbert = hilbert, laberinto
- supportStyle: tree = árbol, árboles, arbolito, ramas
- seam: aligned = alineada, en línea, en una sola línea
- seam: random = aleatoria, repartida, al azar, salteada
- seam: nearest = más cercana

## Herramientas

A la izquierda, la herramienta; a la derecha, palabras que hacen pensar en ella.

- slicer_transform = tamaño, medida, grande, pequeño, espejo, lado, vuelta, centímetros, milímetros
- slicer_object = más, otros, otras, iguales, nombre, basura, copias, llama
- slicer_add_text = palabra, letras, nombre, número, inicial, firma, fecha, hunde, letrero
- slicer_events = parada, pausa, detenga, alto, bobina, imán, tuerca, insertar
- slicer_cut = trozos, mitades, serrar, rebanar
- slicer_texture = rugoso, agarre, dibujo por fuera, superficie
- slicer_paint = color, colorea, dorado, negro
- slicer_plate = placa, plataforma, bandeja
- slicer_diagnose = falla, roto, agujeros, revisa

## Ejemplos

Una frase y la llamada exacta. Cuando Slicy necesita al modelo, le enseña los dos ejemplos más parecidos a lo que se ha pedido.

- slicer_transform {"height": 80} = que mida 8 cm de alto
- slicer_transform {"width": 40} = quiero que tenga 40 mm de ancho
- slicer_transform {"scale": 0.8} = escálalo al 80 %, un poco más pequeño
- slicer_transform {"scale": 1.5} = agrándalo una vez y media
- slicer_transform {"move_x": -10} = muévelo 10 mm a la izquierda
- slicer_transform {"move_x": 30} = llévalo 3 cm a la derecha
- slicer_transform {"move_y": 20} = échalo 2 cm hacia atrás
- slicer_transform {"move_y": -20} = tráelo 2 cm hacia delante
- slicer_transform {"rotate_z": 45} = gíralo 45 grados
- slicer_transform {"rotate_x": 90} = túmbalo, acuéstalo
- slicer_transform {"mirror": "x"} = refléjalo de izquierda a derecha
- slicer_transform {"center": true} = ponlo en el centro de la cama
- slicer_object {"action": "duplicate", "copies": 3} = necesito tres más como este
- slicer_object {"action": "delete"} = bórralo, ya no me sirve
- slicer_object {"action": "rename", "name": "Dragón"} = llámalo Dragón
- slicer_object {"action": "repair"} = arregla los agujeros de la malla
- slicer_add_text {"text": "ANA", "face": "front", "effect": "raised"} = pon ANA en relieve por delante
- slicer_add_text {"text": "2026", "face": "bottom", "effect": "engraved"} = talla 2026 en la parte de abajo
- slicer_events {"action": "add", "kind": "pause", "z": 25} = haz una pausa a los 25 mm para meter una tuerca
- slicer_events {"action": "add", "kind": "change", "z": 8} = cambia de color a los 8 mm de altura
- slicer_settings_set {"values": {"infillDensity": 40}} = más macizo por dentro, al 40
- slicer_settings_set {"values": {"infillPattern": "cubic"}} = el dibujo del relleno en cúbico
- slicer_settings_set {"values": {"wallLoops": 4}} = ponle cuatro paredes
- slicer_settings_set {"values": {"topShellLayers": 6}} = seis capas en la tapa de arriba
- slicer_settings_set {"values": {"outerWallSpeed": 40}} = que la pared exterior vaya a 40
- slicer_settings_set {"values": {"support": "everywhere"}} = ponle soportes donde haga falta
- slicer_cut {"connectors": 2} = pártelo por la mitad con dos pasadores
- slicer_texture {"pattern": "knurl"} = que tenga agarre como un mango
- slicer_plate {"action": "add"} = necesito otra cama
- slicer_slice {} = cuánto tardará en imprimirse
