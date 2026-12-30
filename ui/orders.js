// Órdenes habituales en español, entendidas al momento y sin modelo de lenguaje.
// Es estricto a propósito: si queda una sola palabra sin entender, devuelve null y contesta el modelo.
const N = '(\\d+(?:[.,]\\d+)?)', MM = '\\s*(mm|milimetros?|cm|centimetros?)?', ART = '(?:el |la |los |las |al |del |de la |a la |un |una |mi )?';
const DIGITS = { cero: 0, uno: 1, una: 1, dos: 2, tres: 3, cuatro: 4, cinco: 5, seis: 6, siete: 7, ocho: 8, nueve: 9, diez: 10, doce: 12, quince: 15, veinte: 20, treinta: 30, cuarenta: 40, cincuenta: 50, noventa: 90, cien: 100 };
const SHAPES = { cubo: 'cube', caja: 'cube', cilindro: 'cylinder', esfera: 'sphere', bola: 'sphere', cono: 'cone', disco: 'disc', toro: 'torus', anillo: 'torus' };
const SETTINGS = {
  relleno: 'infillDensity', 'densidad de relleno': 'infillDensity', 'densidad del relleno': 'infillDensity', densidad: 'infillDensity', paredes: 'wallLoops', perimetros: 'wallLoops', capa: 'layerHeight', 'altura de capa': 'layerHeight', 'altura de la capa': 'layerHeight', 'primera capa': 'firstLayerHeight',
  'capas superiores': 'topShellLayers', 'capas inferiores': 'bottomShellLayers', borde: 'brimWidth', brim: 'brimWidth', falda: 'skirtLoops', balsa: 'raftLayers', temperatura: 'nozzleTemp', 'temperatura de boquilla': 'nozzleTemp', 'temperatura de la boquilla': 'nozzleTemp', boquilla: 'nozzleTemp',
  cama: 'bedTemp', placa: 'bedTemp', 'temperatura de la cama': 'bedTemp', 'temperatura de cama': 'bedTemp', 'temperatura de la placa': 'bedTemp', ventilador: 'fanPercent', 'velocidad de la pared exterior': 'outerWallSpeed', 'velocidad de pared exterior': 'outerWallSpeed', 'velocidad del relleno': 'infillSpeed', 'velocidad de relleno': 'infillSpeed',
};
const PATTERNS = { giroide: 'gyroid', gyroid: 'gyroid', rejilla: 'grid', cuadricula: 'grid', panal: 'honeycomb', cubico: 'cubic', triangulos: 'triangles', triangular: 'triangles', trihexagono: 'triHexagon', rectilineo: 'rectilinear', concentrico: 'concentric', hilbert: 'hilbert' };
const TEXTURES = { moleteado: 'knurl', piramides: 'pyramids', estrias: 'ribs', ondas: 'waves', panal: 'hex', ladrillos: 'bricks', escamas: 'scales', trenzado: 'weave', 'fibra de carbono': 'carbon', carbono: 'carbon', madera: 'wood', cuero: 'leather', puntos: 'dots' };
const AXES = { alto: 'height', altura: 'height', ancho: 'width', anchura: 'width', fondo: 'depth', profundidad: 'depth' };
const FACES = { arriba: 'top', superior: 'top', abajo: 'bottom', inferior: 'bottom', delante: 'front', frente: 'front', frontal: 'front', detras: 'back', atras: 'back', trasera: 'back', izquierda: 'left', derecha: 'right' };
/** «escalar», «centrarla» y «mover» se entienden como «escala», «céntrala» y «mueve». */
const VERBS = 'escala|centra|ajusta|adapta|encaja|gira|rota|corta|repara|orienta|simplifica|duplica|copia|clona|borra|elimina|quita|agranda|aumenta|coloca|distribuye|ordena|organiza|anade|crea|pinta|cambia|usa|activa|desactiva|deja|aplica|desplaza|separa|encuadra|cancela|baja|carga';
const ODD = { mover: 'mueve', poner: 'pon', hacer: 'haz', subir: 'sube', reducir: 'reduce', dividir: 'divide', partir: 'parte', dar: 'da', distribuir: 'distribuye' };
const plainVerb = t => t.replace(/^([a-z]+?r)(lo|la|los|las|le|me)?(?= |$)/, (all, v, x = '') => ODD[v] ? ODD[v] + x : new RegExp(`^(?:${VERBS})r$`).test(v) ? v.slice(0, -1) + x : all);
const WISH = { use: 'usa', ponga: 'pon', haga: 'haz', quite: 'quita', gire: 'gira', mueva: 'mueve', corte: 'corta', centre: 'centra', pinte: 'pinta', repare: 'repara' };
const ANY = /^(?:pieza|objeto|modelo|figura|figurita|munec[oa]|personaje|estatua|busto|juguete|seleccionad[oa]|es[ea] pieza|est[ea] pieza|es[ea]|est[ea])$/;

