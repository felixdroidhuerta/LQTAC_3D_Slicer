// Pantalla de carga: app.js avisa de cada paso real del arranque.
// Va aparte y sin módulos para poder explicar un fallo aunque app.js no llegue a cargarse.
(() => {
  const $ = id => document.getElementById(id), box = $('splash');
  // Lo justo para que no sea un destello cuando el arranque es inmediato.
  const SHOWN = 1500, born = performance.now();
  let over = false;
  const close = () => { over = true; box.classList.add('out'); setTimeout(() => box.remove(), 400); };
  const step = (percent, text) => { if (over) return; $('splash-fill').style.width = $('splash-percent').textContent = `${percent}%`; $('splash-text').textContent = text; };
  const fail = e => {
    if (over) return;
    box.classList.add('bad');
    $('splash-text').textContent = `No se ha podido iniciar: ${e?.message ?? e}`;
    $('splash-close').hidden = false;
  };
  $('splash-close').onclick = close;
  window.addEventListener('error', e => fail(e.error ?? e.message));
  window.addEventListener('unhandledrejection', e => fail(e.reason));
  window.splash = { step, done() { step(100, '¡Todo listo para crear!'); setTimeout(close, Math.max(250, SHOWN - (performance.now() - born))); } };
})();
