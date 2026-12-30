# Con una impresora de verdad encendida en la red: buscarla, añadirla, probar la conexión y leer su estado. No le envía nada.
from arnes import *
r=js(C+"""document.querySelector('[data-tab=link]').click();await wait(300);const L=$('link-page');btn('Buscar en la red',L).click();await wait(4500);await idle();
const filas=[...L.querySelectorAll('.card .row')].map(e=>e.innerText.replace(/\\s+/g,' ')),texto=L.innerText;return [filas,/Pulsa la tuya/.test(texto)]"""); print('encontradas',r); shot('red_1')
if not r[0]: fin(); sys.exit('Ninguna impresora ha respondido.')
r=js(C+"""const L=$('link-page');L.querySelector('.card .row').click();await wait(400);btn('Probar',L).click();await wait(300);await idle();const t=$('toast').textContent;
btn('Conectar',$('link-status')).click();await until(()=>/°C/.test($('link-status').innerText));return [t,$('link-status').innerText.replace(/\\s+/g,' '),__err]"""); print(r); shot('red_2')
js(C+"const L=$('link-page');btn('Dejar de mirar',L).click();btn('Olvidar esta',L).click();await wait(300);btn('Olvidar',$('dialog')).click();await wait(500)")
ok='conectada' in r[0] and not r[2]; print('BIEN' if ok else 'MAL'); fin(); sys.exit(not ok)
