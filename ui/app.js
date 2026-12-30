// Interfaz de 3D Slicer. El estado del proyecto vive en Rust; aquí solo se muestra.
import { Viewer, ROLES, KINDS, MARKS, RAMP } from './viewer.js';
import { describe, between } from './measure.js';
import { profiles, adapt, usable, PRINTER, FILAMENT } from './profiles.js';
import { calibration } from './calibration.js';
import { link } from './link.js';
import { createTools } from './tools.js';
import { createMind } from './mind.js';
import { createManual } from './manual.js';
import { createSlicy } from './slicy.js';
import * as sprite from './sprite.js';

const { invoke } = window.__TAURI__.core;
const { open, save, ask } = window.__TAURI__.dialog;
const { getCurrentWindow } = window.__TAURI__.window;
const $ = id => document.getElementById(id);

/** Crea un elemento. El texto va siempre por textContent: los nombres vienen de archivos ajenos. */
function h(tag, props = {}, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith('on')) e[k] = v;
    else if (k in e && k !== 'list') e[k] = v;
    else e.setAttribute(k, v);
  }
  e.append(...kids.flat().filter(k => k != null && k !== false));
  return e;
}
const fmt = (n, d = 1) => n.toLocaleString('es', { minimumFractionDigits: d, maximumFractionDigits: d });

let project = { objects: [], palette: [], plates: [''], plateEvents: [[]], plateTest: [null], plateDrawn: [false], active: 0 };
let settings, library, scopes;
let selection = [];           // ids en orden de selección: el primero es el macho
let part = null;               // parte elegida del objeto: su posición en la lista
let scope = 'global';          // a qué se aplican los ajustes del panel
let tool = 'select', tab = 'prepare', processTab = 'Calidad';
let slices = {}, sliced = null, busy = 0; // laminados por cama y el de la cama en uso
let loaded = null;             // laminado cuyas trayectorias tiene el visor
let jointInfo = null;         // última zona de contacto encontrada
const joint = { kind: 'threadAcme', diameterMm: 16, lengthMm: 10, pitchMm: 2.5, starts: 1, leadInMm: 1.5, minWallMm: 1.2, clearanceMm: 0.2 };
let resolveOverlaps = true;
let saved = '';               // ruta del último guardado

const viewer = new Viewer($('viewport'), {
  loadPaint: (id, channel) => invoke('paint_mesh', { id, channel }),
  onPaint: step => painted(step),
  onPainted: () => paintDone(),
  onSelect: (id, add) => setSelection(id == null ? (add ? selection : []) : add ? (selection.includes(id) ? selection.filter(x => x !== id) : [...selection, id]) : [id]),
  onTransform: (id, matrix, mode, plate) => act(plate != null ? { type: 'moveToPlate', items: [[id, matrix]], plate, arrange: false } : { type: 'setMatrices', items: [[id, matrix]], drop: mode !== 'translate' }).catch(() => viewer.place()),
  onFace: (id, matrix) => { setSelection([id]); act({ type: 'setMatrices', items: [[id, matrix]], drop: true }, 'Apoyado en la cara elegida'); },
  onPlate: i => call(() => selectPlate(i)),
  onPart: (id, matrix) => act({ type: 'transformPart', id, matrix }).catch(() => viewer.place()),
  onCut: (point, normal) => { Object.assign(cut, { point, normal, spots: [] }); call(previewCut); },
  onPick: hit => ({ cut: toggleSpot, measure: measured, relief: placeRelief })[hit.type](hit),
});

// ───────────── Mensajes ─────────────

let toastTimer;
function toast(text, error = false) {
  const t = $('toast');
  t.textContent = text;
  t.className = `toast show${error ? ' error' : ''}`;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.classList.remove('show'), error ? 7000 : 2600);
}

function slicy(state, title, text) {
  sprite.mood(state);
  const said = `${title}|${text}`;
  // Se enseña un momento junto al botón, y solo cuando dice algo nuevo.
  if (said !== slicy.last) { slicy.last = said; if (!['saludo', 'reposo', 'procesando'].includes(state) && !sprite.busy(state)) sprite.tip(['aviso', 'error'].includes(state) ? 11000 : 6000); }
  $('slicy-title').textContent = title;
  $('slicy-text').textContent = text;
}

/** Ejecuta algo lento con indicador y convierte los fallos en un aviso visible. */
async function run(label, f) {
  busy++;
  const does = sprite.forLabel(label);
  if (does) sprite.doing(does);
  const timer = setTimeout(() => { $('busy').hidden = false; $('busy').lastElementChild.textContent = label; slicy(does ?? (sprite.now() in { reposo: 1, saludo: 1, explicando: 1, exito: 1, aviso: 1, error: 1 } ? 'procesando' : sprite.now()), label, 'Dame un momento.'); }, 180);
  try { return await f(); }
  catch (e) {
    const msg = typeof e === 'string' ? e : e?.message ?? String(e);
    toast(msg, true);
    slicy('error', 'No ha sido posible', msg);
    throw e;
  } finally { clearTimeout(timer); if (!--busy) $('busy').hidden = true; }
}

// Los fallos del núcleo ya se han mostrado; los demás quedan en la consola.
const call = f => Promise.resolve().then(f).catch(e => typeof e === "string" || console.error(e));

async function act(action, done, label = 'Procesando…') {
  sprite.doing(sprite.forAct(action.type));
  const r = await run(label, () => invoke('act', { action }));
  mind.observe(action);
  const extra = r.project.plates.length - project.plates.length;
  await apply(r.project);
  if (extra > 0 && !['addPlate', 'duplicatePlate', 'undo', 'redo', 'proposeInlay'].includes(action.type)) toast(`No cabía todo en una cama: he añadido ${extra === 1 ? 'otra' : `${extra} más`}.`);
  else if (done) toast(done);
  return r.data;
}

async function apply(next) {
  const lost = project.objects.some(o => o.heights.length && next.objects.some(n => n.id === o.id && !n.heights.length && n.bounds?.max[2] !== o.bounds?.max[2]));
  if (lost) toast('La pieza ha cambiado de altura: vuelve a adaptar la altura de capa.');
  const same = project.objects.length === next.objects.length;
  project = next;
  selection = selection.filter(id => project.objects.some(o => o.id === id));
  if (part != null && !partNow()) part = null;
  viewer.part = partNow()?.id;
  if (tool === 'cut' || tool === 'measure') { tool = 'select'; viewer.setTool(tool); }
  slices = {}; sliced = null;
  jointInfo = null;
  if (inlayInfo && !project.objects.some(o => o.id === inlayInfo.id && JSON.stringify([o.matrix, o.parts.map(p => [p.id, p.paint[0]])]) === inlayInfo.key)) inlayInfo = null;
  viewer.setLocked(!!project.pending);
  await viewer.sync(project, id => invoke('part_mesh', { id }));
  if (tab === 'preview' && !viewing) setTab('prepare');
  if (!same) viewer.selection = new Set(selection);
  render();
  advise();
  assistant.fresh();
}

/** Slicy describe el estado real; no promete lo que el programa no hace. */
function advise() {
  const o = project.objects;
  if (project.pending) return slicy('explicando', project.pending, 'Revisa la vista previa. «Aplicar» lo confirma en un solo paso que podrás deshacer.');
  if (!o.length && project.plateTest.some(Boolean)) return slicy('explicando', 'Prueba preparada', 'Esta prueba son líneas, no una pieza: lamínala para verla.');
  if (!o.length) return slicy('saludo', 'Hola, soy Slicy', 'Abre un STL, 3MF, STEP u OBJ y te digo qué se puede hacer con él.');
  const discrete = o.find(x => x.analysis.class === 'discreteColorVolumes');
  if (discrete) return slicy('explicando', 'Varios colores', `«${discrete.name}» tiene ${discrete.analysis.filaments.length} colores en volúmenes distintos. Se puede separar en piezas.`);
  const painted = o.find(x => x.analysis.class === 'paintedSurface');
  if (painted) return slicy('aviso', 'Color pintado', `«${painted.name}» lleva los colores pintados. Se puede imprimir en varios colores o sacar cada color en piezas para pegar.`);
  if (o.some(x => solids(x).some(p => !p.report.watertight))) return slicy('aviso', 'Hay algo que arreglar', 'La superficie de una pieza tiene defectos. Pulsa mi botón y lo arreglo, o usa «Arreglarlo» en Diagnóstico.');
  if (o.filter(x => x.assembly).length > 1) return slicy('explicando', 'Piezas separadas', 'Elige dos con Ctrl y clic para unirlas: la primera lleva el macho y la segunda la hembra.');
  slicy('reposo', 'Todo listo', 'Las piezas son sólidos cerrados. Puedes laminar cuando quieras.');
}

// ───────────── Acciones ─────────────

const one = () => project.objects.find(o => o.id === selection[0]);
const partNow = () => selection.length === 1 ? one()?.parts[part] : undefined;
const solids = o => o.parts.filter(p => p.kind === 'solid');
const baseName = p => p.split(/[\\/]/).pop();

