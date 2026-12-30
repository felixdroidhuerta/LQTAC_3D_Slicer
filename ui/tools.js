// Herramientas del programa para Slicy, Claude, Codex y los procesos guardados.
// Aquí se ejecuta lo que describe tools.json: todos pasan por el mismo sitio y la ventana enseña cada cambio.
const { invoke } = window.__TAURI__.core;

const flat = s => String(s).normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/[«»"“”]/g, '').trim();
const round = (v, d = 2) => +(+v).toFixed(d);
const AXIS = { x: 0, y: 1, z: 2 };
const SIDES = { top: [0, 0, 1], bottom: [0, 0, -1], front: [0, -1, 0], back: [0, 1, 0], left: [-1, 0, 0], right: [1, 0, 0] };

// ───────────── Matrices 4×4 por columnas ─────────────
const mul = (a, b) => Array.from({ length: 16 }, (_, i) => { const c = i >> 2, r = i & 3; let s = 0; for (let k = 0; k < 4; k++) s += a[k * 4 + r] * b[c * 4 + k]; return s; });
const shift = ([x, y, z]) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, y, z, 1];
const stretch = ([x, y, z]) => [x, 0, 0, 0, 0, y, 0, 0, 0, 0, z, 0, 0, 0, 0, 1];
const turn = (axis, deg) => { const c = Math.cos(deg * Math.PI / 180), s = Math.sin(deg * Math.PI / 180), m = stretch([1, 1, 1]), [a, b] = [[1, 2], [2, 0], [0, 1]][axis]; m[a * 4 + a] = m[b * 4 + b] = c; m[a * 4 + b] = s; m[b * 4 + a] = -s; return m; };
const around = (c, m) => mul(shift(c), mul(m, shift(c.map(v => -v))));
const point = (m, [x, y, z]) => [0, 1, 2].map(r => m[r] * x + m[4 + r] * y + m[8 + r] * z + m[12 + r]);
function inverse(m) {
  const [a, b, c, d, e, f, g, h, i] = [m[0], m[4], m[8], m[1], m[5], m[9], m[2], m[6], m[10]], A = e * i - f * h, B = f * g - d * i, C = d * h - e * g, k = 1 / (a * A + b * B + c * C);
  const out = [A, B, C, 0, c * h - b * i, a * i - c * g, b * g - a * h, 0, b * f - c * e, c * d - a * f, a * e - b * d, 0, 0, 0, 0, 1].map((v, j) => j < 12 ? v * k : v);
  const t = point(out, [m[12], m[13], m[14]]);
  [out[12], out[13], out[14]] = t.map(v => -v);
  return out;
}

import { review, room } from './guia.js';

