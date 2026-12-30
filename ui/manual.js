// Lo que Slicy sabe del programa y de cómo habla la gente.
// Las fichas de herramientas y ajustes salen del propio programa, así que no se quedan anticuadas.
// Las palabras salen de vocabulario.md y del archivo de la persona, que se suma al de serie.
const { invoke } = window.__TAURI__.core;

const fold = s => [...String(s)].map(c => { const f = c.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase(); return f.length === c.length ? f : c.toLowerCase().length === c.length ? c.toLowerCase() : c; }).join('');
const safe = s => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const root = w => w.length > 5 ? w.slice(0, w.length - 2) : w;
const DULL = new Set('que los las del con por para una uno unos unas este esta ese esa esto eso como mas muy pero sin sobre algo todo quiero hacer haz ponle poner tenga donde haga dos tres cuatro cinco seis siete ocho nueve diez veinte altura mitad'.split(' '));
const wordsOf = s => fold(s).split(/[^a-z0-9ñ]+/).filter(w => w.length > 2 && !DULL.has(w));
const LO = '(lo|la|los|las|le|les|me|melo|mela|selo|sela)?';

/** Lee un vocabulario. Las líneas mal escritas se saltan y se devuelven en `bad`. */
export function parseWords(text) {
  const out = { expresiones: [], ajustes: [], opciones: [], herramientas: [], ejemplos: [], bad: [] };
  let part = null;
  for (const line of String(text ?? '').replace(/^\uFEFF/, '').split(/\r?\n/)) {
    const head = /^##\s+(.+?)\s*$/.exec(line);
    if (head) { part = out[fold(head[1])] && fold(head[1]) !== 'bad' ? fold(head[1]) : null; continue; }
    const m = /^\s{0,3}-\s+(.+?)\s+=\s+(.+?)\s*$/.exec(line);
    if (!m) { if (part && /^\s{0,3}-\s/.test(line)) out.bad.push(line.trim()); continue; }
    if (!part) continue;
    if (part === 'ejemplos') {
      const e = /^(slicer_\w+)\s+(\{.*\})$/.exec(m[1]);
      try { out.ejemplos.push({ tool: e[1], args: JSON.parse(e[2]), said: m[2] }); } catch { out.bad.push(line.trim()); }
      continue;
    }
    out[part].push({ is: m[1], said: m[2].split(/\s*,\s*/).filter(Boolean) });
  }
  return out;
}

