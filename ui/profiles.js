// Página «Impresora y perfiles»: ajustes de máquina y filamento, y gestión de perfiles.
const { invoke } = window.__TAURI__.core;
const { open, save, ask } = window.__TAURI__.dialog;

export const PRINTER = {
  General: [['name', 'Nombre', ''], ['flavor', 'Firmware', { marlin: 'Marlin', klipper: 'Klipper', reprap: 'RepRapFirmware' }], ['nozzleDiameter', 'Boquilla', 'mm'],
    'Volumen de impresión', ['bedX', 'Ancho', 'mm'], ['bedY', 'Fondo', 'mm'], ['maxZ', 'Alto', 'mm'], ['originX', 'Origen X', 'mm', , 'Coordenada de la esquina delantera izquierda. Negativa si el cero está en el centro'], ['originY', 'Origen Y', 'mm', , 'Coordenada de la esquina delantera izquierda. Negativa si el cero está en el centro'],
    'Altura de capa variable', ['minLayerHeight', 'Mínima', 'mm'], ['maxLayerHeight', 'Máxima', 'mm'],
    'Equipamiento', ['auxiliaryFan', 'Ventilador auxiliar'], ['chamberControl', 'Cámara calefactada'], ['hourCost', 'Coste por hora', '']],
  Retracción: [['retractionLength', 'Longitud', 'mm'], ['retractionSpeed', 'Velocidad', 'mm/s'], ['deretractionSpeed', 'Velocidad de reposición', 'mm/s', , '0 usa la de retracción'], ['retractExtra', 'Extra al reponer', 'mm'], ['minTravel', 'Viaje mínimo', 'mm', , 'Los viajes más cortos no retraen'],
    ['retractOnLayerChange', 'Al cambiar de capa'], ['firmwareRetraction', 'La hace el firmware', , , 'Usa G10 y G11'], 'Elevación', ['zHop', 'Altura', 'mm'], ['hopType', 'Tipo', { normal: 'Vertical', slope: 'En rampa', spiral: 'En espiral' }],
    'Limpieza', ['wipe', 'Limpiar al retraer'], ['wipeDistance', 'Recorrido', 'mm', p => p.wipe], ['retractBeforeWipe', 'Retracción previa', '%', p => p.wipe]],
  Movimiento: [['acceleration', 'Aceleración', 'mm/s²'], ['jerk', 'Velocidad en esquinas', 'mm/s'], 'Límites de la máquina. 0 no limita', ['maxSpeed.0', 'Velocidad X e Y', 'mm/s'], ['maxSpeed.1', 'Velocidad Z', 'mm/s'], ['maxSpeed.2', 'Velocidad del extrusor', 'mm/s'],
    ['maxAcceleration.0', 'Aceleración X e Y', 'mm/s²'], ['maxAcceleration.1', 'Aceleración Z', 'mm/s²'], ['maxAcceleration.2', 'Aceleración del extrusor', 'mm/s²'], ['emitLimits', 'Escribirlos en el G-code']],
  Multifilamento: [['multiMaterial', 'Cambia de filamento sola', , , 'AMS, CFS, MMU o varias herramientas'], ['singleNozzle', 'Una sola boquilla'], ['changeTime', 'Tiempo de cada cambio', 's'], ['changeRetraction', 'Retracción antes de cambiar', 'mm']],
  'G-code': [],
};
const CODES = [['startGcode', 'Inicio'], ['endGcode', 'Final'], ['beforeLayerGcode', 'Antes de cambiar de capa'], ['layerGcode', 'Al cambiar de capa'], ['pauseGcode', 'Pausa'], ['changeGcode', 'Cambio de filamento (vacío: T0, T1…)']];
export const FILAMENT = {
  General: [['name', 'Nombre', ''], ['material', 'Material', ''], ['diameter', 'Diámetro', 'mm'], ['density', 'Densidad', 'g/cm³'], ['cost', 'Precio por kilo', ''], ['flowRatio', 'Flujo', ''], ['maxVolumetricSpeed', 'Caudal máximo', 'mm³/s'], ['pressureAdvance', 'Avance de presión', 'K', , '0 no lo cambia'],
    'Temperaturas', ['nozzleTemp', 'Boquilla', '°C'], ['nozzleTempFirst', 'Boquilla, primera capa', '°C'], ['bedTemp', 'Placa', '°C'], ['bedTempFirst', 'Placa, primera capa', '°C', , '0 usa la general'], ['chamberTemp', 'Cámara', '°C', , '0 no la controla']],
  Enfriamiento: [['fanPercent', 'Ventilador', '%'], ['fanMin', 'Mínimo', '%'], ['fanLayerTime', 'Mínimo si la capa dura más de', 's'], ['noFanLayers', 'Primeras capas sin ventilador', ''], ['fullFanLayer', 'A tope desde la capa', ''], ['bridgeFanPercent', 'Puentes y voladizos', '%'], ['interfaceFan', 'Techo de soportes', '%', , '−1 usa el normal'], ['auxiliaryFan', 'Ventilador auxiliar', '%'],
    'Capas rápidas', ['minLayerTime', 'Mínimo por capa', 's'], ['minSpeed', 'No frenar por debajo de', 'mm/s']],
  Avanzado: ['Sustituye a la impresora. −1 usa la suya', ['retractionLength', 'Retracción', 'mm'], ['retractionSpeed', 'Velocidad de retracción', 'mm/s'], ['zHop', 'Elevación en Z', 'mm'],
    'Encogimiento: 100 no compensa', ['shrinkXy', 'En X e Y', '%'], ['shrinkZ', 'En Z', '%'], 'Uniones', ['defaultClearance', 'Holgura de partida', 'mm']],
};
const KINDS = { printers: ['printer', 'impresora'], filaments: ['filament', 'filamento'], processes: ['process', 'proceso'] };