const DIMS = ['width', 'depth', 'height'];
const SIZING = s => s.tool === 'slicer_transform' && Object.keys(s.args).every(k => ['objects', 'scale', 'center', 'fit', 'plate', ...DIMS].includes(k));

const num = s => +String(s).replace(',', '.');
const mm = (v, unit) => num(v) * (/^c/.test(unit ?? '') ? 10 : 1);
const re = (...p) => new RegExp(`^${p.join('')}$`);

/** `known(nombre)` dice si hay un objeto que se llame así. */
export function understand(original, { flat, known, settings, processes }) {
  // Recordar guarda las palabras tal cual.
  const keep = /^\s*(?:slicy[,:]?\s*)?(?:recuerda|acu[eé]rdate|no olvides|memoriza)\s+(?:de\s+)?(?:que\s+)?(.{4,})$/is.exec(original);
  if (keep) return [{ tool: 'slicer_memory', args: { action: 'remember', text: keep[1].trim() } }];
  // El texto que se graba conserva sus mayúsculas y acentos.
  const write = /^\s*(?:slicy[,:]?\s*)?(?:(?:quiero|necesito|quisiera)\s+)?(graba|escrib[ei]|pon)(?:e?r)?(?:le)?\s+(?:(?:el texto|la palabra|el nombre)\s+[«"“']?([^«»"“”]+?)[»"”']?|[«"“]([^«»"“”]+)[»"”])\s+(?:en|por)\s+(?:la\s+)?(?:cara\s+|parte\s+)?(?:de\s+)?([a-zñáéíóú]+)[\s.]*$/i.exec(original);
  if (write && FACES[flat(write[4])]) return [{ tool: 'slicer_add_text', args: { text: write[2] ?? write[3], face: FACES[flat(write[4])], effect: /^graba/i.test(write[1]) ? 'engraved' : 'raised' } }];
  const call = /^\s*(?:slicy[,:]?\s*)?ll[aá]ma(?:lo|la)\s+[«"“]?([^«»"“”]+?)[»"”]?(?:\s+en (?:vez|lugar) de .+)?[\s.]*$/i.exec(original);
  if (call) return [{ tool: 'slicer_object', args: { action: 'rename', name: call[1].trim() } }];
  let text = flat(original).replace(/[¿?¡!]/g, ' ').replace(/(\d)\s*(?:%|por ciento)/g, '$1 %').replace(/\s+/g, ' ').replace(/[.\s]+$/, '').trim();
  text = text.replace(/^(?:hola|oye|vale|venga|ok)[, ]+/, '').replace(/^slicy[,: ]+/, '').replace(/^(?:por favor|puedes|podrias|quiero que|necesito que|me gustaria que)[, ]+/, '').replace(/[, ]+(?:por favor|porfa|porfi|gracias)$/, '');
  text = text.replace(/^(?:(?:a mi )?me gustaria|quisiera|quiero|necesito|voy a|vamos a|hay que|puedes|podrias)\s+(?=[a-z]+r(?:lo|la|los|las|le|me)?\b)/, '').replace(/\bun par de\b/g, '2').replace(/\bde es[oa]s (?=de )/g, '').replace(/[, ]+(?:y )?cambial[oa]$/, '').replace(/ para (?:usar|que |hacer|poner|tener|servir)[a-z]* ?.*$/, '').replace(/^[a-z]+/, w => WISH[w] ?? w);
  text = text.replace(/\b[a-z]+\b/g, w => w in DIGITS && !/^(una|uno)$/.test(w) ? DIGITS[w] : w);
  if (!text || text.length > 240) return null;

  for (const p of processes) {
    const root = w => w.slice(0, Math.max(5, w.length - 2)), words = flat(p.name).split(/\s+/).filter(w => w.length > 3), said = text.split(/\s+/);
    if (words.length > 1 && said.length <= words.length + 4 && !/^(borra|elimina|edita|programa|crea|que |como )/.test(text) && words.every(w => said.some(s => s.startsWith(root(w).slice(0, 7))))) return [{ tool: 'slicer_process', args: { action: 'run', name: p.id } }];
  }

  // Las formas nuevas ya se colocan en el hueco libre más cercano.
  text = text.replace(/ (?:al lado|cerca|junto)(?: (?:del|de la|al|a la) (?:cubo|caja|cilindro|esfera|bola|cono|disco|toro|anillo|pieza))?$/, '');
  const bits = text.split(/(\s*;\s*|\.\s+|,\s+(?:y\s+)?|\s+y\s+(?:luego\s+|despues\s+)?|\s+(?:luego|despues)\s+)/), made = new Set(), out = [];
  let before = null;
  const exists = who => { const w = flat(who); return made.has(w) || known(w); };
  /** Objeto de la frase: undefined es «el que toca», null es que no se reconoce. */
  const who = t => { t = (t ?? '').trim().replace(/^(?:el|la|los|las|al|del|a la|de la|en el|en la|de|en|a) /, '').replace(/^(?:objeto|pieza|modelo|figura) (?=\S)/, ''); return !t || ANY.test(t) ? undefined : /^(?:tod[oa]s?|(?:todas )?las piezas|(?:todos )?los objetos|todo lo que hay)$/.test(t) ? 'todos' : exists(t) ? t : null; };
  const make = (tool, args, ref, key = 'objects') => { const o = who(ref); return o === null ? null : { tool: `slicer_${tool}`, args: { ...(o === undefined ? {} : { [key]: o }), ...args } }; };
  const set = values => ({ tool: 'slicer_settings_set', args: { values } });

  function single(t) {
    let m;
    // Ajustes
    const names = Object.keys(SETTINGS).sort((a, b) => b.length - a.length).join('|'), pats = Object.keys(PATTERNS).join('|');
    const VERB = '(?:pon(?:me|le)?|cambia(?:r)?|sube|baja|ajusta|usa|deja|quiero|haz|con) ';
    if (m = re(`(${VERB})?${ART}(${names})(?: de relleno)? (a |al |en |de |hasta |con )?${N}\\s*(%|mm|°|grados|°c|c|capas|mm/s)?(?: (?:con|de|en|y)(?: patron)?(?: de)? (${pats}))?`).exec(t)) {
      const key = SETTINGS[m[2]]; let v = num(m[4]);
      if (!m[1] && !m[3] && before !== 'set') return null;
      if (key === 'bedTemp' && /^(cama|placa)$/.test(m[2]) && !/grados|°|c$/.test(m[5] ?? '')) return null;
      // «Sube la temperatura 5 grados» suma; «súbela a 215» fija.
      if (/^(sube|baja)/.test(m[1] ?? '') && !m[3]) v = settings(key) + (m[1].startsWith('sube') ? v : -v);
      return set({ [key]: v, ...(m[6] ? { infillPattern: PATTERNS[m[6]] } : {}) });
    }
    if (m = re(`(${VERB})?${N} ?(%|mm|capas)? ?(?:de |del )?(relleno|paredes|perimetros|capas superiores|capas inferiores|borde|brim|altura de capa)(?: (?:con|de|en)(?: patron)?(?: de)? (${pats}))?`).exec(t)) { if (!m[1] && before !== 'set') return null; return set({ [SETTINGS[m[4]]]: num(m[2]), ...(m[5] ? { infillPattern: PATTERNS[m[5]] } : {}) }); }
    if (m = re(`(?:${VERB})?(?:${ART}(?:patron(?: de relleno)?|relleno) )(?:de |en |a |con |tipo )*(${pats})`).exec(t)) return set({ infillPattern: PATTERNS[m[1]] });
    if (m = re('(?:pon(?:le)?|activa|usa|anade|genera|con|quiero) (?:los |con )?soportes?(?: (?:de |en |tipo )*(arbol|normales))?(?: (solo desde la placa|desde la placa|en la placa|en todas partes))?').exec(t)) return set({ support: /placa/.test(m[2] ?? '') ? 'buildPlate' : 'everywhere', ...(m[1] ? { supportStyle: m[1] === 'arbol' ? 'tree' : 'normal' } : {}) });
    if (re('(?:quita(?:le)?|desactiva|elimina|sin) (?:los )?soportes?').test(t)) return set({ support: 'none' });
    if (m = re('(apaga|quita|desactiva|para|enciende|activa|pon) (?:el |los )?ventilador(?:es)?(?: de capa)?').exec(t)) return set({ fanPercent: /^(?:enciende|activa|pon)/.test(m[1]) ? 100 : 0 });
    if (m = re(`(?:quita(?:le)?|desactiva|sin) ${ART}(borde|brim|falda|balsa)`).exec(t)) return set({ [SETTINGS[m[1]]]: 0 });
    if (m = re('(?:usa|pon|cambia a|cambia al|carga|elige|tengo|tengo puesto|he puesto|ahora tengo) (?:el )?(?:filamento |material )?(?:de |a |al )?(pla|petg|abs|asa|tpu|pa|pc|pet)').exec(t)) return { tool: 'slicer_profile', args: { action: 'use', kind: 'filament', name: m[1].toUpperCase() } };

    // Formas nuevas
    const MAKE = `(?:anade|anademe|crea|creame|pon|ponme|haz|hazme|agrega|dibuja|mete|quiero|necesito) (?:un|una|otro|otra) (${Object.keys(SHAPES).join('|')})`;
    const shape = (n, args) => { made.add(n); return { tool: 'slicer_add_shape', args: { shape: SHAPES[n], ...args } }; };
    if (m = re(MAKE, `(?: de ${N}${MM}(?: de (?:lado|diametro|arista))?)?`).exec(t)) {
      if (!m[2]) return shape(m[1], {});
      const v = mm(m[2], m[3]);
      return shape(m[1], { cube: { width: v, depth: v, height: v }, disc: { width: v }, torus: { width: v } }[SHAPES[m[1]]] ?? { width: v, ...(['cylinder', 'cone'].includes(SHAPES[m[1]]) ? { height: v } : {}) });
    }
    if (m = re(MAKE, ` de ${N}${MM} ?(?:x|por|×) ?${N}${MM} ?(?:x|por|×) ?${N}${MM}`).exec(t)) { const u = m[7] ?? m[5] ?? m[3]; return shape(m[1], { width: mm(m[2], u), depth: mm(m[4], u), height: mm(m[6], u) }); }
    if (m = re(MAKE, ` de ${N}${MM}(?: de (?:diametro|ancho|lado))? (?:y|por|con) ${N}${MM} de (?:alto|altura|largo)`).exec(t)) { const w = mm(m[2], m[3] ?? m[5]); return shape(m[1], { width: w, depth: w, height: mm(m[4], m[5] ?? m[3]) }); }

    // Medidas, giros y sitio
    if (m = re('(?:ajusta|adapta|encaja|acomoda)(?:lo|la|me|mela|melo)?(?: (?!(?:a|en) )(.+?))? (?:a|al|en)(?: (?:el )?(?:tamano|espacio) (?:de|del))?(?: (?:la|mi))? (?:cama|placa|impresora|plataforma|base)(?: (\\d+))?').exec(t)) return make('transform', { fit: true, ...(m[2] ? { plate: +m[2] } : {}) }, m[1]);
    if (m = re('(?:haz|quiero|necesito)(?:la|lo)? ?que (?:me )?quepa(?: (.+?))?(?: en (?:la|mi) (?:cama|placa|impresora))?').exec(t)) return make('transform', { fit: true }, m[1]);
    if (m = re(`(?:dale|ponle|dejale|dame)(?: (?:una |un )?(${Object.keys(AXES).join('|')})(?: total)?(?: de)?)? ${N}${MM}(?: (?:de )?(${Object.keys(AXES).join('|')}))?`).exec(t)) if (!m[1] !== !m[4] && (m[3] || !m[1])) return make('transform', { [AXES[m[1] ?? m[4]]]: mm(m[2], m[3]) });
    if (before === 'size' && (m = re(`(?:(?:que )?(?:tenga|mida) )?(?:a |de |con )?${N}${MM} (?:de )?(${Object.keys(AXES).join('|')})`).exec(t))) return make('transform', { [AXES[m[3]]]: mm(m[1], m[2]) });
    if ((m = re(`(?:haz(?:lo|la|me)?|pon(?:lo|la)?|deja(?:lo|la)?|escala(?:lo|la)?|agranda(?:lo|la)?|reduce(?:lo|la)?|cambia(?:lo|la)?)(?: (?!(?:a|de|en|con|hasta) (?:una? )?(?:${Object.keys(AXES).join('|')}))(.+?))?(?: (?:a|de|en|con|hasta))?(?: (?:una|un|la|el))? (${Object.keys(AXES).join('|')})(?: total)?(?: (?:de|a|en))? ${N}\\s*(mm|milimetros?|cm|centimetros?)`).exec(t)) && mm(m[3], m[4]) >= 2) return make('transform', { [AXES[m[2]]]: mm(m[3], m[4]) }, m[1]);
    if (m = re(`(?:haz(?:lo|la|me|mela|melo)?|pon(?:lo|la)?|deja(?:lo|la|me|melo|mela)?|escala(?:lo|la)?|agranda(?:lo|la)?|reduce(?:lo|la)?|que|(?:la |lo )?quiero|que mida|mida|que tenga|tenga)(?: (?!(?:a|de|en|con|tenga|mida|hasta) \\d)(.+?))?(?: (?:a|de|en|con|tenga|mida|hasta))* ${N}${MM} (?:de )?(${Object.keys(AXES).join('|')})`).exec(t)) return make('transform', { [AXES[m[4]]]: mm(m[2], m[3]) }, m[1]);
    if (m = re(`(?:escala(?:lo|la)?|agranda(?:lo|la)?|reduce(?:lo|la)?)(?: (.+?))? (?:al|a|un) ${N} %`).exec(t)) return / un \d/.test(t) ? null : make('transform', { scale: num(m[2]) / 100 }, m[1]);
    if (m = re('(?:haz(?:lo|la)?|escala(?:lo|la)?|pon(?:lo|la)?|agranda(?:lo|la)?|reduce(?:lo|la)?)(?: (.+?))?(?: a)? (el doble|la mitad)(?: de (?:grande|tamano|pequen[oa]))?').exec(t)) return make('transform', { scale: m[2] === 'el doble' ? 2 : 0.5 }, m[1]);
    if (m = re(`(?:gira(?:lo|la)?|rota(?:lo|la)?|dale la vuelta)(?: (?!${N})(.+?))? ${N} ?(?:grados|°)(?: (?:en|sobre|alrededor de)(?: el)?(?: eje)? ?([xyz]))?`).exec(t)) return make('transform', { [`rotate_${m[4] ?? 'z'}`]: num(m[3]) }, m[2]);
    if (m = re(`(?:mueve(?:lo|la)?|desplaza(?:lo|la)?)(?: (?!${N})(.+?))? ${N}${MM} (?:a la |hacia la |hacia el |hacia |al |a )?(derecha|izquierda|atras|detras|fondo|delante|adelante|arriba)`).exec(t)) { const v = mm(m[3], m[4]), d = { derecha: ['x', 1], izquierda: ['x', -1], atras: ['y', 1], detras: ['y', 1], fondo: ['y', 1], delante: ['y', -1], adelante: ['y', -1], arriba: ['z', 1] }[m[5]]; return make('transform', { [`move_${d[0]}`]: v * d[1] }, m[2]); }
    if (m = re('refleja(?:lo|la)?(?: (?!(?:de|en|como) )(.+?))?(?: como)?(?: en (?:un |el )?espejo)?(?: de (izquierda a derecha|derecha a izquierda|delante a atras|delante atras|arriba a abajo|arriba abajo))?').exec(t)) return make('transform', { mirror: /delante/.test(m[2] ?? '') ? 'y' : /arriba/.test(m[2] ?? '') ? 'z' : 'x' }, m[1]);
    if (m = re('(?:pon|quiero|necesito|haz|anade|dame)(?:me)? (?:otr[oa]s )?(\\d+)(?: (?!mas\\b)(?:pieza|figura|munec|objeto|modelo)[a-z]*)?(?: mas| (?:mas )?como est[ea])').exec(t)) return make('object', { action: 'duplicate', copies: +m[1] });
    if (m = re('(?:(?:haz |pon |mete |anade )?(?:una )?pausa|(?:se )?(?:pare|detenga)|parate) (?:en |a |cuando llegue a )(?:la |los |una )?(?:altura )?(?:de |del )?', N, MM, '(?: de (?:alto|altura))?(?: para (.+))?').exec(t)) return { tool: 'slicer_events', args: { action: 'add', kind: /cambi\w* (?:de |el |la )?(?:bobina|filamento|color|rollo)/.test(m[3] ?? '') ? 'change' : 'pause', z: mm(m[1], m[2]) } };
    if (m = re('(?:centra(?:lo|la)?|pon(?:lo|la)?(?: (?:en el|al) centro))(?: (?!en )(.+?))?(?: en (?:(?:la |mi )?(?:cama|placa)|el centro)(?: (?:de|en) (?:la )?(?:cama|placa))?(?: (\\d+))?)?').exec(t)) return make('transform', { center: true, ...(m[2] ? { plate: +m[2] } : {}) }, m[1]);

    if (m = re('(?:corta(?:lo|la|me|melo|mela)?|parte(?:lo|la|me|melo|mela)?|divide(?:lo|la|me)?)(?: (.+?))? (?:por la mitad|en (?:2|dos)(?: trozos| partes| mitades)?)(?: en (vertical|horizontal))?(?: con (\\d+|un) (?:conector|conectores|pasador|pasadores|enganches?|anclajes?|encajes?))?').exec(t)) return make('cut', { ...(m[2] === 'vertical' ? { axis: 'x' } : {}), ...(m[3] ? { connectors: m[3] === 'un' ? 1 : +m[3] } : {}) }, m[1], 'object');
    if (m = re(`(?:aplica|pon|anade|dale|ponle) (?:una )?textura (?:de |tipo )?(${Object.keys(TEXTURES).join('|')})(?: ((?:al|a|en) .+))?`).exec(t)) return make('texture', { pattern: TEXTURES[m[1]] }, m[2], 'object');

    // Objetos
    if (m = re('(?:ten(?:er|go)?|quiero|necesito|haz(?:me)?|dame|pon)(?: (?:en total|un total de))? (\\d+) (?:iguales|unidades|piezas iguales)(?: en total)?').exec(t)) return +m[1] > 1 ? make('object', { action: 'duplicate', copies: +m[1] - 1 }) : null;
    if (m = re('(?:(?:pon|mete|coloca|lleva|mueve|pasa)(?:lo|la|los|las)?(?: (?:ahi|alli|en ella|a ella))?(?: (.+?))?(?: (?:ahi|alli|en ella|a ella))?)').exec(t)) if (before === 'bed' && /\b(?:ahi|alli|ella)\b/.test(t)) return make('plate', { action: 'move' }, m[1]);
    if (m = re('(?:pon|mete|coloca|lleva|mueve|pasa)(?:lo|la|los|las)?(?: (?!(?:a|en) )(.+?))? (?:a|en) (?:la |otra )?(?:cama|placa) (\\d+)').exec(t)) return make('plate', { action: 'move', plate: +m[2] }, m[1]);
    if (re('en que (?:cama|placa) (?:esta|estan)(?: .+)?').test(t)) return { tool: 'slicer_status', args: {} };
    if (m = re('(borra|elimina|quita)(?:lo|la|los|las)?(?: (.+))?').exec(t)) return make('object', { action: 'delete' }, m[2]);
    if (m = re('(?:duplica|copia|clona)(?:lo|la)?(?: (.+?))?').exec(t)) return make('object', { action: 'duplicate' }, m[1]);
    if (m = re('(?:haz(?:me)?|crea|anade|pon) (\\d+|una) copias?(?: mas)?(?: (?:de|del) (.+))?').exec(t)) return make('object', { action: 'duplicate', copies: m[1] === 'una' ? 1 : +m[1] }, m[2]);
    if (m = re('(repara|orienta|simplifica|divide)(?:lo|la|los|las)?(?: (.+))?').exec(t)) return make('object', { action: { repara: 'repair', orienta: 'orient', simplifica: 'simplify', divide: 'split' }[m[1]] }, m[2]);
    if (re('(?:distribuye|ordena|organiza|coloca|reparte)(?:lo|la|los|las)?(?: (?:todo|la cama|las piezas|los objetos|las piezas en la cama|bien))?').test(t)) return { tool: 'slicer_plate', args: { action: 'arrange' } };
    if (re('(?:anade|crea|pon) (?:una|otra) cama(?: nueva| mas)?').test(t)) return { tool: 'slicer_plate', args: { action: 'add' } };

    // Laminado, historial, preguntas
    if (re('(?:lamina(?:r|lo|la|los|las|me)?|rebana(?:r|lo|la)?|genera el gcode)(?: (?:todo|la cama|la pieza|esto|el proyecto|otra vez))?').test(t)) return { tool: 'slicer_slice', args: /todo|proyecto/.test(t) ? { plate: 'todas' } : {} };
    if (re('lamina(?:r)? todas(?: las camas)?').test(t)) return { tool: 'slicer_slice', args: { plate: 'todas' } };
    if (re('(?:dime )?(?:cuanto (?:tiempo |filamento |material |plastico )?(?:tarda|tardara|dura|pesa|cuesta|gasta|consume|necesita)(?: en imprimirse| (?:la )?impresion| (?:la|el) pieza)?|cuantas capas (?:tiene|son|lleva)|que (?:tiempo|peso) (?:tarda|tiene))').test(t)) return { tool: 'slicer_slice', args: {} };
    if (re('(?:deshaz(?:lo|er)?|vuelve atras)(?: (?:el |lo )?ultimo(?: cambio| paso)?)?').test(t)) return { tool: 'slicer_history', args: { action: 'undo' } };
    if (re('rehaz(?:lo)?|rehacer').test(t)) return { tool: 'slicer_history', args: { action: 'redo' } };
    if (re('(?:aplica|confirma)(?:lo|la|r)?(?: (?:los cambios|la vista previa))?').test(t)) return { tool: 'slicer_history', args: { action: 'apply' } };
    if (re('cancela(?:lo|la|r)?(?: (?:los cambios|la vista previa))?').test(t)) return { tool: 'slicer_history', args: { action: 'cancel' } };
    if (re('(?:que (?:tengo|hay|tenemos)(?: (?:abierto|aqui|en la cama|en el proyecto|cargado))?|(?:dime el |cual es el )?estado(?: del proyecto)?|como esta el proyecto)').test(t)) return { tool: 'slicer_status', args: {} };
    if (re('que (?:recuerdas|sabes|has aprendido)(?: de mi| sobre mi)?').test(t)) return { tool: 'slicer_memory', args: { action: 'list' } };
    if (m = re(`(?:mira|ensena(?:me)?|muestra(?:me)?|vista|pon la vista|ver)(?: la vista| la pieza| el modelo| la cama)?(?: desde| por| de)? ?(${Object.keys(FACES).join('|')})`).exec(t)) return { tool: 'slicer_view', args: { angle: FACES[m[1]] } };
    if (re('encuadra(?:lo|la)?(?: (?:todo|la pieza))?').test(t)) return { tool: 'slicer_view', args: { angle: 'fit' } };
    return null;
  }

  // Se prueba primero el trozo más largo: «30 mm de diámetro y 50 de alto» es una sola orden.
  for (let i = 0; i < bits.length;) {
    let hit = null, j = bits.length;
    for (; j > i; j -= 2) if (hit = single(plainVerb(bits.slice(i, j).join('').trim()))) break;
    if (!hit) return null;
    before = hit.tool === 'slicer_settings_set' ? 'set' : SIZING(hit) ? 'size' : hit.tool === 'slicer_plate' && hit.args.action === 'add' ? 'bed' : null;
    const last = out.at(-1);
    // «Escala el Groot a 15 cm y céntralo» es un solo cambio, y se deshace de una vez.
    if (last && SIZING(last) && SIZING(hit) && (!hit.args.objects || hit.args.objects === last.args.objects) && !Object.keys(hit.args).some(k => k !== 'objects' && k in last.args) && !(('scale' in last.args || 'scale' in hit.args) && DIMS.some(k => k in last.args || k in hit.args))) { Object.assign(last.args, hit.args); i = j + 1; continue; }
    if (before === 'set' && last?.tool === hit.tool) Object.assign(last.args.values, hit.args.values);
    else if (JSON.stringify(last) !== JSON.stringify(hit)) out.push(hit);
    i = j + 1;
  }
  return out;
}

