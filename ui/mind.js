// Lo que Slicy recuerda: notas de la persona, costumbres que deduce de sus decisiones, procesos y horarios.
const { invoke } = window.__TAURI__.core;

export const MIN_PROMPT = 1000;
const today = () => { const d = new Date(); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`; };
const newId = () => Math.random().toString(36).slice(2, 8);
export const DAYS = ['lunes', 'martes', 'miércoles', 'jueves', 'viernes', 'sábado', 'domingo'];

/** Instrucciones completas a partir de lo que se sabe: nunca quedan por debajo del mínimo. */
export function compose({ name, description, goal, steps = [], lines = [], habits = [] }) {
  const list = lines.length ? lines : steps.map(s => s.text);
  return `OBJETIVO
${(goal || description || name).trim()}

CUÁNDO USARLO
Cuando la persona pida «${name}» o describa una tarea igual. Si lo que pide es parecido pero cambia una medida, un material o una pieza, sigue estos pasos con el valor nuevo y dilo al terminar.

ANTES DE EMPEZAR
Mira el estado con slicer_status y lee la memoria con slicer_memory. Comprueba que hay un modelo abierto si los pasos lo necesitan; si no lo hay, pide el archivo en lugar de inventar una pieza. Si hay una vista previa pendiente, pregunta si se aplica o se cancela.${habits.length ? `\nPreferencias conocidas de la persona:\n${habits.map(t => `- ${t}`).join('\n')}` : ''}

PASOS
${list.length ? list.map((t, i) => `${i + 1}. ${t}`).join('\n') : '1. Haz lo que describe el objetivo, un cambio cada vez, con la herramienta slicer_ que corresponda.\n2. Después de cada cambio, lee el resultado que devuelve la herramienta antes de pasar al siguiente.'}

COMPROBACIONES
Revisa que cada paso ha devuelto un resultado correcto y que no quedan mallas abiertas ni piezas fuera de la cama. Si se ha laminado, lee todos los avisos. Mira la escena con slicer_view antes de dar la tarea por terminada.

SI ALGO FALLA
Detente en el paso que falle y no lo repitas más de una vez. Explica en lenguaje sencillo qué ha pasado, qué ha quedado hecho y qué opciones hay. Los cambios se pueden deshacer con slicer_history. No descartes trabajo sin guardar, no sustituyas archivos y no envíes nada a una impresora si la persona no lo pide en ese momento.

RESULTADO
Un resumen de dos o tres frases con lo que se ha hecho, las medidas o ajustes que han cambiado y, si se ha laminado, el tiempo y los gramos.`;
}

export function createMind(ctx) {
  let memory = { notes: [], habits: {}, schedules: [] }, processes = [], proposal = null, timer = 0;
  const flat = s => ctx.tools.flat(s);
  let job = Promise.resolve();
  const keep = () => { const copy = structuredClone(memory); job = job.then(() => invoke('memory_save', { memory: copy })).catch(e => ctx.toast(String(e), true)); ctx.changedMind?.(); return job; };

  async function start() {
    const m = await invoke('memory_load');
    memory = { notes: Array.isArray(m.notes) ? m.notes : [], habits: m.habits && !Array.isArray(m.habits) ? m.habits : {}, schedules: Array.isArray(m.schedules) ? m.schedules : [] };
    processes = await invoke('processes_load');
    timer ||= setInterval(tick, 15000);
  }

  // ───────────── Costumbres ─────────────
  /** Cuenta una decisión de la persona. Lo que hacen Slicy o un cliente MCP no cuenta. */
  function learn(key, label, value) {
    if (!ctx.config().learn) return;
    const h = memory.habits[key] ??= { label, values: {} };
    h.label = label;
    const v = h.values[String(value).slice(0, 80)] ??= { n: 0 };
    v.n++; v.at = today();
    const keys = Object.keys(h.values);
    // Solo interesan los valores que se repiten: se olvida el más raro.
    if (keys.length > 8) delete h.values[keys.filter(k => k !== String(value)).sort((a, b) => h.values[a].n - h.values[b].n)[0]];
    keep();
  }
  /** Costumbres claras: el mismo valor al menos dos veces y en la mayoría de los casos. */
  const habits = () => Object.entries(memory.habits).map(([key, h]) => {
    const l = Object.entries(h.values).sort((a, b) => b[1].n - a[1].n), total = l.reduce((s, x) => s + x[1].n, 0), [value, { n }] = l[0] ?? ['', { n: 0 }];
    return { key, label: h.label, value, n, total, text: key.startsWith('no.') ? `Ha rechazado ${h.label}: ${value} (${n} veces)` : `${h.label}: suele elegir ${value} (${n} de ${total} veces)` };
  }).filter(h => h.n >= 2 && h.n / h.total >= 0.6).sort((a, b) => b.n - a.n);

  const TEXTURES = { knurl: 'moleteado', pyramids: 'pirámides', ribs: 'estrías', waves: 'ondas', dots: 'puntos', hex: 'panal', bricks: 'ladrillo', scales: 'escamas', weave: 'trenzado', carbon: 'carbono', wood: 'madera', leather: 'cuero' };
  function traits(p) {
    if (p.type === 'proposeTexture') return [['texture.pattern', 'Textura', p.spec.image ? 'una imagen' : TEXTURES[p.spec.pattern] ?? p.spec.pattern], ['texture.size', 'Tamaño de textura', `${p.spec.size} mm`], ['texture.depth', 'Profundidad de textura', `${p.spec.depth} mm`]];
    if (p.type === 'proposeJoint') return [['joint.kind', 'Unión entre piezas', p.spec.kind], ['joint.length', 'Longitud de la unión', `${p.spec.lengthMm} mm`]];
    if (p.type === 'proposeSeparation') return [['colors', 'Modelos con varios colores', 'separarlos en piezas']];
    return [];
  }
  function observe(action) {
    // Una propuesta se aprende cuando la persona decide, la haya preparado quien sea.
    if (action.type.startsWith('propose')) { proposal = structuredClone({ ...action, spec: action.spec && { ...action.spec, image: !!action.spec.image } }); return; }
    if (ctx.agent) { if (['commit', 'cancel'].includes(action.type)) proposal = null; return; }
    if (action.type === 'commit' && proposal) { traits(proposal).forEach(t => learn(...t)); proposal = null; }
    else if (action.type === 'cancel' && proposal) { const t = traits(proposal)[0]; if (t) learn(`no.${t[0]}`, t[1], t[2]); proposal = null; }
    else if (action.type === 'cutPlane') { const s = action.spec; learn('cut.connectors', 'Al cortar', s.connectors.length ? `conectores de ${s.connector.diameter} mm` : 'sin conectores'); }
    else if (action.type === 'autoOrient') learn('orient', 'Antes de imprimir', 'orientar con menos voladizo');
    else if (action.type === 'addTest') learn('test', 'Pruebas de calibración', action.spec.id);
  }
  /** Cambios de ajustes hechos por la persona. Si cambia de perfil, cuenta el perfil y no cada valor. */
  function observeSettings(before, after) {
    if (ctx.agent) return;
    for (const [k, label, table] of [['printer', 'Impresora', ctx.PRINTER], ['filament', 'Filamento', ctx.FILAMENT], ['process', 'Proceso', ctx.PROCESS]]) {
      if (before[k].name !== after[k].name) { learn(`profile.${k}`, label, after[k].name); continue; }
      for (const d of Object.values(table).flat()) {
        if (typeof d === 'string' || d[0].includes('.') || d[0] === 'name' || before[k][d[0]] === after[k][d[0]]) continue;
        const v = after[k][d[0]], text = typeof d[2] === 'object' ? d[2][v] ?? v : typeof v === 'boolean' ? (v ? 'activado' : 'desactivado') : `${v}${d[2] ? ` ${d[2]}` : ''}`;
        learn(`${k}.${d[0]}${k === 'filament' ? `.${after.filament.material}` : ''}`, `${d[1]}${k === 'filament' ? ` con ${after.filament.material}` : ''}`, text);
      }
    }
  }
  /** Respuesta a una pregunta de Slicy. */
  function answered(name, text, yes) { if (!yes) learn(`no.${name}`, 'lo que propuso Slicy', text.slice(0, 70)); }

  // ───────────── Herramienta de memoria ─────────────
  async function remember(text, by = 'persona') {
    text = String(text ?? '').trim();
    if (text.length < 4) throw 'Escribe lo que hay que recordar.';
    if (text.length > 1000) throw 'Es demasiado largo para un recuerdo: guárdalo como proceso.';
    const same = memory.notes.find(n => flat(n.text) === flat(text));
    if (same) return same;
    if (memory.notes.length >= 300) throw 'La memoria está llena: olvida algo antes.';
    const note = { id: newId(), text, by, at: today() };
    memory.notes.push(note);
    await keep();
    return note;
  }
  async function forget(id) {
    const n = memory.notes.length;
    memory.notes = memory.notes.filter(x => x.id !== id);
    const habit = memory.habits[id];
    if (n === memory.notes.length && !habit) throw 'No recuerdo nada con ese id. Míralos con action=list.';
    delete memory.habits[id];
    await keep();
  }
  async function tool(a) {
    if (a.action === 'list') return { notes: memory.notes.map(({ id, text, at }) => ({ id, text, at })), habits: habits().map(h => ({ id: h.key, text: h.text })), processes: processes.map(p => p.name) };
    if (a.action === 'remember') { const n = await remember(a.text, 'asistente'); return `Recordado: ${n.text}`; }
    if (a.id) { await forget(a.id); return 'Olvidado.'; }
    const l = memory.notes.filter(n => a.text && flat(n.text).includes(flat(a.text)));
    if (l.length !== 1) throw l.length ? `Hay ${l.length} recuerdos parecidos: indica el id. ${l.map(n => `${n.id}: ${n.text}`).join(' | ')}` : 'No recuerdo nada parecido.';
    await forget(l[0].id);
    return `Olvidado: ${l[0].text}`;
  }
  /** Lo que debe saber quien vaya a ayudar, en pocas líneas. */
  const facts = (notes = 12, n = 8) => [...memory.notes.slice(-notes).map(x => x.text), ...habits().slice(0, n).map(h => h.text)];

  // ───────────── Procesos ─────────────
  function lookup(ref) {
    const f = flat(ref ?? ''), p = processes.find(p => p.id === ref || flat(p.name) === f) ?? processes.filter(p => f && flat(p.name).includes(f))[0];
    if (!p) throw `No hay ningún proceso «${ref ?? ''}». Hay: ${processes.map(p => p.name).join(', ')}.`;
    return p;
  }
  async function saveProcess(p) { processes = await invoke('process_save', { process: { runs: 0, steps: [], description: '', id: '', ...p } }); ctx.changedMind?.(); return lookup(p.id || p.name); }
  async function removeProcess(id) { processes = await invoke('process_delete', { id }); memory.schedules = memory.schedules.filter(s => s.process !== id); await keep(); }
  /** Repite las órdenes guardadas, una a una. `tell` recibe cada resultado. */
  async function replay(p, who, tell = () => {}) {
    const out = [];
    for (const [i, s] of p.steps.entries()) {
      const text = s.text || ctx.tools.describe(s.tool, s.args);
      if (who !== 'mcp' && ctx.tools.risk(s.tool, s.args) === 'danger' && !await ctx.confirm(s.tool, s.args)) { tell(text, 'La persona ha dicho que no.', true); throw `Parado en el paso ${i + 1}: la persona ha dicho que no.`; }
      try { const r = await ctx.tools.run(s.tool, s.args, who); out.push({ step: text, result: r?.content ? 'Imagen mostrada en la ventana.' : r }); tell(text, r); }
      catch (e) { tell(text, e, true); throw `Parado en el paso ${i + 1} (${text}): ${e}`; }
    }
    return out;
  }
  async function count(p) { p.runs++; if (!p.builtIn) await invoke('process_save', { process: p }).catch(() => {}); }
  async function process(a, who) {
    if (a.action === 'list') return processes.map(p => ({ id: p.id, name: p.name, description: p.description, promptChars: [...p.prompt].length, steps: p.steps.length, builtIn: p.builtIn, runs: p.runs }));
    if (a.action === 'save') {
      if (!a.name) throw 'Indica el nombre.';
      const old = processes.find(p => p.id === a.name || flat(p.name) === flat(a.name)), names = new Set(ctx.tools.list.map(t => t.name));
      const steps = a.steps ?? (who === 'slicy' ? ctx.done() : old?.steps ?? []);
      for (const s of steps) if (!names.has(s.tool)) throw `La herramienta «${s.tool}» no existe.`;
      for (const s of steps) { s.args ??= {}; s.text ||= ctx.tools.describe(s.tool, s.args); }
      let prompt = a.prompt ?? old?.prompt ?? '';
      // Slicy redacta el resto; un cliente capaz debe escribirlo entero.
      if (who === 'slicy' && [...prompt].length < MIN_PROMPT) prompt = compose({ name: a.name, description: a.description, goal: prompt, steps, habits: facts(6, 4) });
      const p = await saveProcess({ id: old?.id ?? '', name: old?.name ?? a.name, description: a.description ?? old?.description ?? '', prompt, steps, runs: old?.runs ?? 0 });
      return `Proceso «${p.name}» guardado (id ${p.id}, ${[...p.prompt].length} caracteres, ${p.steps.length} órdenes).`;
    }
    const p = lookup(a.name);
    if (a.action === 'get') return { ...p };
    if (a.action === 'delete') { await removeProcess(p.id); return `Proceso «${p.name}» borrado.`; }
    await count(p);
    if (p.steps.length && !a.details) return { done: `Proceso «${p.name}» ejecutado.`, steps: await replay(p, who) };
    return `Sigue ahora estas instrucciones con las herramientas slicer_*.\n\n${p.prompt}${a.details ? `\n\nESTA VEZ: ${a.details}` : ''}`;
  }

  // ───────────── Horarios ─────────────
  const said = s => ({ time: s.date ? `el ${s.date} a las ${s.time}` : `a las ${s.time}, ${s.days?.length ? s.days.map(d => DAYS[d - 1]).join(', ') : 'todos los días'}`, import: 'al abrir un modelo', slice: 'al terminar de laminar', start: 'al abrir el programa' })[s.when];
  async function addSchedule(a) {
    const p = lookup(a.process), when = a.when ?? 'time', s = { id: newId(), process: p.id, when, on: true };
    if (when === 'time') {
      const m = /^(\d{1,2}):(\d{2})$/.exec(a.time ?? '');
      if (!m || +m[1] > 23 || +m[2] > 59) throw 'Indica la hora como HH:MM.';
      s.time = `${m[1].padStart(2, '0')}:${m[2]}`;
      if (a.date) { if (!/^\d{4}-\d{2}-\d{2}$/.test(a.date)) throw 'Indica la fecha como AAAA-MM-DD.'; s.date = a.date; }
      if (a.days?.length) { s.days = [...new Set(a.days)].sort(); if (s.days.some(d => !(d >= 1 && d <= 7))) throw 'Los días van de 1 (lunes) a 7 (domingo).'; }
    }
    memory.schedules.push(s);
    await keep();
    return s;
  }
  async function schedule(a) {
    if (a.action === 'list') return memory.schedules.map(s => ({ id: s.id, process: processes.find(p => p.id === s.process)?.name ?? s.process, when: said(s), on: s.on, last: s.last }));
    if (a.action === 'add') { const s = await addSchedule(a); return `Programado «${lookup(s.process).name}» ${said(s)} (id ${s.id}). Solo se ejecuta con el programa abierto.`; }
    const s = memory.schedules.find(s => s.id === a.id);
    if (!s) throw 'No hay ninguna programación con ese id. Míralas con action=list.';
    if (a.action === 'remove') memory.schedules = memory.schedules.filter(x => x !== s); else s.on = a.action === 'on';
    await keep();
    return 'Hecho.';
  }
  /** Lanza lo que toque ahora. `event` es import, slice o start. */
  async function fire(event) {
    for (const s of memory.schedules.filter(s => s.on && s.when === event)) await launch(s);
  }
  async function launch(s) {
    const p = processes.find(p => p.id === s.process);
    if (!p) return;
    s.last = `${today()} ${new Date().toTimeString().slice(0, 5)}`;
    if (s.date) s.on = false;
    await keep();
    await ctx.runProcess(p, `Programado ${said(s)}`);
  }
  let ticking = false;
  async function tick() {
    if (ticking || ctx.busy || ctx.agent || ctx.thinking?.() || document.querySelector('dialog[open]')) return;
    ticking = true;
    try {
      const d = new Date(), now = d.getHours() * 60 + d.getMinutes(), day = (d.getDay() + 6) % 7 + 1;
      for (const s of memory.schedules.filter(s => s.on && s.when === 'time')) {
        const [h, m] = s.time.split(':').map(Number), late = now - (h * 60 + m);
        // Diez minutos de margen si justo entonces el programa estaba ocupado.
        if (late < 0 || late > 10 || s.last?.startsWith(today()) && s.last.slice(11) >= s.time || s.date && s.date !== today() || s.days?.length && !s.days.includes(day)) continue;
        await launch(s);
      }
    } finally { ticking = false; }
  }

  return { start, learn, observe, observeSettings, answered, remember, forget, tool, process, schedule, addSchedule, fire, tick, facts, habits, said, replay, count, saveProcess, removeProcess, lookup,
    get notes() { return memory.notes; }, get schedules() { return memory.schedules; }, get processes() { return processes; },
    wipe: async () => { memory.notes = []; memory.habits = {}; await keep(); } };
}