/** ¿Sirve este perfil para la impresora? */
export const fits = (x, printer) => !x.compatible?.length || x.compatible.includes(printer.base) || x.compatible.includes(printer.name);

/** Los de esta impresora primero; los genéricos, detrás. */
export const usable = (list, printer) => list.filter(x => fits(x, printer)).sort((a, b) => !!b.compatible?.length - !!a.compatible?.length);

/** Al cambiar de impresora, busca un filamento y un proceso que sirvan para ella. */
export function adapt(settings, library) {
  const p = settings.printer, copy = structuredClone;
  if (!fits(settings.process, p) || p.nozzleDiameter * 0.75 > settings.process.lineWidth || settings.process.layerHeight > p.nozzleDiameter) {
    const near = x => Math.abs(x.layerHeight - p.nozzleDiameter / 2);
    const q = usable(library.processes, p).filter(q => q.lineWidth >= p.nozzleDiameter * 0.75 && q.layerHeight <= p.nozzleDiameter).sort((a, b) => !!b.compatible.length - !!a.compatible.length || near(a) - near(b))[0];
    settings.process = q ? copy(q) : { ...settings.process, compatible: [], lineWidth: +(p.nozzleDiameter * 1.05).toFixed(2), layerHeight: +(p.nozzleDiameter / 2).toFixed(2), firstLayerHeight: +(p.nozzleDiameter / 2).toFixed(2) };
  }
  const swap = f => fits(f, p) ? f : copy(usable(library.filaments, p).find(g => g.material === f.material) ?? usable(library.filaments, p)[0] ?? f);
  settings.filament = swap(settings.filament);
  settings.moreFilaments = settings.moreFilaments.map(swap);
}

