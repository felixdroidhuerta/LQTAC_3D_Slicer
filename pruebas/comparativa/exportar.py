# Crea informe.html (un solo archivo, con los datos dentro) e informe.pdf a partir de los resultados.
import json,os,re,subprocess,tempfile
A=os.path.dirname(os.path.abspath(__file__)); src=open(A+'/panel.py',encoding='utf8').read().split('ThreadingHTTPServer((')[0]
g=dict(__file__=A+'/panel.py'); exec(src,g); datos=g['leer']()
for m in datos: m['nota']={'El de Qbit':'El más grande de los tres'}.get(m['nota'],m['nota'])
s=open(A+'/panel.html',encoding='utf8').read()
s=s[:s.index('async function tick')]+'draw('+json.dumps(datos,ensure_ascii=False).replace('</','<\\/')+");$('live').textContent='Comparación hecha el 24 de diciembre de 2026.';\n</script></body></html>"
intro='''<section><h2>Qué se ha comparado</h2><p>Slicy es el asistente de 3D Slicer by LQTAC, un programa que prepara piezas para impresión 3D. Convierte frases normales en órdenes del programa y funciona en el propio ordenador, sin internet. Se han probado tres modelos de lenguaje con las mismas frases.</p></section>
<section><h2>Conclusión</h2><p><b>Se mantiene Qwen3 1,7B.</b> Con el manual, el modelo solo acierta 11 de 12, igual que Qwen3 4B, y tarda 31 s de media frente a 46 s. Darle la información adecuada ha contado más que cambiar de modelo.</p></section>'''
notas='''<section><h2>Cómo se ha medido</h2><ul><li>Portátil con Intel i5-8265U y 16 GB de memoria, sin tarjeta gráfica dedicada.</li><li><b>Sin ajustar:</b> cada modelo con el asistente tal como estaba. <b>Ajustado:</b> obligado a responder con una orden y con mejor selección de herramientas. <b>Con manual:</b> recibe además la frase dicha con las palabras del programa y las fichas y ejemplos que le tocan.</li><li><b>Slicy completo:</b> el vocabulario resuelve al momento las frases claras y el modelo se ocupa del resto. Por eso hay respuestas de 1 segundo.</li></ul></section>
<section><h2>Límites de la prueba</h2><ul><li>Son 12 frases por ronda y una sola pasada: una diferencia de una o dos puede ser casualidad.</li><li>Los ajustes se hicieron viendo fallar las 12 primeras frases, así que esas rondas salen algo favorecidas. Por eso se añadieron 12 nuevas.</li><li>Una de las nuevas, «ponlo de espaldas», coincidió con una expresión del vocabulario.</li><li>La comprobación mira el resultado principal. LFM3 colocó el texto LUNA en relieve cuando se pedía hundido, y cuenta como acierto.</li><li>Tras la prueba se corrigieron dos frases que falló Qwen3 1,7B. Las cifras son las de antes de corregirlas.</li></ul></section>'''
s=s.replace('<div class="tiles" id="tiles">',intro+'<div class="tiles" id="tiles">',1).replace('<section><h2>Solo el modelo, frase',notas+'<section><h2>Solo el modelo, frase',1)
s=s.replace('</style>','ul{margin:8px 0 0;padding-left:20px;color:var(--ink2)}li{margin:5px 0}b{color:var(--ink)}\n@page{size:A4 landscape;margin:10mm}@media print{body{padding:0;background:#fff}main{max-width:none}section{break-inside:avoid}.scroll{overflow:visible}*{-webkit-print-color-adjust:exact;print-color-adjust:exact}.scroll table{min-width:0!important;font-size:11px}th,td{padding:5px 6px}.hint{display:none}}\n</style>',1)
s=s.replace(' Pasa el ratón por un resultado para ver qué hizo.','<span class="hint"> Pasa el ratón por un resultado para ver qué hizo.</span>')
open(A+'/informe.html','w',encoding='utf8').write(s)
edge=next((p for p in (os.environ.get(v,'')+r'\Microsoft\Edge\Application\msedge.exe' for v in ('ProgramFiles(x86)','ProgramFiles')) if os.path.exists(p)),None)
if edge:
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as t: subprocess.run([edge,'--headless','--disable-gpu','--user-data-dir='+t,'--no-pdf-header-footer','--print-to-pdf='+A+'\\informe.pdf','file:///'+(A+'/informe.html').replace('\\','/')],capture_output=True,timeout=60)
for f in ('informe.html','informe.pdf'): print(f,os.path.exists(A+'/'+f) and os.path.getsize(A+'/'+f))
print('datos personales:',re.findall(r'(?i)huerta|f[ée]lix|C:\\\\|@gmail',s))
