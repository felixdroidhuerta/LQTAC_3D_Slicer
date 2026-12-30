// Página «Calibración»: crea camas de prueba y guarda el resultado en el perfil.
const { invoke } = window.__TAURI__.core;

/** Pruebas con una base de 1 mm antes del primer escalón. */
const BASE = ['temp', 'fan', 'retraction', 'retractionSpeed'];
const CLEAR = [0.15, 0.2, 0.25];

export function calibration(ctx) {
  const { h, $, fmt, act, toast, call, changed } = ctx;
  const typed = {}; // valores escritos por la persona, por prueba
  let list = [];

  const digits = v => +v.toFixed(4);
  const text = v => String(digits(v)).replace('.', ',');
  function steps({ start, end, step }) {
    const s = Math.abs(step) * Math.sign(end - start || 1), n = Math.round((end - start) / s);
    return Number.isFinite(n) && n >= 0 && n < 400 ? Array.from({ length: n + 1 }, (_, i) => digits(start + i * s)) : [];
  }
  const target = t => { const [group, key] = t.target.split('.'); return { obj: ctx.settings[group], key, name: { filament: 'el filamento', printer: 'la impresora', process: 'el proceso' }[group] }; };
  function apply(t, v) {
    const { obj, key, name } = target(t);
    // El caudal se guarda con un margen: el punto exacto en el que falla no sirve para imprimir.
    const value = digits(t.relative ? obj[key] * (1 + v / 100) : t.id === 'flowRate' ? v * 0.9 : v);
    obj[key] = value;
    if (t.id === 'temp') obj.nozzleTempFirst = value;
    changed();
    const said = `Guardado en ${name}: ${text(value)} ${t.relative ? 'de flujo' : t.unit}`;
    toast(said);
    return said;
  }
  async function create(t) {
    const spec = { id: t.id, start: typed[t.id].start, end: typed[t.id].end, step: typed[t.id].step };
    await act({ type: 'addTest', spec }, `«${t.name}» preparada: ya puedes laminarla`, 'Creando la prueba…');
    await ctx.setTab('prepare');
    ctx.viewer.frame();
  }
  function card(t) {
    const now = typed[t.id] ??= { start: t.start, end: t.end, step: t.step };
    const num = (k, label) => { const i = h('input', { type: 'number', step: 'any', value: now[k], 'aria-label': `${label} de ${t.name}`, onchange: () => { if (i.value === '' || !Number.isFinite(+i.value)) return void (i.value = now[k]); now[k] = +i.value; draw(); } }); return h('label', {}, label, i); };
    const v = steps(now), base = BASE.includes(t.id) ? 1 : 0;
    const good = h('select', { 'aria-label': `Mejor resultado de ${t.name}`, onchange: () => { if (good.value !== '') apply(t, +good.value); } }, h('option', { value: '' }, 'Elegir el mejor…'),
      v.map((x, i) => h('option', { value: x }, `${t.relative && x > 0 ? '+' : ''}${text(x)} ${t.unit}${t.height ? ` · ${text(i ? base + i * t.height : 0)} a ${text(base + (i + 1) * t.height)} mm` : ''}`)));
    const cur = t.target && (() => { const { obj, key } = target(t); return obj[key]; })();
    return h('div', { className: 'card test' }, h('h3', {}, t.name), h('p', { className: 'note' }, t.help),
      h('div', { className: 'range' }, num('start', 'Desde'), num('end', 'Hasta'), num('step', `Paso (${t.unit})`)),
      h('button', { className: 'btn', disabled: !!ctx.project.pending || !v.length, onclick: () => call(() => create(t)) }, 'Crear cama de prueba'),
      t.target ? h('label', { className: 'field' }, h('span', {}, `Ahora: ${text(cur)}${t.relative ? '' : ` ${t.unit}`}`), good) : h('p', { className: 'note' }, 'El resultado se escribe en el firmware de la impresora.'));
  }
  function clearances() {
    const p = ctx.settings.printer, f = ctx.settings.filament;
    return h('div', { className: 'card test' }, h('h3', {}, 'Holgura de roscas y uniones'),
      h('p', { className: 'note' }, 'Imprime el tornillo y sus tres tuercas, y elige la que gire suave y sin juego. Las muescas indican cuál es cuál.'),
      h('button', { className: 'btn', disabled: !!ctx.project.pending, onclick: () => call(async () => { await act({ type: 'calibrationKit', clearances: CLEAR }, 'Kit añadido a la placa', 'Creando el kit…'); await ctx.setTab('prepare'); ctx.viewer.frame(); }) }, 'Añadir el kit a la placa'),
      h('p', { className: 'note' }, p.clearances[f.material] != null ? `Holgura guardada para ${f.material}: ${fmt(p.clearances[f.material], 2)} mm.` : `${f.material} aún no está calibrado en esta impresora.`),
      h('div', { className: 'seg' }, CLEAR.map((c, i) => h('button', { className: p.clearances[f.material] === c ? 'active' : '', onclick: () => { p.clearances[f.material] = c; changed(); toast(`Holgura de ${fmt(c, 2)} mm guardada para ${f.material}`); } }, `${i + 1} muesca${i ? 's' : ''} · ${fmt(c, 2)}`))));
  }
  function draw() {
    const groups = [...new Set(list.map(t => t.group))];
    $('calib-page').replaceChildren(h('p', { className: 'note' }, `Los valores se proponen para «${ctx.settings.printer.name}» y «${ctx.settings.filament.name}». Cada prueba se coloca en su propia cama.`),
      ...groups.flatMap(g => [h('h2', {}, g), h('div', { className: 'tests' }, list.filter(t => t.group === g).map(card), g === groups[0] && clearances())]));
  }
  async function render() {
    list = await invoke('tests');
    draw();
  }
  return { render, save: apply };
}