const RANGE = { infillDensity: [0, 100], wallLoops: [1, 20], layerHeight: [0.04, 1], firstLayerHeight: [0.04, 1], topShellLayers: [0, 30], bottomShellLayers: [0, 30], brimWidth: [0, 30], skirtLoops: [0, 20], raftLayers: [0, 10], nozzleTemp: [150, 350], bedTemp: [0, 130], fanPercent: [0, 100], outerWallSpeed: [5, 600], infillSpeed: [5, 600] };
/** Frases largas en las que solo se nombra un ajuste y un valor, o un corte por la mitad. Null si hay la menor duda. */
export function loosely(original, flat, extra = {}, picks = {}) {
  const NAMES = { ...SETTINGS, ...extra }, chosen = Object.keys(picks).length ? picks : null;
  let t = flat(original).replace(/[¿?¡!.,;:]+(?=\s|$)/g, ' ').replace(/\b[a-z]+\b/g, w => w in DIGITS && !/^(una|uno)$/.test(w) ? DIGITS[w] : w).replace(/\s+/g, ' ').trim();
  if (/[¿?]/.test(original) || /\b(?:no|sin|nunca|colou?r(?:es)?)\b/.test(t) || /^(?:que (?!\w+[ae]n?\b)|que (?:relleno|es|pasa|diferencia|hace|hay|costura|soportes?|patron)\b|cual|cuant|como|cuando|donde|por que|para que|es |son |hay |sirve|explica|dime|merece|conviene)/.test(t)) return null;
  if (chosen && !/\d/.test(t) && !/\b(?:quit|textura|pint|cort|agujero|cubo de|escrib|grab|borr|copia|duplic)/.test(t)) return [{ tool: 'slicer_settings_set', args: { values: { ...chosen, ...(chosen.supportStyle ? { support: 'everywhere' } : {}) } } }];
  if (/\b(?:cort|part|divid|separ)[a-z]*\b.*\b(?:por la mitad|en 2\b)/.test(t) && !/\b(?:cama|gira|pint|mueve|\d+ ?(?:mm|cm))/.test(t)) {
    const n = /(\d+|un|unos|unas) (?:conector|pasador|enganche|anclaje|encaje|pestana)/.exec(t);
    return [{ tool: 'slicer_cut', args: { ...(/vertical|de arriba (?:a )?abajo/.test(t) ? { axis: 'x' } : {}), ...(n ? { connectors: +n[1] || (n[1] === 'un' ? 1 : 2) } : /conector|pasador|enganche|anclaje|encaje/.test(t) ? { connectors: 2 } : {}) } }];
  }
  const skin = /\btextura\b/.test(t) && !/\b(?:cama|imagen|foto|quita|solo|pint)/.test(t) && Object.keys(TEXTURES).filter(k => new RegExp(`\\b${k}\\b`).test(t));
  if (skin?.length && new Set(skin.map(k => TEXTURES[k])).size === 1 && !/\d/.test(t)) return [{ tool: 'slicer_texture', args: { pattern: TEXTURES[skin[0]] } }];
  if (/\b(?:cort|gir|muev|grab|escrib|textura|anad|copia|pint|cubo|cilindro|esfera|cono|soporte|pausa|pare\b|iman|duplic|alto|(?<!borde )ancho de|fondo|escal|solo en)/.test(t)) return null;
  const nums = [...t.matchAll(/\d+(?:[.,]\d+)?/g)];
  if (nums.length !== 1) return null;
  let rest = t; const keys = new Set();
  for (const k of Object.keys(NAMES).sort((a, b) => b.length - a.length)) if (new RegExp(`\\b${k}\\b`).test(rest)) { keys.add(NAMES[k]); rest = rest.replace(new RegExp(`\\b${k}\\b`, 'g'), ' '); }
  // «Que agarre a la cama con un borde de 8»: la cama solo es el sitio.
  if (keys.size > 1 && /\b(?:a|en|de) la (?:cama|placa)\b/.test(t)) keys.delete('bedTemp');
  if (keys.size !== 1) return null;
  // «Un hueco de 5 mm» es un agujero, no relleno.
  if (keys.has('infillDensity') && (/\d ?(?:mm|cm|mili|centi)/.test(t) || /\bun hueco\b|\bhuecos\b/.test(t))) return null;
  const key = [...keys][0], v = num(nums[0][0]) * (/^\s*cm/.test(t.slice(nums[0].index + nums[0][0].length)) ? 10 : 1), [lo, hi] = RANGE[key] ?? [1, 0];
  // «Cinco más» suma; sin saber el valor de partida, mejor que lo aclare.
  return v < lo || v > hi || /\d+ (?:grados |% |mm |paredes |capas )?(?:mas|menos)\b/.test(t) ? null : [{ tool: 'slicer_settings_set', args: { values: { [key]: v, ...(chosen && key === 'infillDensity' ? chosen : {}) } } }];
}