export function createTools(ctx) {
  let catalog = { tools: [], guide: {} };
  const ready = invoke('tool_catalog').then(c => catalog = c);
  const find = name => catalog.tools.find(t => t.name === name);

  // ───────────── Lectura de argumentos ─────────────
  // Un modelo pequeño manda «20 mm», "20" o «sí»: se entiende igual.
  const number = v => { if (typeof v === 'number') return v; const n = parseFloat(String(v).replace(',', '.')); if (!Number.isFinite(n)) throw `«${v}» no es un número.`; return n; };
  /** En los campos de milímetros, «15 cm» son 150. */
  const amount = (v, p) => number(v) * (/\bmm\b/.test(p?.description ?? '') && /^\s*-?[\d.,]+\s*(cm|cent[ií]metros?)\b/i.test(String(v)) ? 10 : 1);
  const truth = v => typeof v === 'boolean' ? v : /^(true|si|1|on|activ)/.test(flat(v));
  function clean(tool, raw) {
    const props = tool.inputSchema.properties, out = {};
    for (const [k, v] of Object.entries(raw ?? {})) {
      const p = props[k];
      if (!p) throw `${tool.name} no tiene el dato «${k}». Admite: ${Object.keys(props).join(', ') || 'ninguno'}.`;
      if (v == null || v === '') continue;
      if (p.type === 'number' || p.type === 'integer') out[k] = p.type === 'integer' ? Math.round(number(v)) : amount(v, p);
      else if (p.type === 'boolean') out[k] = truth(v);
      else if (p.type === 'string') {
        out[k] = Array.isArray(v) ? v.join(',') : String(v);
        if (p.enum && !p.enum.includes(out[k])) {
          const near = p.enum.find(e => flat(e) === flat(out[k]));
          if (!near) throw `«${k}» debe ser ${p.enum.join(', ')}.`;
          out[k] = near;
        }
      } else if (p.type === 'array') {
        let a = v;
        if (typeof a === 'string') { try { a = JSON.parse(a); } catch { a = a.split(/[;,]/).map(x => x.trim()); } }
        out[k] = (Array.isArray(a) ? a : [a]).map(x => ['number', 'integer'].includes(p.items?.type) ? number(x) : x);
        if (p.minItems && out[k].length !== p.minItems) throw `«${k}» necesita ${p.minItems} números.`;
      } else out[k] = typeof v === 'string' ? JSON.parse(v) : v;
    }
    const miss = (tool.inputSchema.required ?? []).filter(k => !(k in out));
    if (miss.length) throw `Falta ${miss.map(k => `«${k}» (${props[k].description})`).join(' y ')}.`;
    return out;
  }

  const all = () => ctx.project.objects;
  /** Objeto escrito de cualquiera de las maneras en que se nombra: 2, #2, id 2, «Groot», 2 «Groot», Groot (2), Groot.stl, el objeto Groot. */
  function named(r) {
    const list = all(), strip = s => flat(s).replace(/^#/, '').replace(/\.(stl|3mf|obj|step|stp|amf)$/, ''), f = strip(r);
    const direct = list.find(o => String(o.id) === f) ?? list.find(o => flat(o.name) === flat(r)) ?? list.find(o => strip(o.name) === f);
    if (direct) return direct;
    const g = f.replace(/^(?:(?:el|la|los|las|un|una|mi|este|esta|ese|esa)\s+)?(?:(?:objeto|pieza|modelo|figura|id|numero|object)\b[\s:#=]*)?/, '').trim();
    const m = /^(\d+)\s*[:,.\-·(]*\s*(.+?)\)?$/.exec(g) ?? (x => x && [x[0], x[2], x[1]])(/^(.+?)\s*[(\[#]\s*(?:id\s*)?(\d+)\s*[)\]]?$/.exec(g));
    if (m) { const o = list.find(o => String(o.id) === m[1]); if (o && (flat(o.name).includes(m[2].trim()) || m[2].includes(flat(o.name)))) return o; }
    return g && g !== f ? list.find(o => String(o.id) === g) ?? list.find(o => strip(o.name) === g) : undefined;
  }
  /** «la pieza» o «el objeto» a secas: lo seleccionado o lo único que haya. */
  const VAGUE = /^(?:(?:el|la|mi|este|esta|ese|esa) )?(?:objeto|pieza|modelo|figura|figurita|munec[oa]|personaje|estatua|busto|juguete|object|model|actual|current|este|esta|ese|esa)$/;
  const names = () => all().length ? `Hay: ${all().map(o => `${o.id} «${o.name}»`).join(', ')}.` : 'No hay ningún objeto abierto.';
  function objects(ref, fallback = 'auto') {
    const list = all();
    if (ref == null || ref === '' || VAGUE.test(flat(ref)) && !all().some(o => flat(o.name) === flat(ref))) {
      if (ctx.selection.length) return ctx.selection.map(id => list.find(o => o.id === id));
      if (list.length === 1 || fallback === 'all' && list.length) return [...list];
      throw `Indica qué objeto. ${names()}`;
    }
    const whole = flat(ref);
    if (/^(todos?|todas?|all|\*)$/.test(whole)) { if (!list.length) throw names(); return [...list]; }
    if (/^(cama|plate|la cama)$/.test(whole)) { const l = list.filter(o => o.plate === ctx.project.active); if (!l.length) throw 'La cama en uso está vacía.'; return l; }
    if (/^(selecci\w*|selected|selection)$/.test(whole)) { if (!ctx.selection.length) throw `No hay nada seleccionado. ${names()}`; return ctx.selection.map(id => list.find(o => o.id === id)); }
    const exact = named(ref);
    if (exact) return [exact];
    const found = String(ref).split(',').map(r => r.trim()).filter(Boolean).map(r => {
      const f = flat(r).replace(/^#/, ''), o = named(r);
      if (o) return o;
      const like = list.filter(o => flat(o.name).includes(f));
      if (like.length === 1) return like[0];
      throw like.length ? `Hay ${like.length} objetos que se llaman parecido a «${r}»: usa su id. ${names()}` : `No encuentro «${r}». ${names()}`;
    });
    return [...new Set(found)];
  }
  const object = ref => { const l = objects(ref); if (l.length > 1) throw `Esta herramienta trabaja con un solo objeto. ${names()}`; return l[0]; };
  function part(o, ref) {
    const f = flat(ref), p = o.parts.find(p => String(p.id) === f) ?? o.parts.find(p => flat(p.name) === f) ?? o.parts.find(p => flat(p.name).includes(f));
    if (!p) throw `«${o.name}» no tiene la parte «${ref}». Tiene: ${o.parts.map(p => `${p.id} «${p.name}»`).join(', ')}.`;
    return p;
  }
  function plate(n) {
    if (n == null) return ctx.project.active;
    if (!Number.isInteger(n) || n < 1 || n > ctx.project.plates.length) throw `No existe la cama ${n}. Hay ${ctx.project.plates.length}.`;
    return n - 1;
  }
  const plates = ref => /^(tod[ao]s?|all|\*)$/.test(flat(ref ?? '')) ? ctx.project.plates.map((_, i) => i).filter(ctx.can) : [plate(ref == null ? null : Math.round(number(ref)))];
  const free = () => { if (ctx.project.pending) throw `Hay una vista previa sin confirmar: «${ctx.project.pending}». Aplícala o cancélala con slicer_history.`; };

  // ───────────── Descripciones ─────────────
  const size = o => o.bounds ? o.bounds.max.map((v, i) => round(v - o.bounds.min[i])) : null;
  const center = o => o.bounds.max.map((v, i) => (v + o.bounds.min[i]) / 2);
  /** Los informes de malla van sin la escala del objeto. */
  const bulk = (o, parts = o.parts.filter(p => p.kind === 'solid')) => { const m = o.matrix; return Math.abs(m[0] * (m[5] * m[10] - m[6] * m[9]) - m[4] * (m[1] * m[10] - m[2] * m[9]) + m[8] * (m[1] * m[6] - m[2] * m[5])) * parts.reduce((s, p) => s + p.report.volumeMm3, 0) / 1000; };
  const defects = p => p.report.openEdges + p.report.nonManifoldEdges + p.report.flippedEdges;
  const brief = o => ({ id: o.id, name: o.name, plate: o.plate + 1, sizeMm: size(o), ...(ctx.selection.includes(o.id) ? { selected: true } : {}), ...(o.parts.some(p => p.kind === 'solid' && !p.report.watertight) ? { openMesh: true } : {}) });
  const stats = i => { const s = ctx.slices[i]; return s && { plate: i + 1, timeMin: Math.round(s.stats.timeS / 60), grams: round(s.stats.filamentG, 1), meters: round(s.stats.filamentMm / 1000), layers: s.stats.layers, ...(s.stats.cost > 0 ? { cost: round(s.stats.cost) } : {}), ...(s.stats.changes ? { filamentChanges: s.stats.changes, purgedGrams: round(s.stats.purgedG, 1) } : {}), warnings: s.warnings }; };
  function status() {
    const p = ctx.project, s = ctx.settings;
    return {
      file: ctx.title, savedAs: ctx.saved || null, unsavedChanges: p.dirty, page: ctx.tab, pendingPreview: p.pending,
      plates: p.plates.map((n, i) => ({ number: i + 1, name: n || undefined, active: i === p.active || undefined, objects: all().filter(o => o.plate === i).length, sliced: stats(i), test: p.plateTest[i] ?? undefined })),
      objects: all().slice(0, 60).map(brief), ...(all().length > 60 ? { more: all().length - 60 } : {}),
      printer: s.printer.name, bedMm: [s.printer.bedX, s.printer.bedY, s.printer.maxZ], nozzleMm: s.printer.nozzleDiameter, filament: s.filament.name, process: s.process.name,
      settings: Object.fromEntries(['layerHeight', 'wallLoops', 'infillDensity', 'infillPattern', 'support', 'brimWidth'].map(k => [k, s.process[k]])), nozzleTemp: s.filament.nozzleTemp, bedTemp: s.filament.bedTemp,
      undo: p.undo, redo: p.redo,
    };
  }
  const after = (done, list) => ({ done, objects: (list ?? []).map(o => all().find(x => x.id === o.id)).filter(Boolean).map(brief), ...(ctx.project.pending ? { pendingPreview: ctx.project.pending } : {}) });

  // ───────────── Ajustes ─────────────
  const SECTIONS = { process: 'PROCESS', filament: 'FILAMENT', printer: 'PRINTER' };
  const EXTRA = { filament: { startGcode: 'G-code al empezar', endGcode: 'G-code al terminar' }, printer: { startGcode: 'G-code de inicio', endGcode: 'G-code final', beforeLayerGcode: 'G-code antes de cambiar de capa', layerGcode: 'G-code al cambiar de capa', pauseGcode: 'G-code de pausa', changeGcode: 'G-code de cambio de filamento' }, process: {} };
  /** Todos los ajustes de un grupo: clave, nombre, unidad u opciones y ayuda. */
  function table(section) {
    const out = [];
    for (const [group, list] of Object.entries(ctx[SECTIONS[section]])) {
      let sub = '';
      for (const d of list) { if (typeof d === 'string') { sub = d; continue; } if (d[0] !== 'name') out.push({ key: d[0], label: d[1], unit: d[2], hint: d[4], group: sub ? `${group} · ${sub}` : group }); }
    }
    for (const [key, label] of Object.entries(EXTRA[section])) out.push({ key, label, group: 'G-code' });
    return out;
  }
  /** Cómo se suelen llamar los ajustes al hablar. */
  const ALIAS = { relleno: 'infillDensity', hueco: 'infillDensity', hueca: 'infillDensity', dentro: 'infillDensity', interior: 'infillDensity', macizo: 'infillDensity', maciza: 'infillDensity', densidad: 'infillDensity', 'densidad de relleno': 'infillDensity', 'patron de relleno': 'infillPattern', 'patron': 'infillPattern', paredes: 'wallLoops', perimetros: 'wallLoops', capa: 'layerHeight', 'altura de capa': 'layerHeight', soporte: 'support', soportes: 'support', borde: 'brimWidth', brim: 'brimWidth', falda: 'skirtLoops', balsa: 'raftLayers', planchado: 'ironing', costura: 'seam', temperatura: 'nozzleTemp', 'temperatura de boquilla': 'nozzleTemp', cama: 'bedTemp', placa: 'bedTemp', 'temperatura de cama': 'bedTemp', 'temperatura de la cama': 'bedTemp', ventilador: 'fanPercent', flujo: 'flowRatio', torre: 'primeTower', 'piel rugosa': 'fuzzySkin',
    // Como los llaman los modelos.
    wallthickness: 'wallLoops', wallcount: 'wallLoops', walls: 'wallLoops', wall: 'wallLoops', perimeters: 'wallLoops', infill: 'infillDensity', density: 'infillDensity', layer: 'layerHeight', temperature: 'nozzleTemp', nozzletemperature: 'nozzleTemp', bedtemperature: 'bedTemp', supports: 'support', fan: 'fanPercent' };
  const value = (obj, key) => { const [k, i] = key.split('.'); return i == null ? obj[k] : obj[k]?.[i]; };
  function locate(name, section) {
    const f = flat(name), order = section ? [section] : ['process', 'filament', 'printer'];
    const every = order.flatMap(s => table(s).map(d => ({ ...d, section: s })));
    const hit = every.find(d => d.key === name) ?? every.find(d => flat(d.key) === f) ?? every.find(d => d.key === (ALIAS[f] ?? ctx.manual?.keyOf(f)));
    if (hit) return hit;
    const same = every.filter(d => flat(d.label) === f);
    if (same.length === 1) return same[0];
    const like = every.filter(d => flat(`${d.group} ${d.label}`).includes(f) || flat(d.key).includes(f));
    if (like.length === 1) return like[0];
    const words = f.split(/\s+/).filter(w => w.length > 3), hint = like.length ? like : every.filter(d => words.some(w => flat(`${d.group} ${d.label}`).includes(w.slice(0, 5))));
    throw `No existe el ajuste «${name}».${hint.length ? ` Parecidos: ${hint.slice(0, 12).map(d => `${d.key} (${d.group} · ${d.label})`).join(', ')}.` : ' Búscalo con slicer_settings_get.'}`;
  }
  function parse(d, raw, now) {
    if (typeof now === 'boolean') return truth(raw);
    if (d.unit && typeof d.unit === 'object') {
      const f = flat(raw), hit = Object.entries(d.unit).find(([k, t]) => flat(k) === f || flat(t) === f);
      if (hit) return hit[0];
      if (d.key === 'support' && typeof raw === 'boolean') return raw ? 'everywhere' : 'none';
      throw `${d.label} (${d.key}) admite: ${Object.entries(d.unit).map(([k, t]) => `${k} (${t})`).join(', ')}.`;
    }
    if (typeof now === 'string') return String(raw);
    const n = /^\s*([\d.,]+)\s*\*\s*nozzle\s*$/.exec(raw);
    return n ? round(number(n[1]) * ctx.settings.printer.nozzleDiameter, 3) : number(raw);
  }
  const put = (obj, key, v) => { const [k, i] = key.split('.'); if (i == null) obj[k] = v; else obj[k][i] = v; };
  const shown = (d, v) => d.unit && typeof d.unit === 'object' ? d.unit[v] ?? v : typeof v === 'boolean' ? (v ? 'sí' : 'no') : typeof v === 'string' && /\D$/.test(v) ? v : `${v}${d.unit ? ` ${d.unit}` : ''}`;
  function level(a) {
    const scope = a.scope ?? 'global', p = ctx.project;
    if (scope === 'global') return null;
    if (scope === 'plate') { const i = plate(a.plate); return { scope, target: { type: 'plate', plate: i }, own: p.plateProcess[i], name: `la cama ${i + 1}` }; }
    const o = object(a.object);
    if (scope === 'object') return { scope, target: { type: 'object', id: o.id }, own: o.process, name: `«${o.name}»` };
    if (a.part == null) throw 'Indica la parte.';
    const q = part(o, a.part);
    return { scope, target: { type: 'part', id: q.id }, own: q.process, name: `«${q.name}»` };
  }

  // ───────────── Superficie ─────────────
  /** Punto de la pieza que se ve primero desde un lado, cerca del centro de esa cara. */
  async function touch(o, side, dx = 0, dy = 0) {
    const n = SIDES[side], c = center(o), half = size(o).map(v => v / 2), axis = n.findIndex(v => v);
    // Derecha y arriba de la cara, vista de frente.
    const right = { top: [1, 0, 0], bottom: [1, 0, 0], front: [1, 0, 0], back: [-1, 0, 0], left: [0, -1, 0], right: [0, 1, 0] }[side], up = axis === 2 ? [0, side === 'top' ? 1 : -1, 0] : [0, 0, 1];
    const tris = [];
    for (const p of o.parts.filter(p => p.kind === 'solid')) {
      const a = new Float32Array(await invoke('part_mesh', { id: p.id }));
      for (let i = 0; i < a.length; i += 9) tris.push([p, i / 9, ...[0, 3, 6].map(k => point(o.matrix, [a[i + k], a[i + k + 1], a[i + k + 2]]))]);
    }
    const [u, v] = [0, 1, 2].filter(k => k !== axis);
    const probe = (x, y) => {
      let best = null;
      for (const [p, i, A, B, C] of tris) {
        const d = (B[u] - A[u]) * (C[v] - A[v]) - (B[v] - A[v]) * (C[u] - A[u]);
        if (Math.abs(d) < 1e-12) continue;
        const s = ((x - A[u]) * (C[v] - A[v]) - (y - A[v]) * (C[u] - A[u])) / d, t = ((B[u] - A[u]) * (y - A[v]) - (B[v] - A[v]) * (x - A[u])) / d;
        if (s < -1e-9 || t < -1e-9 || s + t > 1 + 1e-9) continue;
        const w = A[axis] + s * (B[axis] - A[axis]) + t * (C[axis] - A[axis]), depth = w * n[axis];
        if (!best || depth > best.depth) {
          const e = [0, 1, 2].map(k => B[k] - A[k]), f = [0, 1, 2].map(k => C[k] - A[k]), m = [e[1] * f[2] - e[2] * f[1], e[2] * f[0] - e[0] * f[2], e[0] * f[1] - e[1] * f[0]], l = Math.hypot(...m) || 1;
          const at = []; at[u] = x; at[v] = y; at[axis] = w;
          best = { depth, part: p, tri: i, point: at, normal: m.map(q => q / l) };
        }
      }
      // Una pieza reflejada tiene las normales del revés.
      if (best && best.normal[axis] * n[axis] < 0) best.normal = best.normal.map(q => -q);
      return best;
    };
    const at = c.map((q, k) => q + right[k] * dx + up[k] * dy);
    for (let r = 0; r <= 6; r++) for (let k = 0; k < (r ? 12 : 1); k++) {
      const a = k * Math.PI / 6, hit = probe(at[u] + Math.cos(a) * half[u] * r / 7, at[v] + Math.sin(a) * half[v] * r / 7);
      if (hit) return hit;
    }
    throw 'No hay superficie en ese lado de la pieza.';
  }

  // ───────────── Interfaz ─────────────
  let refs = [];
  const visible = e => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== 'hidden'; };
  /** Permisos y envíos: solo la persona. */
  const guarded = e => !!e.closest('#slicy-panel,#slicy-ask,#link-page,#send,[data-person]');
  const label = e => (e.getAttribute('aria-label') || e.title || (e.labels?.[0]?.innerText ?? '') || e.innerText || e.placeholder || '').replace(/\s+/g, ' ').trim().slice(0, 90);
  const press = e => { if (e.disabled) throw 'Ese botón está desactivado ahora.'; e.click(); };
  const settle = async () => { for (let i = 0; i < 1200 && (i < 3 || ctx.busy); i++) await new Promise(r => setTimeout(r, 60)); };

  const RUN = {
    status: () => status(),
    guide: a => { const g = catalog.guide; return a.topic ? g[a.topic] : `${g.inicio}\n\nTemas: ${Object.keys(g).join(', ')}.`; },
    project: a => {
      const list = a.object ? objects(a.object) : all(), p = ctx.project;
      return {
        plates: p.plates.map((n, i) => ({ number: i + 1, name: n || undefined, ownSettings: p.plateProcess[i], events: p.plateEvents[i], test: p.plateTest[i] ?? undefined })),
        palette: p.palette.map((color, i) => ({ filament: i + 1, color })),
        objects: list.map(o => ({
          ...brief(o), centerMm: o.bounds ? center(o).map(v => round(v)) : null, bottomMm: o.bounds ? round(o.bounds.min[2]) : null, analysis: { class: o.analysis.class, message: o.analysis.message, filaments: o.analysis.filaments }, ownSettings: o.process, variableLayers: o.heights.length > 0,
          parts: o.parts.map(q => ({ id: q.id, name: q.name, kind: q.kind, filament: q.filament, triangles: q.report.triangles, volumeCm3: round(bulk(o, [q])), closed: q.report.watertight, defects: defects(q), ownSettings: q.process, painted: ['color', 'support', 'seam', 'fuzzy', 'texture'].filter((_, i) => q.paint[i]) })),
        })),
        pendingPreview: p.pending,
      };
    },
    diagnose: a => review(a.object ? { ...ctx, project: { ...ctx.project, objects: [object(a.object)] }, settings: ctx.settings, slices: ctx.slices } : ctx).map(({ title, text, chips }) => ({ title, text, options: chips.filter(c => c.plan).map(c => ({ label: c.label, calls: c.plan })) })),
    measure: a => {
      const x = object(a.a), grams = o => round(bulk(o) * ctx.settings.filament.density, 1);
      const one = o => ({ id: o.id, name: o.name, sizeMm: size(o), centerMm: center(o).map(v => round(v)), volumeCm3: round(bulk(o)), solidGrams: grams(o) });
      if (a.b == null) return one(x);
      const y = object(a.b), gap = [0, 1, 2].map(k => round(Math.max(0, x.bounds.min[k] - y.bounds.max[k], y.bounds.min[k] - x.bounds.max[k])));
      return { a: one(x), b: one(y), boxGapMm: { x: gap[0], y: gap[1], z: gap[2], total: round(Math.hypot(...gap)) }, centerDistanceMm: round(Math.hypot(...center(x).map((v, k) => v - center(y)[k]))) };
    },
    files: async a => { const l = await invoke('find_files', { text: a.text ?? '', folder: a.folder ?? null }); return l.length ? l.map(([path, bytes]) => ({ path, kb: Math.round(bytes / 1024) })) : 'No he encontrado ningún archivo.'; },
    open: async a => {
      const list = a.paths ?? (a.path ? [a.path] : []);
      if (!list.length) throw 'Indica la ruta del archivo. slicer_files ayuda a encontrarla.';
      if (list.some(p => !/\.(gcode|gco|g|nc)$/i.test(p))) free();
      const before = new Set(all().map(o => o.id));
      await ctx.importPaths(list);
      const made = all().filter(o => !before.has(o.id));
      return ctx.opened && !made.length ? { done: `Abierto «${ctx.opened.name}» en el visor.`, layers: ctx.opened.layers.length, timeMin: Math.round(ctx.opened.timeS / 60) } : after(`Añadidos ${made.length} objetos.`, made);
    },
    save: async a => {
      const path = a.path ?? ctx.saved;
      if (!path) throw 'Indica la ruta completa del archivo, terminada en .3mf.';
      if (path !== ctx.saved && !a.overwrite && await invoke('path_exists', { path })) throw `Ya existe «${path}». Repite con overwrite=true solo si la persona quiere sustituirlo.`;
      free();
      await ctx.saveTo(path);
      return `Proyecto guardado en ${path}`;
    },
    new: async a => {
      if (ctx.project.dirty && !a.discard) throw 'Hay cambios sin guardar. Guárdalos con slicer_save o repite con discard=true si la persona quiere perderlos.';
      if (ctx.project.pending) await ctx.cancel();
      await ctx.renew();
      return 'Proyecto nuevo.';
    },
    export: async a => {
      const jobs = [], dir = p => p.replace(/[\\/]+$/, ''), safe = s => s.replace(/[<>:"/\\|?*·]/g, '-');
      if (a.kind === 'stl') {
        const list = objects(a.objects, 'all');
        for (const o of list) jobs.push([list.length > 1 ? `${dir(a.path)}\\${safe(o.name)}-${o.id}.stl` : a.path, path => invoke('export_stl', { id: o.id, path })]);
      } else {
        const list = plates(a.plate);
        if (!list.length) throw 'No hay nada que laminar.';
        for (const i of list) { await ctx.slicePlate(i); jobs.push([list.length > 1 ? `${dir(a.path)}\\${safe(ctx.fileName())}-cama${i + 1}.gcode` : a.path, path => invoke('export_gcode', { plate: i, path, thumbnails: ctx.thumbnails(i) })]); }
      }
      if (!a.overwrite) for (const [path] of jobs) if (await invoke('path_exists', { path })) throw `Ya existe «${path}». Repite con overwrite=true solo si la persona quiere sustituirlo.`;
      for (const [path, go] of jobs) await go(path);
      return { done: 'Exportado', files: jobs.map(j => j[0]) };
    },
    history: async a => {
      if (a.action === 'apply') { if (!ctx.project.pending) throw 'No hay ninguna vista previa pendiente.'; const t = ctx.project.pending; await ctx.commit(); return after(`Aplicado: ${t}`, all()); }
      if (a.action === 'cancel') { if (!ctx.project.pending) throw 'No hay ninguna vista previa pendiente.'; const t = ctx.project.pending; await ctx.cancel(); return `Cancelado: ${t}`; }
      free();
      const done = [];
      for (let i = 0; i < Math.min(50, Math.max(1, a.times ?? 1)); i++) { const what = ctx.project[a.action]; if (!what) break; await ctx.act({ type: a.action }); done.push(what); }
      if (!done.length) throw a.action === 'undo' ? 'No hay nada que deshacer.' : 'No hay nada que rehacer.';
      return after(`${a.action === 'undo' ? 'Deshecho' : 'Rehecho'}: ${done.join(', ')}`, all());
    },
    select: a => {
      if (/^(ningun\w*|nada|none)$/.test(flat(a.objects))) { ctx.select([]); return 'Selección vacía.'; }
      const list = objects(a.objects), o = list[0];
      ctx.select(list.map(o => o.id), a.part == null ? null : o.parts.indexOf(part(o, a.part)));
      return after('Seleccionado', list);
    },
    transform: async a => {
      free();
      const list = objects(a.objects), uniform = a.uniform ?? true, bed = ctx.settings.printer, AXES3 = ['width', 'depth', 'height'];
      // Una medida a cero, o igual a la que ya tiene, no pide nada.
      const same = (k, o) => Math.abs(a[k] - size(o)[AXES3.indexOf(k)]) < 0.06;
      let sized = AXES3.filter(k => a[k]), scale = a.scale || null;
      if (sized.length > 1 || scale) { const left = sized.filter(k => !list.every(o => same(k, o))); if (left.length || scale) sized = left; }
      if (scale && sized.length) throw 'Usa la escala o una medida, no las dos a la vez.';
      if (sized.length > 1 && uniform && a.uniform === true) throw 'Con varias medidas a la vez la pieza se deforma: usa uniform=false o una sola medida.';
      if (sized.some(k => a[k] < 0) || scale < 0) throw 'La medida debe ser mayor que cero.';
      const moved = ['move_x', 'move_y', 'move_z'].map(k => a[k] ?? 0), spin = ['x', 'y', 'z'].map(k => a[`rotate_${k}`] ?? 0);
      if (a.plate != null) { const n = plate(a.plate), off = list.filter(o => o.plate !== n); if (off.length) await ctx.act({ type: 'moveToPlate', plate: n, arrange: false, items: off.map(o => [o.id, o.matrix]) }); }
      const fresh = o => all().find(x => x.id === o.id), fits = o => room(fresh(o), ctx.settings) >= 0.999;
      // «Que quepa» solo encoge lo que no cabe; si además se da una medida, manda la medida.
      const shrink = !!a.fit && !scale && !sized.length && list.some(o => !fits(o));
      const shape = scale || sized.length || shrink || spin.some(Boolean) || a.mirror, place = a.position || a.center || a.fit || moved.some(Boolean);
      if (!shape && !place && a.drop == null && a.plate == null) throw 'Indica qué cambiar: escala, medida, giro o posición.';
      const high = a.drop !== true && (a.drop === false || moved[2] || a.position && a.position[2] > 0), tied = shape && place && !high && !spin.some(Boolean);
      const goal = o => { const c = center(o); return a.position ? [a.position[0], a.position[1], a.position[2] + c[2] - o.bounds.min[2]] : a.center || a.fit ? [bed.bedX / 2, bed.bedY / 2, c[2]] : c; };
      if (shape) await ctx.act({ type: 'setMatrices', drop: true, items: list.map(o => {
        const c = center(o), now = size(o);
        let k = [1, 1, 1].map(() => scale ?? (shrink ? Math.min(1, Math.floor(room(o, ctx.settings) * 980) / 1000) : 1));
        if (sized.length === 1 && uniform) { const i = ['width', 'depth', 'height'].indexOf(sized[0]); k = k.map(() => a[sized[0]] / now[i]); }
        else sized.forEach(s => { const i = ['width', 'depth', 'height'].indexOf(s); k[i] = a[s] / now[i]; });
        if (new Set(k.map(v => round(v, 6))).size > 1) {
          const cols = [0, 4, 8].map(i => o.matrix.slice(i, i + 3)), straight = cols.every(v => v.filter(x => Math.abs(x) > 1e-4 * Math.hypot(...v)).length === 1);
          if (!straight) throw `«${o.name}» está girada y no se puede deformar en un solo eje: usa una medida uniforme.`;
        }
        let m = stretch(k);
        if (a.mirror) m = mul(stretch([0, 1, 2].map(i => i === AXIS[a.mirror] ? -1 : 1)), m);
        spin.forEach((d, i) => { if (d) m = mul(turn(i, d), m); });
        // Escalar y colocar es un solo paso del historial. Al girar hay que medir antes la pieza ya girada.
        return [o.id, mul(tied ? shift(goal(o).map((v, i) => i < 2 ? v - c[i] + moved[i] : 0)) : shift([0, 0, 0]), mul(around(c, m), o.matrix))];
      }) });
      if (!tied && (place || a.drop === true)) {
        await ctx.act({ type: 'setMatrices', drop: !high, items: list.map(({ id }) => {
          const o = all().find(o => o.id === id), c = center(o);
          return [id, mul(shift(goal(o).map((v, i) => v - c[i] + moved[i])), o.matrix)];
        }) });
      }
      const big = list.filter(o => !fits(o));
      return { ...after(shrink ? 'Reducida para que quepa y centrada' : a.fit && !sized.length && !scale ? 'Ya cabía: la he centrado' : 'Hecho', list), ...(big.length ? { warnings: [`${big.map(o => `«${o.name}»`).join(', ')} no cabe en la impresora, que admite ${bed.bedX} × ${bed.bedY} × ${bed.maxZ} mm.`] } : {}) };
    },
    object: async a => {
      free();
      const list = objects(a.objects), ids = list.map(o => o.id);
      switch (a.action) {
        case 'delete': await ctx.act({ type: 'delete', ids }); return after(`Eliminado: ${list.map(o => `«${o.name}»`).join(', ')}. Se puede deshacer.`, all());
        case 'duplicate': { const copies = Math.min(200, Math.max(1, a.copies ?? 1)), old = new Set(all().map(o => o.id)); for (const id of ids) await ctx.act({ type: 'duplicate', id, copies }); return after(`${copies === 1 ? '1 copia' : `${copies} copias`} de ${list.map(o => `«${o.name}»`).join(', ')}`, all().filter(o => !old.has(o.id)).slice(0, 30)); }
        case 'rename': if (!a.name) throw 'Indica el nombre nuevo.'; await ctx.act({ type: 'rename', id: object(a.objects).id, name: a.name }); return after('Nombre cambiado', list);
        case 'split': for (const id of ids) await ctx.act({ type: 'split', id }); return after('Dividido en objetos', all());
        case 'group': if (ids.length < 2) throw 'Para agrupar hacen falta dos objetos o más.'; await ctx.act({ type: 'group', ids }); return after('Agrupados', all());
        case 'repair': {
          const out = [];
          for (const o of list) {
            if (o.parts.every(p => !defects(p))) { out.push(`«${o.name}» ya era un sólido cerrado.`); continue; }
            const [x, y] = await ctx.act({ type: 'repair', id: o.id }), left = y.openEdges + y.nonManifoldEdges + y.flippedEdges;
            out.push(left ? `«${o.name}»: quedan ${left} defectos de ${x.openEdges + x.nonManifoldEdges + x.flippedEdges}.` : `«${o.name}»: reparada.`);
          }
          return out.join(' ');
        }
        case 'simplify': { const out = []; for (const id of ids) { const [x, y] = await ctx.act({ type: 'simplify', id, keep: (a.keep ?? 50) / 100, maxError: a.max_error ?? 0.05 }); out.push({ id, trianglesBefore: x, trianglesAfter: y }); } return out; }
        case 'orient': for (const id of ids) await ctx.act({ type: 'autoOrient', id }); return after('Orientado con menos voladizo', list);
        case 'filament': if (!a.filament) throw 'Indica el número de filamento.'; for (const o of list) await ctx.act({ type: 'setFilament', id: o.id, part: a.part == null ? null : part(o, a.part).id, filament: a.filament }); return after(`Filamento ${a.filament} asignado`, list);
      }
    },
    add_shape: async a => {
      free();
      const old = new Set(all().map(o => o.id));
      await ctx.act({ type: 'addPrimitive', kind: a.shape });
      let o = all().find(o => !old.has(o.id));
      const now = size(o), want = [a.width || null, a.depth || null, a.height || null];
      if (want.some(v => v != null)) {
        if (want.some(v => v != null && v <= 0)) throw 'La medida debe ser mayor que cero.';
        // En una forma redonda, un solo diámetro vale para los dos ejes.
        if (a.shape !== 'cube') { want[0] ??= want[1]; want[1] ??= want[0]; if (['sphere'].includes(a.shape)) want[2] ??= want[0]; }
        await ctx.act({ type: 'setMatrices', drop: true, items: [[o.id, mul(around(center(o), stretch(want.map((v, i) => v == null ? 1 : v / now[i]))), o.matrix)]] });
      }
      if (a.name) await ctx.act({ type: 'rename', id: o.id, name: a.name });
      ctx.select([o.id]);
      return after('Añadido', [o]);
    },
    add_text: async a => {
      free();
      if (!a.text && !a.svg) throw 'Indica el texto o la ruta de un SVG.';
      let font = null;
      if (a.font) {
        if (/[\\/]/.test(a.font)) font = a.font;
        else { const f = (await invoke('fonts')).find(([n]) => flat(n).includes(flat(a.font))); if (!f) throw `No hay ninguna fuente instalada que se llame «${a.font}».`; font = f[1]; }
      }
      const o = a.object == null && (!a.face && !a.effect || !all().length) ? null : object(a.object), effect = a.effect ?? 'raised';
      const source = a.svg ? { type: 'svg', path: a.svg, width: a.size ?? null } : { type: 'text', text: a.text, font, size: a.size ?? 8, spacing: a.spacing ?? 0 };
      const hit = o && await touch(o, a.face ?? 'top', a.offset_x ?? 0, a.offset_y ?? 0), old = new Set(all().map(x => x.id));
      const warn = await ctx.act({ type: 'addRelief', source, relief: { face: hit ? { id: o.id, point: hit.point, normal: hit.normal } : null, depth: a.depth ?? 1, embed: 0.5, turn: a.turn ?? 0, kind: hit ? { raised: 'solid', engraved: 'negative', modifier: 'modifier' }[effect] : 'solid' } });
      return { ...after(hit ? `Añadido sobre «${o.name}»` : 'Añadido como objeto suelto', hit ? [o] : all().filter(x => !old.has(x.id))), warnings: warn };
    },
    part: async a => {
      free();
      const o = object(a.object);
      let q = a.action === 'add' ? null : part(o, a.part ?? (() => { throw `Indica la parte: ${o.parts.map(p => `${p.id} «${p.name}»`).join(', ')}.`; })());
      if (a.action === 'kind') { if (!a.kind) throw 'Indica el tipo.'; await ctx.act({ type: 'setPartKind', id: q.id, kind: a.kind }); return RUN.project({ object: String(o.id) }).objects[0]; }
      if (a.action === 'delete') { await ctx.act({ type: 'deletePart', id: q.id }); return after('Parte quitada', [o]); }
      if (a.action === 'add') { await ctx.act({ type: 'addPart', id: o.id, shape: a.shape ?? 'cube', kind: a.kind ?? 'modifier' }); q = all().find(x => x.id === o.id).parts.at(-1); }
      if (a.size || a.position) {
        // La matriz de la parte se aplica en coordenadas del objeto.
        const m = all().find(x => x.id === o.id).matrix, v = new Float32Array(await invoke('part_mesh', { id: q.id })), lo = [1e9, 1e9, 1e9], hi = [-1e9, -1e9, -1e9];
        for (let i = 0; i < v.length; i += 3) point(m, [v[i], v[i + 1], v[i + 2]]).forEach((x, k) => { lo[k] = Math.min(lo[k], x); hi[k] = Math.max(hi[k], x); });
        const c = lo.map((x, k) => (x + hi[k]) / 2), k = a.size ? a.size.map((s, i) => s / (hi[i] - lo[i])) : [1, 1, 1];
        if (k.some(x => !(x > 0))) throw 'Las medidas deben ser mayores que cero.';
        await ctx.act({ type: 'transformPart', id: q.id, matrix: mul(inverse(m), mul(mul(shift((a.position ?? c)), mul(stretch(k), shift(c.map(x => -x)))), m)) });
      } else if (a.action === 'transform') throw 'Indica size o position.';
      const list = RUN.project({ object: String(o.id) }).objects[0];
      ctx.select([o.id]);
      return list;
    },
    cut: async a => {
      free();
      const o = object(a.object), axis = AXIS[a.axis ?? 'z'], c = center(o), s = size(o), at = a.at ?? s[axis] / 2;
      if (!a.point && (at <= 0 || at >= s[axis])) throw `El corte debe quedar entre 0 y ${s[axis]} mm.`;
      const spec = { point: a.point ?? c.map((v, i) => i === axis ? o.bounds.min[i] + at : v), normal: a.normal ?? [0, 1, 2].map(i => +(i === axis)), keep: a.keep ?? 'both', lay: a.lay ?? true, connectors: [],
        connector: { kind: a.connector_kind ?? 'plug', shape: a.connector_shape ?? 'circle', diameter: a.diameter ?? 6, depth: a.depth ?? 6, clearance: a.clearance ?? ctx.clearance(), taper: false } };
      const warn = [];
      if (a.connectors > 0) {
        const { spots } = await ctx.act({ type: 'previewCut', id: o.id, spec, count: Math.min(50, a.connectors) });
        if (!spots.length) throw 'No cabe ningún conector de ese tamaño en el corte: usa uno más pequeño.';
        if (spots.length < a.connectors) warn.push(`Solo caben ${spots.length} conectores.`);
        spec.connectors = spots;
      }
      const old = new Set(all().map(x => x.id));
      warn.push(...await ctx.act({ type: 'cutPlane', id: o.id, spec }, null, 'Cortando…'));
      return { ...after('Cortado', all().filter(x => !old.has(x.id) || x.id === o.id)), warnings: warn };
    },
    boolean: async a => { free(); const [x, y] = [object(a.a), object(a.b)], old = new Set(all().map(o => o.id)); await ctx.act({ type: 'boolean', a: x.id, b: y.id, op: a.op }, null, 'Combinando…'); return after('Combinados', all().filter(o => !old.has(o.id) || o.id === x.id)); },
    split_colors: async a => {
      free();
      const o = object(a.object ?? (ctx.selection.length ? null : (all().find(o => o.analysis.class === 'discreteColorVolumes') ?? all().find(o => o.analysis.class === 'paintedSurface'))?.id));
      if (o.analysis.class === 'paintedSurface') {
        const spec = { depth: a.depth ?? 2, clearance: a.clearance ?? 0.15, minWidth: a.min_width ?? 1.6, pins: a.pins ?? true, keepOriginal: a.keep_original ?? true };
        const r = await ctx.act({ type: 'proposeInlay', id: o.id, spec, check: !!a.check }, null, a.check ? 'Mirando qué se puede separar…' : 'Convirtiendo la pintura en piezas…');
        const sum = { pieces: r.pieces, pins: r.pins, separablePercent: Math.round(r.keptMm2 / Math.max(r.paintedMm2, 1e-9) * 100), zonesTooSmall: r.leftOut, scales: r.scales.map(([scale, share]) => ({ scale, separablePercent: Math.round(share * 100), heightMm: round(size(o)[2] * scale, 0) })) };
        if (a.check) return sum;
        if (a.apply ?? true) {
          await ctx.commit();
          const body = all().find(x => x.name === `${o.name} · cuerpo`);
          if (body) await ctx.selectPlate(body.plate);
        } else ctx.explode(18);
        const old = new Set([o.id]);
        return { ...after(`${r.pieces} piezas para pegar y el cuerpo con sus huecos. Cada color está en su propia cama`, all().filter(x => !old.has(x.id)).slice(0, 3)), ...sum, scales: undefined, warnings: [`Se separa el ${sum.separablePercent} % de lo pintado.`, r.pieces >= 40 && `Son muchas piezas para pegar${r.pieces >= 150 ? ' (150 es el máximo)' : ''}: si sube el ancho mínimo, saldrán menos y más grandes.`, r.leftOut && `${r.leftOut} zonas eran demasiado finas o pequeñas y se quedan en el cuerpo.`, r.body.openEdges + r.body.nonManifoldEdges > 0 && 'El cuerpo conserva algún defecto de la malla original.'].filter(Boolean) };
      }
      if (a.check) return { separable: o.analysis.class === 'discreteColorVolumes', message: o.analysis.message };
      if (o.analysis.class !== 'discreteColorVolumes') throw o.analysis.message;
      const reports = await ctx.act({ type: 'proposeSeparation', id: o.id, resolveOverlaps: a.resolve_overlaps ?? true }, null, 'Separando por color…');
      if (a.apply ?? true) await ctx.commit(); else ctx.explode(18);
      return { ...after(`${reports.length} piezas`, all()), warnings: reports.flatMap(r => r.warnings), trimmedMm3: round(reports.reduce((s, r) => s + r.trimmedMm3, 0)) };
    },
    joint: async a => {
      free();
      const [x, y] = [object(a.a), object(a.b)];
      const at = await ctx.act({ type: 'findInterface', a: x.id, b: y.id }, null, 'Buscando la zona de contacto…');
      const clearanceMm = a.clearance ?? ctx.clearance(), minWallMm = a.min_wall ?? 1.2, fits = Math.max(0, at.maxRadiusMm * 2 - 2 * (clearanceMm + minWallMm));
      const contact = { contactAreaMm2: round(at.areaMm2), maxDiameterMm: round(fits), clearanceMm, calibrated: ctx.settings.printer.clearances[ctx.settings.filament.material] != null };
      if (a.check) return contact;
      const kind = a.kind ?? (fits >= 10 ? 'threadAcme' : 'pinKeyed'), diameterMm = a.diameter ?? Math.max(2, Math.floor(Math.min(fits * 0.8, 40)));
      const { report } = await ctx.act({ type: 'proposeJoint', a: x.id, b: y.id, spec: { kind, diameterMm, lengthMm: a.length ?? Math.min(12, Math.max(5, diameterMm)), pitchMm: a.pitch ?? (diameterMm >= 14 ? 2.5 : 2), starts: a.starts ?? 1, leadInMm: a.lead_in ?? 1.5, minWallMm, clearanceMm } }, null, 'Creando la unión…');
      if (a.apply ?? true) await ctx.commit(); else ctx.explode(16);
      return { ...after('Unión creada', [x, y]), kind, diameterMm, ...contact, turns: report.indexed ? round(report.indexed.turns) : undefined, warnings: report.warnings };
    },
    texture: async a => {
      if (ctx.project.pending !== 'Aplicar textura') free();
      const o = object(a.object), image = a.image ? await ctx.picture(a.image) : null;
      const spec = { pattern: a.pattern ?? 'knurl', image, repeat: a.repeat ?? true, size: a.size ?? (image ? 30 : 5), depth: a.depth ?? 0.6, turn: a.turn ?? 0, relief: a.direction ?? 'out', projection: a.projection ?? 'box', invert: a.invert ?? false, painted: a.painted ?? false, keepBase: a.keep_base ?? true, keepTop: a.keep_top ?? false, detail: a.detail ?? 0.35 };
      const r = await ctx.act({ type: 'proposeTexture', id: o.id, part: a.part == null ? null : o.parts.indexOf(part(o, a.part)), spec }, null, 'Creando la textura…');
      if (a.apply ?? true) await ctx.commit();
      return { ...after('Textura creada', [o]), triangles: r.triangles, warnings: r.warnings };
    },
    paint: async a => {
      free();
      const list = objects(a.objects), state = a.value ?? 1, stroke = Date.now();
      let parts = list.flatMap(o => a.part == null ? o.parts.filter(p => p.kind === 'solid') : [part(o, a.part)]), tool;
      if (a.channel === 'color' && state > ctx.project.palette.length) throw `Solo hay ${ctx.project.palette.length} filamentos. Añade otro con slicer_filaments.`;
      if (a.zone === 'all') tool = { type: 'all' };
      if (a.zone === 'overhang') tool = { type: 'overhang', angle: a.angle ?? 30 };
      if (a.zone === 'height') { if (a.from_z == null && a.to_z == null) throw 'Indica from_z y to_z.'; tool = { type: 'height', from: a.from_z ?? 0, to: a.to_z ?? 1e4 }; }
      if (a.zone === 'face') { const hit = await touch(object(a.objects), a.face ?? 'top'); parts = [hit.part]; tool = { type: 'smart', tri: hit.tri, angle: a.angle ?? 20 }; }
      if (a.zone === 'relief') tool = { type: 'relief', spec: { width: a.line_width ?? null, sensitivity: a.sensitivity ?? 50, sunken: a.sunken ?? false } };
      await ctx.paint(parts.map(p => p.id), a.channel, tool, state, stroke);
      const notes = [];
      if (a.channel === 'support' && state && ctx.settings.process.support === 'none') notes.push('El ajuste support está en none: actívalo para que se generen.');
      if (a.channel === 'color' && !ctx.settings.printer.multiMaterial) notes.push('La impresora está configurada con un solo filamento: usa slicer_filaments action=multi.');
      return { ...after(state ? 'Pintado' : 'Pintura borrada', list), notes };
    },
    plate: async a => {
      const i = a.action === 'add' || a.action === 'move' ? 0 : plate(a.plate);
      if (a.action === 'select') { await ctx.selectPlate(i); return `Cama ${i + 1} en uso.`; }
      free();
      if (a.action === 'add') await ctx.act({ type: 'addPlate' });
      if (a.action === 'delete') await ctx.act({ type: 'deletePlate', plate: i });
      if (a.action === 'duplicate') await ctx.act({ type: 'duplicatePlate', plate: i });
      if (a.action === 'rename') { if (a.name == null) throw 'Indica el nombre.'; await ctx.act({ type: 'renamePlate', plate: i, name: a.name }); }
      if (a.action === 'arrange') { if (a.plate != null) await ctx.selectPlate(i); await ctx.act({ type: 'arrange' }); }
      if (a.action === 'move') {
        const n = plate(a.plate), list = objects(a.objects).filter(o => o.plate !== n);
        if (!list.length) return `Ya estaba en la cama ${n + 1}.`;
        await ctx.act({ type: 'moveToPlate', plate: n, arrange: true, items: list.map(o => [o.id, o.matrix]) });
      }
      const n = ctx.project.active + 1, name = a.objects == null ? '' : ` ${objects(a.objects).map(o => `«${o.name}»`).slice(0, 4).join(', ')}`;
      return { done: { add: `Cama ${ctx.project.plates.length} añadida`, delete: 'Cama eliminada', duplicate: `Cama ${i + 1} duplicada con todo lo que tenía`, rename: `La cama ${i + 1} se llama ahora «${a.name}»`, arrange: `Piezas distribuidas en la cama ${n}`, move: `Movido${name} a la cama ${a.plate ?? n}` }[a.action] ?? 'Hecho', plates: status().plates };
    },
    layers: async a => {
      free();
      const o = object(a.object);
      if (a.action === 'adapt') await ctx.act({ type: 'adaptHeights', id: o.id, coarse: Math.min(100, Math.max(0, a.coarse ?? 50)) / 100 });
      else if (a.action === 'clear') await ctx.act({ type: 'setHeights', id: o.id, profile: [] });
      else { if (!a.profile?.length) throw 'Indica profile: [[altura, altura de capa], …].'; await ctx.act({ type: 'setHeights', id: o.id, profile: a.profile }); }
      const now = all().find(x => x.id === o.id).heights.map(h => h[1]);
      return now.length ? { done: 'Altura de capa variable', minMm: round(Math.min(...now), 3), maxMm: round(Math.max(...now), 3) } : 'Altura de capa constante.';
    },
    events: async a => {
      const i = plate(a.plate), list = ctx.project.plateEvents[i];
      if (a.action === 'list') return list;
      free();
      if (a.action !== 'clear' && a.z == null) throw 'Indica la altura z.';
      const type = a.kind ?? 'pause';
      if (type === 'custom' && a.action === 'add' && !a.gcode) throw 'Indica el G-code.';
      const next = a.action === 'clear' ? [] : a.action === 'remove' ? list.filter(e => Math.abs(e.z - a.z) > 0.01 || a.kind && e.kind.type !== a.kind) : [...list, { z: a.z, kind: { type, ...(type === 'custom' ? { gcode: a.gcode } : {}) } }];
      await ctx.act({ type: 'setEvents', plate: i, events: next });
      return ctx.project.plateEvents[i];
    },
    settings_get: a => {
      const at = level(a), sections = at ? ['process'] : a.section ? [a.section] : ['process', 'filament', 'printer'], f = a.search && flat(a.search), out = {};
      for (const s of sections) {
        const obj = at ? { ...ctx.settings.process, ...at.own } : ctx.settings[s];
        const list = table(s).filter(d => !f || flat(`${d.group} ${d.label} ${d.key}`).includes(f)).filter(d => !at || ctx.scopes[at.scope].includes(d.key.split('.')[0]));
        if (list.length) out[s] = list.map(d => ({ key: d.key, name: `${d.group} · ${d.label}`, value: value(obj, d.key), ...(typeof d.unit === 'object' ? { options: d.unit } : d.unit ? { unit: d.unit } : {}), ...(d.hint ? { note: d.hint } : {}), ...(at && d.key.split('.')[0] in at.own ? { own: true } : {}) }));
      }
      if (!Object.keys(out).length) throw `Ningún ajuste coincide con «${a.search}».`;
      // Sin filtro, solo claves y valores: la lista completa es muy larga.
      if (!f && !a.section) for (const s in out) out[s] = Object.fromEntries(out[s].map(d => [d.key, d.value]));
      return { profile: { printer: ctx.settings.printer.name, filament: ctx.settings.filament.name, process: ctx.settings.process.name }, ...out };
    },
    settings_set: async a => {
      const at = level(a), list = Object.entries(a.values ?? {}).map(([k, v]) => { const d = locate(k, at ? 'process' : a.section); return { d, v: parse(d, v, value(ctx.settings[d.section], d.key)) }; });
      if (!list.length && !a.reset?.length) throw 'Indica al menos un ajuste.';
      const said = list.map(({ d, v }) => `${d.label}: ${shown(d, v)}`);
      if (at) {
        free();
        const own = structuredClone(at.own);
        for (const k of a.reset ?? []) delete own[locate(k, 'process').key];
        for (const { d, v } of list) {
          if (!ctx.scopes[at.scope].includes(d.key.split('.')[0])) throw `${d.label} no se puede cambiar solo en ${at.name}: es un ajuste general.`;
          const key = d.key.split('.')[0];
          if (d.key.includes('.')) own[key] ??= structuredClone(ctx.settings.process[key]);
          put(own, d.key, v);
        }
        await ctx.act({ type: 'setProcess', target: at.target, process: own });
        return `Cambiado solo en ${at.name}. ${said.join(' · ')}`;
      }
      const next = structuredClone(ctx.settings), before = list.map(({ d }) => shown(d, value(next[d.section], d.key)));
      for (const { d, v } of list) put(next[d.section], d.key, v);
      if (list.some(x => x.d.key === 'nozzleTemp') && !list.some(x => x.d.key === 'nozzleTempFirst')) next.filament.nozzleTempFirst += next.filament.nozzleTemp - ctx.settings.filament.nozzleTemp;
      await ctx.useSettings(next);
      return `Cambiado. ${said.map((t, i) => `${t} (antes ${before[i]})`).join(' · ')}`;
    },
    profile: async a => {
      const L = { printer: 'printers', filament: 'filaments', process: 'processes' }, kinds = a.kind ? [a.kind] : Object.keys(L);
      const list = k => k === 'printer' ? ctx.library.printers : ctx.usable(ctx.library[L[k]], ctx.settings.printer);
      const pick = (k, name) => {
        const f = flat(name), l = list(k), hit = l.find(x => flat(x.name) === f) ?? (k === 'filament' && l.find(x => flat(x.material) === f)) ?? l.filter(x => flat(x.name).includes(f))[0];
        if (!hit) throw `No hay ningún perfil de ${{ printer: 'impresora', filament: 'filamento', process: 'proceso' }[k]} que se llame «${name}». Hay: ${l.slice(0, 30).map(x => x.name).join(', ')}.`;
        return hit;
      };
      const need = () => { if (!a.kind) throw 'Indica kind: printer, filament o process.'; return a.kind; };
      switch (a.action) {
        case 'list': return Object.fromEntries(kinds.map(k => [k, { inUse: ctx.settings[k].name, available: list(k).slice(0, 80).map(x => x.name), own: ctx.library.own[L[k]] }]));
        case 'use': {
          if (!a.name) throw 'Indica el nombre del perfil o el material.';
          // Sin tipo, se prueba en el orden en que suele decirse.
          let k = a.kind, x;
          if (k) x = pick(k, a.name); else for (k of ['filament', 'process', 'printer']) { try { x = pick(k, a.name); break; } catch (e) { if (k === 'printer') throw e; } }
          await ctx.useProfile(k, x);
          return `En uso: ${ctx.settings.printer.name} · ${ctx.settings.filament.name} · ${ctx.settings.process.name}.`;
        }
        case 'save': {
          const k = need(), x = structuredClone(ctx.settings[k]);
          x.name = a.name ?? x.name;
          if (!a.overwrite && ctx.library[L[k]].some(y => y.name === x.name)) throw `Ya existe el perfil «${x.name}». Usa otro nombre o overwrite=true.`;
          ctx.library = await invoke('save_profiles', { library: { printers: [], filaments: [], processes: [], [L[k]]: [x] } });
          const next = structuredClone(ctx.settings); next[k].name = x.name;
          await ctx.useSettings(next);
          return `Perfil «${x.name}» guardado.`;
        }
        case 'delete': { const k = need(); if (!a.name || !ctx.library.own[L[k]].includes(a.name)) throw `Solo se pueden borrar los propios, con su nombre exacto: ${ctx.library.own[L[k]].join(', ') || 'no hay ninguno'}.`; ctx.library = await invoke('delete_profile', { kind: L[k], name: a.name }); ctx.render(); return `Perfil «${a.name}» borrado.`; }
        case 'compare': { const k = need(), x = a.name ? pick(k, a.name) : ctx.settings[k], y = a.other ? pick(k, a.other) : ctx.settings[k]; return { a: x.name, b: y.name, differences: await invoke('compare_profiles', { a: x, b: y }) }; }
        case 'import': if (!a.path) throw 'Indica la ruta.'; return ctx.machines.take(await invoke('import_profiles', { path: a.path }), 'perfiles importados');
        case 'export': {
          if (!a.path) throw 'Indica la ruta, terminada en .json.';
          if (!a.overwrite && await invoke('path_exists', { path: a.path })) throw `Ya existe «${a.path}».`;
          const lib = { printers: [], filaments: [], processes: [] };
          for (const k of kinds) lib[L[k]].push(structuredClone(ctx.settings[k]));
          await invoke('export_profiles', { path: a.path, library: lib });
          return `Exportado en ${a.path}`;
        }
        default: {
          const dir = a.folder ?? (await invoke('profile_sources'))[0];
          if (!dir) throw 'No he encontrado otro laminador compatible en este equipo. Indica folder.';
          const [real, vendors] = await invoke('profile_vendors', { dir });
          if (a.action === 'vendors') return { folder: real, vendors };
          const vendor = a.vendor ? vendors.find(v => flat(v) === flat(a.vendor)) : vendors.find(v => flat(a.name ?? '').includes(flat(v)));
          if (!vendor) throw `Indica el fabricante: ${vendors.join(', ')}.`;
          const models = await invoke('profile_printers', { dir: real, vendor });
          if (a.action === 'models') return models.filter(m => !a.name || flat(m.name).includes(flat(a.name)));
          const m = models.find(m => flat(m.name) === flat(a.name ?? '')) ?? models.find(m => a.name && flat(m.name).includes(flat(a.name)));
          if (!m) throw `No encuentro ese modelo. Míralos con action=models vendor=${vendor}.`;
          return ctx.machines.take(await invoke('add_printer', { dir: real, vendor, preset: m.name }), 'con sus filamentos y procesos');
        }
      }
    },
    filaments: async a => {
      const p = ctx.project, n = a.number ?? (a.action === 'add' ? p.palette.length + 1 : 1);
      if (a.action === 'color' || a.action === 'add') {
        if (a.action === 'color' && !a.color) throw 'Indica el color, por ejemplo #FF8800.';
        const c = (a.color ?? '#23D9D4').replace(/^#?/, '#');
        if (!/^#[0-9a-f]{6}$/i.test(c)) throw 'El color debe tener la forma #RRGGBB.';
        free(); await ctx.act({ type: 'setColor', filament: n, color: c });
      }
      if (a.action === 'remove_last') { free(); await ctx.act({ type: 'dropFilament' }); }
      if (a.action === 'multi') { const next = structuredClone(ctx.settings); next.printer.multiMaterial = a.on ?? true; await ctx.useSettings(next); }
      if (a.action === 'profile') {
        if (!a.profile) throw 'Indica el perfil o el material.';
        const l = ctx.usable(ctx.library.filaments, ctx.settings.printer), f = flat(a.profile), x = l.find(x => flat(x.name) === f) ?? l.find(x => flat(x.material) === f) ?? l.find(x => flat(x.name).includes(f));
        if (!x) throw `No hay ningún filamento «${a.profile}».`;
        const next = structuredClone(ctx.settings);
        if (n === 1) next.filament = structuredClone(x); else { while (next.moreFilaments.length < n - 1) next.moreFilaments.push(structuredClone(next.filament)); next.moreFilaments[n - 2] = structuredClone(x); }
        await ctx.useSettings(next);
      }
      return { multi: ctx.settings.printer.multiMaterial, filaments: ctx.project.palette.map((color, i) => ({ number: i + 1, color, profile: (i ? ctx.settings.moreFilaments[i - 1] ?? ctx.settings.filament : ctx.settings.filament).name })) };
    },
    calibration: async a => {
      const list = await invoke('tests'), t = list.find(t => t.id === a.id) ?? list.find(t => a.id && flat(t.name).includes(flat(a.id)));
      if (a.action === 'list') return list.map(t => ({ id: t.id, name: t.name, help: t.help, unit: t.unit, start: t.start, end: t.end, step: t.step }));
      if (a.action === 'clearance_kit') { free(); await ctx.act({ type: 'calibrationKit', clearances: [0.15, 0.2, 0.25] }, null, 'Creando el kit…'); return 'Kit añadido: un tornillo y tres tuercas con holguras de 0,15, 0,20 y 0,25 mm (1, 2 y 3 muescas).'; }
      if (a.action === 'clearance_result') { if (!(a.value > 0 && a.value < 1)) throw 'Indica la holgura en mm, por ejemplo 0.2.'; const next = structuredClone(ctx.settings); next.printer.clearances[next.filament.material] = a.value; await ctx.useSettings(next); return `Holgura de ${a.value} mm guardada para ${next.filament.material}.`; }
      if (a.action === 'drop') { free(); await ctx.act({ type: 'dropTest', plate: plate(a.plate) }); return 'La cama ya no es una prueba.'; }
      if (!t) throw `Indica la prueba: ${list.map(t => t.id).join(', ')}.`;
      if (a.action === 'create') { free(); await ctx.act({ type: 'addTest', spec: { id: t.id, start: a.start ?? t.start, end: a.end ?? t.end, step: a.step ?? t.step } }, null, 'Creando la prueba…'); return { done: `«${t.name}» preparada en la cama ${ctx.project.active + 1}.`, help: t.help }; }
      if (a.value == null) throw 'Indica el mejor valor, el que diga la persona.';
      if (!t.target) return 'El resultado de esta prueba se escribe en el firmware de la impresora.';
      return ctx.tests.save(t, a.value);
    },
    slice: async a => { free(); const list = plates(a.plate); if (!list.length || !list.some(ctx.can)) throw 'No hay nada que laminar: abre un modelo antes.'; for (const i of list) await ctx.slicePlate(i); if (list.includes(ctx.project.active)) await ctx.setTab('preview'); return list.map(stats); },
    preview: async a => {
      if (!ctx.opened) { free(); if (!ctx.can(ctx.project.active)) throw 'La cama está vacía.'; await ctx.slicePlate(ctx.project.active); }
      return ctx.look({ layer: a.layer, z: a.z, single: a.single, travels: a.travels, mode: a.color_by == null ? undefined : ['type', 'filament', 'layer_height', 'line_width', 'speed', 'flow', 'fan', 'temperature', 'layer_time'].indexOf(a.color_by) });
    },
    gcode: async a => {
      const p = ctx.opened && a.plate == null ? null : plate(a.plate), count = Math.min(400, Math.max(1, a.count ?? 80));
      if (p != null) await ctx.slicePlate(p);
      if (!a.search) return invoke('gcode_lines', { plate: p, from: Math.max(0, a.from ?? 0), count });
      const out = [], f = a.search.toLowerCase();
      for (let i = Math.max(0, a.from ?? 0); out.length < Math.min(count, 80);) { const t = await invoke('gcode_lines', { plate: p, from: i, count: 2000 }); if (!t) break; const l = t.split('\n'); l.forEach((x, k) => { if (out.length < 80 && x.toLowerCase().includes(f)) out.push(`${i + k}: ${x}`); }); i += l.length; }
      return out.join('\n') || 'No aparece.';
    },
    printer: async (a, who) => {
      const P = ctx.printers;
      if (a.action === 'list') return { printers: P.hosts().map((x, i) => ({ name: x.name, kind: x.kind, address: x.address, selected: i === P.selected() || undefined })), kinds: P.kinds().map(k => ({ kind: k.id, name: k.name, help: k.help })), sendingAllowed: ctx.config().printers };
      if (a.action === 'discover') return invoke('discover_printers');
      if (a.action === 'add') { if (!P.kinds().some(k => k.id === a.kind && k.id !== 'none')) throw `Indica kind: ${P.kinds().map(k => k.id).join(', ')}.`; if (!a.address) throw 'Indica la dirección.'; P.add({ name: a.name ?? 'Impresora', kind: a.kind, address: a.address }); return 'Impresora añadida. Si necesita clave, la escribe la persona en la página Conexión.'; }
      const i = a.name ? P.hosts().findIndex(x => flat(x.name) === flat(a.name)) : P.selected();
      const x = P.hosts()[i];
      if (!x || x.kind === 'none') throw 'No hay ninguna impresora configurada con ese nombre. La persona puede añadirla en la página Conexión.';
      if (a.action === 'select') { P.select(i); return `Elegida «${x.name}».`; }
      if (a.action === 'remove') { P.remove(i); return `«${x.name}» olvidada.`; }
      if (a.action === 'test') return invoke('test_printer', { host: x });
      if (a.action === 'status') return invoke('printer_status', { host: x });
      if (a.action === 'spools') return invoke('printer_spools', { host: x });
      // Desde fuera hace falta el permiso; dentro, Slicy ya ha preguntado.
      if (who === 'mcp' && !ctx.config().printers) throw 'La persona no ha dado permiso para enviar trabajos ni manejar impresoras desde fuera. Se activa en Slicy → Ajustes.';
      if (a.action === 'send') { const n = plate(a.plate); await ctx.slicePlate(n); if (i !== P.selected()) P.select(i); return P.upload({ plate: n, name: a.file ?? `${ctx.fileName()}-cama${n + 1}.gcode`, start: a.start ?? false }); }
      await invoke('control_printer', { host: x, command: a.action });
      return { pause: 'En pausa', resume: 'Reanudada', cancel: 'Cancelada' }[a.action];
    },
    view: async a => {
      const v = ctx.viewer;
      if (!['prepare', 'preview'].includes(ctx.tab)) await ctx.setTab('prepare');
      if (a.explode != null) ctx.explode(a.explode);
      const go = { default: () => v.view('default'), fit: () => v.frame() }[a.angle ?? 'current'] ?? (a.angle && a.angle !== 'current' ? () => v.view(a.angle) : null);
      if (go) { go(); await new Promise(r => setTimeout(r, 450)); }
      const { data, width, height } = v.picture(Math.min(1600, Math.max(256, a.width ?? 960)));
      return { content: [{ type: 'image', data, mimeType: 'image/jpeg' }, { type: 'text', text: `Vista 3D de ${width} × ${height}. Página: ${ctx.tab}. ${all().length} objetos en ${ctx.project.plates.length} camas.` }] };
    },
    tab: async a => { await ctx.setTab(a.tab); if (ctx.tab !== a.tab) throw 'No se puede abrir esa página ahora.'; return `Página abierta: ${a.tab}`; },
    ui_read: a => {
      const root = document.querySelector('dialog[open]') ?? document, f = a.text && flat(a.text);
      refs = [...root.querySelectorAll('button,input,select,textarea,[role=tab],.menu>div>button')].filter(e => (visible(e) || e.closest('.menu')) && !guarded(e));
      const items = refs.map((e, i) => ({ ref: `r${i}`, type: e.tagName === 'INPUT' ? e.type : e.tagName.toLowerCase(), text: label(e) || label(e.closest('label') ?? e), ...(e.tagName === 'BUTTON' ? {} : { value: e.type === 'checkbox' ? e.checked : e.type === 'password' ? '•••' : String(e.value).slice(0, 80) }), ...(e.tagName === 'SELECT' ? { options: [...e.options].map(o => o.text).slice(0, 40) } : {}), ...(e.closest('.menu>div') ? { menu: e.closest('.menu').firstElementChild.textContent } : {}), ...(e.disabled ? { disabled: true } : {}), ...(e.classList.contains('active') || e.classList.contains('sel') ? { active: true } : {}) }));
      return { page: ctx.tab, dialog: root === document ? undefined : root.querySelector('h2')?.textContent, notes: [...root.querySelectorAll('.note,.warn,.toast.show')].filter(e => visible(e) && !guarded(e)).map(e => e.textContent.trim()).slice(0, 25), items: items.filter(x => !f || flat(JSON.stringify(x)).includes(f)).slice(0, 220) };
    },
    ui_do: async a => {
      if (a.action === 'key') {
        const list = (a.value ?? '').toLowerCase().split('+').map(k => k.trim()), key = { escape: 'Escape', esc: 'Escape', tab: 'Tab', supr: 'Delete', delete: 'Delete' }[list.at(-1)] ?? list.at(-1);
        if (!key) throw 'Indica la tecla en value.';
        // Estos atajos abren cuadros del sistema que nadie podría cerrar desde fuera.
        if (list.includes('ctrl') && 'osgni'.includes(key)) throw 'Ese atajo abre un cuadro del sistema: usa slicer_open, slicer_save, slicer_export o slicer_new.';
        document.body.dispatchEvent(new KeyboardEvent('keydown', { key, ctrlKey: list.includes('ctrl'), shiftKey: list.includes('shift') || list.includes('mayus'), bubbles: true, cancelable: true }));
      } else {
        const e = refs[+String(a.ref ?? '').replace(/^r/, '')];
        if (!e?.isConnected) throw 'Esa referencia ya no sirve: vuelve a leer la interfaz con slicer_ui_read.';
        if (guarded(e)) throw 'Eso solo puede tocarlo la persona.';
        if (/archivo…|guardar proyecto|exportar .*…|importar .*…|elegir (otra )?carpeta|usar una imagen|ver un g-code/i.test(e.textContent)) throw 'Ese botón abre un cuadro del sistema: usa slicer_open, slicer_save, slicer_export, slicer_profile o slicer_texture.';
        if (/enviar/i.test(e.textContent)) throw 'Para enviar a la impresora usa slicer_printer.';
        if (a.action === 'click') press(e);
        else {
          if (e.disabled) throw 'Ese campo está desactivado ahora.';
          if (e.type === 'checkbox') { if (e.checked !== truth(a.value)) e.click(); }
          else {
            if (e.tagName === 'SELECT') { const o = [...e.options].find(o => o.value === a.value || flat(o.text) === flat(a.value)); if (!o) throw `Opciones: ${[...e.options].map(o => o.text).join(', ')}.`; e.value = o.value; } else e.value = a.value ?? '';
            for (const t of ['input', 'change']) e.dispatchEvent(new Event(t, { bubbles: true }));
          }
        }
      }
      await settle();
      const d = document.querySelector('dialog[open]'), toast = document.querySelector('.toast.show');
      return { page: ctx.tab, dialog: d?.querySelector('h2')?.textContent, message: toast?.textContent, pendingPreview: ctx.project.pending };
    },
    memory: a => ctx.mind.tool(a),
    process: (a, who) => ctx.mind.process(a, who),
    schedule: a => ctx.mind.schedule(a),
  };

  /** Riesgo de una llamada concreta: read, edit o danger. */
  function risk(name, a = {}) {
    const t = find(name);
    if (!t) return 'danger';
    if (a.overwrite && truth(a.overwrite)) return 'danger';
    const k = name.slice(7);
    if (k === 'printer') return ['list', 'discover', 'test', 'status', 'spools'].includes(a.action) ? 'read' : ['add', 'select'].includes(a.action) ? 'edit' : 'danger';
    if (k === 'profile') return ['list', 'compare', 'vendors', 'models'].includes(a.action) ? 'read' : a.action === 'delete' ? 'danger' : 'edit';
    if (k === 'process') return a.action === 'delete' ? 'danger' : ['list', 'get'].includes(a.action) ? 'read' : 'edit';
    if (k === 'memory' || k === 'schedule' || k === 'events' || k === 'calibration' || k === 'filaments') return a.action === 'list' ? 'read' : a.action === 'forget' || k === 'schedule' && a.action === 'add' ? 'danger' : 'edit';
    if (k === 'object' && a.action === 'delete' && /^(tod|all)/.test(flat(a.objects ?? ''))) return 'danger';
    if (['joint', 'split_colors'].includes(k) && a.check && truth(a.check)) return 'read';
    if (k === 'ui_do') return 'danger';
    if (['save', 'export'].includes(k)) return 'edit';
    return t.risk === 'mixed' ? 'edit' : t.risk;
  }

  const WORDS = { objects: 'a', object: 'en', a: 'pieza', b: 'con', action: '', kind: 'tipo', name: 'nombre', path: 'archivo', text: 'texto', plate: 'cama', width: 'ancho', depth: 'fondo', height: 'alto', scale: 'escala', copies: 'copias', shape: 'forma', filament: 'filamento', layer: 'capa', at: 'a', axis: 'eje', pattern: 'patrón', size: 'tamaño', diameter: 'diámetro', length: 'longitud', channel: 'canal', zone: 'zona', value: 'valor', start: 'empezar', overwrite: 'sustituir', discard: 'descartar', connectors: 'conectores', angle: 'ángulo', process: 'proceso', when: 'cuándo', time: 'hora', rotate_x: 'giro X', rotate_y: 'giro Y', rotate_z: 'giro Z', move_x: 'X', move_y: 'Y', move_z: 'Z', tab: 'página' };
  const VERBS = { undo: 'Deshacer', redo: 'Rehacer', apply: 'Aplicar', cancel: 'Cancelar', delete: 'Eliminar', duplicate: 'Duplicar', rename: 'Cambiar nombre', split: 'Dividir', group: 'Agrupar', repair: 'Reparar', simplify: 'Simplificar', orient: 'Orientar', filament: 'Asignar filamento', add: 'Añadir', arrange: 'Distribuir', move: 'Mover a otra cama', select: 'Elegir', use: 'Usar', save: 'Guardar', send: 'Enviar a la impresora', pause: 'Pausar', resume: 'Reanudar', remove: 'Quitar', remember: 'Recordar', forget: 'Olvidar', run: 'Ejecutar', create: 'Crear', result: 'Guardar resultado', adapt: 'Adaptar', clear: 'Quitar', click: 'Pulsar', set: 'Escribir', key: 'Tecla' };
  const SAID = { cube: 'cubo', cylinder: 'cilindro', sphere: 'esfera', cone: 'cono', disc: 'disco', torus: 'anillo', prepare: 'Preparar', preview: 'Vista previa', profiles: 'Impresora y perfiles', calib: 'Calibración', link: 'Conexión', filament: 'filamento', process: 'proceso', printer: 'impresora' };
  /** Medidas dichas con palabras: «15 cm de alto», «altura de 150 mm». */
  function measures(text) {
    const out = {}, A = { alto: 'height', alta: 'height', altura: 'height', ancho: 'width', ancha: 'width', anchura: 'width', fondo: 'depth', profundidad: 'depth' }, N = '(\\d+(?:[.,]\\d+)?)\\s*(mm|milimetros?|cm|centimetros?)', X = `(${Object.keys(A).join('|')})`;
    const add = (v, u, k) => { out[A[k]] = number(v) * (u[0] === 'c' ? 10 : 1); };
    for (const m of flat(text).matchAll(new RegExp(`${N}\\s+(?:de\\s+)?${X}\\b`, 'g'))) add(m[1], m[2], m[3]);
    if (!Object.keys(out).length) for (const m of flat(text).matchAll(new RegExp(`${X}\\s+(?:de |a |en |total |= ?|: ?)*${N}`, 'g'))) add(m[2], m[3], m[1]);
    return out;
  }
  /** Datos en los que un cero solo significa «sin indicar». */
  const POSITIVE = new Set(['width', 'depth', 'height', 'scale', 'size', 'at', 'diameter', 'length', 'pitch', 'starts', 'copies', 'plate', 'filament', 'number', 'line_width', 'min_width', 'min_wall', 'layer', 'keep', 'times', 'count']);
  /** Arregla una llamada escrita por un modelo: quita el relleno, traduce los nombres a ids y hace valer las medidas que ha dicho la persona. */
  function mend(name, raw, said = '') {
    const t = find(name), a = { ...raw }, p = t?.inputSchema.properties ?? {}, must = t?.inputSchema.required ?? [];
    if (!t) return [name, a];
    for (const [k, v] of Object.entries(a)) {
      if (!(k in p)) { if (v == null || v === '' || v === 0 || v === false) delete a[k]; continue; }
      const none = v == null || v === '' || Array.isArray(v) && !v.length || typeof v === 'string' && /^(null|undefined|none|ninguno|n\/a)$/i.test(v.trim()) && !p[k].enum?.includes(v) && k !== 'objects';
      if (none || !must.includes(k) && (POSITIVE.has(k) || /^(move|rotate|offset)_|^turn$/.test(k)) && ['number', 'integer'].includes(p[k].type) && parseFloat(v) === 0) delete a[k];
    }
    for (const k of ['objects', 'object', ...(['slicer_boolean', 'slicer_joint', 'slicer_measure'].includes(name) ? ['a', 'b'] : [])]) if (a[k] != null && k in p) {
      if (VAGUE.test(flat(a[k])) && !named(a[k])) { if (!must.includes(k)) delete a[k]; continue; }
      if (/^(todos?|todas?|all|\*|cama|plate|la cama|selecci\w*|selected|selection|ningun\w*|nada)$/.test(flat(a[k]))) continue;
      try { a[k] = objects(a[k]).map(o => o.id).join(','); } catch { /* la herramienta explica qué falta */ }
    }
    if (name === 'slicer_transform') {
      const m = measures(said);
      if (Object.keys(m).length) { for (const k of ['scale', 'width', 'depth', 'height']) delete a[k]; Object.assign(a, m); }
      const pct = /(\d+(?:[.,]\d+)?)\s*(?:%|por ciento)/.exec(said);
      if (a.scale != null && pct && number(a.scale) === number(pct[1]) && number(pct[1]) > 3) a.scale = number(pct[1]) / 100;
    }
    if (name === 'slicer_settings_set' && a.values && typeof a.values === 'object') {
      const v = { ...a.values }, kind = Object.keys(v).find(k => /^(filament|filamento|material)$/.test(flat(k)));
      // El material no es un ajuste, sino un perfil.
      if (kind && Object.keys(v).length === 1) return ['slicer_profile', { action: 'use', kind: 'filament', name: String(v[kind]) }];
      for (const k of Object.keys(v)) if (/^(support|soportes?)$/.test(flat(k)) && /tree|arbol|normal/.test(flat(v[k]))) { delete v[k]; const now = ctx.settings.process.support; Object.assign(v, { support: now === 'none' ? 'everywhere' : now, supportStyle: /normal/.test(flat(a.values[k])) ? 'normal' : 'tree' }); }
      a.values = v;
    }
    if (name === 'slicer_transform' && /centimetros?|\bcm\b/.test(flat(said)) && !/milimetros?|\bmm\b/.test(flat(said))) {
      // «Dos centímetros» son 20 mm aunque el modelo copie el 2.
      const n = [...flat(said).replace(/\b(?:un par de|dos)\b/g, '2').replace(/\b(?:un|uno|medio)\b(?= cent)/g, w => w === 'medio' ? '0.5' : '1').replace(/\btres\b/g, '3').replace(/\bcuatro\b/g, '4').replace(/\bcinco\b/g, '5').matchAll(/(\d+(?:[.,]\d+)?)\s*(?:cm|cent)/g)].map(m => number(m[1]));
      for (const k of ['move_x', 'move_y', 'move_z']) if (a[k] != null && n.some(v => Math.abs(Math.abs(number(a[k])) - v) < 1e-6)) a[k] = number(a[k]) * 10;
    }
    if (name === 'slicer_transform' && a.rotate_z == null && /mirando|mire|hacia (?:el otro lado|atras|la pared)|de espaldas|sobre si mism/.test(flat(said))) {
      // Mirar hacia otro lado es girar de pie, no ponerla cabeza abajo.
      const k = ['rotate_x', 'rotate_y'].find(k => a[k] != null);
      if (k) { a.rotate_z = a[k]; delete a[k]; }
    }
    if (name === 'slicer_cut' && /mitad/.test(flat(said)) && !/\d\s*(?:mm|cm)/.test(said)) delete a.at;
    return [name, a];
  }

  /** ¿Lo que ha elegido el modelo tiene que ver con lo que se le ha pedido? */
  function relates(name, a, said) {
    const t = flat(said);
    if (name === 'slicer_settings_set' && ctx.manual && Object.keys(a.values ?? {}).length && Object.keys(a.values).every(k => { try { return ctx.manual.names(locate(k, a.section).key, said); } catch { return false; } })) return true;
    const hit = words => flat(words).split(/[^a-z0-9]+/).some(w => w.length > 3 && t.includes(w.slice(0, Math.max(4, w.length - 2))));
    // Estas cambian la pieza de maneras difíciles de ver: hace falta que se nombren.
    if (name === 'slicer_part') return /modificador|negativ|hueco|agujero|bloque|refuerz|reforz/.test(t);
    if (name !== 'slicer_settings_set') return true;
    return Object.keys(a.values ?? {}).every(k => { try { const d = locate(k, a.section); return hit(d.label) || hit(d.group.split(' · ').at(-1)) || Object.entries(ALIAS).some(([w, key]) => key === d.key && hit(w)); } catch { return true; } });
  }

  /** Frase corta para enseñar lo que se va a hacer. */
  function describe(name, a = {}) {
    const t = find(name), show = v => typeof v === 'boolean' ? (v ? 'sí' : 'no') : Array.isArray(v) ? v.join(' × ') : typeof v === 'object' ? Object.entries(v).map(([k, x]) => { try { const d = locate(k); return `${d.label} ${shown(d, x)}`; } catch { return `${k} ${x}`; } }).join(', ') : String(v).length > 60 ? `${String(v).slice(0, 57)}…` : SAID[v] ?? String(v);
    const id = v => all().filter(o => String(v).split(',').map(x => x.trim()).includes(String(o.id))).map(o => `«${o.name}»`).join(', ') || v;
    let ref = '';
    if (name === 'slicer_ui_do' && a.ref) { const e = refs[+String(a.ref).replace(/^r/, '')]; ref = e ? `«${label(e)}»` : ''; }
    if (name === 'slicer_paint' && a.channel === 'color') {
      const what = { all: 'la pieza entera', relief: a.sunken ? 'los surcos' : 'las líneas en relieve', height: 'una franja de altura', face: 'una cara', overhang: 'los voladizos' }[a.zone];
      return `${+(a.value ?? 1) ? 'Pintar' : 'Despintar'} ${what}${a.objects ? ` de ${id(a.objects)}` : ''}${+(a.value ?? 1) ? ` con el filamento ${a.value ?? 1}` : ''}`;
    }
    const of = a.objects ? ` ${id(a.objects)}` : '', mm = v => `${round(v, 1)} mm`.replace('.', ',');
    if (name === 'slicer_transform' && !a.position && !a.mirror) {
      const spin = ['x', 'y', 'z'].filter(k => +a[`rotate_${k}`]), go = ['x', 'y', 'z'].filter(k => +a[`move_${k}`]), dims = [['height', 'alto'], ['width', 'ancho'], ['depth', 'fondo']].filter(([k]) => +a[k]).map(([k, w]) => `${mm(parseFloat(a[k]))} de ${w}`);
      const l = [dims.length && `dejar en ${dims.join(' y ')}`, +a.scale && `escalar al ${round(a.scale * 100, 1)} %`.replace('.', ','), a.fit && !dims.length && !+a.scale && 'ajustar a la cama', ...spin.map(k => `girar ${a[`rotate_${k}`]}° en ${k.toUpperCase()}`), ...go.map(k => `mover ${mm(a[`move_${k}`])} en ${k.toUpperCase()}`), (a.center || a.fit && (dims.length || +a.scale)) && `centrar en la cama${a.plate ? ` ${a.plate}` : ''}`, a.drop && 'apoyar en la cama'].filter(Boolean).join(', ');
      if (l) return `${l[0].toUpperCase()}${l.slice(1)}${of ? ` ·${of}` : ''}`;
    }
    if (name === 'slicer_plate') { const n = a.plate ? ` ${a.plate}` : '', l = { add: 'Añadir una cama', move: `Mover${of || ' la selección'} a la cama${n}`, arrange: `Distribuir las piezas en la cama${n}`, select: `Ir a la cama${n}`, delete: `Eliminar la cama${n}`, duplicate: `Duplicar la cama${n}` }[a.action]; if (l) return l; }
    if (name === 'slicer_split_colors') return a.check && truth(a.check) ? 'Comprobar qué colores se pueden separar' : `${a.keep_original === false ? 'Separar' : 'Hacer una copia separada'} en piezas por colores${a.object ? ` · ${id(a.object)}` : ''}`;
    const head = VERBS[a.action] ? `${VERBS[a.action]}${['object', 'history', 'ui_do', 'printer'].includes(name.slice(7)) ? '' : ` · ${t?.title ?? name}`}` : t?.title ?? name;
    const rest = Object.entries(a).filter(([k, v]) => k !== 'action' && k !== 'prompt' && k !== 'steps' && k !== 'ref' && v != null && v !== '').map(([k, v]) => k === 'values' ? show(v) : `${WORDS[k] ?? k} ${show(['objects', 'object', 'a', 'b'].includes(k) ? id(v) : v)}`.trim());
    return [head, ref, ...rest].filter(Boolean).join(' · ');
  }

  /** Ejecuta una herramienta. Lanza un texto si falla. */
  async function run(name, args, who = 'slicy') {
    await ready;
    const t = find(name);
    if (!t) throw `La herramienta «${name}» no existe.`;
    const a = clean(t, args);
    await ctx.flush();
    ctx.agent++;
    try { const out = await RUN[name.slice(7)](a, who); await ctx.flush(); return out; }
    catch (e) { if (typeof e === 'string') throw e; console.error(e); throw `No se ha podido hacer: ${e?.message ?? e}`; }
    finally { ctx.agent--; }
  }
  /** Fichas de todos los ajustes, con su valor de ahora. */
  const cards = () => ['process', 'filament', 'printer'].flatMap(s => table(s).map(d => ({ ...d, section: s, value: value(ctx.settings[s], d.key) })));
  return { ready, cards, run, risk, describe, mend, relates, find, status, flat, get list() { return catalog.tools; }, missing: () => catalog.tools.filter(t => !RUN[t.name.slice(7)]).map(t => t.name) };
}