export function createManual(ctx) {
  const { tools } = ctx;
  let book = parseWords(''), swaps = [], base = '';
  const has = (t, phrase) => new RegExp(`(?:^|[^a-z0-9ñ])${safe(fold(phrase))}(?![a-z0-9ñ])`).test(t);

  function build(own) {
    const a = parseWords(base), b = parseWords(own);
    // Lo de la persona va delante: si repite una expresión, manda la suya.
    book = Object.fromEntries(Object.keys(a).map(k => [k, [...b[k], ...a[k]]]));
    book.bad = b.bad;
    const seen = new Set();
    swaps = book.expresiones.flatMap(e => e.said.map(s => ({ from: fold(s), to: e.is }))).filter(s => !seen.has(s.from) && seen.add(s.from)).sort((x, y) => y.from.length - x.from.length)
      .map(s => { const [first, ...rest] = s.from.split(/\s+/); return { ...s, re: new RegExp(`(^|[^a-z0-9ñ])${safe(first)}${/(?:lo|la|le|me)$/.test(first) && first.length > 5 ? '()' : LO}${rest.length ? `\\s+${rest.map(safe).join('\\s+')}` : ''}(?![a-z0-9ñ])`) }; });
  }
  async function load() {
    const [ours, own] = await invoke('vocabulary_load');
    base = ours;
    build(own);
    return book.bad;
  }
  const ready = load();

  /** Cambia las expresiones de la calle por las que Slicy conoce. Lo que se escribe entre medias conserva mayúsculas y acentos. */
  function translate(text) {
    let t = String(text), used = 0;
    const done = [];
    // Las palabras que se van a grabar o a poner de nombre no se tocan.
    const hold = /(?:la palabra|el texto|el nombre de|llam\S*|nombre a|[«"“])\s*(.+)$/i.exec(t), limit = () => hold ? t.length - hold[1].length : Infinity;
    for (const s of swaps) {
      const m = s.re.exec(fold(t));
      if (!m || m.index >= limit() || used > 4) continue;
      const at = m.index + m[1].length, end = m.index + m[0].length;
      if (done.some(d => at < d[1] && end > d[0])) continue;
      const to = m[2] && !/\s/.test(s.to) ? s.to + m[2] : s.to;
      t = t.slice(0, at) + to + t.slice(end); used++;
      const grow = to.length - (end - at);
      for (const d of done) if (d[0] >= end) { d[0] += grow; d[1] += grow; }
      done.push([at, at + to.length]);
    }
    // Las explicaciones del final no cambian la orden.
    if (!hold) t = t.replace(/[,;]\s*(?:que (?:est[aá]|me|se ve|queda|ya)|porque|ya que|ya no|es que|as[ií])(?![a-záéíóúñ])[^\d]*$/i, '').replace(/\s+para (?!imprimir)[a-záéíóú]+r(?:l[oae]s?)?\s*\.?$/i, '');
    return t.trim();
  }

  const cards = () => { const seen = new Set(); return tools.cards().filter(d => !seen.has(d.key) && seen.add(d.key)); };
  const named = key => book.ajustes.filter(a => a.is === key).flatMap(a => a.said);
  /** Clave de un ajuste a partir de una de sus formas de llamarlo. */
  const keyOf = said => { const f = fold(said).trim(); return book.ajustes.find(a => a.said.some(s => fold(s) === f))?.is ?? null; };
  /** ¿La frase nombra este ajuste? */
  const names = (key, said) => { const t = fold(said); return named(key).some(s => has(t, s)) || book.opciones.some(o => o.is.split(':')[0].trim() === key && o.said.some(s => has(t, s))); };

  /** Opciones que nombra la frase: «relleno de triángulos» → infillPattern: triangles. */
  function picks(said) {
    const t = fold(said), out = {};
    // Dos opciones del mismo ajuste son una duda, no una orden.
    const twice = new Set();
    for (const o of book.opciones) {
      const [key, value] = o.is.split(':').map(s => s.trim());
      if (!o.said.some(s => has(t, s)) || !named(key).some(s => has(t, s))) continue;
      if (key in out && out[key] !== value) twice.add(key);
      out[key] = value;
    }
    for (const k of twice) delete out[k];
    return out;
  }
  /** Ajustes con un número, para el entendedor rápido. Gana el nombre más largo. */
  const numeric = () => Object.fromEntries(book.ajustes.flatMap(a => a.said.map(s => [fold(s), a.is])).filter(([, k]) => !['infillPattern', 'support', 'supportStyle', 'seam', 'ironing', 'fuzzySkin', 'primeTower'].includes(k)));

  const hintsFor = tool => book.herramientas.filter(h => h.is === tool).flatMap(h => h.said).flatMap(wordsOf);
  /** Lo que el modelo necesita saber para esta frase, y nada más. */
  function hints(said) {
    const t = fold(said), w = [...new Set(wordsOf(said))], like = list => w.filter(x => list.some(y => y === x || x.length > 3 && y.startsWith(root(x)))).length, lines = [];
    const found = cards().map(d => [3 * named(d.key).filter(s => has(t, s)).length + 4 * book.opciones.filter(o => o.is.split(':')[0].trim() === d.key && o.said.some(s => has(t, s))).length + (d.section === 'process' ? like(wordsOf(`${d.group} ${d.label}`)) : 0) * .5, d]).filter(x => x[0] >= 3).sort((a, b) => b[0] - a[0]).slice(0, 3);
    for (const [, d] of found) lines.push(`Ajuste ${d.key}: ${d.group.split(' · ').at(-1)}, ${d.label.toLowerCase()}. ${typeof d.unit === 'object' ? `Opciones: ${Object.entries(d.unit).map(([k, v]) => `${k} (${v})`).join(', ')}` : typeof d.value === 'boolean' ? 'true o false' : `Número${d.unit ? ` en ${d.unit}` : ''}, ahora ${d.value}`}.`);
    const near = book.ejemplos.map(e => { const l = e.words ??= [...new Set(wordsOf(`${e.said} ${translate(e.said)}`))]; return [like(l) / Math.sqrt(l.length + 1), e]; }).filter(x => x[0] > .3).sort((a, b) => b[0] - a[0]).slice(0, 2);
    for (const [, e] of near) lines.push(`Ejemplo: «${e.said}» → ${e.tool} ${JSON.stringify(e.args)}`);
    return lines.join('\n');
  }

  /** El manual entero, para leerlo. */
  function markdown() {
    const cell = s => String(s ?? '').replace(/\|/g, '/').replace(/\n/g, ' '), kind = p => p.enum ? p.enum.map(v => `\`${v}\``).join(', ') : { string: 'texto', number: 'número', integer: 'número entero', boolean: 'sí o no', object: 'lista de pares', array: 'lista' }[p.type] ?? p.type;
    const l = ['# Manual de herramientas de Slicy', '', 'Lo genera el programa con `pruebas/ui/correr.ps1 manual.py` a partir de sus herramientas y ajustes. No se edita a mano: las palabras y los ejemplos se cambian en `ui/vocabulario.md`.', '', `${tools.list.length} herramientas y ${cards().length} ajustes.`, '', '## Herramientas', ''];
    for (const t of tools.list) {
      const must = t.inputSchema.required ?? [], ex = book.ejemplos.filter(e => e.tool === t.name);
      l.push(`### ${t.title} · \`${t.name}\``, '', t.description, '', `Tipo: ${{ read: 'solo consulta', edit: 'cambia el proyecto y se puede deshacer' }[t.risk] ?? t.risk}.`, '');
      if (Object.keys(t.inputSchema.properties).length) l.push('| Dato | Qué es | Valores |', '| --- | --- | --- |', ...Object.entries(t.inputSchema.properties).map(([k, p]) => `| \`${k}\`${must.includes(k) ? ' (obligatorio)' : ''} | ${cell(p.description)} | ${cell(kind(p))} |`), '');
      if (ex.length) l.push('Ejemplos:', '', ...ex.map(e => `- «${e.said}» → \`${JSON.stringify(e.args)}\``), '');
    }
    l.push('## Ajustes', '', 'Se cambian con `slicer_settings_set`.', '');
    for (const [s, title] of [['process', 'Proceso'], ['filament', 'Filamento'], ['printer', 'Impresora']]) {
      l.push(`### ${title}`, '', '| Clave | Nombre | Valores | También se dice |', '| --- | --- | --- | --- |');
      for (const d of tools.cards().filter(d => d.section === s)) l.push(`| \`${d.key}\` | ${cell(`${d.group} · ${d.label}`)}${d.hint ? `. ${cell(d.hint)}` : ''} | ${typeof d.unit === 'object' ? cell(Object.entries(d.unit).map(([k, v]) => `\`${k}\` (${v})`).join(', ')) : typeof d.value === 'boolean' ? 'sí o no' : typeof d.value === 'string' ? 'texto' : `número${d.unit ? ` (${cell(d.unit)})` : ''}`} | ${cell(named(d.key).join(', '))} |`);
      l.push('');
    }
    return l.join('\n');
  }
  return { ready, load, translate, picks, numeric, names, keyOf, hints, hintsFor, markdown, get bad() { return book.bad; } };
}