async function importPaths(paths) {
  for (const path of paths) {
    if (/\.(gcode|gco|g|nc)$/i.test(path)) { await openGcode(path); continue; }
    const r = await run(`Abriendo ${baseName(path)}…`, () => invoke('import_file', { path }));
    const empty = !project.objects.length;
    await apply(r.project);
    if (empty) { $('filename').textContent = baseName(path); if (project.plates.length === 1) viewer.frame(); }
    if (r.data.length) toast(r.data.join(' '), true);
    if (!shared.agent) call(() => mind.fire('import'));
  }
}
const MODELS = ['stl', '3mf', 'step', 'stp', 'obj', 'amf', 'drc'];
async function openFiles() {
  const p = await open({ multiple: true, filters: [{ name: 'Modelos 3D', extensions: MODELS }, { name: 'G-code', extensions: ['gcode', 'gco', 'g', 'nc'] }] });
  if (p) await importPaths([].concat(p));
}
async function saveProject() {
  const path = await save({ defaultPath: $('filename').textContent.replace(/\.\w+$/, '') + '.3mf', filters: [{ name: 'Proyecto 3MF', extensions: ['3mf'] }] });
  if (!path) return false;
  await saveTo(path);
  return true;
}
async function saveTo(path) {
  const r = await run('Guardando…', () => invoke('save_project', { path }));
  saved = path;
  project.dirty = r.project.dirty;
  $('filename').textContent = baseName(path);
  render();
  toast('Proyecto guardado');
}
const discardOk = async () => !project.dirty || ask('Hay cambios sin guardar. ¿Descartarlos?', { title: '3D Slicer', kind: 'warning', okLabel: 'Descartar', cancelLabel: 'Volver' });
async function newProject() {
  if (await discardOk()) await renew();
}
async function renew() {
  await act({ type: 'new' });
  saved = '';
  $('filename').textContent = 'Sin título';
}
async function exportStl() {
  for (const id of selection.length ? selection : project.objects.map(o => o.id)) {
    const o = project.objects.find(o => o.id === id);
    const path = await save({ defaultPath: o.name.replace(/[<>:"/\\|?*·]/g, '-') + '.stl', filters: [{ name: 'STL', extensions: ['stl'] }] });
    if (!path) return;
    await run('Exportando…', () => invoke('export_stl', { id, path }));
    toast(`Exportado ${baseName(path)}`);
  }
}
async function exportGcode() {
  if (!sliced) await slice();
  await exportPlate(project.active);
}
/** Las miniaturas que pide la impresora, dibujadas con las piezas de la cama. */
const thumbnails = plate => settings.printer.thumbnails.map(([width, height]) => ({ width, height, png: viewer.thumbnail(plate, width, height) }));
async function exportPlate(plate) {
  const many = project.plates.length > 1 ? `-cama${plate + 1}` : '';
  const path = await save({ defaultPath: $('filename').textContent.replace(/\.\w+$/, '') + many + '.gcode', filters: [{ name: 'G-code', extensions: ['gcode'] }] });
  if (!path) return false;
  await run('Exportando…', () => invoke('export_gcode', { plate, path, thumbnails: thumbnails(plate) }));
  toast(`Exportado ${baseName(path)}`);
  return true;
}

// ───────────── Camas ─────────────

const onPlate = i => project.objects.filter(o => o.plate === i);
/** ¿Hay algo que laminar? Las pruebas de líneas no llevan piezas. */
const can = i => onPlate(i).length > 0 || !!project.plateDrawn[i];
const plateName = i => project.plates[i] || `Cama ${i + 1}`;
async function selectPlate(plate) {
  if (plate === project.active) return;
  project = (await invoke('act', { action: { type: 'selectPlate', plate } })).project;
  sliced = slices[plate] ?? null;
  if (tab === 'preview') return sliced || can(plate) ? setTab('preview') : setTab('prepare');
  render();
}
async function renamePlate(i) {
  const name = await askText('Nombre de la cama', project.plates[i]);
  if (name != null) act({ type: 'renamePlate', plate: i, name });
}
async function moveToPlate() {
  const s = h('select', {}, project.plates.map((_, i) => h('option', { value: i }, plateName(i))));
  s.value = project.objects.find(o => o.id === selection[0]).plate;
  const plate = await dialog('Mover a otra cama', [s], [['Cancelar'], ['Mover', () => +s.value, 'primary']]);
  if (plate != null) act({ type: 'moveToPlate', plate, arrange: true, items: selection.map(id => [id, project.objects.find(o => o.id === id).matrix]) }, `Movido a ${plateName(plate)}`);
}
async function clones() {
  const n = h('input', { type: 'number', min: 1, max: 200, value: 1 });
  const copies = await dialog('Número de copias', [n], [['Cancelar'], ['Clonar', () => Math.round(+n.value), 'primary']]);
  if (copies) act({ type: 'duplicate', id: selection[0], copies });
}
async function sliceAll() {
  await flushSettings();
  const used = project.plates.map((_, i) => i).filter(can);
  for (const i of used) if (!slices[i]) slices[i] = await run(`Laminando ${plateName(i)}…`, () => invoke('slice_plate', { plate: i }));
  if (!used.includes(project.active)) await selectPlate(used[0]);
  sliced = slices[project.active];
  await setTab('preview');
  const sum = k => used.reduce((a, i) => a + slices[i].stats[k], 0), warn = used.flatMap(i => slices[i].warnings.map(w => `${plateName(i)}: ${w}`));
  slicy(warn.length ? 'aviso' : 'exito', used.length === 1 ? '1 cama laminada' : `${used.length} camas laminadas`, [`En total, ${duration(sum('timeS'))} y ${fmt(sum('filamentG'))} g.`, ...warn].join(' '));
}
async function exportAll() {
  await sliceAll();
  for (const i of project.plates.keys()) if (slices[i] && !await exportPlate(i)) return;
}
async function slice() {
  await flushSettings();
  const plate = project.active;
  await run('Laminando…', async () => { sliced = slices[plate] = await invoke('slice_plate', { plate }); });
  await setTab('preview');
  if (sliced.warnings.length) slicy('aviso', 'Laminado con avisos', sliced.warnings.join(' '));
  else slicy('exito', 'Laminado listo', `${sliced.stats.layers} capas y ${fmt(sliced.stats.filamentG)} g de ${settings.filament.material}.`);
  if (!shared.agent) call(() => mind.fire('slice'));
}
// Pintura convertida en piezas para pegar.
const inlay = { depth: 2, clearance: 0.15, minWidth: 1.6, pins: true, keepOriginal: true };
let inlayInfo = null;
async function checkInlay(o) {
  const r = await act({ type: 'proposeInlay', id: o.id, spec: inlay, check: true }, null, 'Mirando qué se puede separar…');
  inlayInfo = { id: o.id, r, key: JSON.stringify([o.matrix, o.parts.map(p => [p.id, p.paint[0]])]), height: o.bounds.max[2] - o.bounds.min[2] };
  renderJoint();
}
async function makeInlay(o) {
  const r = await act({ type: 'proposeInlay', id: o.id, spec: inlay, check: false }, null, 'Convirtiendo la pintura en piezas…');
  viewer.place('assembly', 18); $('explode').value = 18; renderViewModes();
  slicy('explicando', `${r.pieces} piezas para pegar`, `Cada una encaja en su hueco.${r.leftOut ? ` ${r.leftOut} zonas demasiado finas o pequeñas se quedan en el cuerpo.` : ''}`);
}
function inlayBox(o) {
  const x = inlayInfo?.id === o.id ? inlayInfo : null, pct = v => `${Math.round(v * 100)} %`, own = x && x.r.keptMm2 / Math.max(x.r.paintedMm2, 1e-9);
  return [h('h4', {}, 'Convertir lo pintado en piezas'), h('p', { className: 'note' }, 'Cada zona pintada se imprime aparte y se pega en un hueco con su forma. La superficie no cambia.'),
    ...fields(inlay, [['depth', 'Grosor de las piezas', 'mm'], ['clearance', 'Hueco para el pegamento', 'mm'], ['minWidth', 'Ancho mínimo', 'mm'], ['pins', 'Pasador donde quepa'], ['keepOriginal', 'Conservar el original']], () => { inlayInfo = null; renderJoint(); }),
    x ? h('div', { className: `warn${own > 0.6 ? ' ok' : ''}` }, x.r.pieces ? `Saldrían ${x.r.pieces} piezas con el ${pct(own)} de lo pintado.` : 'A este tamaño no sale ninguna pieza: las zonas son demasiado finas.', own < 0.6 ? ` Más grande sale más: ${x.r.scales.filter(s => s[0] > 1 && s[0] <= 3).map(([k, v]) => `${fmt(x.height * k, 0)} mm de alto, ${pct(v)}`).join('; ')}.` : '')
      : h('button', { className: 'btn wide', onclick: () => call(() => checkInlay(o)) }, 'Comprobar qué se puede separar'),
    h('button', { className: 'btn amber wide', onclick: () => call(() => makeInlay(o)) }, 'Ver las piezas')];
}
const separate = async id => {
  const reports = await act({ type: 'proposeSeparation', id, resolveOverlaps }, null, 'Separando por color…');
  viewer.place('assembly', 18); $('explode').value = 18; renderViewModes();
  const warn = reports.flatMap(r => r.warnings);
  const cut = reports.reduce((a, r) => a + r.trimmedMm3, 0);
  slicy(warn.length ? 'aviso' : 'explicando', `${reports.length} piezas`, [cut > 0.01 && `He recortado ${fmt(cut)} mm³ donde los colores se solapaban.`, ...warn, !warn.length && 'Todas son sólidos cerrados.'].filter(Boolean).join(' '));
};
async function findInterface() {
  const [a, b] = selection;
  const data = await act({ type: 'findInterface', a, b }, null, 'Buscando la zona de contacto…');
  jointInfo = data;
  const max = data.maxRadiusMm * 2 - 2 * (joint.clearanceMm + joint.minWallMm);
  if (joint.diameterMm > max) joint.diameterMm = Math.max(2, Math.floor(max * 0.9));
  renderJoint();
  slicy('explicando', 'Se tocan en un plano', `Hay ${fmt(data.areaMm2, 0)} mm² de contacto. Cabe una unión de hasta ${fmt(Math.max(0, max))} mm de diámetro.`);
}
async function proposeJoint() {
  const [a, b] = selection;
  const { report } = await act({ type: 'proposeJoint', a, b, spec: { ...joint } }, null, 'Creando la unión…');
  viewer.place('assembly', joint.lengthMm + 6); $('explode').value = joint.lengthMm + 6; renderViewModes();
  const i = report.indexed;
  slicy(report.warnings.length ? 'aviso' : 'explicando', 'Unión preparada', [i && `Se enrosca en ${fmt(i.turns)} vueltas y hace tope en la orientación original.`, ...report.warnings].filter(Boolean).join(' ') || 'Encaja en la posición original.');
}

// ───────────── Herramientas (nombres y teclas) ─────────────

const ICONS = {
  'paint-texture': 'M4 4h16v16H4zM4 12l8-8M4 20L20 4M12 20l8-8M4 12l8 8M4 4l16 16M12 4l8 8', 'paint-support': 'M4 20h16M6 20v-7M12 20v-9M18 20v-7M3 9l9-5 9 5', 'paint-seam': 'M7 4a8 8 0 1 0 10 0M12 3v7M10 8l2 2 2-2', 'paint-fuzzy': 'M4 18l2-4-2-3 3-1 0-4 4 1 2-3 2 3 4-1-1 4 3 2-3 2 1 4z', 'paint-color': 'M4 20c4 1 6-1 6-4l-2-2c-3 0-4 2-4 6zM9 13l8-9 3 3-9 8',
  select: 'M5 3l14 8-6 2-2 6z', move: 'M12 3v18M3 12h18M12 3l-3 3m3-3l3 3M12 21l-3-3m3 3l3-3M3 12l3-3m-3 3l3 3M21 12l-3-3m3 3l-3 3',
  rotate: 'M20 12a8 8 0 1 1-3-6.2M20 3v5h-5', scale: 'M4 20l7-7M4 20v-6m0 6h6M20 4l-7 7m7-7v6m0-6h-6', flatten: 'M3 20h18M6 16l4-11 9 5-3 6z',
  cut: 'M3 12h18M7 8V4h10v4M7 16v4h10v-4', boolean: 'M4 4h11v11H4zM9 9h11v11H9z', orient: 'M12 3l8 5v8l-8 5-8-5V8zM12 12l8-4M12 12v9M12 12L4 8',
  arrange: 'M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z', heights: 'M4 5h16M4 8h16M4 12h16M4 18h16', relief: 'M5 6V4h14v2M12 4v14M9 18h6M3 21h18', measure: 'M3 15L15 3l6 6L9 21zM7 11l2 2M10 8l3 3M13 5l2 2', color: 'M12 3a9 9 0 1 0 0 18zM12 3a9 9 0 0 1 0 18', joint: 'M9 3h6v5H9zM8 10l8 2M8 13l8 2M8 16l8 2M12 8v13',
};
const TOOLS = [
  ['select', 'Seleccionar', 'Esc'], ['move', 'Mover', 'M'], ['rotate', 'Rotar', 'R'], ['scale', 'Escalar', 'S'], ['flatten', 'Apoyar cara', 'F'],
  null, ['cut', 'Cortar', 'C'], ['boolean', 'Booleana', 'B'], ['relief', 'Relieve', 'T'], ['heights', 'Capas', 'V'], ['paint-texture', 'Textura', 'X'], ['measure', 'Medir', 'U'],
  null, ['paint-support', 'Soportes', 'L'], ['paint-seam', 'Costura', 'P'], ['paint-fuzzy', 'Rugosa', 'H'], ['paint-color', 'Color', 'N'],
  null, ['orient', 'Orientar', 'Q'], ['arrange', 'Distribuir', 'A'],
  null, ['color', 'Separar'], ['joint', 'Unión'],
];
function setTool(t) {
  if (t === 'arrange') return act({ type: 'arrange' }, 'Piezas distribuidas');
  if (t === 'orient') return one() ? act({ type: 'autoOrient', id: one().id }, 'Orientación con menos voladizo') : toast('Selecciona un objeto para orientarlo.', true);
  if (t === 'color') {
    const o = one() ?? project.objects.find(o => o.analysis.class === 'discreteColorVolumes') ?? project.objects.find(o => o.analysis.class === 'paintedSurface') ?? project.objects[0];
    if (o?.analysis.class === 'paintedSurface') { setSelection([o.id]); return $('joint-section').scrollIntoView({ behavior: 'smooth' }); }
    return o && (setSelection([o.id]), o.analysis.class === 'discreteColorVolumes' ? separate(o.id) : toast(o.analysis.message, true));
  }
  if (t === 'joint') { $('joint-section').scrollIntoView({ behavior: 'smooth' }); return selection.length === 2 ? findInterface() : toast('Selecciona dos piezas con Ctrl y clic: primero el macho, luego la hembra.', true); }
  tool = t;
  if ((['move', 'rotate', 'scale', 'flatten', 'cut', 'relief', 'measure'].includes(t) || channel()) && viewer.mode === 'assembly') { viewer.place('plate', 0); renderViewModes(); }
  viewer.setTool(channel() ? 'paint' : t);
  syncBrush();
  if (t === 'paint-texture' && !selection.length && project.objects.length === 1) setSelection([project.objects[0].id]);
  if (t === 'measure') picked = [];
  if (t === 'cut' && one()) startCut();
  renderRail(); renderToolPanel();
}

function renderRail() {
  const off = !project.objects.length || !!project.pending || tab !== 'prepare';
  $('rail').replaceChildren(...TOOLS.map(t => {
    if (!t) return h('hr');
    const [id, name, key] = t;
    const b = h('button', { className: `tool${tool === id ? ' active' : ''}`, title: key ? `${name} (${key})` : name, disabled: off, onclick: () => setTool(id) });
    b.innerHTML = `<svg viewBox="0 0 24 24"><path d="${ICONS[id]}"/></svg>`;
    b.append(name);
    return b;
  }));
}

function renderToolPanel() {
  const p = $('tool-panel'), o = one();
  p.hidden = tab !== 'prepare' || !!project.pending && !texturing() || tool === 'select' || !o && !['relief', 'measure'].includes(tool) && !channel();
  if (p.hidden) return;
  if (tool === 'paint-texture') return renderTexture(p);
  if (channel()) return renderPaint(p);
  if (tool === 'relief') return renderRelief(p);
  if (tool === 'measure') return renderMeasure(p);
  if (tool === 'heights') return renderHeights(p, o);
  if (tool === 'cut') return renderCut(p, o);
  if (partNow() && ['move', 'rotate', 'scale'].includes(tool)) return p.replaceChildren(h('h3', {}, `${TOOLS.find(t => t?.[0] === tool)[1]} parte`), h('p', { className: 'note' }, `Arrastra los ejes sobre «${partNow().name}».`));
  const title = TOOLS.find(t => t?.[0] === tool)[1];
  if (tool === 'flatten') return p.replaceChildren(h('h3', {}, title), h('p', { className: 'note' }, 'Haz clic en la cara que debe quedar sobre la placa.'));
  if (tool === 'boolean') {
    const ready = selection.length === 2;
    const names = selection.map(id => project.objects.find(o => o.id === id).name);
    const btn = (op, label) => h('button', { className: 'btn wide', disabled: !ready, onclick: () => act({ type: 'boolean', a: selection[0], b: selection[1], op }, label) }, label);
    return p.replaceChildren(h('h3', {}, title), h('p', { className: 'note' }, ready ? `A: ${names[0]} · B: ${names[1]}` : 'Selecciona dos objetos con Ctrl y clic.'),
      btn('union', 'Unir A y B'), btn('difference', 'Restar B de A'), btn('intersection', 'Quedarse con lo común'));
  }
  const d = Viewer.decompose(o.matrix);
  const size = o.bounds.max.map((v, i) => v - o.bounds.min[i]);
  const center = o.bounds.max.map((v, i) => (v + o.bounds.min[i]) / 2);
  const grid = (label, vals, digits, commit) => {
    const ins = vals.map((v, i) => h('input', { type: 'number', step: 'any', value: +v.toFixed(digits), 'aria-label': `${label} ${'XYZ'[i]}`, onchange: () => {
      const next = ins.map((x, k) => k === i ? +x.value : vals[k]);
      if (!next.every(Number.isFinite)) return renderToolPanel();
      commit(next, i).catch(renderToolPanel);
    } }));
    return h('div', { className: 'xyz' }, h('span', {}, label), ins);
  };
  const send = (matrix, drop) => act({ type: 'setMatrices', items: [[o.id, matrix]], drop });
  const head = [h('h3', {}, title), h('div', { className: 'xyz' }, h('span'), ...'XYZ'.split('').map(a => h('span', {}, a)))];
  if (tool === 'move') p.replaceChildren(...head, grid('Centro', [center[0], center[1], center[2]], 2, v => {
    const m = [...o.matrix]; v.forEach((x, i) => m[12 + i] += x - center[i]); return send(m, false);
  }), h('button', { className: 'btn wide', onclick: () => send(o.matrix, true) }, 'Bajar a la placa'));
  if (tool === 'rotate') p.replaceChildren(...head, grid('Grados', d.deg, 2, v => send(Viewer.compose(d.pos, v, d.scale), true)),
    h('button', { className: 'btn wide', onclick: () => send(Viewer.compose(d.pos, [0, 0, 0], d.scale), true) }, 'Quitar rotación'));
  if (tool === 'scale') {
    const lock = h('input', { type: 'checkbox', checked: renderToolPanel.lock ?? true, onchange: e => renderToolPanel.lock = e.target.checked });
    const by = f => (v, i) => {
      const k = f(v[i], i);
      if (!(Math.abs(k) > 1e-4)) { toast('La escala debe ser mayor que cero.', true); return Promise.reject(); }
      return send(Viewer.compose(d.pos, d.deg, d.scale.map((s, j) => lock.checked || i === j ? s * k : s)), true);
    };
    p.replaceChildren(...head, grid('%', d.scale.map(s => s * 100), 2, by((v, i) => v / (d.scale[i] * 100))),
      grid('mm', size, 2, by((v, i) => v / size[i])), h('label', { className: 'field' }, 'Escala uniforme', lock),
      h('p', { className: 'note' }, 'La fila en mm es la medida sobre la placa.'));
  }
}

// ───────────── Pintura ─────────────

/** Búsqueda de líneas en relieve. `stroke` es la última prueba: al cambiar un control se rehace. */
const ridge = { width: 0, sensitivity: 50, sunken: false, undo: null };
const brush = { kind: 'sphere', radius: 3, angle: 30, band: 4, overhang: 30, from: 0, to: 10, support: 1, seam: 1, fuzzy: 1, texture: 1, color: 2 };
const PAINT = { support: ['Pintar soportes', ['Forzar', 'Bloquear']], seam: ['Pintar costura', ['Forzar', 'Evitar']], fuzzy: ['Piel rugosa', ['Rugosa']], color: ['Pintar color'] };
const channel = () => tool.startsWith('paint-') ? tool.slice(6) : null;
const syncBrush = () => viewer.setBrush(channel() && (tool !== 'paint-texture' || texture.painted) ? { channel: channel(), kind: brush.kind, radius: brush.radius } : null);
async function painted({ part, hits, dir, erase, stroke }) {
  const c = channel(), { kind, radius, angle } = brush;
  const step = kind === 'smart' ? { type: 'smart', tri: hits[0][0], angle } : kind === 'bucket' ? { type: 'bucket', tri: hits[0][0] }
    : kind === 'height' ? { type: 'height', from: Math.min(...hits.map(q => q[1][2])) - brush.band / 2, to: Math.max(...hits.map(q => q[1][2])) + brush.band / 2 } : { type: 'brush', hits, radius, dir: kind === 'circle' ? dir : null };
  try { viewer.setSkin(part, c, await invoke('paint', { id: part, channel: c, tool: step, state: erase ? 0 : brush[c], stroke })); }
  catch (e) { toast(String(e), true); throw e; }
}
/** Al soltar se actualiza el resto: deshacer, diagnóstico y laminados. */
const paintDone = () => call(async () => apply((await invoke('act', { action: { type: 'view' } })).project));
/** Aplica algo a la selección entera o, si no hay, a toda la cama. */
async function paintAll(step, state) {
  const list = (selection.length ? project.objects.filter(o => selection.includes(o.id)) : onPlate(project.active)).flatMap(solids), stroke = Date.now(), c = channel();
  if (partNow()?.kind === 'solid') list.splice(0, list.length, partNow());
  await run('Pintando…', async () => { for (const p of list) viewer.setSkin(p.id, c, await invoke('paint', { id: p.id, channel: c, tool: step, state, stroke })); });
  paintDone();
}
/** Pinta varias partes. Al buscar relieve basta con que lo tenga una de ellas. */
const paintParts = (ids, channel, tool, state, stroke) => run('Pintando…', async () => {
  let done = 0, error;
  for (const id of ids) {
    try { viewer.setSkin(id, channel, await invoke('paint', { id, channel, tool, state, stroke })); done++; }
    catch (e) { if (tool.type !== 'relief') throw e; error = e; }
  }
  if (!done && error) throw error;
});
/** Pinta las líneas en relieve. Si lo último era otra prueba, la sustituye. */
async function paintRelief() {
  if (ridge.undo && project.undo === ridge.undo.label && project.objects.some(o => o.parts.some(p => p.id === ridge.undo.part && p.paint[0] === ridge.undo.rev))) await act({ type: 'undo' });
  const list = (selection.length ? project.objects.filter(o => selection.includes(o.id)) : onPlate(project.active)).flatMap(solids), stroke = Date.now();
  if (partNow()?.kind === 'solid') list.splice(0, list.length, partNow());
  if (!list.length) return toast('No hay ninguna pieza que pintar.', true);
  // Con el color que ya tiene la pieza no se vería nada: se usa otro.
  if (list.every(p => p.filament === brush.color)) brush.color = brush.color === 1 ? 2 : 1;
  await paintParts(list.map(p => p.id), 'color', { type: 'relief', spec: { width: ridge.width || null, sensitivity: ridge.sensitivity, sunken: ridge.sunken } }, brush.color, stroke);
  await apply((await invoke('act', { action: { type: 'view' } })).project);
  const p = project.objects.flatMap(o => o.parts).find(p => p.id === list[0].id);
  ridge.undo = { label: project.undo, part: p.id, rev: p.paint[0] };
  renderToolPanel();
}
function reliefBox() {
  const again = () => ridge.undo && call(() => paintRelief());
  const s = h('input', { type: 'range', min: 0, max: 100, value: ridge.sensitivity, 'aria-label': 'Sensibilidad', oninput: () => { s.nextSibling.textContent = s.value; }, onchange: () => { ridge.sensitivity = +s.value; again(); } });
  return h('details', { open: !!ridge.undo, className: 'relief' }, h('summary', {}, 'Líneas en relieve'), h('p', { className: 'note' }, 'Busca las líneas que sobresalen y las pinta con el filamento elegido. Retoca después con el pincel.'),
    h('label', { className: 'field' }, 'Sensibilidad', s, h('small', {}, String(ridge.sensitivity))), ...fields(ridge, [['width', 'Ancho de las líneas', 'mm', , '0 lo deduce del tamaño'], ['sunken', 'Buscar surcos']], again),
    h('button', { className: 'btn amber wide', onclick: () => call(() => paintRelief()) }, ridge.undo ? 'Volver a buscar' : 'Buscar y pintar'));
}
/** Tipo, tamaño y explicación del pincel. Devuelve también cómo hacer un selector. */
function brushBox() {
  const again = () => { brush.radius = Math.min(50, Math.max(0.1, brush.radius)); syncBrush(); renderToolPanel(); };
  const seg = (list, key) => h('div', { className: 'seg' }, list.map(([v, t]) => h('button', { className: brush[key] === v ? 'active' : '', onclick: () => { brush[key] = v; again(); } }, t)));
  const size = h('input', { type: 'range', min: 0, max: 100, value: Math.sqrt(brush.radius / 30) * 100, 'aria-label': 'Radio del pincel', oninput: () => { brush.radius = Math.max(0.2, +((size.value / 100) ** 2 * 30).toFixed(1)); syncBrush(); size.nextSibling.textContent = `${fmt(brush.radius)} mm`; } });
  const box = [seg([['sphere', 'Esfera'], ['circle', 'Círculo'], ['smart', 'Zona']], 'kind'), seg([['bucket', 'Bote'], ['height', 'Banda']], 'kind'),
    ['sphere', 'circle'].includes(brush.kind) ? h('label', { className: 'field' }, 'Radio', size, h('small', {}, `${fmt(brush.radius)} mm`)) : '',
    ...fields(brush, brush.kind === 'smart' ? [['angle', 'Ángulo máximo', '°']] : brush.kind === 'height' ? [['band', 'Alto de la banda', 'mm']] : [], again),
    h('p', { className: 'note' }, { sphere: 'Arrastra sobre la pieza. Pinta todo lo que queda dentro de la esfera.', circle: 'Arrastra sobre la pieza. Pinta solo las caras que miran hacia ti.', smart: 'Haz clic: rellena la zona hasta el primer borde más marcado que el ángulo.', bucket: 'Haz clic: rellena toda la zona del mismo color.', height: 'Haz clic: pinta una banda horizontal a esa altura.' }[brush.kind] + ' Con Mayús borras.')];
  return { box, seg };
}
function renderPaint(p) {
  const c = channel(), [title, states] = PAINT[c], { box, seg } = brushBox();
  p.replaceChildren(h('h3', {}, title),
    states ? states.length > 1 ? seg(states.map((t, i) => [i + 1, t]), c) : ''
      : h('div', { className: 'swatches' }, project.palette.map((color, i) => h('button', { className: brush.color === i + 1 ? 'active' : '', style: `background:${color}`, title: `Filamento ${i + 1} (${i + 1})`, onclick: () => { brush.color = i + 1; renderToolPanel(); } }, String(i + 1)))),
    ...box,
    c === 'support' ? h('div', {}, ...fields(brush, [['overhang', 'Ángulo de voladizo', '°']], renderToolPanel), h('button', { className: 'btn wide', onclick: () => call(() => paintAll({ type: 'overhang', angle: brush.overhang }, 1)) }, 'Pintar los voladizos')) : '',
    c === 'fuzzy' ? h('button', { className: 'btn wide', onclick: () => call(() => paintAll({ type: 'all' }, 1)) }, 'Pintar todo') : '',
    c === 'color' ? reliefBox() : '',
    c === 'color' && !settings.printer.multiMaterial ? h('p', { className: 'note' }, 'La impresora está configurada con un solo filamento: actívalos en el panel Filamentos para laminar con colores.') : '',
    h('button', { className: 'btn wide', onclick: () => call(() => paintAll({ type: 'all' }, 0)) }, 'Borrar todo'));
}

// ───────────── Partes ─────────────

const KIND_NAMES = { solid: 'Pieza', ...Object.fromEntries(Object.entries(KINDS).map(([k, v]) => [k, v[0]])) };
const options = (list, value) => { const s = h('select', {}, Object.entries(list).map(([v, t]) => h('option', { value: v }, t))); s.value = value; return s; };
async function addPart() {
  const o = one();
  const kind = options(KIND_NAMES, 'modifier'), shape = options({ cube: 'Cubo', cylinder: 'Cilindro', sphere: 'Esfera', cone: 'Cono', disc: 'Disco', torus: 'Toro' }, 'cube');
  const ok = await dialog(`Añadir a «${o.name}»`, [h('label', { className: 'field' }, 'Tipo', kind), h('label', { className: 'field' }, 'Forma', shape),
    h('p', { className: 'note' }, 'Una parte negativa se resta de la pieza. Un modificador cambia los ajustes de lo que queda dentro. Los otros dos fuerzan o impiden los soportes en su zona.')], [['Cancelar'], ['Añadir', () => true, 'primary']]);
  if (!ok) return;
  await act({ type: 'addPart', id: o.id, shape: shape.value, kind: kind.value });
  setSelection([o.id], one().parts.length - 1);
  setTool('move');
}
async function partType() {
  const p = partNow(), kind = options(KIND_NAMES, p.kind);
  if (await dialog(`Tipo de «${p.name}»`, [kind], [['Cancelar'], ['Cambiar', () => true, 'primary']])) await act({ type: 'setPartKind', id: p.id, kind: kind.value });
}
async function delPart() {
  const id = partNow().id, object = selection;
  await act({ type: 'deletePart', id }, 'Parte eliminada. Puedes deshacerlo con Ctrl+Z.');
  setSelection(object);
}
async function simplify() {
  const o = one(), n = solids(o).reduce((a, p) => a + p.report.triangles, 0);
  const keep = h('input', { type: 'number', min: 1, max: 100, value: 50 }), error = h('input', { type: 'number', min: 0.001, max: 5, step: 0.01, value: 0.05 });
  const ok = await dialog('Simplificar malla', [h('p', { className: 'note' }, `«${o.name}» tiene ${n.toLocaleString('es')} triángulos.`), h('label', { className: 'field' }, 'Triángulos que se conservan (%)', keep), h('label', { className: 'field' }, 'Desviación máxima (mm)', error)], [['Cancelar'], ['Simplificar', () => true, 'primary']]);
  if (!ok) return;
  const [a, b] = await act({ type: 'simplify', id: o.id, keep: +keep.value / 100, maxError: +error.value }, null, 'Simplificando…');
  toast(`De ${a.toLocaleString('es')} a ${b.toLocaleString('es')} triángulos${b > a * keep.value / 100 + 4 ? ': la desviación máxima no permite quitar más' : ''}.`);
}

// ───────────── Corte ─────────────

const cut = { point: [0, 0, 0], normal: [0, 0, 1], spots: [], outline: [], area: 0, keep: 'both', lay: true, on: false, kind: 'plug', shape: 'circle', diameter: 6, depth: 6, clearance: 0.2, taper: false, count: 2 };
const cutSpec = (connectors = cut.spots) => ({ point: cut.point, normal: cut.normal, keep: cut.keep, lay: cut.lay, connectors: cut.on ? connectors : [], connector: { kind: cut.kind, shape: cut.shape, diameter: cut.diameter, depth: cut.depth, clearance: cut.clearance, taper: cut.taper } });
const middle = o => o.bounds.max.map((v, i) => (v + o.bounds.min[i]) / 2);
function startCut() {
  Object.assign(cut, { point: middle(one()), normal: [0, 0, 1], spots: [] });
  viewer.cutMode = 'translate';
  call(previewCut);
}
/** Vuelve a calcular la sección. Con `count` coloca además los conectores. */
async function previewCut(count = 0) {
  const o = one();
  if (tool !== 'cut' || !o) return;
  const token = previewCut.token = {};
  const { data } = await run('Calculando el corte…', () => invoke('act', { action: { type: 'previewCut', id: o.id, spec: cutSpec([]), count } }));
  if (token !== previewCut.token || tool !== 'cut') return;
  Object.assign(cut, { outline: data.outline, area: data.areaMm2 });
  if (count) {
    cut.spots = data.spots;
    if (data.spots.length < count) toast(data.spots.length ? `Solo caben ${data.spots.length} con esta medida.` : 'No cabe ningún conector: usa uno más pequeño.', true);
  }
  showCut();
}
function showCut() {
  const o = one(), size = Math.hypot(...o.bounds.max.map((v, i) => v - o.bounds.min[i])) * 1.25;
  viewer.setCut({ id: o.id, point: cut.point, normal: cut.normal, size, radius: cut.diameter / 2, spots: cut.on ? cut.spots : [], outline: cut.outline });
  renderToolPanel();
}
function toggleSpot({ point }) {
  if (!cut.on) return;
  const i = cut.spots.findIndex(s => Math.hypot(...s.map((v, k) => v - point[k])) < cut.diameter / 2 + 1);
  if (i >= 0) cut.spots.splice(i, 1); else cut.spots.push(point);
  showCut();
}
async function doCut() {
  const o = one(), warn = await act({ type: 'cutPlane', id: o.id, spec: cutSpec() }, 'Pieza cortada', 'Cortando…');
  if (warn.length) toast(warn.join(' '), true);
}
function renderCut(p, o) {
  const again = () => { cut.spots = []; return call(previewCut); };
  // Inclinación alrededor de X y de Y, en grados.
  const [x, y, z] = cut.normal, tilt = [Math.atan2(-y, Math.hypot(x, z)), Math.atan2(x, z)].map(a => a * 180 / Math.PI);
  const num = (value, onchange, label) => h('input', { type: 'number', step: 'any', value: +value.toFixed(2), 'aria-label': label, onchange: e => Number.isFinite(+e.target.value) && e.target.value !== '' ? onchange(+e.target.value) : renderToolPanel() });
  const setTilt = (a, b) => { const [u, v] = [a, b].map(d => d * Math.PI / 180); cut.normal = [Math.cos(u) * Math.sin(v), -Math.sin(u), Math.cos(u) * Math.cos(v)]; again(); };
  const mode = (m, t) => h('button', { className: (viewer.cutMode ?? 'translate') === m ? 'active' : '', onclick: () => { viewer.cutMode = m; viewer.attach(); viewer.draw(); renderToolPanel(); } }, t);
  const redo = key => { if (['diameter', 'depth', 'kind'].includes(key)) showCut(); else renderToolPanel(); };
  p.replaceChildren(h('h3', {}, 'Cortar'), h('div', { className: 'seg' }, mode('translate', 'Mover plano'), mode('rotate', 'Girar plano')),
    h('label', { className: 'field' }, 'Altura del centro', num(cut.point[2], v => { cut.point = [cut.point[0], cut.point[1], v]; again(); }, 'Altura')),
    h('label', { className: 'field' }, 'Inclinar en X (°)', num(tilt[0], v => setTilt(v, tilt[1]), 'Inclinación X')), h('label', { className: 'field' }, 'Inclinar en Y (°)', num(tilt[1], v => setTilt(tilt[0], v), 'Inclinación Y')),
    ...fields(cut, [['keep', 'Conservar', { both: 'Las dos partes', upper: 'La superior', lower: 'La inferior' }], ['lay', 'Apoyar por el corte'], ['on', 'Conectores']], redo),
    ...(cut.on ? [...fields(cut, [['kind', 'Tipo', { plug: 'Macho y hembra', dowel: 'Pasador suelto' }], ['shape', 'Forma', { circle: 'Redonda', square: 'Cuadrada', hexagon: 'Hexagonal', triangle: 'Triangular' }], ['diameter', 'Diámetro', 'mm'], ['depth', 'Profundidad', 'mm'], ['clearance', 'Holgura', 'mm'], ['taper', 'Punta estrecha'], ['count', 'Cantidad', '']], redo),
      h('button', { className: 'btn wide', onclick: () => call(() => previewCut(Math.max(1, Math.min(50, Math.round(cut.count))))) }, 'Colocar automáticamente'),
      h('p', { className: 'note' }, cut.spots.length ? `${cut.spots.length === 1 ? '1 puesto' : `${cut.spots.length} puestos`}. Haz clic en la sección para añadir o quitar.` : 'O haz clic en la sección para ponerlos a mano.')] : []),
    h('p', { className: 'note' }, cut.area > 0 ? `Sección de ${fmt(cut.area, 0)} mm².` : 'El plano no atraviesa la pieza.'),
    h('button', { className: 'btn primary wide', disabled: !(cut.area > 0), onclick: () => call(doCut) }, 'Cortar'));
}

// ───────────── Relieve ─────────────

const relief = { source: 'text', text: 'LQTAC', font: '', size: 8, spacing: 0, path: '', width: 30, depth: 1, embed: 0.5, turn: 0, kind: 'solid' };
let fonts = null;
const reliefSource = () => relief.source === 'text' ? { type: 'text', text: relief.text, font: relief.font || null, size: relief.size, spacing: relief.spacing } : { type: 'svg', path: relief.path, width: relief.width };
async function addRelief(face) {
  if (relief.source === 'svg' && !relief.path) return toast('Elige antes un archivo SVG.', true);
  const { depth, embed, turn, kind } = relief;
  const warn = await act({ type: 'addRelief', source: reliefSource(), relief: { face, depth, embed, turn, kind: face ? kind : 'solid' } }, 'Relieve añadido', 'Creando el relieve…');
  if (warn.length) toast(warn.join(' '), true);
}
const placeRelief = ({ id, point, normal }) => call(async () => { selection = [id]; part = null; await addRelief({ id, point, normal }); setSelection([id]); });
async function pickSvg() {
  const path = await open({ filters: [{ name: 'Dibujo SVG', extensions: ['svg'] }] });
  if (path) { relief.path = path; renderToolPanel(); }
}
function renderRelief(p) {
  if (!fonts) { fonts = []; invoke('fonts').then(f => { fonts = f; if (tool === 'relief') renderToolPanel(); }).catch(() => {}); }
  const svg = relief.source === 'svg', seg = (k, t) => h('button', { className: relief.source === k ? 'active' : '', onclick: () => { relief.source = k; renderToolPanel(); } }, t);
  const text = h('textarea', { value: relief.text, rows: 2, spellcheck: false, 'aria-label': 'Texto', oninput: () => relief.text = text.value });
  p.replaceChildren(h('h3', {}, 'Relieve'), h('div', { className: 'seg' }, seg('text', 'Texto'), seg('svg', 'Dibujo SVG')),
    ...(svg ? [h('button', { className: 'btn wide', onclick: () => call(pickSvg) }, relief.path ? baseName(relief.path) : 'Elegir archivo…'), ...fields(relief, [['width', 'Ancho', 'mm']], renderToolPanel)]
      : [text, ...fields(relief, [['font', 'Fuente', { '': 'Oxanium', ...Object.fromEntries(fonts.map(([n, f]) => [f, n])) }], ['size', 'Altura de letra', 'mm'], ['spacing', 'Espaciado', 'mm']], renderToolPanel)]),
    ...fields(relief, [['kind', 'Efecto', { solid: 'En relieve', negative: 'Grabado', modifier: 'Modificador' }], ['depth', relief.kind === 'solid' ? 'Altura' : 'Profundidad', 'mm'], ['embed', relief.kind === 'solid' ? 'Hundido en la pieza' : 'Margen exterior', 'mm'], ['turn', 'Giro', '°']], renderToolPanel),
    h('p', { className: 'note' }, project.objects.length ? 'Haz clic en la cara donde quieres ponerlo. En una superficie curva, aumenta lo que se hunde.' : 'Aún no hay piezas: créalo como objeto suelto.'),
    h('button', { className: 'btn wide', onclick: () => call(() => addRelief(null)) }, 'Crear como objeto suelto'));
}

// ───────────── Textura ─────────────

const texture = { pattern: 'knurl', image: null, repeat: true, size: 5, depth: 0.6, turn: 0, relief: 'out', projection: 'box', invert: false, painted: false, keepBase: true, keepTop: false, detail: 0.35 };
let textures = null, picture = '';
const texturing = () => tool === 'paint-texture' && project.pending === 'Aplicar textura';
const greys = (canvas, sample) => { const c = canvas.getContext('2d'), n = Math.sqrt(sample.length), d = c.createImageData(n, n); sample.forEach((v, i) => d.data.set([v * 0.86 + 20, v * 0.88 + 22, v * 0.9 + 24, 255], i * 4)); c.putImageData(d, 0, 0); return canvas; };

/** Lee una imagen y la pasa a grises: lo transparente queda abajo. */
async function pictureOf(path) {
  let bmp;
  try { bmp = await createImageBitmap(new Blob([await invoke('read_image', { path })])); }
  catch (e) { throw typeof e === 'string' ? e : 'No se ha podido abrir esa imagen.'; }
  const k = Math.min(1, 1024 / Math.max(bmp.width, bmp.height)), [w, t] = [bmp.width, bmp.height].map(v => Math.max(2, Math.round(v * k)));
  const c = h('canvas', { width: w, height: t }).getContext('2d', { willReadFrequently: true });
  c.imageSmoothingQuality = 'high';
  c.drawImage(bmp, 0, 0, w, t);
  const d = c.getImageData(0, 0, w, t).data;
  let text = '';
  for (let i = 0; i < d.length; i += 4) text += String.fromCharCode(Math.round((d[i] * 0.299 + d[i + 1] * 0.587 + d[i + 2] * 0.114) * d[i + 3] / 255));
  return { width: w, height: t, data: btoa(text) };
}
async function readPicture(path) {
  texture.image = await pictureOf(path);
  picture = baseName(path);
}
async function pickPicture() {
  const path = await open({ filters: [{ name: 'Imagen', extensions: ['png', 'jpg', 'jpeg', 'webp', 'bmp', 'gif'] }] });
  if (path) await usePicture(path);
}
async function usePicture(path) { await run('Leyendo la imagen…', () => readPicture(path)); renderToolPanel(); }
async function applyTexture() {
  const o = one();
  if (!o) return toast('Selecciona la pieza que llevará la textura.', true);
  const p = partNow();
  const { warnings, triangles } = await act({ type: 'proposeTexture', id: o.id, part: p ? part : null, spec: texture }, null, 'Creando la textura…');
  toast(warnings.length ? warnings.join(' ') : `Vista previa: ${triangles.toLocaleString('es')} triángulos.`, warnings.length > 0);
}
function renderTexture(p) {
  if (!textures) { textures = []; invoke('textures').then(t => { textures = t; if (tool === 'paint-texture') renderToolPanel(); }).catch(() => { textures = null; }); }
  const locked = !!project.pending, nozzle = settings.printer.nozzleDiameter, y = p.scrollTop;
  const zone = (v, t) => h('button', { className: texture.painted === v ? 'active' : '', disabled: locked, onclick: () => { texture.painted = v; syncBrush(); renderToolPanel(); } }, t);
  const pick = (id, name, inner) => h('button', { className: (texture.image ? '' : texture.pattern) === id ? 'active' : '', title: name, 'aria-label': name, onclick: () => { texture.pattern = id; texture.image = null; renderToolPanel(); } }, inner);
  p.replaceChildren(h('h3', {}, 'Textura'),
    h('div', { className: 'textures' }, textures.map(t => pick(t.id, t.name, greys(h('canvas', { width: 48, height: 48 }), t.sample)))),
    h('p', { className: 'note' }, texture.image ? `Imagen: ${picture}. Lo claro sobresale.` : `${textures.find(t => t.id === texture.pattern)?.name ?? ''}. También puedes soltar aquí una imagen.`),
    h('button', { className: 'btn wide', onclick: () => call(pickPicture) }, 'Usar una imagen…'),
    h('div', { className: 'seg' }, zone(false, partNow() ? 'Toda la parte' : 'Toda la pieza'), zone(true, 'Zona pintada')),
    ...(texture.painted && !locked ? [...brushBox().box, h('button', { className: 'btn wide', onclick: () => call(() => paintAll({ type: 'all' }, 0)) }, 'Borrar lo pintado')] : []),
    ...fields(texture, [['size', 'Tamaño', 'mm'], ['depth', 'Profundidad', 'mm'], ['turn', 'Giro', '°'], ['relief', 'Sentido', { out: 'Hacia fuera', in: 'Hacia dentro', both: 'A medias' }],
      ['projection', 'Proyección', { box: 'Todas las caras', cylinder: 'Cilíndrica', flat: 'Plana' }], ['detail', 'Detalle', { 0.6: 'Rápido', 0.35: 'Normal', 0.2: 'Fino' }],
      ['repeat', 'Repetir la imagen', '', t => t.image], ['invert', 'Invertir el relieve'], ['keepBase', 'Base lisa'], ['keepTop', 'Cara superior lisa']], () => { texture.detail = +texture.detail; renderToolPanel(); }),
    texture.projection === 'cylinder' && texture.turn % 90 ? h('p', { className: 'note' }, 'Alrededor de un cilindro solo se puede girar de 90 en 90 grados: con otro ángulo, el dibujo no cerraría.') : '',
    texture.image || texture.size >= nozzle * 7 ? '' : h('p', { className: 'note' }, `Con boquilla de ${fmt(nozzle, 2)} mm, un dibujo tan pequeño apenas se verá al imprimir.`),
    h('button', { className: 'btn primary wide', disabled: !one(), onclick: () => call(applyTexture) }, locked ? 'Actualizar la vista previa' : 'Ver cómo queda'),
    h('p', { className: 'note' }, locked ? 'Cambia los valores y actualiza, o confirma con «Aplicar» abajo.' : one() ? 'Las roscas, los encajes y las caras que tocan otra pieza se quedan lisos.' : 'Selecciona la pieza que llevará la textura.'));
  p.scrollTop = y;
}

// ───────────── Medir ─────────────

let picked = [];
function measured({ feature }) {
  picked = feature ? [...picked.slice(picked.length === 2 ? 2 : 0), feature] : [];
  viewer.showMeasure(picked, picked.length === 2 ? between(...picked).line : null);
  renderToolPanel();
}
function renderMeasure(p) {
  const row = ([a, b], color) => h('tr', {}, h('td', {}, color && h('i', { className: 'dot', style: `background:${color}` }), a), h('td', {}, b));
  p.replaceChildren(h('h3', {}, 'Medir'), picked.length ? h('table', {}, picked.map((f, i) => row(describe(f), ['#0ee0e3', '#f89d0d'][i])), picked.length === 2 ? between(...picked).rows.map(r => row(r)) : []) : '',
    h('p', { className: 'note' }, picked.length === 1 ? 'Elige otro elemento para medir entre los dos.' : 'Haz clic en un vértice, una arista, un círculo o una cara.'),
    picked.length > 0 && h('button', { className: 'btn wide', onclick: () => measured({}) }, 'Borrar medida') || '');
}

// ───────────── Altura de capa variable ─────────────

let coarse = 50;
function renderHeights(p, o) {
  const top = o.bounds.max[2] - o.bounds.min[2], base = scopeLayer(o), nozzle = settings.printer.nozzleDiameter;
  const [min, max] = [nozzle * 0.2, nozzle * 0.75], n = 120;
  const at = z => { const l = o.heights; if (!l.length) return base; const i = l.findIndex(q => q[0] >= z); if (i <= 0) return l.at(i ? -1 : 0)[1]; const [a, b] = [l[i - 1], l[i]]; return a[1] + (b[1] - a[1]) * (z - a[0]) / Math.max(b[0] - a[0], 1e-9); };
  let vals = Array.from({ length: n + 1 }, (_, i) => at(i / n * top));
  const W = 224, H = 240, c = h('canvas', { width: W * 2, height: H * 2, className: 'heights', 'aria-label': 'Altura de capa según la altura de la pieza' }), k = c.getContext('2d');
  const X = v => 26 + (v - min) / (max - min) * (W - 42), Y = i => H - 14 - i / n * (H - 24);
  const paint = () => {
    k.setTransform(2, 0, 0, 2, 0, 0);
    k.clearRect(0, 0, W, H);
    k.font = '10px "Segoe UI"'; k.strokeStyle = '#504e57'; k.fillStyle = '#b5afb8'; k.lineWidth = 1;
    for (let i = 0; i <= 4; i++) { const v = min + (max - min) * i / 4; k.beginPath(); k.moveTo(X(v), Y(n)); k.lineTo(X(v), Y(0)); k.stroke(); k.textAlign = 'center'; k.fillText(fmt(v, 2), X(v), H - 3); }
    k.textAlign = 'left';
    for (const i of [0, n / 2, n]) k.fillText(fmt(top * i / n, 0), 1, Y(i) + 3);
    k.beginPath(); vals.forEach((v, i) => k.lineTo(X(Math.min(max, Math.max(min, v))), Y(i))); k.strokeStyle = '#0ee0e3'; k.lineWidth = 2; k.stroke();
  };
  const save = (profile, done) => act({ type: 'setHeights', id: o.id, profile }, done);
  const send = done => save(vals.map((v, i) => [i / n * top, Math.min(max, Math.max(min, v))]), done);
  const brush = e => { const r = c.getBoundingClientRect(), i0 = (H - 14 - (e.clientY - r.top)) / (H - 24) * n, v = min + ((e.clientX - r.left) - 26) / (W - 42) * (max - min); vals = vals.map((w, i) => { const g = Math.exp(-(((i - i0) / 6) ** 2)); return w + (Math.min(max, Math.max(min, v)) - w) * g; }); paint(); };
  c.onpointerdown = e => { c.setPointerCapture(e.pointerId); brush(e); c.onpointermove = brush; };
  c.onpointerup = () => { c.onpointermove = null; call(send); };
  const range = h('input', { type: 'range', min: 0, max: 100, value: coarse, onchange: () => coarse = +range.value, 'aria-label': 'Detalle o rapidez' });
  p.replaceChildren(h('h3', {}, 'Altura de capa variable'), h('p', { className: 'note' }, o.heights.length ? 'Arrastra sobre la curva para retocarla.' : `Ahora es constante: ${fmt(base, 2)} mm. Adáptala o arrastra sobre la gráfica.`), c,
    h('label', { className: 'field' }, 'Más detalle', range, 'Más rápido'),
    h('button', { className: 'btn primary wide', onclick: () => { coarse = +range.value; call(() => act({ type: 'adaptHeights', id: o.id, coarse: coarse / 100 }, 'Altura adaptada a la forma')); } }, 'Adaptar a la forma'),
    h('button', { className: 'btn wide', disabled: !o.heights.length, onclick: () => call(() => { for (let r = 0; r < 4; r++) vals = vals.map((v, i) => (vals[Math.max(0, i - 1)] + v * 2 + vals[Math.min(n, i + 1)]) / 4); return send('Curva suavizada'); }) }, 'Suavizar'),
    h('button', { className: 'btn wide', disabled: !o.heights.length, onclick: () => call(() => save([], 'Altura de capa constante')) }, 'Quitar'));
  paint();
}
const scopeLayer = o => o.process.layerHeight ?? project.plateProcess[o.plate].layerHeight ?? settings.process.layerHeight;

// ───────────── Paneles ─────────────

function setSelection(ids, index = null) {
  const recut = tool === 'cut' && ids[0] !== selection[0];
  selection = ids;
  part = index;
  viewer.part = partNow()?.id;
  if (scope === 'part' && !partNow() || scope === 'object' && !ids.length) scope = 'global';
  if (index != null && partNow()) scope = ['solid', 'modifier'].includes(partNow().kind) ? 'part' : 'object';
  jointInfo = null;
  viewer.select(ids);
  render();
  const last = project.objects.find(o => o.id === ids.at(-1));
  if (last && last.plate !== project.active) call(() => selectPlate(last.plate));
  if (recut) { viewer.setCut(null); if (one()) startCut(); }
}

function renderPlates() {
  const locked = !!project.pending, i = project.active;
  $('add-plate').disabled = locked;
  $('plates').replaceChildren(...project.plates.map((_, k) => h('button', { className: `row${k === i ? ' sel' : ''}`, title: 'Doble clic para cambiar el nombre', onclick: () => call(() => selectPlate(k)), ondblclick: () => !locked && call(() => renamePlate(k)) },
    h('b', { className: 'num' }, String(k + 1)), h('span', {}, plateName(k)), h('small', {}, slices[k] ? 'laminada' : project.plateDrawn[k] ? 'prueba' : onPlate(k).length ? `${onPlate(k).length} pza.` : 'vacía'))),
  h('div', { className: 'links' },
    h('button', { className: 'link', disabled: locked, onclick: () => call(() => renamePlate(i)) }, 'Renombrar'),
    h('button', { className: 'link', disabled: locked, onclick: () => call(() => act({ type: 'duplicatePlate', plate: i }, 'Cama duplicada')) }, 'Duplicar'),
    project.plates.length > 1 && h('button', { className: 'link', disabled: locked, onclick: () => call(() => act({ type: 'deletePlate', plate: i }, 'Cama eliminada. Puedes deshacerlo con Ctrl+Z.')) }, 'Eliminar'),
    project.plates.length > 1 && h('button', { className: 'link', disabled: locked || !project.plates.some((_, k) => can(k)), onclick: () => call(sliceAll) }, 'Laminar todas')),
  project.plateTest[i] && h('p', { className: 'note' }, `Calibración: ${project.plateTest[i]}. `, h('button', { className: 'link', disabled: locked, title: 'La cama vuelve a ser normal y las piezas se quedan', onclick: () => call(() => act({ type: 'dropTest', plate: i }, 'La cama ya no es una prueba')) }, 'Quitar la prueba')) || '');
}

function renderTree() {
  const many = project.plates.length > 1;
  $('tree').replaceChildren(...(many ? project.plates.flatMap((_, i) => onPlate(i)) : project.objects).flatMap((o, i, list) => {
    const sel = selection.indexOf(o.id);
    const tuned = x => Object.keys(x.process).length || x.heights?.length ? ' ⚙' : '';
    const badge = (selection.length === 2 && sel >= 0 ? ['macho · A', 'hembra · B'][sel] : o.parts.length > 1 ? `${o.parts.length} partes` : '') + tuned(o);
    const sw = (p, c = p.kind === 'solid' ? project.palette[p.filament - 1] ?? '#888' : KINDS[p.kind][1]) => h('i', { className: 'swatch', style: `background:${c}`, title: p.kind === 'solid' ? `Filamento ${p.filament}` : KINDS[p.kind][0] });
    const open = selection.length === 1 && sel === 0;
    return [
      many && o.plate !== list[i - 1]?.plate && h('p', { className: 'group' }, plateName(o.plate)) || '',
      h('button', { className: `row${sel >= 0 && part == null ? ' sel' : ''}`, onclick: e => viewer.onSelect(o.id, e.ctrlKey), ondblclick: () => rename(o), title: `${o.name}\nDoble clic para cambiar el nombre` },
        o.parts.length === 1 && sw(o.parts[0]), h('span', {}, o.name), h('small', { title: tuned(o) ? 'Tiene ajustes propios' : '' }, badge)),
      ...(o.parts.length > 1 && o.parts.length <= 40 ? o.parts.map((p, k) => h('button', { className: `row part${open && part === k ? ' sel' : ''}`, onclick: () => setSelection([o.id], k) }, sw(p), h('span', {}, p.name), h('small', {}, (p.kind === 'solid' ? '' : KINDS[p.kind][0]) + tuned(p)))) : []),
      open && !project.pending && h('div', { className: 'links' }, h('button', { className: 'link', onclick: () => call(addPart) }, '+ Parte o modificador'), partNow() && h('button', { className: 'link', onclick: () => call(partType) }, 'Tipo…'), partNow() && h('button', { className: 'link', onclick: () => call(delPart) }, 'Quitar parte')) || '',
    ];
  }), ...(project.objects.length ? [] : [h('p', { className: 'note' }, 'Aún no hay objetos.')]));

  const locked = !!project.pending, used = project.palette.length;
  $('palette').replaceChildren(...project.palette.map((c, i) => {
    const color = h('input', { type: 'color', value: c.toLowerCase(), disabled: locked, title: 'Cambiar color', onchange: () => call(() => act({ type: 'setColor', filament: i + 1, color: color.value })) });
    return h('div', { className: 'row filament' }, color,
      h('button', { className: 'link', title: 'Asignar a la selección', disabled: locked, onclick: () => call(() => assign(i + 1)) }, `Filamento ${i + 1}`),
      settings.printer.multiMaterial && slotPicker(i));
  }), h('div', { className: 'links' },
    h('button', { className: 'link', disabled: locked || used >= 16, onclick: () => call(() => act({ type: 'setColor', filament: used + 1, color: ['#23D9D4', '#FA7D70', '#F2B84B', '#7E8CE0', '#6CC070', '#E6E6E6', '#3A3A3A', '#C95FC0'][used % 8] })) }, '+ Añadir'),
    used > 1 && h('button', { className: 'link', disabled: locked, onclick: () => call(() => act({ type: 'dropFilament' })) }, 'Quitar el último')),
  used > 1 && !settings.printer.multiMaterial && h('button', { className: 'btn wide', onclick: () => { settings.printer.multiMaterial = true; changed(); } }, 'Imprimir con varios filamentos') || '');
}

const assign = async n => {
  if (!selection.length) return toast('Selecciona un objeto para asignarle este filamento.', true);
  for (const id of selection) await act({ type: 'setFilament', id, part: partNow()?.id ?? null, filament: n });
};
/** Perfil de cada filamento: el primero es el general. */
function slotPicker(i) {
  const now = i ? settings.moreFilaments[i - 1] ?? settings.filament : settings.filament;
  const names = [...new Set([now.name, ...usable(library.filaments, settings.printer).map(f => f.name)])];
  const s = h('select', { title: now.name, onchange: () => {
    const f = structuredClone(library.filaments.find(f => f.name === s.value));
    if (!i) settings.filament = f;
    else { while (settings.moreFilaments.length < i) settings.moreFilaments.push(structuredClone(settings.filament)); settings.moreFilaments[i - 1] = f; }
    changed();
  } }, names.map(n => h('option', { value: n }, n)));
  s.value = now.name;
  return s;
}

function renderReport() {
  const list = selection.length ? project.objects.filter(o => selection.includes(o.id)) : project.objects;
  $('diagnosis').hidden = !list.length;
  const parts = list.flatMap(solids), sum = f => parts.reduce((a, p) => a + f(p.report), 0);
  // Los informes de malla van sin la escala del objeto.
  const scaled = o => { const m = o.matrix; return Math.abs(m[0] * (m[5] * m[10] - m[6] * m[9]) - m[4] * (m[1] * m[10] - m[2] * m[9]) + m[8] * (m[1] * m[6] - m[2] * m[5])); };
  const bad = parts.filter(p => !p.report.watertight), count = sum(r => r.openEdges + r.nonManifoldEdges + r.flippedEdges);
  $('report').replaceChildren(
    h('div', { className: `warn${bad.length ? '' : ' ok'}` }, bad.length
      ? `La superficie tiene ${count === 1 ? '1 defecto' : `${count} defectos`}${parts.length > 1 ? ` en ${bad.length} de ${parts.length} piezas` : ''}. Pueden salir huecos o capas raras: conviene arreglarlo.`
      : parts.length === 1 ? 'La superficie está completa, sin errores.' : `${parts.length} piezas completas, sin errores.`),
    bad.length > 0 && h('div', { className: 'links' }, h('button', { className: 'link', onclick: () => call(async () => toast(await showDefects())) }, 'Ver dónde están'), h('button', { className: 'link', onclick: () => { assistant.show('chat'); assistant.submit('¿Qué es una malla abierta?'); } }, '¿Qué significa?')) || '',
    bad.length > 0 && h('details', { className: 'note' }, h('summary', {}, 'Detalle técnico'), `${bad.length} de ${parts.length} mallas no son sólidos cerrados: ${sum(r => r.openEdges)} aristas abiertas, ${sum(r => r.nonManifoldEdges)} no múltiples y ${sum(r => r.flippedEdges)} con normales incoherentes.`) || '',
    h('p', { className: 'note' }, `${sum(r => r.triangles).toLocaleString('es')} triángulos · ${fmt(list.reduce((a, o) => a + scaled(o) * solids(o).reduce((s, p) => s + p.report.volumeMm3, 0), 0) / 1000, 2)} cm³`),
    ...(list.length === 1 && list[0].bounds ? [h('p', { className: 'note' }, list[0].bounds.max.map((v, i) => fmt(v - list[0].bounds.min[i], 2)).join(' × ') + ' mm')] : []),
    bad.length && list.length === 1 && h('button', { className: 'btn amber wide', onclick: () => call(() => repair(list[0].id)) }, 'Arreglarlo') || '',
  );
}
/** Marca en rojo los defectos de lo seleccionado o de todo. */
async function showDefects() {
  const list = (selection.length ? project.objects.filter(o => selection.includes(o.id)) : project.objects).flatMap(solids).filter(p => !p.report.watertight);
  if (!list.length) return 'No hay defectos que enseñar.';
  await setTab('prepare');
  const n = viewer.showDefects(await Promise.all(list.map(async p => [p.id, new Float32Array(await invoke('part_defects', { id: p.id }))])));
  return `He marcado en rojo ${n === 1 ? 'el defecto' : `los ${n} defectos`}. Gira la pieza para verlos: se ven también los de detrás.`;
}
async function repair(id) {
  const [a, b] = await act({ type: 'repair', id }, null, 'Reparando…');
  const left = b.openEdges + b.nonManifoldEdges + b.flippedEdges;
  toast(left ? `He arreglado parte: quedan ${left} defectos de ${a.openEdges + a.nonManifoldEdges + a.flippedEdges}. Puede imprimirse bien igualmente; revisa las capas después de laminar.` : 'Arreglada: la superficie ya está completa.', !!left);
}

// Campos de ajustes: [clave, etiqueta, unidad | opciones, condición]. Un texto suelto es un subtítulo.
const AUTO = '0 usa el valor general';
const tree = p => p.support !== 'none' && p.supportStyle === 'tree', sup = p => p.support !== 'none';
const PROCESS = {
  Calidad: [['layerHeight', 'Altura de capa', 'mm'], ['firstLayerHeight', 'Primera capa', 'mm'], ['seam', 'Costura', { nearest: 'Más cercana', aligned: 'Alineada', random: 'Aleatoria' }], ['elephantFoot', 'Pata de elefante', 'mm'],
    'Ancho de línea', ['lineWidth', 'General', 'mm'], ['firstLayerLineWidth', 'Primera capa', 'mm', , AUTO], ['outerWallLineWidth', 'Pared exterior', 'mm', , AUTO], ['innerWallLineWidth', 'Pared interior', 'mm', , AUTO],
    ['infillLineWidth', 'Relleno', 'mm', , AUTO], ['solidLineWidth', 'Relleno macizo', 'mm', , AUTO], ['topLineWidth', 'Superficie superior', 'mm', , AUTO], ['supportLineWidth', 'Soportes', 'mm', , AUTO],
    'Puentes', ['bridgeFlow', 'Flujo', '%'], ['thickBridges', 'Hilo grueso', , , 'Usa un cordón redondo del diámetro de la boquilla'],
    'Planchado', ['ironing', 'Planchar', { none: 'No', top: 'Superficies superiores', topmost: 'Solo la última capa' }], ['ironingFlow', 'Flujo', '%', p => p.ironing !== 'none'], ['ironingSpacing', 'Separación', 'mm', p => p.ironing !== 'none'],
    'Piel rugosa', ['fuzzySkin', 'Dónde', { none: 'Solo donde la pintes', external: 'Contorno exterior', all: 'Todos los contornos' }], ['fuzzyThickness', 'Grosor', 'mm'], ['fuzzyPointDistance', 'Distancia entre puntos', 'mm'], ['fuzzyFirstLayer', 'También en la primera capa']],
  Resistencia: [['wallLoops', 'Paredes', ''], ['variableWalls', 'Ancho variable y huecos', , , 'Imprime zonas más finas que dos líneas y rellena los huecos entre paredes'], ['outerWallFirst', 'Exterior primero'], ['topShellLayers', 'Capas superiores', ''], ['bottomShellLayers', 'Capas inferiores', ''], ['concentricSurfaces', 'Superficies concéntricas'],
    'Relleno', ['infillDensity', 'Densidad', '%'], ['infillPattern', 'Patrón', { rectilinear: 'Rectilíneo', alignedRectilinear: 'Rectilíneo alineado', grid: 'Rejilla', triangles: 'Triángulos', triHexagon: 'Trihexágono', honeycomb: 'Panal', cubic: 'Cúbico', gyroid: 'Giroide', tpmsD: 'TPMS-D', hilbert: 'Curva de Hilbert', concentric: 'Concéntrico' }], ['infillAngle', 'Ángulo', '°'], ['infillOverlap', 'Solape con paredes', '%']],
  Velocidad: [['firstLayerSpeed', 'Primera capa', 'mm/s'], ['outerWallSpeed', 'Pared exterior', 'mm/s'], ['innerWallSpeed', 'Pared interior', 'mm/s'], ['gapFillSpeed', 'Relleno de huecos', 'mm/s'], ['infillSpeed', 'Relleno', 'mm/s'],
    ['solidSpeed', 'Relleno macizo', 'mm/s'], ['topSpeed', 'Superficie superior', 'mm/s'], ['ironingSpeed', 'Planchado', 'mm/s'], ['supportSpeed', 'Soportes', 'mm/s'], ['supportInterfaceSpeed', 'Techo del soporte', 'mm/s'], ['travelSpeed', 'Desplazamiento', 'mm/s'],
    'Puentes y voladizos', ['bridgeSpeed', 'Puente', 'mm/s'], ['internalBridgeSpeed', 'Puente interno', 'mm/s'], ['slowOverhangs', 'Frenar en voladizos'],
    ...['10-25', '25-50', '50-75', '75-100'].map((t, i) => [`overhangSpeeds.${i}`, `${t} % en el aire`, 'mm/s', p => p.slowOverhangs, '0 no frena']),
    'Aceleración', ...[['firstLayer', 'Primera capa'], ['outerWall', 'Pared exterior'], ['innerWall', 'Pared interior'], ['infill', 'Relleno'], ['top', 'Superficie superior'], ['bridge', 'Puentes'], ['travel', 'Desplazamiento']].map(([k, t]) => [`${k}Acceleration`, t, 'mm/s²', , '0 usa la de la impresora'])],
  Soporte: [['support', 'Soportes', { none: 'No', buildPlate: 'Solo desde la placa', everywhere: 'En todas partes' }], ['supportStyle', 'Tipo', { normal: 'Normal', tree: 'Árbol' }, sup], ['supportAngle', 'Ángulo límite', '°', sup],
    ['supportXy', 'Separación XY', 'mm', sup], ['supportZGap', 'Separación Z', 'mm', sup, 'Se redondea a capas enteras'], ['supportDensity', 'Densidad', '%', p => sup(p) && !tree(p)], ['supportInterfaceLayers', 'Capas de techo', '', sup], ['supportInterfaceDensity', 'Densidad del techo', '%', sup],
    ['treeBranchAngle', 'Ángulo de las ramas', '°', tree], ['treeBranchDiameter', 'Diámetro de las ramas', 'mm', tree], ['treeTipDiameter', 'Diámetro de la punta', 'mm', tree], ['treeDiameterAngle', 'Ensanche', '°', tree],
    'Adhesión a la placa', ['skirtLoops', 'Vueltas de falda', ''], ['brimWidth', 'Brim', 'mm', p => !p.raftLayers], ['raftLayers', 'Capas de balsa', ''], ['raftGap', 'Separación de la balsa', 'mm', p => p.raftLayers], ['raftExpansion', 'Margen de la balsa', 'mm', p => p.raftLayers]],
  Colores: ['Filamento de cada línea', ...[['wall', 'Paredes'], ['infill', 'Relleno'], ['solid', 'Relleno macizo'], ['support', 'Soportes'], ['supportInterface', 'Techo del soporte']].map(([k, t]) => [`${k}Filament`, t, 'n.º', , '0 usa el de la pieza']), ['colorDepth', 'Profundidad de la pintura', 'mm', , '0 llega hasta el centro de la pieza'],
    'Torre de purga', ['primeTower', 'Usar torre'], ['primeTowerWidth', 'Ancho', 'mm', p => p.primeTower], ['primeTowerBrim', 'Borde', 'mm', p => p.primeTower], ['primeTowerX', 'Posición X', 'mm', p => p.primeTower, 'Negativo la coloca sola'], ['primeTowerY', 'Posición Y', 'mm', p => p.primeTower, 'Negativo la coloca sola'],
    'Purga', ['primeVolume', 'Mínima por cambio', 'mm³'], ['flushMultiplier', 'Factor', '×', , 'Multiplica la purga calculada con los colores'], ['flushIntoInfill', 'Purgar en el relleno']],
};
function fields(obj, defs, onchange = changed, own = null, reset = null) {
  return defs.filter(d => typeof d === 'string' || !d[3] || d[3](obj)).map(d => {
    if (typeof d === 'string') return h('h4', {}, d);
    const [path, label, unit, , hint] = d;
    const [key, index] = path.split('.');
    const get = () => index == null ? obj[key] : obj[key][index];
    const set = v => { if (index == null) obj[key] = v; else obj[key][index] = v; onchange(key); };
    let input, box;
    if (typeof get() === 'boolean') {
      input = h('input', { type: 'checkbox', checked: get(), onchange: () => set(input.checked) });
    } else if (typeof unit === 'object') {
      input = h('select', { onchange: () => set(input.value) }, Object.entries(unit).map(([v, t]) => h('option', { value: v }, t)));
      input.value = get();
    } else {
      const text = typeof get() === 'string';
      input = h('input', { type: text ? 'text' : 'number', step: 'any', value: get(), onchange: () => {
        const v = text ? input.value.trim() : +input.value;
        if (text ? !v : input.value === '' || !Number.isFinite(v)) return void (input.value = get());
        set(v);
      } });
      if (unit) box = h('span', { className: 'unit' }, input, h('em', {}, unit));
    }
    const mine = own && key in own;
    return h('label', { className: `field${mine ? ' own' : ''}`, title: hint ?? '' }, h('span', { className: 'name' }, label, mine && h('button', { className: 'link', title: 'Volver al valor general', onclick: e => { e.preventDefault(); reset(key); } }, '↺')), box ?? input);
  });
}

let settingsJob = Promise.resolve(), goodSettings;
/** Guarda los ajustes; si Rust los rechaza, vuelve a los últimos válidos. */
function changed() {
  const wanted = structuredClone(settings);
  const byHand = !shared.agent;
  settingsJob = settingsJob.then(async () => {
    try {
      await invoke('set_settings', { settings: wanted });
      if (byHand) mind.observeSettings(goodSettings, wanted);
      goodSettings = wanted;
    } catch (e) {
      settings = structuredClone(goodSettings);
      toast(String(e), true);
    }
    settled();
  });
}
function settled() {
  slices = {}; sliced = null;
  if (tab === 'preview' && !viewing) setTab('prepare');
  cut.clearance = clearance();
  joint.clearanceMm = clearance();
  render();
}
/** Cambio pedido por una herramienta: si Rust lo rechaza, falla y no cambia nada. */
async function useSettings(next) {
  await flushSettings();
  await invoke('set_settings', { settings: next });
  settings = next;
  goodSettings = structuredClone(next);
  settled();
}
const flushSettings = () => settingsJob;
const clearance = () => settings.printer.clearances[settings.filament.material] ?? settings.filament.defaultClearance;

function renderSettings() {
  const pick = (label, list, key) => {
    const cur = settings[key].name;
    const names = [...new Set([cur, ...list.map(x => x.name)])];
    const s = h('select', { onchange: () => {
      const found = list.find(x => x.name === s.value);
      if (!found) return;
      const next = structuredClone(found);
      if (key === 'printer') next.clearances = { ...next.clearances, ...(next.name === cur ? settings.printer.clearances : {}) };
      settings[key] = next;
      if (key === 'printer') adapt(settings, library);
      changed();
    } }, names.map(n => h('option', { value: n }, n)));
    s.value = cur;
    return h('label', { className: 'field' }, label, s);
  };
  $('profiles').replaceChildren(pick('Impresora', library.printers, 'printer'), h('button', { className: 'link', onclick: () => call(machines.addPrinter) }, '+ Añadir impresora'), pick('Filamento', usable(library.filaments, settings.printer), 'filament'), pick('Proceso', usable(library.processes, settings.printer), 'process'), machines.actions('processes'));
  renderProcess();
  $('plate-info').textContent = `Placa de ${settings.printer.bedX} × ${settings.printer.bedY} mm`;
  viewer.setBed(settings.printer.bedX, settings.printer.bedY, settings.printer.maxZ, project.plates, project.active, { shape: settings.printer.bedShape, excluded: settings.printer.excluded });
}

/** Ajustes propios de cama, objeto o parte: se guarda solo lo que cambia. */
const SCOPES = { global: 'General', plate: 'Cama', object: 'Objeto', part: 'Parte' };
function scopeData() {
  const o = selection.length === 1 ? one() : null, p = partNow();
  const levels = { plate: project.plateProcess[scope === 'plate' ? project.active : o?.plate ?? project.active], object: o?.process, part: p?.process };
  const target = { plate: { type: 'plate', plate: project.active }, object: { type: 'object', id: o?.id }, part: { type: 'part', id: p?.id } }[scope];
  const base = structuredClone(settings.process);
  for (const k of ['plate', 'object', 'part']) {
    if (k === scope) break;
    Object.assign(base, structuredClone(levels[k]));
  }
  return { target, base, own: levels[scope] ?? {}, can: { global: true, plate: true, object: !!o, part: !!p && ['solid', 'modifier'].includes(p.kind) } };
}
function renderProcess() {
  if (!scopeData().can[scope]) scope = 'global';
  const { target, base, own, can } = scopeData(), locked = !!project.pending;
  $('scope').replaceChildren(...Object.entries(SCOPES).map(([k, t]) => h('button', { className: k === scope ? 'active' : '', disabled: !can[k], title: can[k] ? '' : k === 'part' ? 'Elige una pieza o un modificador en la lista de objetos' : 'Selecciona un solo objeto', onclick: () => { scope = k; renderProcess(); } }, t)));
  const keep = k => scope === 'global' || scopes[scope].includes(k.split('.')[0]);
  const defs = Object.fromEntries(Object.entries(PROCESS).map(([k, list]) => [k, list.filter(d => typeof d === 'string' || keep(d[0]))]).filter(([, list]) => list.some(d => typeof d !== 'string')));
  if (!defs[processTab]) processTab = Object.keys(defs)[0];
  $('process-tabs').replaceChildren(...Object.keys(defs).map(k => h('button', { className: k === processTab ? 'active' : '', onclick: () => { processTab = k; renderProcess(); } }, k)));
  if (scope === 'global') return $('process').replaceChildren(...fields(settings.process, defs[processTab]));
  const now = Object.assign(structuredClone(base), structuredClone(own));
  const send = process => locked ? toast('Aplica o cancela la vista previa antes.', true) : act({ type: 'setProcess', target, process }).catch(() => renderProcess());
  const drop = key => { const next = { ...own }; delete next[key]; return send(next); };
  // Un subtítulo sin campos debajo sobra.
  const list = defs[processTab].filter((d, i, a) => typeof d !== 'string' || a[i + 1] && typeof a[i + 1] !== 'string');
  const n = Object.keys(own).length, name = { plate: plateName(project.active), object: one()?.name, part: partNow()?.name }[scope];
  $('process').replaceChildren(h('p', { className: 'note' }, n ? `${n === 1 ? '1 ajuste propio' : `${n} ajustes propios`} en «${name}». ` : `«${name}» usa los ajustes de su nivel superior. Lo que cambies aquí solo le afecta a él.`, n > 0 && h('button', { className: 'link', onclick: () => send({}) }, 'Quitar todos')),
    ...fields(now, list, key => JSON.stringify(now[key]) === JSON.stringify(base[key]) ? drop(key) : send({ ...own, [key]: now[key] }), own, drop));
}

const JOINTS = { threadAcme: 'Rosca ACME', threadTrapezoidal: 'Rosca trapezoidal', threadIso: 'Rosca ISO métrica', pin: 'Pin redondo', pinKeyed: 'Pin con llave' };
function renderJoint() {
  const box = $('joint'), o = selection.length === 1 ? one() : project.objects.length === 1 ? project.objects[0] : null;
  if (project.pending) return box.replaceChildren(h('p', { className: 'note' }, 'Aplica o cancela la vista previa para seguir.'));
  if (selection.length === 2) {
    const [a, b] = selection.map(id => project.objects.find(o => o.id === id).name);
    const thread = joint.kind.startsWith('thread');
    return box.replaceChildren(
      h('p', { className: 'note' }, `Macho en «${a}», hembra en «${b}».`),
      h('button', { className: 'link', onclick: () => setSelection([...selection].reverse()) }, 'Intercambiar'),
      ...fields(joint, [['kind', 'Tipo', JOINTS], ['diameterMm', 'Diámetro', 'mm'], ['lengthMm', 'Longitud', 'mm'],
        ...(thread ? [['pitchMm', 'Paso', 'mm'], ['starts', 'Entradas', '']] : []),
        ['clearanceMm', 'Holgura', 'mm'], ['leadInMm', 'Chaflán de entrada', 'mm'], ['minWallMm', 'Pared mínima', 'mm']], renderJoint),
      h('p', { className: 'note' }, settings.printer.clearances[settings.filament.material] != null
        ? `Holgura calibrada para ${settings.filament.material} en esta impresora: ${fmt(clearance(), 2)} mm.` : `Holgura de partida para ${settings.filament.material}, sin calibrar.`),
      jointInfo ? h('div', { className: 'warn ok' }, `Contacto de ${fmt(jointInfo.areaMm2, 0)} mm², radio útil ${fmt(jointInfo.maxRadiusMm)} mm.`)
        : h('button', { className: 'btn wide', onclick: findInterface }, 'Comprobar contacto'),
      h('button', { className: 'btn amber wide', onclick: proposeJoint }, 'Ver la unión'));
  }
  if (o) {
    const can = o.analysis.class === 'discreteColorVolumes';
    return box.replaceChildren(h('div', { className: `warn${o.analysis.class === 'paintedSurface' ? '' : ' ok'}` }, o.analysis.message),
      can && h('label', { className: 'field' }, 'Recortar solapes entre colores', h('input', { type: 'checkbox', checked: resolveOverlaps, onchange: e => resolveOverlaps = e.target.checked })) || '',
      can && h('button', { className: 'btn amber wide', onclick: () => separate(o.id) }, 'Ver la separación') || '', ...(o.analysis.class === 'paintedSurface' ? inlayBox(o) : []));
  }
  box.replaceChildren(h('p', { className: 'note' }, project.objects.length > 1 ? 'Selecciona una pieza para ver sus colores, o dos con Ctrl y clic para unirlas.' : 'Abre un modelo para analizar sus colores.'));
}

function duration(s) { const t = Math.round(s / 60); return t >= 60 ? `${Math.floor(t / 60)} h ${t % 60} min` : `${t} min`; }

function renderMetrics() {
  if (viewing) { const m = (label, value) => h('div', { className: 'metric' }, h('small', {}, label), h('b', { title: value }, value)); return $('metrics').replaceChildren(m('Archivo', viewing.name), m('Tiempo de movimiento', duration(viewing.timeS)), m('Filamento', `${fmt(Object.values(viewing.filamentMm).reduce((a, b) => a + b, 0) / 1000, 2)} m`), m('Capas', String(viewing.layers.length))); }
  const m = (label, value) => h('div', { className: 'metric' }, h('small', {}, label), h('b', { title: value }, value));
  $('metrics').replaceChildren(...(sliced
    ? [m('Tiempo aproximado', duration(sliced.stats.timeS)), m('Material', `${fmt(sliced.stats.filamentG)} g`), m('Filamento', `${fmt(sliced.stats.filamentMm / 1000, 2)} m`), sliced.stats.cost > 0 ? m('Coste', fmt(sliced.stats.cost, 2)) : m('Capas', String(sliced.stats.layers))]
    : [m('Proceso', settings.process.name), m('Filamento', settings.filament.name), m('Impresora', settings.printer.name), m('Estado', can(project.active) ? 'Sin laminar' : 'Cama vacía')]));
}

function renderViewModes() {
  const can = project.objects.some(o => o.assembly);
  if (!can && viewer.mode === 'assembly') viewer.place('plate', 0);
  $('viewmodes').hidden = !can || tab !== 'prepare';
  document.querySelectorAll('#viewmodes button').forEach(b => b.classList.toggle('active', b.dataset.mode === (viewer.mode ?? 'plate')));
  $('explode-box').hidden = viewer.mode !== 'assembly';
}

function render() {
  if (!settings) return;
  renderRail(); renderToolPanel(); renderPlates(); renderTree(); renderReport(); renderSettings(); renderJoint(); renderMetrics(); renderViewModes(); renderMenus();
  if (tab === 'printer') machines.render();
  if (tab === 'calib') call(tests.render);
  if (tab === 'link') printers.render();
  const locked = !!project.pending;
  $('pending').hidden = !locked || tab !== 'prepare';
  document.body.classList.toggle('texturing', texturing()); // el panel sigue abierto: la barra se aparta
  $('pending-title').textContent = project.pending ?? '';
  $('empty').hidden = !!project.objects.length || project.plateTest.some(Boolean) || tab !== 'prepare';
  $('save').disabled = !has();
  $('slice').disabled = !can(project.active) || locked;
  $('send').hidden = !sliced || !printers.ready();
  $('slice').textContent = sliced ? 'Exportar G-code' : 'Laminar';
  getCurrentWindow().setTitle?.(`${project.dirty ? '• ' : ''}${$('filename').textContent} — 3D Slicer by LQTAC`).catch(() => {});
}

const PAGES = ['printer', 'calib', 'link'];
async function setTab(t) {
  if (t === 'preview' && !shown()) return can(project.active) && !project.pending ? slice().catch(() => {}) : toast('Añade un modelo a esta cama para ver las capas, o abre un G-code.', true);
  if (t === 'preview' && loaded !== shown()) {
    const want = shown(), plate = project.active;
    const buf = await invoke('preview_data', { plate: want.name ? null : plate }).catch(() => null);
    if (!buf || want !== shown()) return; // el proyecto ha cambiado entretanto
    viewer.setPaths(buf, plate, want.layers, project.palette);
    loaded = want;
  }
  if (t !== 'preview') viewing = null;
  tab = t;
  document.querySelectorAll('.tabs [data-tab]').forEach(b => b.classList.toggle('active', b.dataset.tab === t));
  document.querySelector('.workspace').classList.toggle('wide-page', PAGES.includes(t));
  for (const p of PAGES) $(`${p}-page`).hidden = t !== p;
  if (t !== 'link') printers.stop();
  $('layerbox').hidden = $('legend').hidden = $('movebox').hidden = t !== 'preview';
  $('events').hidden = t !== 'preview' || !!viewing || !!project.pending;
  viewer.setPreview(t === 'preview');
  if (t === 'preview') {
    const l = $('layer');
    l.max = loaded.layers.length - 1; l.value = l.max;
    renderLegend(); showLayer();
  } else $('gcode').hidden = true;
  render();
}

// ───────────── Vista previa ─────────────

let viewing = null; // G-code abierto con el visor; si no hay, se muestra el laminado de la cama
const shown = () => viewing ?? sliced;
const looks = { mode: 0, travels: false, marks: new Set(), code: false };
const LOOKS = ['Tipo de línea', 'Filamento', 'Altura de capa', 'Ancho de línea', 'Velocidad', 'Caudal', 'Ventilador', 'Temperatura', 'Tiempo de capa'];
const UNITS = ['', '', 'mm', 'mm', 'mm/s', 'mm³/s', '%', '°C', 's'];

async function openGcode(path) {
  path = typeof path === 'string' ? path : await open({ filters: [{ name: 'G-code', extensions: ['gcode', 'gco', 'g', 'nc'] }] });
  if (!path) return;
  viewing = await run(`Leyendo ${baseName(path)}…`, () => invoke('open_gcode', { path }));
  await setTab('preview');
  const mm = Object.values(viewing.filamentMm).reduce((a, b) => a + b, 0);
  slicy('explicando', viewing.name, `${viewing.layers.length} capas, ${fmt(mm / 1000, 2)} m de filamento y unos ${duration(viewing.timeS)} de movimiento.`);
}

/** Recorre la capa: `moves` a tope al cambiar de capa. */
function showLayer(partial = false) {
  const i = +$('layer').value, l = loaded.layers[i], n = l.segments - (loaded.layers[i - 1]?.segments ?? 0), m = $('move');
  m.max = n;
  if (partial !== true) m.value = n;
  viewer.showLayers(i, +m.value, $('single').checked);
  $('layer-top').textContent = `${fmt(l.z, 2)} mm\n${i + 1} / ${loaded.layers.length}`;
  $('move-at').textContent = `${m.value} / ${n}`;
  if (!viewing) renderEvents(l.z);
  if (looks.code) showCode(l.line);
}
/** Pausas y órdenes de la cama. Se hacen justo antes de imprimir la capa elegida. */
const EVENTS = { pause: 'Pausa', change: 'Cambio de bobina', custom: 'G-code' };
function renderEvents(z) {
  const plate = project.active, list = project.plateEvents[plate] ?? [], first = +$('layer').value === 0;
  const put = async events => {
    const at = $('layer').value;
    await act({ type: 'setEvents', plate, events });
    await slice();
    $('layer').value = at; showLayer();
  };
  const add = (type, more) => put([...list.filter(e => Math.abs(e.z - z) > 1e-6 || e.kind.type !== type), { z, kind: { type, ...more } }]);
  const own = async () => {
    const t = h('textarea', { rows: 5, spellcheck: false, 'aria-label': 'G-code' });
    const gcode = await dialog(`G-code antes de la capa a ${fmt(z, 2)} mm`, [t], [['Cancelar'], ['Añadir', () => t.value.trim(), 'primary']]);
    if (gcode) await add('custom', { gcode });
  };
  const b = (label, f) => h('button', { className: 'btn', disabled: first, title: first ? 'Elige una capa posterior a la primera' : `Antes de imprimir la capa a ${fmt(z, 2)} mm`, onclick: () => call(f) }, label);
  $('events').replaceChildren(h('div', { className: 'bar' }, b('Pausar aquí', () => add('pause')), b('Cambiar bobina', () => add('change')), b('G-code…', own)),
    ...list.map((e, i) => h('div', { className: 'row' }, h('span', {}, `${fmt(e.z, 2)} mm · ${EVENTS[e.kind.type]}`), h('button', { className: 'link', onclick: () => call(() => put(list.filter((_, k) => k !== i))) }, 'Quitar'))));
}
async function showCode(from) {
  const plate = viewing ? null : project.active, token = showCode.token = {};
  const text = await invoke('gcode_lines', { plate, from, count: 400 });
  if (token !== showCode.token) return;
  $('gcode').textContent = text;
  $('gcode').scrollTop = 0;
}

const ROLE_KEYS = ['Skirt', 'Brim', 'Support', 'Support interface', 'Inner wall', 'Outer wall', 'Sparse infill', 'Internal solid infill', 'Bottom surface', 'Top surface', 'Bridge', 'Internal Bridge', 'Gap infill', 'Ironing', 'Overhang wall', 'Prime tower'];
function renderLegend() {
  const data = loaded, pick = h('select', { 'aria-label': 'Colorear por', onchange: () => { looks.mode = +pick.value; renderLegend(); } }, LOOKS.map((t, i) => h('option', { value: i }, t)));
  pick.value = looks.mode;
  const row = (color, name, extra, input) => h('label', {}, input, h('i', { className: 'swatch', style: `background:${color}` }), name, extra != null && h('small', {}, extra));
  let rows;
  if (looks.mode === 0) {
    // Sin estadísticas (archivo ajeno) se cuenta la longitud de cada tipo.
    const v = data.stats?.byRoleMm3 ?? viewer.lengths(), total = Object.values(v).reduce((a, b) => a + b, 0);
    rows = ROLES.map(([name, color], i) => v[data.stats ? ROLE_KEYS[i] : i] > 0 && row(color, name, `${fmt(v[data.stats ? ROLE_KEYS[i] : i] / total * 100, 0)} %`, h('input', { type: 'checkbox', checked: true, onchange: e => viewer.showRole(i, e.target.checked) })));
  } else if (looks.mode === 1) {
    rows = data.stats ? Object.entries(data.stats.byFilamentG).map(([n, g]) => row(project.palette[n - 1] ?? '#888', `Filamento ${n}`, `${fmt(g)} g`))
      : Object.entries(data.filamentMm).map(([n, mm]) => row(project.palette[n - 1] ?? '#888', `Filamento ${n}`, `${fmt(mm / 1000, 2)} m`));
    if (data.stats?.changes) rows.push(h('p', { className: 'note' }, `${data.stats.changes === 1 ? "1 cambio" : `${data.stats.changes} cambios`} · ${fmt(data.stats.purgedG)} g en la torre de purga`));
  } else {
    const [lo, hi] = viewer.range(looks.mode), n = hi - lo < 1e-4 ? 1 : RAMP.length, digits = hi < 10 ? 2 : hi < 100 ? 1 : 0;
    rows = Array.from({ length: n }, (_, k) => row(RAMP[n - 1 - k], n === 1 ? `${fmt(hi, digits)} ${UNITS[looks.mode]}` : `${fmt(hi - (hi - lo) * k / (n - 1), digits)} ${UNITS[looks.mode]}`));
  }
  const marks = [['Viajes', '#4fb3ff', null], ['Retracciones', MARKS[0][1], [0, 1]], ['Costuras', MARKS[2][1], [2]], ['Cambios y pausas', MARKS[3][1], [3, 4, 5]]].map(([name, color, kinds]) => {
    const on = kinds ? looks.marks.has(name) : looks.travels;
    if (kinds) viewer.showMarks(kinds, on); else viewer.showTravels(on);
    return row(color, name, null, h('input', { type: 'checkbox', checked: on, onchange: e => { if (kinds) { looks.marks[e.target.checked ? 'add' : 'delete'](name); viewer.showMarks(kinds, e.target.checked); } else viewer.showTravels(looks.travels = e.target.checked); } }));
  });
  viewer.colorBy(looks.mode);
  $('gcode').hidden = !looks.code;
  $('legend').replaceChildren(pick, ...rows.filter(Boolean), h('hr'), ...marks,
    h('label', {}, h('input', { type: 'checkbox', checked: looks.code, onchange: e => { looks.code = e.target.checked; $('gcode').hidden = !looks.code; showLayer(true); } }), 'Ver el G-code de la capa'));
}

// ───────────── Páginas ─────────────

const shared = {
  h, $, fmt, fields, act, call, run, toast, slicy, dialog, askText, changed, PROCESS, viewer, setTab, slice, can, thumbnails, render: () => render(),
  fileName: () => $('filename').textContent.replace(/\.\w+$/, ''),
  get project() { return project; }, get settings() { return settings; }, get sliced() { return sliced; }, get tab() { return tab; },
  get library() { return library; }, set library(l) { library = l; },
  // Para las herramientas de Slicy y los clientes MCP.
  agent: 0, PRINTER, FILAMENT, usable, importPaths, saveTo, renew, selectPlate, useSettings, clearance, flush: flushSettings, picture: pictureOf, select: setSelection, mood: slicy, sprite,
  get selection() { return selection; }, get slices() { return slices; }, get opened() { return viewing; }, get busy() { return busy; }, get saved() { return saved; }, get scopes() { return scopes; }, get title() { return $('filename').textContent; },
  commit: applyPending, cancel: cancelPending,
  explode: mm => { viewer.place('assembly', mm); $('explode').value = mm; renderViewModes(); },
  slicePlate: async plate => { await flushSettings(); if (project.pending) throw 'Aplica o cancela la vista previa antes de laminar.'; if (!can(plate)) throw `La cama ${plate + 1} está vacía.`; slices[plate] ??= await run(`Laminando ${plateName(plate)}…`, () => invoke('slice_plate', { plate })); if (plate === project.active) { sliced = slices[plate]; render(); } },
  useProfile: async (kind, profile) => {
    const next = structuredClone(settings), p = structuredClone(profile);
    if (kind === 'printer') p.clearances = { ...p.clearances, ...(p.name === next.printer.name ? next.printer.clearances : {}) };
    next[kind] = p;
    if (kind === 'printer') adapt(next, library);
    await useSettings(next);
  },
  paint: async (ids, channel, tool, state, stroke) => {
    await paintParts(ids, channel, tool, state, stroke);
    await apply((await invoke('act', { action: { type: 'view' } })).project);
  },
  look: async ({ layer, z, single, travels, mode }) => {
    await setTab('preview');
    const l = loaded.layers, i = layer != null ? layer - 1 : z != null ? l.reduce((b, x, k) => Math.abs(x.z - z) < Math.abs(l[b].z - z) ? k : b, 0) : +$('layer').value;
    if (!(i >= 0 && i < l.length)) throw `Hay ${l.length} capas.`;
    if (mode != null) looks.mode = mode;
    if (travels != null) looks.travels = travels;
    renderLegend();
    $('layer').value = i;
    if (single != null) $('single').checked = single;
    showLayer();
    return { layer: i + 1, of: l.length, zMm: +l[i].z.toFixed(3), legend: [...$('legend').querySelectorAll('label')].map(e => e.textContent).slice(0, 20) };
  },
  go: where => ({
    open: async () => { if (project.pending) throw 'Aplica o cancela antes la vista previa.'; await openFiles(); },
    export: async () => { if (!can(project.active)) throw 'Esta cama está vacía.'; await exportGcode(); },
    defects: showDefects,
    profiles: async () => { await setTab('profiles'); return 'Aquí eliges tu impresora y el filamento que tienes puesto. Cuando termines, vuelve a Preparar.'; },
    link: async () => { await setTab('link'); return 'Aquí conecto con tu impresora si está encendida y en la misma red. La dirección y las claves las escribes tú.'; },
  })[where](),
  pickFolder: () => open({ directory: true, title: 'Carpeta del motor de Slicy' }),
};
const machines = profiles(shared), tests = calibration(shared), printers = link(shared);
Object.assign(shared, { machines, tests, printers });
const tools = shared.tools = createTools(shared), mind = shared.mind = createMind(shared), manual = shared.manual = createManual(shared), assistant = createSlicy(shared);
/** Las herramientas van de una en una, las pida quien las pida. */
let turn = Promise.resolve();
shared.lock = f => { const out = turn.then(f); turn = out.catch(() => {}); return out; };
shared.exec = (name, args, who) => shared.lock(() => { sprite.doing(sprite.forTool(name, args)); return tools.run(name, args, who).finally(() => { if (!thinkingNow() && !busy) sprite.mood('reposo'); }); });
const thinkingNow = () => assistant.thinking();
Object.assign(shared, { config: assistant.config, confirm: assistant.confirm, done: assistant.done, runProcess: assistant.runProcess, thinking: assistant.thinking, changedMind: () => assistant.draw() });
window.__TAURI__.event.listen('tool-call', async ({ payload: { id, name, args } }) => {
  let result;
  try { const out = await shared.exec(name, args ?? {}, 'mcp'); result = { result: out ?? 'Hecho.' }; if (tools.risk(name, args ?? {}) !== 'read') assistant.outside(name, args ?? {}, true, out); }
  catch (e) { result = { error: String(e) }; assistant.outside(name, args ?? {}, false, String(e)); }
  invoke('tool_result', { id, result });
});

// ───────────── Diálogos y menús ─────────────

function dialog(title, body, actions) {
  const d = $('dialog');
  return new Promise(res => {
    d.replaceChildren(h('h2', {}, title), ...body, h('div', { className: 'actions' }, actions.map(([label, value, cls]) => h('button', { className: `btn ${cls ?? ''}`, onclick: () => { d.close(); res(value?.()); } }, label))));
    d.oncancel = () => res(undefined);
    d.showModal();
  });
}
async function rename(o) {
  if (project.pending) return;
  const name = await askText('Cambiar nombre', o.name);
  if (name) act({ type: 'rename', id: o.id, name });
}
function askText(title, value) {
  const input = h('input', { value, onkeydown: e => { if (e.key === 'Enter') $('dialog').querySelector('.primary').click(); } });
  return dialog(title, [input], [['Cancelar'], ['Guardar', () => input.value, 'primary']]);
}
const shortcuts = () => dialog('Atajos de teclado', [h('table', {}, [
  ['M · R · S · F', 'Mover, rotar, escalar, apoyar cara'], ['C · B', 'Cortar, booleana'], ['T · V · U', 'Relieve, altura de capa, medir'], ['L · P · H · N', 'Pintar soportes, costura, piel rugosa y color'], ['X', 'Textura'], ['[ · ]', 'Radio del pincel. Con Mayús se borra'], ['A · Q', 'Distribuir en placa, orientar'], ['Rueda · Ctrl++ / Ctrl+−', 'Acercar y alejar'], ['Ctrl+Mayús + ratón o rueda', 'Desplazar la cámara'], ['Arrastrar', 'Girar la cámara (botón izquierdo o control de ejes)'], ['Z', 'Encuadrar'],
  ['Flechas', 'Mover 10 mm (1 mm con Mayús)'], ['1–9', 'Asignar filamento a la selección'], ['Ctrl+0…6', 'Vistas de cámara'], ['Tab', 'Preparar o vista previa'], ['Ctrl+R · Ctrl+G', 'Laminar, exportar G-code'], ['Supr · Ctrl+K', 'Eliminar, clonar'], ['Ctrl+J', 'Hablar con Slicy'],
].map(r => h('tr', {}, r.map(c => h('td', {}, c)))))], [['Cerrar', null, 'primary']]);

const here = () => can(project.active) && !project.pending;
const has = () => (project.objects.length || project.plateTest.some(Boolean)) && !project.pending, sel = () => selection.length && !project.pending;
const del = () => act({ type: 'delete', ids: selection }), clone = () => act({ type: 'duplicate', id: selection[0] });
const all = () => setSelection(project.objects.map(o => o.id));
const mirror = axis => { const o = one(), m = [...o.matrix], c = (o.bounds.max[axis] + o.bounds.min[axis]) / 2; for (const col of [0, 4, 8]) m[col + axis] *= -1; m[12 + axis] = 2 * c - m[12 + axis]; return act({ type: 'setMatrices', items: [[o.id, m]], drop: true }); };
const MENUS = {
  Archivo: [['Nuevo proyecto', 'Ctrl+N', newProject], ['Abrir o importar…', 'Ctrl+O', openFiles, () => !project.pending], ['Ver un G-code…', '', openGcode], ['Guardar proyecto…', 'Ctrl+S', saveProject, has], null,
    ['Exportar STL…', '', exportStl, has], ['Exportar G-code…', 'Ctrl+G', exportGcode, here], ['Exportar G-code de todas las camas…', '', exportAll, has], null,
    ['Enviar a la impresora…', '', () => printers.send(), here], null, ['Importar perfiles…', '', () => machines.importFile()], ['Exportar perfiles…', '', () => machines.exportFile()]],
  Editar: [['Deshacer', 'Ctrl+Z', () => act({ type: 'undo' }), () => project.undo && !project.pending, () => project.undo], ['Rehacer', 'Ctrl+Y', () => act({ type: 'redo' }), () => project.redo && !project.pending, () => project.redo], null,
    ['Seleccionar todo', 'Ctrl+A', all, has], ['Clonar', 'Ctrl+K', clone, sel], ['Clonar varias veces…', '', clones, sel], ['Eliminar', 'Supr', del, sel]],
  Objeto: [...[['cubo', 'cube'], ['cilindro', 'cylinder'], ['esfera', 'sphere'], ['cono', 'cone'], ['disco', 'disc'], ['toro', 'torus']].map(([n, kind]) => [`Añadir ${n}`, '', () => act({ type: 'addPrimitive', kind }), () => !project.pending]), null,
    ['Añadir texto o dibujo SVG…', 'T', () => setTool('relief'), () => !project.pending], ['Aplicar textura…', 'X', () => setTool('paint-texture'), sel], ['Añadir parte o modificador…', '', addPart, () => selection.length === 1 && !project.pending], null,
    ['Dividir en objetos', '', () => act({ type: 'split', id: selection[0] }, 'Objeto dividido'), sel], ['Agrupar en un objeto', '', () => act({ type: 'group', ids: selection }, 'Objetos agrupados'), () => selection.length > 1 && !project.pending],
    ['Mover a otra cama…', '', moveToPlate, () => sel() && project.plates.length > 1], null,
    ['Reflejar en X', '', () => mirror(0), sel], ['Reflejar en Y', '', () => mirror(1), sel], ['Reflejar en Z', '', () => mirror(2), sel], null, ['Reparar malla', '', () => repair(selection[0]), sel], ['Simplificar malla…', '', simplify, sel]],
  Cama: [['Añadir cama', '', () => act({ type: 'addPlate' }), () => !project.pending], ['Duplicar cama', '', () => act({ type: 'duplicatePlate', plate: project.active }), () => !project.pending],
    ['Renombrar cama…', '', () => renamePlate(project.active), () => !project.pending], ['Eliminar cama', '', () => act({ type: 'deletePlate', plate: project.active }), () => project.plates.length > 1 && !project.pending], null,
    ['Seleccionar todo en la cama', '', () => setSelection(onPlate(project.active).map(o => o.id)), here], ['Distribuir la cama', 'A', () => setTool('arrange'), here], null,
    ['Laminar cama', 'Ctrl+R', slice, here], ['Laminar todas', '', sliceAll, has]],
  Vista: [['Acercar', 'Ctrl++', () => viewer.zoom(0.85)], ['Alejar', 'Ctrl+−', () => viewer.zoom(1 / 0.85)], ['Encuadrar', 'Z', () => viewer.frame()], ...[['Todas las camas', 'default'], ['Superior', 'top'], ['Inferior', 'bottom'], ['Frontal', 'front'], ['Trasera', 'back'], ['Izquierda', 'left'], ['Derecha', 'right']].map(([n, v], i) => [n, `Ctrl+${i}`, () => viewer.view(v)])],
  Impresora: [['Añadir impresora…', '', () => machines.addPrinter()], ['Ajustes de impresora y filamento', '', () => setTab('printer')], ['Pruebas de calibración', '', () => setTab('calib')], ['Conexión y estado', '', () => setTab('link')]],
  Slicy: [['Hablar con Slicy', 'Ctrl+J', () => assistant.show('chat')], ['Procesos guardados', '', () => assistant.show('process')], ['Lo que recuerda', '', () => assistant.show('memory')], null, ['Conectar Claude o Codex…', '', () => assistant.show('config')], ['Ajustes de Slicy', '', () => assistant.show('config')]],
  Ayuda: [['Atajos de teclado', '?', shortcuts]],
};
function renderMenus() {
  $('menubar').replaceChildren(...Object.entries(MENUS).map(([name, items]) => {
    const m = h('div', { className: 'menu' }, h('button', { onclick: e => { e.stopPropagation(); const was = m.classList.contains('open'); closeMenus(); m.classList.toggle('open', !was); }, onpointerenter: () => { if (document.querySelector('.menu.open')) { closeMenus(); m.classList.add('open'); } } }, name),
      h('div', {}, items.map(i => i ? h('button', { disabled: i[3] ? !i[3]() : false, onclick: () => { closeMenus(); call(i[2]); } }, i[0] + (i[4]?.() ? `: ${i[4]()}` : ''), h('kbd', {}, i[1])) : h('hr'))));
    return m;
  }));
}
const closeMenus = () => document.querySelectorAll('.menu.open').forEach(m => m.classList.remove('open'));

// ───────────── Eventos ─────────────

document.addEventListener('click', closeMenus);
window.addEventListener('unhandledrejection', e => e.preventDefault());
document.addEventListener('contextmenu', e => { if (!e.target.closest('input,textarea')) e.preventDefault(); });
document.addEventListener('keydown', e => {
  if ($('dialog').open || busy) return;
  const typing = e.target.closest('input:not([type=range],[type=checkbox]),select,textarea');
  const k = e.key.toLowerCase(), ctrl = e.ctrlKey || e.metaKey;
  const go = f => { e.preventDefault(); call(f); };
  if (ctrl) {
    if (k === 'j') return go(assistant.toggle);
    if (typing && 'azyxcv'.includes(k)) return;
    const views = ['default', 'top', 'bottom', 'front', 'back', 'left', 'right'];
    if (['+', '=', '-', '_'].includes(k)) return go(() => { if (!PAGES.includes(tab)) viewer.zoom(k === '+' || k === '=' ? 0.85 : 1 / 0.85); });
    if (views[k]) return go(() => viewer.view(views[k]));
    const map = { n: newProject, o: !project.pending && openFiles, i: !project.pending && openFiles, s: has() && saveProject, g: here() && exportGcode, r: here() && slice, z: project.undo && !project.pending && (() => act({ type: 'undo' })), y: project.redo && !project.pending && (() => act({ type: 'redo' })), a: has() && all, k: sel() && clone };
    if (k in map) go(map[k] || (() => {}));
    return;
  }
  if (typing) return;
  if (e.key === 'Tab') return go(() => setTab(tab === 'prepare' ? 'preview' : 'prepare'));
  if (k === '?') return go(shortcuts);
  if (k === 'i' || k === 'o') return go(() => viewer.zoom(k === 'i' ? 0.85 : 1 / 0.85));
  if (k === 'z') return go(() => viewer.frame());
  if (k === 'escape') return go(() => project.pending ? act({ type: 'cancel' }) : (setTool('select'), setSelection([])));
  if (tab !== 'prepare' || !has()) return;
  const t = TOOLS.find(t => t?.[2]?.toLowerCase() === k);
  if (t) return go(() => setTool(t[0]));
  if (channel()) {
    if (k === '[' || k === ']') return go(() => { brush.radius = +Math.min(30, Math.max(0.2, brush.radius * (k === ']' ? 1.2 : 1 / 1.2))).toFixed(2); syncBrush(); renderToolPanel(); });
    if (k >= '1' && k <= '9' && tool === 'paint-color' && +k <= project.palette.length) return go(() => { brush.color = +k; renderToolPanel(); });
  }
  if (!selection.length) return;
  if (k === 'delete' || k === 'backspace') return go(partNow() ? delPart : del);
  if (k >= '1' && k <= '9' && !channel()) return go(async () => { for (const id of selection) await act({ type: 'setFilament', id, part: partNow()?.id ?? null, filament: +k }); });
  if (partNow()) return;
  const dir = { arrowleft: [-1, 0], arrowright: [1, 0], arrowup: [0, 1], arrowdown: [0, -1] }[k];
  if (dir) go(() => act({ type: 'setMatrices', drop: false, items: selection.map(id => { const m = [...project.objects.find(o => o.id === id).matrix]; const s = e.shiftKey ? 1 : 10; m[12] += dir[0] * s; m[13] += dir[1] * s; return [id, m]; }) }));
});

$('add').onclick = $('open-empty').onclick = () => call(openFiles);
$('add-plate').onclick = () => call(() => act({ type: 'addPlate' }, 'Cama añadida'));
$('save').onclick = () => call(saveProject);
$('send').onclick = () => call(printers.send);
$('slice').onclick = () => call(sliced ? exportGcode : slice);
async function applyPending() { const fits = await act({ type: 'commit' }, 'Cambios aplicados'); if (!fits) toast('Alguna pieza es más grande que la cama: escálala, córtala o usa una impresora mayor antes de laminar.', true); viewer.place('plate', 0); renderViewModes(); }
async function cancelPending() { await act({ type: 'cancel' }, 'Cancelado: el modelo sigue igual'); viewer.place('plate', 0); renderViewModes(); }
$('commit').onclick = () => call(applyPending);
$('cancel').onclick = () => call(cancelPending);
$('slicy-open').onclick = () => assistant.toggle();
$('slicy-tip').onclick = () => { sprite.hideTip(); assistant.show('chat'); };
document.querySelectorAll('.tabs [data-tab]').forEach(b => b.onclick = () => setTab(b.dataset.tab));
document.querySelectorAll('#viewmodes button').forEach(b => b.onclick = () => { viewer.place(b.dataset.mode, b.dataset.mode === 'assembly' ? +$('explode').value : 0); renderViewModes(); });
$('home').onclick = () => viewer.view('default');
$('explode').oninput = e => viewer.place('assembly', +e.target.value);
$('layer').oninput = $('single').onchange = () => showLayer();
$('move').oninput = () => showLayer(true);

getCurrentWindow().onDragDropEvent(({ payload }) => {
  $('viewport').classList.toggle('drop', payload.type === 'enter' || payload.type === 'over');
  if (payload.type === 'drop' && !busy) call(() => tool === 'paint-texture' && /\.(png|jpe?g|webp|bmp|gif)$/i.test(payload.paths[0]) ? usePicture(payload.paths[0]) : project.pending ? toast('Aplica o cancela la vista previa antes de añadir modelos.', true) : importPaths(payload.paths));
});
getCurrentWindow().onCloseRequested(async e => { if (!await discardOk()) e.preventDefault(); });

splash.step(35, 'Cargando perfiles de impresión…');
({ settings, library, scopes } = await invoke('get_settings'));
goodSettings = structuredClone(settings);
joint.clearanceMm = cut.clearance = clearance();
splash.step(60, 'Buscando tus impresoras guardadas…');
await printers.start();
splash.step(75, 'Despertando a Slicy…');
await assistant.start();
splash.step(90, 'Preparando el espacio de trabajo…');
await apply((await invoke('act', { action: { type: 'view' } })).project);
await invoke('assistant_ready').catch(e => toast(String(e), true));
splash.done();
call(() => mind.fire('start'));
/** Para generar docs/MANUAL_SLICY.md. */
export { manual };
