// Página «Conexión»: busca impresoras, envía trabajos y muestra su estado. No contacta con nada hasta que se pide.
const { invoke, Channel } = window.__TAURI__.core;

const STATES = { unknown: 'Conectada', idle: 'Lista', busy: 'Ocupada', printing: 'Imprimiendo', paused: 'En pausa', finished: 'Terminado', error: 'Error' };

export function link(ctx) {
  const { h, $, fmt, run, toast, dialog, call, act } = ctx;
  let conn = null, status = null, failed = '', spools = null, found = null, watching = false, timer = 0, camera = null;
  const host = () => conn?.hosts[conn.selected];
  const info = () => conn.kinds.find(k => k.id === host()?.kind) ?? conn.kinds[0];
  /** Creality numera los huecos desde 0 y Flashforge desde 1. */
  const place = s => !s.unit ? 'Externa' : host().kind === 'creality' ? `${s.unit}${'ABCD'[s.slot] ?? s.slot}` : `Hueco ${s.slot}`;
  const ready = () => !!host() && host().kind !== 'none';

  async function start() {
    conn = await invoke('connections');
    conn.selected = Math.min(conn.selected, Math.max(0, conn.hosts.length - 1));
  }
  const keep = () => call(async () => { try { await invoke('save_connections', { connections: { hosts: conn.hosts, selected: conn.selected } }); } catch (e) { toast(String(e), true); } });
  function choose(i) { stop(); conn.selected = i; status = null; failed = ''; spools = null; keep(); draw(); }
  function add(x = {}) { conn.hosts.push({ name: 'Impresora', kind: 'none', address: '', key: '', user: '', password: '', slot: '', ...x }); choose(conn.hosts.length - 1); }

  // ── Estado ──
  function stop() { watching = false; clearTimeout(timer); if (camera) { URL.revokeObjectURL(camera.src); camera = null; } }
  async function poll() {
    const h0 = host();
    if (!watching || !h0) return;
    try { const s = await invoke('printer_status', { host: h0 }); if (h0 === host()) { status = s; failed = ''; } }
    catch (e) { if (h0 === host()) { status = null; failed = String(e); } }
    if (!watching || h0 !== host()) return;
    if (ctx.tab === 'link') drawStatus();
    timer = setTimeout(poll, failed ? 8000 : 2500);
  }
  function watch(on) { if (on) { watching = true; poll(); } else stop(); drawStatus(); }
  async function control(command) {
    if (command === 'cancel' && await dialog('¿Cancelar la impresión?', [h('p', { className: 'note' }, 'La pieza se quedará a medias y no se puede reanudar.')], [['Volver'], ['Cancelar la impresión', () => true, 'amber']]) !== true) return;
    await run('Enviando la orden…', () => invoke('control_printer', { host: host(), command }));
    clearTimeout(timer); poll();
  }
  async function film() {
    if (camera) { URL.revokeObjectURL(camera.src); camera = null; return drawStatus(); }
    camera = h('img', { alt: 'Cámara de la impresora' });
    const mine = camera;
    drawStatus();
    for (let fails = 0; camera === mine && ctx.tab === 'link';) {
      try {
        const buf = await invoke('printer_frame', { host: host() }), old = mine.src;
        mine.src = URL.createObjectURL(new Blob([buf], { type: 'image/jpeg' }));
        if (old) URL.revokeObjectURL(old);
        fails = 0;
      } catch (e) { if (++fails > 2) { camera = null; toast(String(e), true); return drawStatus(); } }
      await new Promise(r => setTimeout(r, 700));
    }
    if (camera === mine) camera = null;
  }
  async function readSpools() {
    spools = await run('Leyendo bobinas…', () => invoke('printer_spools', { host: host() }));
    draw();
  }
  async function useSpools() {
    for (const [i, s] of spools.entries()) if (/^#[0-9a-f]{6}$/i.test(s.color) && i < 16) await act({ type: 'setColor', filament: i + 1, color: s.color });
    toast('Colores de las bobinas copiados al proyecto');
  }

  // ── Envío ──
  /** Bobina de color más parecido al filamento `n`. */
  function nearest(n) {
    const want = ctx.project.palette[n - 1] ?? '#888888', far = c => [1, 3, 5].reduce((a, i) => a + Math.abs(parseInt(c.slice(i, i + 2), 16) - parseInt(want.slice(i, i + 2), 16)), 0);
    return spools.map((s, i) => [/^#[0-9a-f]{6}$/i.test(s.color) ? far(s.color) : 999, i]).sort((a, b) => a[0] - b[0])[0][1];
  }
  async function send() {
    if (!ready()) { await ctx.setTab('link'); return toast('Configura antes la conexión de tu impresora.', true); }
    if (!ctx.sliced) await ctx.slice();
    const plate = ctx.project.active, used = Object.keys(ctx.sliced.stats.byFilamentG).map(Number);
    const name = h('input', { value: `${ctx.fileName()}${ctx.project.plates.length > 1 ? `-cama${plate + 1}` : ''}.gcode` }), begin = h('input', { type: 'checkbox' });
    const picks = spools?.length && ['creality', 'flashforge'].includes(host().kind) ? used.map(n => {
      const want = ctx.project.palette[n - 1] ?? '#888888', best = nearest(n);
      const s = h('select', {}, spools.map((x, i) => h('option', { value: i }, `${place(x)} · ${x.material}`)));
      s.value = best;
      return [n, h('label', { className: 'field' }, h('span', { className: 'name' }, h('i', { className: 'swatch', style: `background:${want}` }), `Filamento ${n}`), s), s];
    }) : [];
    const ok = await dialog(`Enviar a «${host().name}»`, [h('label', { className: 'field' }, 'Nombre', name), h('label', { className: 'field' }, 'Empezar a imprimir al terminar', begin), ...picks.map(p => p[1]),
      h('p', { className: 'note' }, 'Antes de empezar, comprueba que la placa está vacía y limpia.')], [['Volver'], ['Enviar', () => true, 'primary']]);
    if (!ok) return;
    // La impresora espera una bobina por cada filamento, en orden.
    const list = picks.length ? Array.from({ length: Math.max(...used) }, (_, i) => spools[picks.find(p => p[0] === i + 1)?.[2].value ?? picks[0][2].value]) : [];
    await upload({ plate, name: name.value, start: begin.checked, list }).catch(() => {});
  }
  /** Manda la cama ya laminada. Sin lista de bobinas elige las de color más parecido. */
  async function upload({ plate, name, start: begin, list }) {
    const bar = h('progress', { max: 1, value: 0 }), text = h('p', { className: 'note' }, 'Conectando…'), progress = new Channel();
    if (!list) {
      list = [];
      if (['creality', 'flashforge'].includes(host().kind)) {
        spools = await invoke('printer_spools', { host: host() });
        const used = Object.keys(ctx.slices[plate].stats.byFilamentG).map(Number);
        if (spools.length && used.length) list = Array.from({ length: Math.max(...used) }, (_, i) => spools[nearest(i + 1)]);
      }
    }
    progress.onmessage = v => { bar.value = v; text.textContent = v < 1 ? `Enviado el ${Math.round(v * 100)} %` : 'Esperando la respuesta de la impresora…'; };
    dialog('Enviando', [bar, text], [['Cancelar', () => invoke('cancel_send')]]);
    try {
      const msg = await invoke('send_gcode', { host: host(), plate, name, start: begin, spools: list, thumbnails: ctx.thumbnails(plate), progress });
      toast(msg);
      ctx.slicy('exito', 'Enviado', msg);
      if (begin) { await ctx.setTab('link'); watch(true); }
      return msg;
    } catch (e) { toast(String(e), true); ctx.slicy('error', 'No se ha enviado', String(e)); throw e; }
    finally { $('dialog').close(); }
  }

  // ── Dibujo ──
  async function discover() {
    found = await run('Buscando impresoras en tu red…', () => invoke('discover_printers'));
    draw();
  }
  async function test() {
    const msg = await run('Probando la conexión…', () => invoke('test_printer', { host: host() }));
    toast(msg);
  }
  async function slots() {
    const list = await run('Leyendo impresoras…', () => invoke('host_printers', { host: host() }));
    if (!list.length) return toast('El servidor no tiene impresoras.', true);
    const s = h('select', {}, list.map(([id, n]) => h('option', { value: id }, n)));
    const id = await dialog('Elegir impresora', [s], [['Cancelar'], ['Elegir', () => s.value, 'primary']]);
    if (id) { host().slot = id; keep(); draw(); }
  }
  function form() {
    const x = host(), k = info();
    const field = (key, label, type = 'text') => { const i = h('input', { type, value: x[key], autocomplete: 'off', spellcheck: false, onchange: () => { x[key] = i.value.trim(); keep(); if (key === 'name') draw(); } }); return h('label', { className: 'field' }, label, i); };
    const kind = h('select', { onchange: () => { x.kind = kind.value; stop(); status = null; spools = null; keep(); draw(); } }, conn.kinds.map(k => h('option', { value: k.id }, k.name)));
    kind.value = x.kind;
    return h('div', { className: 'card' }, h('h3', {}, 'Conexión'), field('name', 'Nombre'), h('label', { className: 'field' }, 'Tipo', kind),
      ...(ready() ? [field('address', x.kind === 'simplyPrint' ? 'Organización' : 'Dirección'), k.key && field('key', k.key, 'password') || '', ...(k.login ? [field('user', 'Usuario'), field('password', 'Contraseña', 'password')] : []), k.slot && field('slot', k.slot) || ''] : []),
      h('p', { className: 'note' }, k.help),
      ready() && h('div', { className: 'bar' }, h('button', { className: 'btn', onclick: () => call(test) }, 'Probar'), ['repetier', 'obico', 'simplyPrint'].includes(x.kind) && h('button', { className: 'btn', onclick: () => call(slots) }, 'Elegir impresora…')) || '',
      ready() && (k.key || k.login) && h('p', { className: 'note' }, `Las claves se guardan sin cifrar en ${conn.path}.`) || '',
      h('button', { className: 'link', onclick: () => call(async () => { if (await dialog(`¿Olvidar «${x.name}»?`, [h('p', { className: 'note' }, 'Se borran su dirección y sus claves de este equipo.')], [['Volver'], ['Olvidar', () => true, 'amber']])) { conn.hosts.splice(conn.selected, 1); choose(Math.max(0, conn.selected - 1)); } }) }, 'Olvidar esta impresora'));
  }
  function drawStatus() {
    const box = $('link-status');
    if (!box) return;
    const s = status, temp = (t, name) => t && h('div', { className: 'metric' }, h('small', {}, name), h('b', {}, `${fmt(t[0], 0)}${t[1] ? ` / ${fmt(t[1], 0)}` : ''} °C`));
    const time = v => { const m = Math.round(v / 60); return m >= 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m} min`; };
    const busy = s && ['printing', 'paused'].includes(s.state);
    box.replaceChildren(...[h('h3', {}, 'Estado', h('button', { className: 'link', onclick: () => watch(!watching) }, watching ? 'Dejar de mirar' : 'Conectar')),
      failed && h('div', { className: 'warn' }, failed),
      !s && !failed && h('p', { className: 'note' }, watching ? 'Conectando…' : 'Pulsa «Conectar» para ver temperaturas y progreso.'),
      s && h('p', {}, h('b', {}, STATES[s.state] ?? s.state), s.file && ` · ${s.file}`),
      s?.message && h('p', { className: 'note' }, s.message),
      s?.progress != null && h('progress', { max: 1, value: s.progress }),
      s && h('p', { className: 'note' }, [s.progress != null && `${fmt(s.progress * 100, 0)} %`, s.layer && `capa ${s.layer[0]} de ${s.layer[1]}`, s.leftS != null && `quedan ${time(s.leftS)}`, s.elapsedS != null && `lleva ${time(s.elapsedS)}`].filter(Boolean).join(' · ')),
      s && h('div', { className: 'temps' }, temp(s.nozzle, 'Boquilla') || '', temp(s.bed, 'Placa') || '', s.chamber != null && temp([s.chamber], 'Cámara') || ''),
      busy && h('div', { className: 'bar' }, s.state === 'paused' ? h('button', { className: 'btn', onclick: () => call(() => control('resume')) }, 'Reanudar') : h('button', { className: 'btn', onclick: () => call(() => control('pause')) }, 'Pausar'), h('button', { className: 'btn amber', onclick: () => call(() => control('cancel')) }, 'Cancelar impresión')),
      watching && h('button', { className: 'btn wide', onclick: () => call(film) }, camera ? 'Cerrar la cámara' : 'Ver la cámara'), camera].filter(Boolean));
  }
  function draw() {
    if (ctx.tab !== 'link') return;
    const kindName = id => conn.kinds.find(k => k.id === id)?.name ?? id;
    $('link-page').replaceChildren(
      h('div', { className: 'bar' }, ...conn.hosts.map((x, i) => h('button', { className: `btn${i === conn.selected ? ' on' : ''}`, onclick: () => choose(i) }, x.name)), h('button', { className: 'btn', onclick: () => add() }, '+ Impresora'), h('button', { className: 'btn', onclick: () => call(discover) }, 'Buscar en la red'),
        h('span', { className: 'grow' }), h('button', { className: 'btn primary', disabled: !ready() || !ctx.can(ctx.project.active) || !!ctx.project.pending, onclick: () => call(send) }, 'Enviar la cama actual…')),
      found && h('div', { className: 'card' }, h('h3', {}, 'Encontradas', h('button', { className: 'link', onclick: () => { found = null; draw(); } }, 'Cerrar')), found.length ? h('p', { className: 'note' }, 'Pulsa la tuya para añadirla.') : '', found.length ? found.map(f => h('button', { className: 'row', onclick: () => { found = null; add({ name: f.name, kind: f.kind, address: f.address, slot: f.slot }); } }, h('span', {}, f.name), h('small', {}, `${kindName(f.kind)} · ${f.address}`))) : h('p', { className: 'note' }, 'No ha respondido ninguna. Comprueba que está encendida y en la misma red, y vuelve a buscar. También puedes pulsar «+ Impresora» y escribir la dirección IP que sale en su pantalla.')) || '',
      host() ? h('div', { className: 'cols' }, form(), h('div', {}, h('div', { className: 'card', id: 'link-status' }),
        ready() && ['creality', 'flashforge'].includes(host().kind) && h('div', { className: 'card' }, h('h3', {}, 'Bobinas', h('button', { className: 'link', onclick: () => call(readSpools) }, 'Leer')),
          spools?.length ? [...spools.map(s => h('div', { className: 'row' }, h('i', { className: 'swatch', style: /^#[0-9a-f]{6}$/i.test(s.color) ? `background:${s.color}` : '' }), h('span', {}, `${s.material} ${s.name}`), h('small', {}, place(s)))), h('button', { className: 'btn wide', onclick: () => call(useSpools) }, 'Usar estos colores en el proyecto')] : h('p', { className: 'note' }, spools ? 'No hay bobinas cargadas.' : 'Lee las bobinas del cambiador para asignarlas al enviar.')) || ''))
        : h('div', { className: 'card' }, h('h3', {}, 'Aún no hay impresoras'), h('p', { className: 'note' }, 'Busca la tuya en la red o añádela con su dirección. El programa habla directamente con ella, sin cuentas ni servidores intermedios.')));
    drawStatus();
  }
  function remove(i) { conn.hosts.splice(i, 1); choose(Math.max(0, Math.min(conn.selected, conn.hosts.length - 1))); }
  return { start, render: draw, stop, send, ready, upload, add, remove, select: choose, hosts: () => conn.hosts, kinds: () => conn.kinds, selected: () => conn.selected };
}
