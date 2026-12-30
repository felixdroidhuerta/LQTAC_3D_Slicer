// Animaciones de Slicy: una por estado y otra por cada tipo de acción.
// Una acción rápida se mantiene un momento en pantalla; si no, no daría tiempo a verla.
const HOLD = 1500;

/** Herramientas de Slicy y de los clientes MCP. */
const TOOLS = {
  open: 'abrir', save: 'guardar', export: 'guardar', new: 'abrir', history: 'deshacer', select: 'buscar', status: 'buscar', project: 'buscar', files: 'buscar', view: 'buscar', guide: 'buscar', diagnose: 'buscar', ui_read: 'buscar', measure: 'medir', settings_get: 'buscar',
  transform: 'mover', add_shape: 'mover', part: 'mover', plate: 'ordenar', add_text: 'grabar', texture: 'textura', cut: 'cortar', split_colors: 'cortar', boolean: 'unir', joint: 'unir', paint: 'pintar', filaments: 'pintar',
  layers: 'ajustar', events: 'ajustar', settings_set: 'ajustar', profile: 'ajustar', calibration: 'calibrar', slice: 'laminar', preview: 'laminar', gcode: 'laminar', printer: 'imprimir', memory: 'recordar', process: 'recordar', schedule: 'recordar',
};
const DOES = { delete: 'borrar', remove: 'borrar', clear: 'borrar', forget: 'borrar', drop: 'borrar', remove_last: 'borrar', repair: 'reparar', simplify: 'reparar', duplicate: 'ordenar', group: 'ordenar', arrange: 'ordenar', split: 'cortar', orient: 'mover', send: 'enviar', discover: 'buscar', test: 'buscar', status: 'buscar', list: 'buscar', rename: 'recordar', filament: 'pintar', export: 'guardar', import: 'abrir' };
/** Órdenes del núcleo: lo que hace la persona desde la ventana. */
const ACTS = {
  undo: 'deshacer', redo: 'deshacer', cancel: 'deshacer', arrange: 'ordenar', duplicate: 'ordenar', group: 'ordenar', moveToPlate: 'ordenar', addPlate: 'ordenar', duplicatePlate: 'ordenar', setMatrices: 'mover', transformPart: 'mover', autoOrient: 'mover', addPrimitive: 'mover', addPart: 'mover',
  previewCut: 'cortar', split: 'cortar', proposeSeparation: 'cortar', proposeInlay: 'cortar', proposeJoint: 'unir', boolean: 'unir', findInterface: 'medir', proposeTexture: 'textura', addRelief: 'grabar', repair: 'reparar', simplify: 'reparar', delete: 'borrar', deletePart: 'borrar', deletePlate: 'borrar', dropFilament: 'borrar', dropTest: 'borrar',
  setColor: 'pintar', setFilament: 'pintar', setProcess: 'ajustar', setHeights: 'ajustar', adaptHeights: 'ajustar', setEvents: 'ajustar', addTest: 'calibrar', calibrationKit: 'calibrar',
};
/** Trabajos lentos: por el texto que se enseña mientras duran. */
const LABELS = [[/^Laminando/, 'laminar'], [/^(Abriendo|Leyendo|Importando)/, 'abrir'], [/^(Guardando|Exportando)/, 'guardar'], [/^Enviando/, 'enviar'], [/^(Buscando|Probando)/, 'buscar'], [/^Pintando/, 'pintar'], [/^Borrando/, 'borrar'], [/corte/, 'cortar']];

export const forTool = (name, args) => name.endsWith('memory') || name.endsWith('process') ? (DOES[args?.action] === 'borrar' ? 'borrar' : 'recordar') : DOES[args?.action] ?? TOOLS[name.replace(/^slicer_/, '')] ?? 'procesando';
export const forAct = type => ACTS[type];
export const forLabel = text => LABELS.find(([r]) => r.test(text))?.[1];

const still = matchMedia('(prefers-reduced-motion: reduce)');
const boxes = () => document.querySelectorAll('img[data-slicy]');
let state = 'saludo', until = 0, timer = null, asleep = false;

export const url = name => `assets/slicy/${still.matches ? 'quieto/' : ''}${name}.webp`;
function paint() {
  for (const e of boxes()) {
    // Sin su IA, en el panel duerme; las acciones se ven igual.
    const name = asleep && e.dataset.slicy === 'panel' && ['reposo', 'saludo'].includes(state) ? 'durmiendo' : state;
    if (e.dataset.state !== `${name}${still.matches}`) { e.dataset.state = `${name}${still.matches}`; e.src = url(name); }
  }
}
function put(name) { state = name; paint(); watchers.forEach(f => f(name)); }
const watchers = new Set();
export const watch = f => watchers.add(f);
export const NAMES = { reposo: 'Listo para ayudarte', saludo: 'Listo para ayudarte', pensando: 'Pensando…', explicando: 'Te lo explico', procesando: 'Trabajando…', exito: '¡Hecho!', aviso: 'Revisa esto', error: 'Algo ha fallado', escuchando: 'Te escucho…', hablando: 'Slicy', durmiendo: 'Dormido', abrir: 'Abriendo…', guardar: 'Guardando…', laminar: 'Laminando…', imprimir: 'Con la impresora…', cortar: 'Cortando…', unir: 'Uniendo…', mover: 'Colocando…', pintar: 'Pintando…', grabar: 'Grabando…', textura: 'Dando textura…', reparar: 'Reparando…', ajustar: 'Ajustando…', calibrar: 'Calibrando…', medir: 'Midiendo…', buscar: 'Mirando…', recordar: 'Tomando nota…', borrar: 'Borrando…', deshacer: 'Volviendo atrás…', ordenar: 'Ordenando…', enviar: 'Enviando…' };
const MOODS = ['reposo', 'saludo', 'pensando', 'explicando', 'procesando', 'exito', 'aviso', 'error', 'escuchando', 'hablando', 'durmiendo'];
export const busy = name => !MOODS.includes(name);

// ───────────── Aviso junto al botón ─────────────
let tipTimer = null, tipEnd = 0;
const tipBox = () => document.getElementById('slicy-tip');
/** Con texto, o solo Slicy haciendo la acción. */
export function tip(ms, only = false) {
  const b = tipBox();
  if (only && Date.now() < tipEnd && !b.classList.contains('only')) return;
  clearTimeout(tipTimer);
  b.classList.toggle('only', only);
  b.classList.add('show');
  tipEnd = Date.now() + ms;
  tipTimer = setTimeout(hideTip, ms);
}
export function hideTip() { clearTimeout(tipTimer); tipEnd = 0; tipBox().classList.remove('show'); }
/** Estado de ánimo: espera a que termine de verse la acción en curso. `rest` vuelve a reposo pasado un rato. */
export function mood(name, rest = 0) {
  clearTimeout(timer);
  const set = () => { put(name); if (rest) timer = setTimeout(() => put('reposo'), rest); }, wait = until - Date.now();
  if (wait > 0) timer = setTimeout(set, wait); else set();
}
/** Acción: se ve ya. */
export function doing(name) { if (!name) return; clearTimeout(timer); until = Date.now() + HOLD; put(name); tip(HOLD + 700, true); }
export const sleeping = v => { asleep = v; paint(); };
export const now = () => state;
export const refresh = paint;
still.addEventListener('change', paint);
