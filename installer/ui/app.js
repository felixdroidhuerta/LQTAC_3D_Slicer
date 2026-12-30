/* Pantallas del instalador y del desinstalador. Slicy habla en el bocadillo de la izquierda.
   Las órdenes están en src/setup.rs. */
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = id => document.getElementById(id);
const view = $('view');
const escape = s => String(s ?? '').replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`);
const gb = bytes => `${(bytes / 1e9).toFixed(1).replace('.', ',')} GB`;
const size = bytes => (bytes < 1e9 ? `${Math.max(1, Math.round(bytes / 1e6))} MB` : gb(bytes));
const CANCELLED = 'cancelado';
/** Lo que se descarga de GitHub, aproximado, y el espacio que pide mientras se instala. */
const SLICY = { bytes: 1.9e9, need: 5e9 };
const RELEASES = 'https://api.github.com/repos/felixdroidhuerta/LQTAC_3D_Slicer/releases?per_page=50';

let status, free = null, busy = false;
/** La IA está publicada en GitHub: null mientras se consulta o si no hay conexión. */
let published = null;
const choice = { dir: '', desktop: true, startMenu: true, slicy: false, clients: new Set(), open: true, deleteData: false };

async function checkPublished() {
  try {
    const r = await fetch(RELEASES, { headers: { Accept: 'application/vnd.github+json' } });
    if (r.status === 404) return false;
    if (!r.ok) return null;
    return (await r.json()).some(x => !x.draft && !x.prerelease && x.tag_name?.startsWith('components-v') && x.assets?.some(a => a.name === 'components.json'));
  } catch { return null; }
}

const still = matchMedia('(prefers-reduced-motion: reduce)');
const pose = name => { $('slicy').src = `assets/slicy/${still.matches ? 'quieto/' : ''}${name}.webp`; };
let quiet = 0;
/** Habla un rato, según lo largo que sea el texto, y se queda en `after`. */
function say(text, after = 'reposo') {
  const bubble = $('say');
  bubble.textContent = text;
  bubble.classList.remove('pop');
  void bubble.offsetWidth;
  bubble.classList.add('pop');
  clearTimeout(quiet);
  if (after === 'procesando' || after === 'saludo') return pose(after);
  pose('hablando');
  quiet = setTimeout(() => pose(after), Math.min(4200, 900 + text.length * 28));
}

function steps(now, total) {
  $('steps').innerHTML = Array.from({ length: total }, (_, i) => `<li class="${i < now ? 'done' : i === now ? 'now' : ''}" aria-current="${i === now ? 'step' : 'false'}"></li>`).join('');
}

function screen(title, lead, content, actions) {
  view.innerHTML = `<h1>${title}</h1>${lead ? `<p class="lead">${lead}</p>` : ''}<div class="content">${content}</div><div class="actions">${actions}</div>`;
  view.focus();
}

const on = (id, fn, event = 'click') => $(id)?.addEventListener(event, fn);
const close = () => invoke('close');
const updating = () => status.installed !== null;
const check = (id, on, label) => `<label class="toggle"><input type="checkbox" class="check" id="${id}" ${on ? 'checked' : ''} />${label}</label>`;
const LATER = 'Puedes añadirla más tarde volviendo a abrir este instalador.';

// ───────────── Instalar ─────────────

const STEPS = 6;
const openNotice = action => `<div class="alert">La ventana de 3D Slicer está abierta y hay que cerrarla para ${action}. Guarda antes lo que tengas a medias.</div>`;

function welcome() {
  steps(0, STEPS);
  const update = updating();
  say(status.running ? '3D Slicer está abierto. Si quieres, lo cierro yo.' : update ? '¡Hola de nuevo! Voy a poner al día 3D Slicer. Tus perfiles y ajustes no se tocan.' : '¡Hola! Soy Slicy. Te ayudo a instalar 3D Slicer en un momento.', status.running ? 'aviso' : 'saludo');
  screen(
    update ? 'Actualizar 3D Slicer' : 'Bienvenida',
    update ? `Tienes instalada la versión ${escape(status.installed || 'anterior')}. Se instalará la ${escape(status.version)}.` : `3D Slicer ${escape(status.version)}: prepara, corta, pinta y lamina tus piezas para imprimirlas en 3D.`,
    `${status.running ? openNotice(update ? 'actualizarlo' : 'instalarlo') : ''}
     <ul class="list">
       <li>Programa <span>${size(status.appSize)}</span></li>
       <li>La IA de Slicy <span>opcional, ${gb(status.source?.bytes ?? SLICY.bytes)}</span></li>
       <li>Conexión con Claude y Codex <span>opcional</span></li>
       <li class="keep">Tus proyectos, perfiles y ajustes <span>no se tocan</span></li>
     </ul>
     <p class="note">Se instala solo para tu usuario y no hace falta ser administrador.</p>`,
    `<button class="btn link" id="cancel">Cancelar</button><span class="spacer"></span>${status.running ? '<button class="btn" id="shut">Cerrar 3D Slicer</button>' : ''}<button class="btn primary" id="next" ${status.running ? 'disabled' : ''}>${update ? 'Actualizar' : 'Empezar'}</button>`,
  );
  on('cancel', close);
  on('shut', () => shutDown(welcome));
  on('next', folder);
}

/** Cierra 3D Slicer y vuelve a pintar la pantalla. El que usan Claude y Codex sin ventana se cierra solo al instalar. */
async function shutDown(redraw) {
  $('shut').disabled = true;
  try { status.running = await invoke('close_running', { dir: status.dir }); } catch { status.running = true; }
  redraw();
  if (status.running) say('No he podido cerrarlo. Cierra tú la ventana de 3D Slicer y prueba otra vez.', 'error');
  else say('Cerrado. Ya podemos seguir.', 'exito');
}

async function folder() {
  steps(1, STEPS);
  const update = updating();
  const [space, open] = await invoke('place', { dir: choice.dir });
  free = space;
  const short = free !== null && free < status.appSize;
  if (!open) say('En esa carpeta no puedo escribir. Elige otra, por ejemplo la que te propuse.', 'aviso');
  else say(update ? 'Lo dejo donde estaba. Si quieres, cambia los accesos directos.' : '¿Dónde lo guardo? Te propongo tu carpeta de programas: no necesita permisos.', 'escuchando');
  screen(
    'Carpeta y accesos',
    '',
    `<div><label class="title" for="dir">Carpeta del programa</label>
       <div class="row"><input class="field" id="dir" value="${escape(choice.dir)}" ${update ? 'readonly' : ''} spellcheck="false" />${update ? '' : '<button class="btn" id="pick">Cambiar…</button>'}</div>
       <p class="note" style="margin-top:6px">Necesita <b>${size(status.appSize)}</b>${free !== null ? ` · Hay <b>${gb(free)}</b> libres` : ''}. La IA de Slicy, si la eliges, también se guarda aquí.</p></div>
     ${short ? '<div class="alert">No hay espacio suficiente en esa unidad.</div>' : ''}
     ${open ? '' : '<div class="alert">No se puede escribir en esa carpeta. Tiene que ser una carpeta tuya, con su unidad y sin permisos de administrador.</div>'}
     ${check('desktop', choice.desktop, 'Acceso directo en el escritorio')}
     ${check('start', choice.startMenu, 'Acceso en el menú Inicio')}`,
    `<button class="btn" id="back">Atrás</button><span class="spacer"></span><button class="btn primary" id="next" ${short || !open ? 'disabled' : ''}>Siguiente</button>`,
  );
  on('pick', async () => {
    const picked = await invoke('pick_folder', { current: choice.dir });
    if (picked) { choice.dir = picked; folder(); }
  });
  on('dir', e => { choice.dir = e.target.value.trim(); folder(); }, 'change');
  on('desktop', e => { choice.desktop = e.target.checked; }, 'change');
  on('start', e => { choice.startMenu = e.target.checked; }, 'change');
  on('back', welcome);
  on('next', () => brain());
}

function brain(first = true) {
  steps(2, STEPS);
  const s = status.source, have = status.slicy, none = !have && !s && published === false;
  if (none) choice.slicy = false;
  if (first) {
    if (have) say('Mi IA ya está en este equipo. No hay que hacer nada.', 'exito');
    else if (none) say('Mi IA todavía no está publicada. No pasa nada: entiendo las órdenes habituales sin ella.', 'aviso');
    else say('Sin mi IA ya entiendo las órdenes habituales. Con ella podemos charlar con más libertad, pero pesa bastante.', 'pensando');
  }
  const where = !s ? 'Se descarga de GitHub.' : s.from === 'paquete' ? 'Está junto al instalador: no hay que descargar nada.' : `Se copia de ${escape(s.from)}, que ya está en este equipo: no hay que descargar nada.`;
  const { bytes, need } = s ?? SLICY, on_ = have || choice.slicy;
  const short = choice.slicy && !have && free !== null && need + status.appSize > free;
  screen(
    'Componente opcional',
    'El programa funciona completo sin él.',
    `<label class="option ${on_ ? 'on' : ''} ${have || none ? 'off' : ''}">
       <input type="checkbox" class="check" id="slicy-on" ${on_ ? 'checked' : ''} ${have || none ? 'disabled' : ''} />
       <span><strong>La IA de Slicy</strong><p>Un modelo de lenguaje para pedir las cosas con tus palabras. Funciona en tu equipo, sin conexión y sin enviar nada fuera. ${have || none ? '' : where}</p></span>
       ${have ? '<span class="chip ok">Ya instalada</span>' : none ? '<span class="chip off">Aún no publicada</span>' : `<span class="size">${s ? '' : '~'}${gb(bytes)}</span>`}
     </label>
     ${!have && !none ? `<p class="note">Necesita <b>${gb(need)}</b> libres${need > bytes * 1.5 ? ' mientras se instala' : ''} y un equipo con 8 GB de memoria o más. ${choice.slicy ? '' : LATER}</p>` : ''}
     ${!have && !s && published === null ? '<p class="note">No he podido consultar GitHub: puede que la descarga falle.</p>' : ''}
     ${short ? '<div class="alert">No hay espacio suficiente para la IA de Slicy.</div>' : ''}`,
    `<button class="btn" id="back">Atrás</button><span class="spacer"></span><button class="btn primary" id="next" ${short ? 'disabled' : ''}>Siguiente</button>`,
  );
  on('slicy-on', e => { choice.slicy = e.target.checked; brain(false); }, 'change');
  on('back', folder);
  on('next', () => connections());
}

function connections(first = true) {
  steps(3, STEPS);
  const found = status.clients.filter(c => c.detected);
  if (first) say(found.length ? `He visto ${found.map(c => c.name).join(' y ')} en tu equipo. Si los conecto, podrán manejar 3D Slicer cuando se lo pidas.` : 'Si usas Claude o Codex, puedo conectarlos para que manejen 3D Slicer cuando se lo pidas.', 'escuchando');
  const FILES = { claude: '~/.claude.json', 'claude-desktop': 'claude_desktop_config.json', codex: '~/.codex/config.toml' };
  screen(
    'Conexión con Claude y Codex',
    'Opcional. Les da las herramientas de 3D Slicer mediante MCP.',
    `${status.clients.map(c => `<label class="option ${choice.clients.has(c.id) ? 'on' : ''}">
        <input type="checkbox" class="check" data-client="${c.id}" ${choice.clients.has(c.id) ? 'checked' : ''} />
        <span><strong>${c.name}</strong><p>Se añade a ${FILES[c.id]}. Reinícialo para verlo.</p></span>
        ${c.detected ? '<span class="chip ok">Detectado</span>' : '<span class="chip off">No encontrado</span>'}
      </label>`).join('')}
     <p class="note">Antes de cambiar cada configuración se guarda una copia (.bak-3dslicer). Al desinstalar se quita la conexión.</p>`,
    `<button class="btn" id="back">Atrás</button><span class="spacer"></span><button class="btn primary" id="next">${updating() ? 'Actualizar' : 'Instalar'}</button>`,
  );
  view.querySelectorAll('input[data-client]').forEach(i => i.addEventListener('change', () => {
    choice.clients[i.checked ? 'add' : 'delete'](i.dataset.client);
    connections(false);
  }));
  on('back', () => brain(false));
  on('next', install);
}

function renderTasks(tasks, cancellable = false) {
  // Con la pantalla ya puesta solo se cambian las barras: así no se pierde un clic en «Cancelar».
  const boxes = view.querySelectorAll('.task');
  const html = t => `<header><b>${t.title}</b><span>${escape(t.detail)}</span></header>
    ${t.state === 'failed' ? `<p class="error">${escape(t.error)}</p>` : `<div class="meter ${t.state === 'run' && t.value === null ? 'waiting' : ''}" role="progressbar" aria-label="${t.title}" ${t.value === null ? '' : `aria-valuenow="${Math.round(t.value * 100)}"`}><i style="width:${t.state === 'done' ? 100 : Math.round((t.value ?? 0) * 100)}%"></i></div>`}`;
  if (boxes.length !== tasks.length || !!$('stop') !== cancellable) {
    screen(updating() ? 'Actualizando' : 'Instalando', '', tasks.map(() => '<div class="task"></div>').join(''), `<span class="spacer"></span>${cancellable ? '<button class="btn" id="stop">Cancelar la IA de Slicy</button>' : ''}`);
    on('stop', () => { $('stop').disabled = true; say(`La dejo para otro momento. ${LATER}`, 'aviso'); invoke('cancel'); });
  }
  view.querySelectorAll('.task').forEach((box, i) => { box.className = `task ${tasks[i].state}`; box.innerHTML = html(tasks[i]); });
}

/** Botones tras un fallo. Si lo que estorba es la ventana de 3D Slicer, ofrece cerrarla y seguir. */
async function offerRetry(retry) {
  const dir = choice.dir || status.dir, open = await invoke('is_window_open', { dir }).catch(() => false);
  view.querySelector('.actions').innerHTML = `<button class="btn link" id="quit">Salir</button><span class="spacer"></span><button class="btn primary" id="again">${open ? 'Cerrar 3D Slicer y seguir' : 'Reintentar'}</button>`;
  on('quit', close);
  on('again', async () => {
    $('again').disabled = true;
    if (open) await invoke('close_running', { dir }).catch(() => {});
    retry();
  });
}

async function install() {
  steps(4, STEPS);
  busy = true;
  const clients = [...choice.clients], withSlicy = choice.slicy && !status.slicy;
  const app = { title: '3D Slicer', detail: 'Copiando…', value: 0, state: 'run' };
  const mcp = clients.length && { id: 'mcp', title: 'Conexión MCP', detail: 'En espera', value: 0, state: 'wait' };
  const ai = withSlicy && { id: 'slicy', title: 'La IA de Slicy', detail: 'En espera', value: 0, state: 'wait' };
  const tasks = [app, mcp, ai].filter(Boolean);
  let getting = false;
  const off = [await listen('copia', ({ payload: p }) => {
    Object.assign(app, { value: p.done / p.total, detail: `${size(p.done)} de ${size(p.total)}` });
    renderTasks(tasks);
  }), await listen('modulo', ({ payload: p }) => {
    if (!getting) return;
    if (p.phase === 'download') Object.assign(ai, { value: p.received / p.total, detail: `${gb(p.received)} de ${gb(p.total)}` });
    if (p.phase === 'extract') Object.assign(ai, { value: null, detail: 'Descomprimiendo…' });
    renderTasks(tasks, true);
  })];
  say('¡Allá voy! Primero el programa, que es rápido.', 'procesando');
  renderTasks(tasks);
  try {
    await invoke('install_app', { options: { dir: choice.dir, desktop: choice.desktop, startMenu: choice.startMenu } });
    Object.assign(app, { state: 'done', detail: 'Listo', value: 1 });
  } catch (e) {
    Object.assign(app, { state: 'failed', error: String(e), detail: 'No se pudo' });
    off.forEach(f => f());
    busy = false;
    say('Algo me ha frenado. Te explico qué ha pasado.', 'error');
    renderTasks(tasks);
    return offerRetry(install);
  }
  if (mcp) {
    Object.assign(mcp, { state: 'run', value: null, detail: 'Conectando…' });
    renderTasks(tasks);
    try {
      const results = await invoke('connect_mcp', { dir: choice.dir, targets: clients }), name = r => status.clients.find(c => c.id === r.target)?.name;
      const failed = results.filter(r => !r.ok);
      Object.assign(mcp, failed.length ? { state: 'failed', detail: 'Incompleta', error: failed.map(r => `${name(r)}: ${r.error}`).join(' · ') } : { state: 'done', value: 1, detail: results.map(name).join(', ') });
    } catch (e) { Object.assign(mcp, { state: 'failed', detail: 'No se pudo', error: String(e) }); }
  }
  if (ai) {
    getting = true;
    Object.assign(ai, { state: 'run', value: null, detail: 'Preparando…' });
    say(status.source ? 'Ahora mi IA. Tardará un poco: son archivos grandes.' : 'Ahora mi IA. Tardará un rato: puedes ir a por un café.', 'procesando');
    renderTasks(tasks, true);
    try {
      await invoke('install_slicy', { dir: choice.dir, from: status.source?.dir ?? null });
      Object.assign(ai, { state: 'done', value: 1, detail: 'Lista' });
    } catch (e) {
      Object.assign(ai, { state: 'failed', detail: e === CANCELLED ? 'Cancelada' : 'No se pudo', error: e === CANCELLED ? 'Instalación cancelada.' : String(e) });
    }
    getting = false;
  }
  off.forEach(f => f());
  busy = false;
  done(tasks);
}

function done(tasks) {
  steps(5, STEPS);
  const failed = tasks.filter(t => t.state === 'failed');
  say(failed.length ? '3D Slicer ya está listo, aunque ha quedado algo pendiente.' : '¡Todo listo! Cuando quieras, preparamos tu primera pieza.', failed.length ? 'aviso' : 'exito');
  screen(
    updating() ? '3D Slicer está al día' : '3D Slicer está instalado',
    choice.startMenu ? 'Lo encontrarás en el menú Inicio, como «3D Slicer by LQTAC».' : '',
    `${failed.map(t => `<div class="alert info"><b>${t.title}</b>: ${escape(t.error)} ${t.id === 'slicy' ? LATER : 'Puedes repetirlo volviendo a abrir este instalador.'}</div>`).join('')}
     <ul class="list">${tasks.filter(t => t.state === 'done').map(t => `<li>${t.title} <span>${t.id === 'mcp' ? `conectado con ${escape(t.detail)}` : 'instalado'}</span></li>`).join('')}</ul>
     ${tasks.some(t => t.id === 'mcp' && t.state === 'done') ? '<div class="alert info">Falta tu permiso: en 3D Slicer, abre <b>Slicy › Ajustes</b> y activa «Permitir que Claude, Codex y otros clientes manejen la aplicación».</div>' : ''}
     ${check('open', choice.open, 'Abrir 3D Slicer ahora')}
     <p class="note">Para desinstalarlo: Configuración de Windows › Aplicaciones › 3D Slicer by LQTAC.</p>`,
    `<span class="spacer"></span><button class="btn primary" id="finish">Terminar</button>`,
  );
  on('open', e => { choice.open = e.target.checked; }, 'change');
  on('finish', async () => {
    if (choice.open) {
      try { await invoke('open_app', { dir: choice.dir }); } catch (e) { return say(String(e), 'error'); }
    }
    close();
  });
}

// ───────────── Desinstalar ─────────────

function goodbye(first = true) {
  steps(0, 3);
  $('bar-title').textContent = 'Desinstalación';
  if (first) say('¿Te vas? Recojo mis cosas y dejo las tuyas donde están.', 'reposo');
  const keep = !choice.deleteData;
  screen(
    'Desinstalar 3D Slicer',
    `Se borrará de <b>${escape(status.dir)}</b>:`,
    `${status.running ? openNotice('desinstalarlo') : ''}
     <ul class="list"><li>3D Slicer ${escape(status.installed)} <span>programa y accesos directos</span></li>
       ${status.slicy ? '<li>La IA de Slicy <span>componente</span></li>' : ''}
       <li>Conexión MCP <span>se quita de Claude y Codex</span></li>
       ${status.userData ? `<li class="${keep ? 'keep' : ''}">Perfiles, ajustes, impresoras y memoria de Slicy <span>${keep ? 'se quedan' : 'se borrarán'}</span></li>` : ''}
       <li class="keep">Tus proyectos y modelos <span>no se tocan</span></li></ul>
     ${status.userData ? check('data', choice.deleteData, 'Borrar también mis perfiles, ajustes, impresoras y lo que Slicy ha aprendido') : ''}`,
    `<button class="btn link" id="cancel">Cancelar</button><span class="spacer"></span>${status.running ? '<button class="btn" id="shut">Cerrar 3D Slicer</button>' : ''}<button class="btn danger primary" id="go" ${status.running ? 'disabled' : ''}>Desinstalar</button>`,
  );
  on('data', e => {
    choice.deleteData = e.target.checked;
    goodbye(false);
    if (choice.deleteData) say('¿Seguro? Si los borras no se podrán recuperar.', 'aviso');
  }, 'change');
  on('cancel', close);
  on('shut', () => shutDown(() => goodbye(false)));
  on('go', remove);
}

async function remove() {
  steps(1, 3);
  busy = true;
  say('Recogiendo mis cosas…', 'procesando');
  screen('Desinstalando', '', '<div class="task"><header><b>Borrando 3D Slicer</b></header><div class="meter" role="progressbar" aria-label="Desinstalando"><i style="width:0%"></i></div></div>', '<span class="spacer"></span>');
  const off = await listen('copia', ({ payload: p }) => { const bar = view.querySelector('.meter > i'); if (bar) bar.style.width = `${Math.round(p.done / p.total * 100)}%`; });
  try {
    await invoke('uninstall_app', { deleteData: choice.deleteData });
  } catch (e) {
    say('No he podido terminar. Te cuento por qué.', 'error');
    screen('No se pudo desinstalar', '', `<div class="alert">${escape(e)}</div>`, '');
    return offerRetry(remove);
  } finally { off(); busy = false; }
  steps(2, 3);
  say('Hecho. Si algún día vuelves, aquí estaré. ¡Hasta pronto!', 'durmiendo');
  screen('3D Slicer se ha desinstalado', status.userData && !choice.deleteData ? 'Tus perfiles y ajustes siguen guardados: si vuelves a instalarlo, los encontrarás tal cual.' : 'Puedes volver a instalarlo cuando quieras.', '', '<span class="spacer"></span><button class="btn primary" id="finish">Cerrar</button>');
  on('finish', close);
}

// ───────────── Arranque ─────────────

async function start() {
  on('minimize', () => invoke('minimize'));
  on('close', () => busy ? say('Espera un momento, que estoy en mitad de algo.', 'aviso') : close());
  try { status = await invoke('status'); } catch (e) {
    say('No consigo arrancar bien.', 'error');
    screen('Algo ha fallado', '', `<div class="alert">${escape(e)}</div>`, '<span class="spacer"></span><button class="btn" id="quit">Salir</button>');
    return on('quit', close);
  }
  if (status.mode === 'uninstall') return goodbye();
  choice.dir = status.dir;
  if (updating()) Object.assign(choice, { desktop: status.desktop, startMenu: status.startMenu });
  status.clients.filter(c => c.detected).forEach(c => choice.clients.add(c.id));
  if (!status.source && !status.slicy) checkPublished().then(v => { published = v; });
  welcome();
}

start();