export function profiles(ctx) {
  const { h, $, fmt, fields, run, toast, dialog, askText, call, changed } = ctx;
  let tabs = { printer: 'General', filament: 'General' }, slot = 0;
  const only = (kind, x) => ({ printers: [], filaments: [], processes: [], [kind]: [x] });
  const current = kind => kind === 'filaments' && slot ? ctx.settings.moreFilaments[slot - 1] ?? ctx.settings.filament : ctx.settings[KINDS[kind][0]];
  const stored = (kind, name) => ctx.library[kind].find(x => x.name === name);
  const plain = x => JSON.stringify(Object.entries(x ?? {}).filter(([k]) => k !== 'clearances').sort());
  const own = (kind, name) => ctx.library.own[kind].includes(name);

  /** Nombre visible de un ajuste. */
  function label(key) {
    for (const group of [PRINTER, FILAMENT, ctx.PROCESS]) for (const list of Object.values(group)) for (const d of list) if (typeof d !== 'string' && d[0].split('.')[0] === key) return [d[1], d[2]];
    return [CODES.find(c => c[0] === key)?.[1] ?? key];
  }
  const show = (v, unit) => v == null ? '—' : typeof v === 'boolean' ? (v ? 'Sí' : 'No') : typeof unit === 'object' ? unit[v] ?? v : typeof v === 'number' ? `${+v.toFixed(4)}${unit ? ` ${unit}` : ''}`.replace('.', ',') : typeof v === 'string' ? (v || '(vacío)') : JSON.stringify(v);

  async function saveAs(kind, ask = true) {
    const x = structuredClone(current(kind)), before = x.name;
    if (ask) {
      const name = (await askText(`Guardar ${KINDS[kind][1]} como`, own(kind, before) ? before : `${before} (mío)`))?.trim();
      if (!name) return;
      if (name !== before && stored(kind, name) && !await overwrite(name)) return;
      x.name = name;
    }
    ctx.library = await run('Guardando…', () => invoke('save_profiles', { library: only(kind, x) }));
    current(kind).name = x.name;
    changed();
    toast(`Perfil «${x.name}» guardado`);
  }
  const overwrite = name => ask(`Ya existe «${name}». ¿Sustituirlo?`, { title: '3D Slicer', kind: 'warning', okLabel: 'Sustituir', cancelLabel: 'Volver' });
  async function remove(kind) {
    const name = current(kind).name;
    if (!await ask(`¿Borrar el perfil «${name}»? No se puede deshacer.`, { title: '3D Slicer', kind: 'warning', okLabel: 'Borrar', cancelLabel: 'Volver' })) return;
    ctx.library = await run('Borrando…', () => invoke('delete_profile', { kind, name }));
    toast(`Perfil «${name}» borrado. Los ajustes en uso siguen igual hasta que elijas otro.`);
    ctx.render();
  }
  async function compare(kind) {
    const options = [['En uso ahora', current(kind)], ...ctx.library[kind].filter(x => kind === 'printers' || fits(x, ctx.settings.printer)).map(x => [x.name, x])];
    const pick = value => { const s = h('select', { onchange: fill }, options.map(([n], i) => h('option', { value: i }, n))); s.value = value; return s; };
    const box = h('div', { className: 'diff' });
    async function fill() {
      const [x, y] = [options[a.value][1], options[b.value][1]];
      const list = Object.entries(await invoke('compare_profiles', { a: x, b: y }));
      box.replaceChildren(list.length ? h('table', {}, list.map(([k, [u, v]]) => { const [t, unit] = label(k); return h('tr', {}, h('td', {}, t), h('td', { className: 'pre' }, show(u, unit)), h('td', { className: 'pre' }, show(v, unit))); })) : h('p', { className: 'note' }, 'Son iguales.'));
    }
    const same = options.findIndex((o, i) => i && o[0] === current(kind).name);
    const a = pick(0), b = pick(same > 0 ? same : Math.min(1, options.length - 1));
    await fill();
    await dialog(`Comparar perfiles de ${KINDS[kind][1]}`, [h('div', { className: 'pair' }, a, b), box], [['Cerrar', null, 'primary']]);
  }
  /** Botones para el perfil en uso. */
  function actions(kind) {
    const x = current(kind), base = stored(kind, x.name), dirty = plain(x) !== plain(base);
    return h('div', { className: 'links' }, dirty && h('small', { className: 'mod' }, base ? 'Modificado' : 'Sin guardar'),
      dirty && own(kind, x.name) && h('button', { className: 'link', onclick: () => call(() => saveAs(kind, false)) }, 'Guardar'),
      h('button', { className: 'link', onclick: () => call(() => saveAs(kind)) }, 'Guardar como…'), h('button', { className: 'link', onclick: () => call(() => compare(kind)) }, 'Comparar…'),
      own(kind, x.name) && h('button', { className: 'link', onclick: () => call(() => remove(kind)) }, 'Borrar'));
  }

  async function addPrinter() {
    let dir, vendor, list = [], sources = await run('Buscando perfiles…', () => invoke('profile_sources'));
    const select = (label, onchange) => { const s = h('select', { onchange: () => call(onchange), disabled: true, 'aria-label': label }); return [h('label', { className: 'field' }, label, s), s]; };
    const fill = (s, items) => { s.replaceChildren(...items.map(([v, t]) => h('option', { value: v }, t))); s.disabled = !items.length; };
    const program = p => /creality/i.test(p) ? 'Creality Print' : /bambu/i.test(p) ? 'Bambu Studio' : p.match(/([^\\/]+)[\\/]resources[\\/]profiles/i)?.[1] ?? 'Carpeta elegida';
    const [f1, from] = select('Perfiles de', async () => { dir = from.value; await vendors(); }), [f2, brand] = select('Fabricante', models), [f3, model] = select('Modelo', nozzles), [f4, nozzle] = select('Boquilla', async () => {});
    const note = h('p', { className: 'note' });
    async function vendors() {
      const [real, names] = await run('Leyendo fabricantes…', () => invoke('profile_vendors', { dir }));
      dir = real;
      fill(brand, names.map(n => [n, n]));
      await models();
    }
    async function models() {
      vendor = brand.value;
      fill(model, []); fill(nozzle, []);
      const want = vendor, got = await run('Leyendo modelos…', () => invoke('profile_printers', { dir, vendor }));
      if (want !== brand.value) return;
      list = got;
      fill(model, [...new Set(list.map(p => p.model))].map(m => [m, m]));
      nozzles();
    }
    function nozzles() { fill(nozzle, list.filter(p => p.model === model.value).map(p => [p.name, p.nozzle ? `${p.nozzle} mm` : p.name])); note.textContent = `${new Set(list.map(p => p.model)).size} modelos de ${vendor}.`; }
    const folder = h('button', { className: 'btn wide', onclick: () => call(async () => {
      const p = await open({ directory: true, title: 'Carpeta del laminador con los perfiles' });
      if (!p) return;
      dir = p; await vendors();
      if (!sources.includes(dir)) sources = [...sources, dir];
      fill(from, sources.map(s => [s, `${program(s)} · ${s}`])); from.value = dir;
    }) }, 'Elegir otra carpeta…');
    fill(from, sources.map(s => [s, `${program(s)} · ${s}`]));
    if (sources.length) { dir = sources[0]; await vendors(); } else note.textContent = 'No he encontrado otro laminador compatible en este equipo. Elige la carpeta donde estén sus perfiles.';
    const preset = await dialog('Añadir impresora', [h('p', { className: 'note' }, 'Se copian la impresora y los filamentos y procesos que su fabricante preparó para ella. Para enviarle trabajos por la red, búscala en la página «Conexión».'), f1, folder, f2, f3, f4, note], [['Cancelar'], ['Añadir', () => nozzle.value, 'primary']]);
    if (!preset) return;
    const r = await run('Importando la impresora…', () => invoke('add_printer', { dir, vendor, preset }));
    take(r, `${r.added.filaments.length} filamentos y ${r.added.processes.length} procesos`);
  }
  /** Pone en uso lo importado. */
  function take(r, text) {
    ctx.library = r.library;
    const s = ctx.settings, [p, f, q] = [r.added.printers[0], r.added.filaments[0], r.added.processes[0]];
    if (p) s.printer = { ...structuredClone(p), clearances: Object.keys(p.clearances).length ? p.clearances : stored('printers', p.name)?.clearances ?? {} };
    if (p) {
      // Lo que el fabricante preparó para ella va antes que lo genérico.
      const mine = l => l.filter(x => x.compatible.includes(p.base)), near = x => Math.abs(x.layerHeight - p.nozzleDiameter / 2);
      const q = mine(r.added.processes).sort((a, b) => near(a) - near(b))[0], fil = mine(r.added.filaments).filter(x => x.material === s.filament.material);
      if (q) s.process = structuredClone(q);
      if (fil.length) s.filament = structuredClone(fil.find(x => /generic|genérico/i.test(x.name)) ?? fil[0]);
    }
    if (!p && f) s.filament = structuredClone(f);
    if (!p && q) s.process = structuredClone(q);
    adapt(s, ctx.library);
    changed();
    const said = `Añadido «${(p ?? f ?? q).name}»: ${text}.`;
    toast(said);
    // Un cuadro abierto dejaría esperando a quien lo pide desde fuera.
    if (ctx.agent) return { done: said, warnings: r.warnings.slice(0, 20) };
    if (r.warnings.length) call(() => dialog('Avisos de la importación', [h('ul', { className: 'note' }, r.warnings.slice(0, 40).map(w => h('li', {}, w)))], [['Entendido', null, 'primary']]));
  }
  async function importFile() {
    const path = await open({ filters: [{ name: 'Perfiles', extensions: ['json', 'orca_printer', 'orca_filament', 'bbscfg', 'bbsflmt', 'zip'] }] });
    if (!path) return;
    const r = await run('Importando perfiles…', () => invoke('import_profiles', { path })), n = ['printers', 'filaments', 'processes'].reduce((a, k) => a + r.added[k].length, 0);
    take(r, n === 1 ? '1 perfil' : `${n} perfiles`);
  }
  async function exportFile() {
    const kinds = Object.entries({ printers: 'Impresora en uso', filaments: 'Filamento en uso', processes: 'Proceso en uso' }), boxes = kinds.map(([k, t]) => [k, h('input', { type: 'checkbox', checked: true }), t]);
    const all = h('input', { type: 'checkbox' });
    const chosen = await dialog('Exportar perfiles', [...boxes.map(([, i, t]) => h('label', { className: 'field' }, t, i)), h('label', { className: 'field' }, 'Todos mis perfiles guardados', all)], [['Cancelar'], ['Exportar…', () => boxes.filter(b => b[1].checked).map(b => b[0]), 'primary']]);
    if (!chosen || !chosen.length && !all.checked) return;
    const lib = { printers: [], filaments: [], processes: [] };
    for (const k in lib) {
      if (chosen.includes(k)) lib[k].push(structuredClone(ctx.settings[KINDS[k][0]]));
      if (all.checked) lib[k].push(...ctx.library[k].filter(x => own(k, x.name) && !lib[k].some(y => y.name === x.name)));
    }
    const path = await save({ defaultPath: `${ctx.settings.printer.name.replace(/[<>:"/\\|?*·]/g, '-')}.json`, filters: [{ name: 'Perfiles de 3D Slicer', extensions: ['json'] }] });
    if (!path) return;
    await run('Exportando…', () => invoke('export_profiles', { path, library: lib }));
    toast('Perfiles exportados');
  }

  const round = (x, y) => Array.from({ length: 72 }, (_, i) => { const a = i / 36 * Math.PI; return [+(x / 2 * (1 + Math.cos(a))).toFixed(3), +(y / 2 * (1 + Math.sin(a))).toFixed(3)]; });
  function render() {
    const { settings } = ctx, p = settings.printer;
    slot = Math.min(slot, settings.moreFilaments.length);
    const f = current('filaments');
    const seg = (kind, groups) => h('div', { className: 'seg' }, Object.keys(groups).map(k => h('button', { className: tabs[kind] === k ? 'active' : '', onclick: () => { tabs[kind] = k; render(); } }, k)));
    const code = (o, key, label) => { const t = h('textarea', { value: o[key], spellcheck: false, 'aria-label': label, onchange: () => { o[key] = t.value; changed(); } }); return [h('p', { className: 'note' }, label), t]; };
    const bed = key => { if ((key === 'bedX' || key === 'bedY') && p.bedShape.length === 72) p.bedShape = round(p.bedX, p.bedY); changed(); };
    const shape = { kind: !p.bedShape.length ? 'rect' : p.bedShape.length === 72 ? 'round' : 'own' };
    const sizes = h('input', { value: p.thumbnails.map(t => t.join('x')).join(', '), placeholder: 'Ninguna', onchange: () => { p.thumbnails = [...sizes.value.matchAll(/(\d+)\s*[x×]\s*(\d+)/gi)].map(m => [+m[1], +m[2]]).filter(t => t.every(v => v >= 8 && v <= 1024)).slice(0, 8); changed(); } });
    $('printer-page').replaceChildren(
      h('div', { className: 'bar' }, h('button', { className: 'btn primary', onclick: () => call(addPrinter) }, 'Añadir impresora…'), h('button', { className: 'btn', onclick: () => call(importFile) }, 'Importar perfiles…'), h('button', { className: 'btn', onclick: () => call(exportFile) }, 'Exportar perfiles…')),
      h('div', { className: 'cols' },
        h('div', { className: 'card' }, h('h3', {}, 'Impresora'), actions('printers'), seg('printer', PRINTER),
          ...fields(p, PRINTER[tabs.printer], bed),
          ...(tabs.printer === 'General' ? [h('h4', {}, 'Placa'), ...fields(shape, [['kind', 'Forma', { rect: 'Rectangular', round: 'Redonda', ...(shape.kind === 'own' ? { own: 'La del fabricante' } : {}) }]], () => { p.bedShape = shape.kind === 'round' ? round(p.bedX, p.bedY) : []; changed(); }),
            p.excluded.length > 0 && h('p', { className: 'note' }, 'Tiene una zona reservada por el fabricante. ', h('button', { className: 'link', onclick: () => { p.excluded = []; changed(); } }, 'Quitarla')) || ''] : []),
          ...(tabs.printer === 'G-code' ? [h('p', { className: 'note' }, 'Admiten las variables habituales de los perfiles de fabricantes y {nozzle_temp}, {bed_temp}, {bed_x}, {bed_y} y {max_z}.'), ...CODES.flatMap(([k, t]) => code(p, k, t)), h('label', { className: 'field' }, 'Miniaturas (300x300, 48x48)', sizes)] : [])),
        h('div', { className: 'card' }, h('h3', {}, 'Filamento'),
          settings.printer.multiMaterial && settings.moreFilaments.length > 0 && h('div', { className: 'seg' }, [settings.filament, ...settings.moreFilaments].map((_, i) => h('button', { className: i === slot ? 'active' : '', onclick: () => { slot = i; render(); } }, String(i + 1)))) || '',
          actions('filaments'), seg('filament', FILAMENT), ...fields(f, FILAMENT[tabs.filament], changed),
          ...(tabs.filament === 'Avanzado' ? [...code(f, 'startGcode', 'G-code al empezar con este filamento'), ...code(f, 'endGcode', 'G-code al terminar')] : []))));
  }
  return { render, actions, addPrinter, importFile, exportFile, take };
}
