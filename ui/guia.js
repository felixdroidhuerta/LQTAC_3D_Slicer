// Guía para quien no conoce el programa: revisa lo abierto, lo explica con palabras corrientes y propone qué hacer.
// Todo sale de datos reales y sin modelo de lenguaje. Cada propuesta lleva las llamadas exactas que haría.
const call = (tool, args = {}) => ({ tool: `slicer_${tool}`, args });
const es = (v, d = 1) => String(+(+v).toFixed(d)).replace('.', ',');
const solids = o => o.parts.filter(p => p.kind === 'solid');
export const faults = o => solids(o).reduce((s, p) => s + p.report.openEdges + p.report.nonManifoldEdges + p.report.flippedEdges, 0);
const size = o => o.bounds ? o.bounds.max.map((v, i) => v - o.bounds.min[i]) : [0, 0, 0];
const text = o => size(o).map(v => es(v)).join(' × ');
const colored = o => o.analysis.filaments.length > 1;
const ref = o => String(o.id);
const time = m => m >= 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m} min`;

/** Cuánto se puede agrandar sin salirse de la impresora. */
export function room(o, s) { const [x, y, z] = size(o), p = s.printer; return Math.min(Math.max((p.bedX - 4) / x, 0), (p.bedY - 4) / y, p.maxZ / z); }

export const FIX = o => ({ label: 'Arreglarlo', plan: [call('object', { action: 'repair', objects: ref(o) })] });
const WHERE = { label: 'Ver dónde están', go: 'defects' };
const SLICE = { label: 'Preparar la impresión', plan: [call('slice')] };
const NEXT = { label: '¿Qué hago ahora?', say: '¿Qué hago ahora?' };

/** Qué hay que mirar antes de imprimir, de más a menos importante. */
export function review(ctx) {
  const out = [], s = ctx.settings, p = s.printer;
  for (const o of ctx.project.objects) {
    const n = faults(o), [x, y, z] = size(o), fit = room(o, s);
    if (n) out.push({ kind: 'mesh', id: o.id, title: 'La superficie tiene defectos', text: `«${o.name}» tiene ${n === 1 ? '1 punto' : `${n} puntos`} donde su superficie está rota o mal unida. Es habitual en modelos descargados o hechos con IA. A veces se imprime bien igualmente, pero pueden salir huecos o capas raras: conviene arreglarlo.`, chips: [FIX(o), WHERE, { label: '¿Qué significa?', say: '¿Qué es una malla abierta?' }] });
    if (fit < 0.999) {
      const down = Math.floor(fit * 0.98 * 1000) / 1000;
      out.push({ kind: 'big', id: o.id, title: 'No cabe en la impresora', text: `«${o.name}» mide ${text(o)} mm y tu impresora admite ${es(p.bedX)} × ${es(p.bedY)} × ${es(p.maxZ)} mm.`, chips: [{ label: `Ajustarla a la cama (${es(z * down / 10)} cm de alto)`, plan: [call('transform', { objects: ref(o), fit: true })] }, { label: 'Cortarla en dos', plan: [call('cut', { object: ref(o), axis: 'xyz'[[x / p.bedX, y / p.bedY, z / p.maxZ].reduce((b, v, i, l) => v > l[b] ? i : b, 0)], connectors: 2 })] }, { label: 'Elegir otra impresora', go: 'profiles' }] });
    } else if (Math.max(x, y, z) < 4) out.push({ kind: 'tiny', id: o.id, title: 'Es diminuta', text: `«${o.name}» mide ${text(o)} mm. Quizá el archivo venía en otras unidades.`, chips: [{ label: 'Estaba en centímetros', plan: [call('transform', { objects: ref(o), scale: 10 })] }, { label: 'Estaba en pulgadas', plan: [call('transform', { objects: ref(o), scale: 25.4 })] }] });
    if (colored(o) && !p.multiMaterial) out.push({ kind: 'colors', id: o.id, title: 'Tiene varios colores', text: `«${o.name}» lleva ${o.analysis.filaments.length} colores y tu impresora está puesta con un solo filamento: tal como está, saldría de un color.`, chips: colors(o) });
  }
  // Si no cabe, lo demás da igual hasta que se arregle.
  return out.sort((a, b) => (b.kind === 'big') - (a.kind === 'big'));
}
/** Maneras de imprimir una pieza de varios colores. */
export function colors(o) {
  return [{ label: 'Mi impresora cambia de color', plan: [call('filaments', { action: 'multi', on: true })] }, { label: 'Piezas separadas para pegar', plan: [call('split_colors', { object: ref(o) })] }, { label: 'De un solo color', say: 'Imprimirla de un solo color' }];
}

/** Siguiente paso, según lo que hay abierto. */
export function next(ctx) {
  const l = ctx.project.objects, s = ctx.settings, cut = ctx.slices[ctx.project.active];
  if (ctx.project.pending) return { text: `Tienes una vista previa sin confirmar: «${ctx.project.pending}». Si te gusta, aplícala. Si no, cancélala y no cambia nada.`, chips: [{ label: 'Aplicarla', plan: [call('history', { action: 'apply' })] }, { label: 'Cancelarla', plan: [call('history', { action: 'cancel' })] }] };
  if (!l.length) return { text: 'Para imprimir algo hacen falta cuatro pasos:\n1. Abrir un modelo (un archivo STL, 3MF, STEP u OBJ).\n2. Elegir tu impresora y el filamento que tienes puesto.\n3. Preparar la impresión: calculo cada capa, el tiempo y el material.\n4. Guardar el resultado en la tarjeta SD o enviarlo a la impresora.\n\nEmpieza por el primero:', chips: [{ label: 'Abrir un modelo', go: 'open' }, { label: 'Probar con un cubo', plan: [call('add_shape', { shape: 'cube', width: 20, depth: 20, height: 20 })] }] };
  // Solo importa la cama en uso.
  const here = l.filter(o => o.plate === ctx.project.active);
  const bad = review({ ...ctx, settings: s, slices: ctx.slices, project: { ...ctx.project, objects: here } }).filter(r => r.kind !== 'colors' || !cut);
  if (bad.length && bad[0].kind !== 'colors') return { text: `Primero, una cosa. ${bad[0].text}`, chips: bad[0].chips };
  if (cut) return { text: `Ya está preparada: tardará unos ${time(Math.round(cut.stats.timeS / 60))} y gastará ${es(cut.stats.filamentG)} g de ${s.filament.material}.${cut.warnings.length ? `\nAntes mira esto: ${cut.warnings.join(' ')}` : ''}\n\nAhora guarda el archivo en la tarjeta SD o el USB de tu impresora. Si está en tu red, también puedo prepararla en Conexión para enviarlo desde aquí.`, chips: [{ label: 'Guardar el archivo', go: 'export' }, cut.warnings.some(w => /en el aire/.test(w)) && s.process.support === 'none' && { label: 'Poner soportes', plan: SUPPORT(ctx) }, { label: 'Conectar la impresora', go: 'link' }].filter(Boolean) };
  return { text: `Ya tienes la pieza en la cama. Comprueba que esto es lo que usas: impresora «${s.printer.name}» y filamento «${s.filament.name}». Si es correcto, preparo la impresión.${bad.length ? `\n\nOjo: ${bad[0].text}` : ''}`, chips: [SLICE, { label: 'Cambiar impresora o filamento', go: 'profiles' }, ...(bad.length ? bad[0].chips.slice(0, 2) : [])] };
}
const SUPPORT = ctx => [call('settings_set', { values: { support: 'everywhere', supportStyle: ctx.project.objects.some(o => solids(o).some(p => p.report.triangles > 20000)) ? 'tree' : 'normal' } }), call('slice')];

/** Sugerencias para empezar, según lo que hay abierto. */
export function ideas(ctx) {
  const l = ctx.project.objects;
  if (!l.length || ctx.project.pending) return next(ctx).chips.concat({ label: '¿Qué sabes hacer?', say: '¿Qué puedes hacer?' });
  const bad = l.find(faults), many = l.find(colored), big = review(ctx).find(r => r.kind === 'big');
  return [...(big ? big.chips.slice(0, 1) : []), bad && { label: '¿Qué le pasa a mi pieza?', say: '¿Qué le pasa a mi pieza?' }, bad && FIX(bad), many && { label: 'Tiene varios colores: ¿cómo la imprimo?', say: 'Tiene varios colores, ¿cómo la imprimo?' }, NEXT, !bad && SLICE, { label: 'Quiero que sea más resistente', say: 'Quiero que sea más resistente' }].filter(Boolean).slice(0, 4);
}

// ───────────── Lo que suele decir quien empieza ─────────────
const has = (...w) => t => w.some(r => r.test(t));
const COLORS = { negr: '#1E1E20', blanc: '#F2F2EE', roj: '#D93A34', azul: '#2F6FE0', verde: '#36A852', amarill: '#F5C926', naranja: '#F28A1E', gris: '#8E9196', plata: '#B9BDC3', platead: '#B9BDC3', dorad: '#C9A03C', oro: '#C9A03C', marron: '#7A4E2D', rosa: '#EE7FB2', morad: '#7E4BC4', violeta: '#7E4BC4', cian: '#23C4D9', turquesa: '#23C4B0', beige: '#D8C3A0', bronce: '#9C6B30', cobre: '#B86B3A' };
const word = /\b(negr[oa]s?|blanc[oa]s?|roj[oa]s?|azul(?:es)?|verdes?|amarill[oa]s?|naranjas?|gris(?:es)?|plata|platead[oa]s?|dorad[oa]s?|oro|marron(?:es)?|rosas?|morad[oa]s?|violetas?|cian|turquesas?|beige|bronce|cobre)\b/;
const lab = h => { const c = [1, 3, 5].map(i => { const v = parseInt(h.slice(i, i + 2), 16) / 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }), f = v => v > 0.008856 ? Math.cbrt(v) : 7.787 * v + 16 / 116, [x, y, z] = [f((c[0] * 0.4124 + c[1] * 0.3576 + c[2] * 0.1805) / 0.9505), f(c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722), f((c[0] * 0.0193 + c[1] * 0.1192 + c[2] * 0.9505) / 1.089)]; return [116 * y - 16, 500 * (x - y), 200 * (y - z)]; };
/** Filamento del color dicho: uno parecido que ya haya o uno nuevo. Apunta los nuevos en `palette`. */
function filament(name, palette, plan) {
  const hex = Object.entries(COLORS).find(([k]) => name.startsWith(k))[1], want = lab(hex);
  const near = palette.map((c, i) => [Math.hypot(...lab(c).map((v, k) => v - want[k])), i + 1]).sort((a, b) => a[0] - b[0])[0];
  if (near && near[0] < 25.5) return near[1];
  palette.push(hex);
  plan.push(call('filaments', { action: 'add', number: palette.length, color: hex }));
  return palette.length;
}
/** Filamento que corresponde al color dicho en una frase, y lo que hay que añadir antes. Null si no nombra ninguno. */
export function colorOf(text, current) { const c = word.exec(text)?.[1], plan = []; return c ? { value: filament(c, [...current], plan), plan } : null; }
/** Franja de altura dicha con palabras, en mm. */
function band(b) {
  const N = '(\\d+(?:[.,]\\d+)?)\\s*(mm|milimetros?|cm|centimetros?)?', v = (n, u, d) => +n.replace(',', '.') * ((u ?? d ?? 'mm')[0] === 'c' ? 10 : 1);
  let m = new RegExp(`\\b(?:de|desde|entre)(?: los)? ${N} (?:a|hasta|y)(?: los)? ${N}`).exec(b);
  if (m) return { from_z: v(m[1], m[2], m[4]), to_z: v(m[3], m[4]) };
  if (m = new RegExp(`(?:a partir de|desde|por encima de|mas arriba de)(?: los)? ${N}`).exec(b)) return { from_z: v(m[1], m[2]) };
  if (m = new RegExp(`(?:hasta|por debajo de|(?:los )?primeros)(?: los)? ${N}`).exec(b)) return { from_z: 0, to_z: v(m[1], m[2]) };
  return null;
}
const WHOLE = /\b(?:todo|toda|entero|entera|completo|completa)\b|^(?:pinta|pintala|pintalo|colorea|ponla|ponlo|pon)(?: (?:la|el) (?:pieza|figura|modelo|objeto|cuerpo|traje))? (?:en|de|del)(?: color)? \S+$/;
const RELIEF = /\brelieves?\b|lineas? (?:que )?(?:sobresal\w+|elevad\w+|levantad\w+|marcad\w+)|(?:lineas|bordes|detalles|ribetes|adornos) (?:del|de la|de el) (?:traje|armadura|figura|casco|pieza|modelo)|\bsurcos?\b|\branuras?\b/;
const PARTS = /(?:separa\w*|divide\w*|saca\w*|copia|piezas).*\bcolor(?:es)?\b|\bcolor(?:es)?\b.*(?:separad\w+|anclaj\w+|pegar\w*)|(?:pintad\w+|pintura).*(?:piezas|separad\w+)/;
/** Órdenes sobre colores, quizá varias seguidas. Devuelve null si algún trozo no se entiende. */
export function paintPlan(t, ctx) {
  const bits = t.replace(/^(?:primero|lo primero|antes)[, ]+/, '').split(/\s*[.;]\s+|,?\s+(?:y\s+)?(?:por ultimo|al final|finalmente|luego|despues|a continuacion|ahora)[, ]+|,\s+(?:y\s+)?(?=(?:pinta|haz|separa|divide|colorea|saca|que ))/).map(x => x.replace(/^(?:y |que |por ultimo |primero |ahora |luego |despues |despues de eso )+/, '').trim()).filter(Boolean);
  const palette = [...ctx.project.palette], plan = [];
  if (!ctx.project.objects.length) return null;
  for (const b of bits) {
    const c = word.exec(b)?.[1], verb = /^(?:me )?(?:quiero )?(?:pinta|pintar|pinte|pintes|pintame|colorea|pon|haz|quiero|deja)/.test(b);
    const zone = c && verb && band(b);
    if (zone) plan.push(call('paint', { channel: 'color', zone: 'height', value: filament(c, palette, plan), ...zone }));
    else if (c && verb && RELIEF.test(b)) plan.push(call('paint', { channel: 'color', zone: 'relief', value: filament(c, palette, plan), ...(/surco|ranura|hundid/.test(b) ? { sunken: true } : {}) }));
    else if (c && verb && WHOLE.test(b) && !/anade|cubo|cilindro|esfera|cama/.test(b)) plan.push(call('paint', { channel: 'color', zone: 'all', value: filament(c, palette, plan) }));
    else if (PARTS.test(b) && /^(?:haz|hazme|crea|saca|separa|divide|quiero|convierte|pasa|genera|dame|me )/.test(b)) plan.push(call('split_colors', /sin (?:conservar|guardar) el original|no (?:guardes|conserves)/.test(b) ? { keep_original: false } : {}));
    else return null;
  }
  return plan.length ? plan : null;
}

const TOPICS = [
  // Una medida sin decir de qué: se pregunta con botones en vez de adivinar.
  [has(/^(?:haz|pon|deja|escala|agranda|reduce|quiero|que|ajusta|cambia)\w*(?: que)?(?: .*?)? (?:a |de |en |con |mida |hasta )*\d+(?:[.,]\d+)?\s*(?:mm|milimetros?|cm|centimetros?)$/), (ctx, t) => {
    if (/capa|pared|borde|boquilla|hilo|linea|cubo|cilindro|esfera|cono|disco|toro|holgura|relleno|corte|profundidad|altura/.test(t)) return null;
    const l = ctx.project.objects, named = l.filter(o => t.includes(o.name.toLowerCase())), o = named.length === 1 ? named[0] : l.find(o => ctx.selection.includes(o.id)) ?? l[0], m = /(\d+(?:[.,]\d+)?)\s*(mm|mil|cm|cen)/.exec(t);
    if (!o) return null;
    const v = +m[1].replace(',', '.') * (m[2][0] === 'c' ? 10 : 1);
    return { text: `¿Esos ${es(v / 10)} cm son de alto, de ancho o de fondo? El resto cambia en proporción. Ahora «${o.name}» mide ${text(o)} mm (ancho × fondo × alto).`, chips: [['alto', 'height'], ['ancho', 'width'], ['fondo', 'depth']].map(([w, k]) => ({ label: `De ${w}`, plan: [call('transform', { objects: ref(o), [k]: v })] })) };
  }],
  [has(/(?:lo )?mas grande (?:que (?:se pueda|quepa|admita)|posible)|al maximo tamano|tamano maximo/), ctx => {
    const o = ctx.project.objects.find(o => ctx.selection.includes(o.id)) ?? ctx.project.objects[0];
    return o ? { plan: [call('transform', { objects: ref(o), scale: Math.floor(room(o, ctx.settings) * 980) / 1000, center: true })] } : next(ctx);
  }],
  // Arreglar
  [has(/^(?:pues |vale |si |venga )*(?:arregla|repara|corrige|soluciona)(?:lo|la|los|las|me|melo|mela)?(?: (?:los |las |el |la |esos |esas |ese |esto|mi |todos los |todo)?(?:errores?|problemas?|fallos?|defectos?|malla|pieza|figura|modelo|agujeros?|huecos?)?)?(?: (?:de|del|que tiene) .*)?$/), ctx => {
    const bad = ctx.project.objects.filter(faults);
    return bad.length ? { plan: [call('object', { action: 'repair', objects: bad.map(ref).join(',') })] } : { text: 'No veo nada que arreglar: la superficie está completa. Puedes preparar la impresión.', chips: [SLICE, NEXT] };
  }],
  [has(/\bdonde (?:estan|esta|tiene|hay)\b.*(?:error|defecto|problema|fallo|agujero|rot)/, /ensena\w* (?:los |donde )(?:errores|defectos|estan)/), () => ({ go: 'defects' })],
  // Colores
  [has(/(?:dos|2|varios|tres|3|muchos) colores/, /\bcolores\b.*\b(?:solo (?:uno|un)|un solo|imprim)/, /solo (?:tiene|admite|usa|tengo) un (?:color|filamento)/), ctx => {
    const o = ctx.project.objects.find(colored);
    if (!o) return { text: 'Lo que tienes abierto es de un solo color. Puedo pintar la pieza entera, una altura, una cara o las líneas en relieve con otro color.', chips: [{ label: 'Pintar el relieve en dorado', say: 'Pinta las líneas de relieve en dorado' }, NEXT] };
    return { text: `«${o.name}» lleva ${o.analysis.filaments.length} colores. Hay tres maneras de imprimirla:\n• Si tu impresora cambia de filamento sola (AMS, CFS o similar), sale ya con sus colores.\n• Si solo usa un filamento, puedo convertir cada zona de color en una pieza que se imprime aparte y se pega en su hueco. Las líneas muy finas no se pueden sacar.\n• O la imprimes de un color y pintas el resto a mano.`, chips: colors(o) };
  }],
  [has(/^(?:imprim\w+ )?(?:de|en) un solo color$/), ctx => ({ text: 'Perfecto: no hay que cambiar nada. El color del dibujo solo se ve en pantalla y saldrá del filamento que tengas puesto.', chips: [SLICE, NEXT].slice(0, ctx.project.objects.length ? 2 : 0) })],
  // Revisar
  [has(/(?:que|cual|cuales|algun|tiene|hay|ves).*(?:error|errores|problemas?|fallos?|defectos?)\b/, /que (?:le|me) (?:pasa|ocurre)/, /(?:se puede|puedo|se podra|podria) imprimir/, /(?:esta|va|quedo|quedara|saldra) (?:todo )?bien\b/, /(?:esta|va|hay algo|algo) (?:roto|rota|mal)\b/, /por que (?:sale|esta|pone|se ve) (?:en |de )?(?:color )?(?:naranja|rojo|amarillo)/, /^(?:revisa|comprueba|mira)(?:lo|la|me)?(?: (?:la|el|mi|esta|este) (?:pieza|modelo|figura|objeto))?(?: por si .*)?$/, /es (?:grave|importante)\b/, /lista para imprimir/), ctx => {
    if (!ctx.project.objects.length) return next(ctx);
    const l = review(ctx);
    if (!l.length) return { text: 'Está bien: la superficie está completa y cabe en tu impresora. Al preparar la impresión compruebo además si alguna zona queda en el aire.', chips: [SLICE, NEXT] };
    return { text: l.slice(0, 3).map(r => r.text).join('\n\n'), chips: l[0].chips.concat(l[1]?.chips.slice(0, 2) ?? []).slice(0, 4) };
  }],
  // Cabe, tamaño
  [has(/\bcabe\b|\bcabra\b|(?:demasiado|muy) (?:grande|alt[ao])\b|se sale de la cama/), ctx => {
    if (!ctx.project.objects.length) return next(ctx);
    const bad = review(ctx).filter(r => r.kind === 'big');
    if (bad.length) return { text: bad[0].text, chips: bad[0].chips };
    const o = ctx.project.objects.find(o => ctx.selection.includes(o.id)) ?? ctx.project.objects[0], p = ctx.settings.printer;
    return { text: `Sí, cabe. «${o.name}» mide ${text(o)} mm y tu impresora, ${p.name}, admite ${es(p.bedX)} × ${es(p.bedY)} × ${es(p.maxZ)} mm.`, chips: [SLICE, NEXT] };
  }],
  [has(/^(?:quiero que (?:sea|quede)|haz(?:lo|la|me(?:lo|la)?)?|ponl[oa]|que sea|la quiero|lo quiero|quiero (?:hacerla|hacerlo|la|lo)?)\s*(?:un poco |algo |mucho )?mas (?:grande|gordo)$/, /^(?:agrand|ampli|aument)\w*(?: (?:la|el|mi) (?:pieza|figura|modelo|tamano))?$/), ctx => resize(ctx, 1)],
  [has(/^(?:quiero que (?:sea|quede)|haz(?:lo|la|me(?:lo|la)?)?|ponl[oa]|que sea|la quiero|lo quiero)\s*(?:un poco |algo |mucho )?mas pequen[oa]$/, /^(?:reduc|encog|achic)\w*(?: (?:la|el|mi) (?:pieza|figura|modelo|tamano))?$/), ctx => resize(ctx, -1)],
  [has(/cuant[oa]s? (?:mide|triangulos|volumen|es de (?:grande|alt[oa]|anch[oa]))|(?:que|cuales son sus|dime las) (?:medidas?|tamano|dimensiones)|como de (?:grande|alt[oa])/), ctx => {
    const o = ctx.project.objects.find(o => ctx.selection.includes(o.id)) ?? ctx.project.objects[0];
    return o ? { text: `«${o.name}» mide ${text(o)} mm (ancho × fondo × alto) y tiene ${solids(o).reduce((s, p) => s + p.report.triangles, 0).toLocaleString('es')} triángulos.`, chips: [NEXT] } : next(ctx);
  }],
  // Laminado
  [has(/(?:necesit|hac\w+ falta|lleva|hay que poner).*soportes?|soportes?.*(?:necesari|hacen falta)/), ctx => ctx.project.objects.length ? { plan: [call('slice')], then: 'support' } : next(ctx)],
  [has(/^(?:cuanto (?:tiempo |filamento |material |plastico )?(?:va a |me va a |se va a )?(?:tardar|tarda|tardara|durar|gastar|gasta|gastara|costar|cuesta|pesar|pesa|necesita)|cuanto (?:tiempo|filamento|material|plastico))(?: .*)?$/), ctx => ctx.project.objects.length ? { plan: [call('slice')] } : next(ctx)],
  // Objetivos
  [has(/(?:mas|muy|bien) (?:resistente|fuerte|dur[oa]|robust[oa])|que (?:no se rompa|aguante)|se (?:rompe|parte|ha roto|rompera)\b/), ctx => {
    const s = ctx.settings.process, w = Math.max(4, s.wallLoops + 1), d = Math.max(25, Math.min(50, s.infillDensity + 10));
    return { text: `Lo que más resistencia da son las paredes, que ahora son ${s.wallLoops}. Después, el relleno, que está al ${es(s.infillDensity)} %. Para una pieza que trabaje te propongo ${w} paredes y un ${es(d)} % de relleno. Tardará más y gastará algo más. También importa el material: el PETG aguanta mejor los golpes que el PLA.`, chips: [{ label: `Poner ${w} paredes y ${es(d)} %`, plan: [call('settings_set', { values: { wallLoops: w, infillDensity: d } })] }, { label: 'Solo más paredes', plan: [call('settings_set', { values: { wallLoops: w } })] }] };
  }],
  [has(/(?:mas|muy|mejor) (?:bonit[oa]|fin[oa]|lis[oa]|suave|detallad[oa]|calidad|acabado|detalle)|(?:mejor|mas|maxima|buena) (?:calidad|acabado|detalle|definicion)|no se (?:noten|vean) (?:tanto )?las (?:capas|lineas|rayas)|se (?:ven|notan) (?:mucho )?las (?:capas|lineas|rayas)/), ctx => {
    const n = ctx.settings.printer.nozzleDiameter, now = ctx.settings.process.layerHeight, v = +(n * 0.3).toFixed(2);
    return { text: `La pieza sale en capas de ${es(now, 2)} mm. Cuanto más finas, menos se notan, pero tarda más.${v < now ? ` Con ${es(v, 2)} mm tardaría unas ${es(now / v)} veces lo de ahora.` : ' Ya son finas.'} También puedo colocar la costura, la marca donde empieza cada vuelta, siempre en línea para que se note menos.`, chips: [v < now && { label: `Capas de ${es(v, 2)} mm`, plan: [call('settings_set', { values: { layerHeight: v } })] }, { label: 'Alinear la costura', plan: [call('settings_set', { values: { seam: 'aligned' } })] }, { label: 'Capas finas solo en las curvas', plan: [call('layers', { action: 'adapt', coarse: 40 })] }].filter(Boolean) };
  }],
  [has(/mas (?:rapid[oa]|deprisa)|tarda (?:mucho|demasiado)|menos tiempo/), ctx => {
    const n = ctx.settings.printer.nozzleDiameter, v = +(n * 0.65).toFixed(2), s = ctx.settings.process;
    return { text: `Lo que más tiempo ahorra es hacer las capas más gruesas: ahora son de ${es(s.layerHeight, 2)} mm. Se notarán un poco más. Bajar el relleno, que está al ${es(s.infillDensity)} %, también ayuda si la pieza es de adorno.`, chips: [v > s.layerHeight && { label: `Capas de ${es(v, 2)} mm`, plan: [call('settings_set', { values: { layerHeight: v } })] }, s.infillDensity > 10 && { label: 'Relleno al 10 %', plan: [call('settings_set', { values: { infillDensity: 10 } })] }].filter(Boolean) };
  }],
  [has(/se va a (?:caer|despegar|mover)|se (?:despega|cae|levanta|suelta)\b|no se (?:pega|agarra)|(?:que no se (?:caiga|despegue))/), () => ({ text: 'Las piezas altas o con poca base pueden despegarse. Un borde es una lámina fina alrededor de la primera capa que la sujeta y luego se quita con los dedos. Comprueba también que la placa esté limpia.', chips: [{ label: 'Poner un borde de 5 mm', plan: [call('settings_set', { values: { brimWidth: 5 } })] }, { label: 'Girarla para que apoye mejor', plan: [call('object', { action: 'orient', objects: 'todos' })] }] })],
  // Material e impresora
  [has(/(?:que|cual) (?:filamento|material|plastico)|(?:filamento|material) (?:me |)(?:recomiendas|uso|pongo|elijo)/), ctx => ({ text: `Ahora tienes «${ctx.settings.filament.name}». Lo importante es elegir aquí el mismo que hay en la impresora: lo pone en la etiqueta de la bobina.\n• PLA: el más fácil. Adornos, figuras y prototipos.\n• PETG: aguanta mejor golpes, agua y calor. Piezas de uso.\n• TPU: flexible, como la goma. Va más despacio.`, chips: ['PLA', 'PETG', 'TPU'].map(m => ({ label: `Tengo ${m}`, plan: [call('profile', { action: 'use', kind: 'filament', name: m })] })) })],
  [has(/no se (?:que|cual) (?:es mi )?impresora|que impresora (?:tengo|es|uso|elijo)|(?:cambiar|elegir|poner|configurar) (?:mi |la |de )?impresora/), ctx => ({ text: `Ahora está elegida «${ctx.settings.printer.name}». La marca y el modelo de la tuya suelen estar en el frontal, en una etiqueta detrás o en el menú «Acerca de» de su pantalla. En Impresora y perfiles puedes elegirla; si está encendida y en tu red, en Conexión la busco yo.`, chips: [{ label: 'Elegir impresora', go: 'profiles' }, { label: 'Buscarla en mi red', go: 'link' }] })],
  [has(/\b(?:sd|usb|pendrive|tarjeta|memoria usb)\b/, /como (?:lo|la) (?:guardo|mando|envio|paso|llevo)\b.*(?:impresora)?/, /(?:guardar|exportar|sacar) (?:el )?(?:gcode|g-code|archivo)/), ctx => !ctx.project.objects.length ? next(ctx) : ({ text: `${ctx.slices[ctx.project.active] ? 'La impresión ya está preparada.' : 'Primero preparo la impresión.'} Después elige la tarjeta SD o el USB como destino. El archivo termina en .gcode: ponlo en la impresora y elígelo en su pantalla.`, chips: [{ label: 'Guardar el archivo', go: 'export' }, { label: 'Enviarlo por la red', go: 'link' }] })],
  // Volver atrás
  [has(/no me (?:gusta|convence)|(?:vuelve|volver|ir) (?:para )?atras|dejal[oa] como estaba|como estaba antes|me he equivocado|deshaz(?:lo)? (?:todo |eso|esto|lo)/), ctx => ctx.project.pending ? { plan: [call('history', { action: 'cancel' })] } : ctx.project.undo ? { plan: [call('history', { action: 'undo' })] } : { text: 'No hay ningún cambio que deshacer.', chips: [NEXT] }],
  // Guía
  [has(/^(?:ayuda|ayudame|help|socorro)$/, /que (?:puedes|sabes|se puede|puedo) hacer|(?:para que sirves|en que (?:me )?(?:puedes )?ayuda)/), ctx => ({ text: 'Puedo hacer casi todo lo del programa por ti. Dímelo como te salga:\n• Preparar: «¿se puede imprimir?», «arréglalo», «¿cabe en mi impresora?».\n• Cambiar: «hazla de 15 cm de alto», «córtala por la mitad», «graba el texto Ana arriba».\n• Colores: «pinta las líneas de relieve en dorado», «sepárala por colores para pegarla».\n• Imprimir: «quiero que sea más resistente», «¿cuánto va a tardar?».\nSi algo no te gusta, di «deshazlo».', chips: ideas(ctx) })],
  [has(/que (?:hago|tengo que hacer|debo hacer|toca|sigue|viene|paso)\b/, /(?:por donde|como) (?:se )?(?:empiezo|empieza|empezar|comienzo)/, /^y ahora(?: que)?$/, /como (?:se )?(?:imprimo|imprime|imprimir|funciona|uso|usa|va)\b/, /(?:siguiente|primer|proximo) paso/, /soy (?:nuev[oa]|novat[oa]|principiante)|no se (?:como|nada|que hacer|por donde|usar)|nunca he/, /^(?:quiero|puedes) imprimir(?:lo|la)?(?: .*)?$/), next],
];
function resize(ctx, way) {
  const o = ctx.project.objects.find(o => ctx.selection.includes(o.id)) ?? ctx.project.objects[0];
  if (!o) return next(ctx);
  const max = Math.floor(room(o, ctx.settings) * 100) / 100, z = size(o)[2], opt = (way > 0 ? [1.25, 1.5, 2].filter(k => k < max) : [0.75, 0.5]);
  const chip = k => ({ label: `${es(z * k / 10)} cm de alto (${es(k * 100, 0)} %)`, plan: [call('transform', { objects: ref(o), scale: k })] });
  return { text: `«${o.name}» mide ahora ${text(o)} mm: ${es(z / 10)} cm de alto. ${way > 0 ? max > 1.02 ? `En tu impresora puede llegar a ${es(z * max / 10)} cm.` : 'Ya es lo más grande que admite tu impresora.' : 'Al reducirla, los detalles finos pueden perderse.'} Elige una opción o dime la medida, por ejemplo «que mida 12 cm de alto».`, chips: [...opt.map(chip), way > 0 && max > 1.02 && { label: 'Lo más grande que quepa', plan: [call('transform', { objects: ref(o), scale: max })] }].filter(Boolean).slice(0, 4) };
}

/** Respuesta a una frase corriente: { text, chips } o { plan } o { go }. Null si no se reconoce. */
export function guide(original, flat, ctx) {
  const t = flat(original).replace(/[¿?¡!]/g, ' ').replace(/\s+/g, ' ').replace(/[.\s]+$/, '').trim().replace(/^(?:hola|oye|vale|venga|ok|perdona)[, ]+/, '').replace(/^slicy[,: ]+/, '').replace(/^(?:por favor|puedes|podrias)[, ]+(?=\S+ )/, m => /^puedes/.test(m) && /^puedes (?:hacer|imprimir)/.test(flat(original)) ? m : '').replace(/[, ]+por favor$/, '');
  if (!t || t.length > 400) return null;
  const paint = paintPlan(t, ctx);
  if (paint) return { plan: paint };
  if (t.length > 110) return null;
  // Una orden sobre otra cosa no es una pregunta, aunque lleve palabras de estas.
  if (/\btextura\b/.test(t) || /^(?:no (?!se\b|me\b|noto|quiero que se)|pinta|anade|crea|cambia|corta|mueve|gira|borra|duplica|graba|coloca|une|quita)/.test(t) && !/^cambiar? (?:de |mi |la )?impresora/.test(t)) return null;
  for (const [test, make] of TOPICS) if (test(t)) { const r = make(ctx, t); if (r) return r; }
  return null;
}

/** Problemas que tendría un paso antes de darlo. `ask` hace una llamada de solo lectura. */
export async function foresee({ tool, args }, ctx, ask) {
  const list = () => ctx.project.objects;
  const pick = r => r == null ? (ctx.selection.length ? list().filter(o => ctx.selection.includes(o.id)) : list()) : /^(tod|all|cama)/i.test(r) ? list() : list().filter(o => String(r).split(',').some(x => x.trim() === String(o.id) || o.name.toLowerCase() === x.trim().toLowerCase()));
  if (tool === 'slicer_paint' && args.channel === 'color' && args.zone === 'all' && +(args.value ?? 1) > 0) {
    const o = pick(args.objects).find(o => o.analysis.class === 'paintedSurface');
    if (o) return { text: `«${o.name}» ya trae ${o.analysis.filaments.length} colores pintados. Si la pinto entera, se borran (podrás deshacerlo).`, options: [{ label: 'Conservar los colores', skip: true }, { label: 'Pintarla entera', main: true }] };
  }
  if (tool === 'slicer_split_colors' && !args.check) {
    const o = pick(args.object).find(o => o.analysis.class === 'paintedSurface');
    if (!o) return null;
    const r = await ask('slicer_split_colors', { object: String(o.id), check: true, ...(args.min_width ? { min_width: args.min_width } : {}), ...(args.depth ? { depth: args.depth } : {}) });
    if (r.separablePercent >= 60) return null;
    const z = size(o)[2], max = room(o, ctx.settings), up = r.scales.filter(s => s.scale > 1 && s.scale <= max && s.separablePercent > r.separablePercent + 10), best = up.find(s => s.separablePercent >= 60) ?? up.at(-1);
    return { text: `Con ${es(z / 10)} cm de alto, muchas líneas son más finas de lo que se puede imprimir suelto y pegar. ${r.pieces ? `Saldrían ${r.pieces} ${r.pieces === 1 ? 'pieza' : 'piezas'}, con el ${r.separablePercent} % de lo pintado. El resto se quedaría en el cuerpo.` : 'No saldría ninguna pieza.'}${best ? ` Con ${es(z * best.scale / 10)} cm saldría el ${best.separablePercent} %.` : ''}`,
      options: [best && { label: `Agrandarla a ${es(z * best.scale / 10)} cm y separarla`, main: true, before: [call('transform', { objects: String(o.id), scale: best.scale })] }, r.pieces > 0 && { label: 'Separarla así', main: !best }, { label: 'Mejor imprimirla en varios colores', instead: [call('filaments', { action: 'multi', on: true })] }, { label: 'No separarla', skip: true }].filter(Boolean) };
  }
  return null;
}