/** Respuesta en palabras a partir de lo que han devuelto las herramientas. */
export function tell(results) {
  const time = m => m >= 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m} min`, es = v => String(v).replace('.', ',');
  const size = o => o.sizeMm ? ` (${o.sizeMm.map(v => es(Math.round(v * 10) / 10)).join(' × ')} mm)` : '';
  return results.map(({ tool, out }) => {
    if (typeof out === 'string') return tool === 'slicer_settings_set' ? out.replace(/^Cambiado\. /, '') + '.' : /[.!]$/.test(out) ? out : `${out}.`;
    if (tool === 'slicer_slice') return out.map(c => `${out.length > 1 ? `Cama ${c.plate}: tarda` : 'Tarda'} unos ${time(c.timeMin)} y gasta ${es(c.grams)} g de filamento en ${c.layers} capas.${c.warnings.length ? ` Avisos: ${c.warnings.join(' ')}` : ''}`).join(' ');
    if (tool === 'slicer_status') return `${out.objects.length ? `Tienes ${out.objects.length === 1 ? '1 objeto' : `${out.objects.length} objetos`}: ${out.objects.slice(0, 8).map(o => `«${o.name}»${size(o)}${out.plates.length > 1 ? ` en la cama ${o.plate}` : ''}`).join(', ')}${out.objects.length > 8 ? '…' : ''}` : 'No hay ningún modelo abierto'}. ${out.plates.length === 1 ? '1 cama' : `${out.plates.length} camas`}, ${out.printer}, ${out.filament}.`;
    if (tool === 'slicer_memory') return out.notes.length + out.habits.length ? [...out.notes, ...out.habits].map(x => `• ${x.text}`).join('\n') : 'Todavía no recuerdo nada tuyo. Dime «recuerda que…» y lo guardo.';
    if (tool === 'slicer_view') return 'Ahí la tienes.';
    if (tool === 'slicer_plate') return `${out.done}.`;
    if (tool === 'slicer_process') return 'Proceso terminado.';
    return `${out.done ?? 'Hecho'}${out.objects?.length && out.objects.length < 4 ? `: ${out.objects.map(o => `«${o.name}»${size(o)}`).join(', ')}` : ''}.${Array.isArray(out.warnings) && out.warnings.length ? ` Avisos: ${out.warnings.join(' ')}` : ''}`;
  }).join('\n');
}
