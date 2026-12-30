from arnes import *
P=0;F=[]
def ck(n,r,ok=True):
    global P
    if (ok(r) if callable(ok) else r==ok): P+=1
    else: F.append(n); print('✕',n,json.dumps(r,ensure_ascii=False)[:600])
Q=C+"""const sp=$('slicy-panel');if(sp.hidden){$('slicy-open').click();await wait(100)}
const quiet=()=>until(()=>sp.querySelector('.chat-in .btn').textContent==='Enviar',1200);const last=()=>[...sp.querySelectorAll('.msg')].at(-1)?.innerText;const chips=()=>[...sp.querySelectorAll('.ideas .btn')].map(b=>b.textContent);
const say=async t=>{const a=sp.querySelector('.chat-in textarea');a.value=t;sp.querySelector('.chat-in .btn').click();await wait(120)};const chip=async t=>{btn(t,sp.querySelector('.ideas')).click();await wait(150)};const ans=async t=>{await until(()=>$('slicy-ask'),900);btn(t,$('slicy-ask')).click();await wait(100)};"""
def J(x): return js(Q+x)
# 1. Frases: qué respuesta da cada una sin IA, con la pieza rota de dos colores del estado simulado.
frases=dict(revisar=["que errores tiene el modelo","¿qué le pasa a mi pieza?","se puede imprimir","está bien así?","hay algún problema","por qué sale en naranja","revisa la pieza"],
 arreglar=["arréglalo","arregla los errores","repara la pieza","vale, arréglala","corrige los problemas"],
 guia=["qué hago ahora","por dónde empiezo","cómo imprimo esto","y ahora qué","no sé cómo funciona esto","soy nueva, ¿qué hago?","quiero imprimirlo","¿cuál es el siguiente paso?"],
 ayuda=["ayuda","qué puedes hacer","¿qué sabes hacer?"],
 glosario=["qué es una malla abierta","qué son aristas no múltiples","que significa laminar","qué son los soportes","¿Qué es el PLA?"],
 cabe=["cabe en mi impresora","¿es demasiado grande?"], lamina=["cuánto va a tardar","cuánto filamento gasta","lamina","¿cuánto tiempo tarda?"], soportes=["necesita soportes","¿hacen falta soportes?"], ponsop=["ponle soportes"],
 material=["qué filamento uso","¿qué material me recomiendas?"], fuerte=["quiero que sea más resistente","se me rompe, hazla más fuerte"], bonita=["quiero que quede más bonito","que no se noten las capas","mejor calidad"], rapida=["tarda mucho","hazlo más rápido"],
 crece=["hazlo más grande","agrándala","quiero que sea más grande"], medida=["quiero que mida 15 cm de alto","que mida 15 cm de alto","hazla de 15 cm de alto"],
 colores=["tiene dos colores y mi impresora solo uno","tiene varios colores, ¿cómo la imprimo?"], cae=["se va a caer","se despega de la cama"], impresora=["no sé qué impresora tengo","cambiar de impresora"], sd=["cómo lo guardo en la sd","¿cómo lo paso a la impresora?"], atras=["no me gusta como ha quedado, vuelve atrás","déjalo como estaba"],
 pinta=["pinta toda la figura en negro","píntala entera de negro"], relieve=["ahora pinta las líneas de relieve del traje en dorado","pinta los relieves de dorado"], piezas=["hazme una copia por piezas separadas por colores con anclajes para pegarlas","separa los colores en piezas para pegarlas"],
 todo=["primero píntala toda en negro, luego pinta las líneas de relieve del traje en dorado y por último hazme una copia por piezas separadas por colores con anclajes para pegarlas"],
 ia=["¿por qué el cielo es azul?","cuéntame un chiste","pinta un cubo verde muy bonito encima","no toques los errores de la otra pieza y cambia solo la nueva"])
espera=dict(revisar='87 puntos',arreglar='repair',guia='Primero, una cosa',ayuda='Puedo hacer casi todo',glosario='glosario',cabe='cabe',lamina='slicer_slice',soportes='slicer_slice',ponsop='support',material='PLA: el más',fuerte='paredes',bonita='capas',rapida='tiempo',crece='de alto',medida='"height":150',colores='tres maneras',cae='borde',impresora='Ahora está elegida',sd='.gcode',atras='"undo"',pinta='"all"',relieve='"relief"',piezas='split_colors',todo='split_colors',ia='—')
R=js(C+"const [g,o,u]=await Promise.all(['glosario','orders','guia'].map(f=>import(new URL('./'+f+'.js',location.href).href)));const flat=s=>s.normalize('NFD').replace(/[\\u0300-\\u036f]/g,'').toLowerCase().replace(/[«»\"“”]/g,'').trim();const s=(await inv('get_settings')).settings;const fig={id:7,name:'Figura',bounds:{min:[0,0,0],max:[32,25,75]},plate:0,parts:[{kind:'solid',report:{openEdges:43,nonManifoldEdges:44,flippedEdges:0,triangles:443081}}],analysis:{class:'paintedSurface',filaments:[1,2]}};const ctx={project:{objects:[fig],palette:['#30312F','#B0935F'],plates:[''],active:0,pending:null,undo:'x'},settings:s,selection:[],slices:{}};return "+json.dumps([[k,x] for k,l in frases.items() for x in l])+".map(([k,t])=>{const a=g.explain(t,flat),b=a?null:o.understand(t,{flat,settings:()=>20,processes:[],known:()=>false}),c=a||b?null:u.guide(t,flat,ctx);return [k,t,a?'glosario '+a:b?JSON.stringify(b):c?c.text??JSON.stringify(c.plan??c.go):'—',c?.chips?.length??null]})")
for k,t,x,n in R:
    ck(f'[{k}] {t}',x,lambda x:espera[k] in x)
    if n==0: ck('sin botones: '+t,0,1)
r=[x for x in R if x[0]=='todo'][0]; ck('tres órdenes',json.loads(r[2]),lambda p:[s['tool'] for s in p]==['slicer_paint','slicer_paint','slicer_split_colors'] and [p[0]['args']['value'],p[1]['args']['value']]==[1,2])
print('frases',len(R),'fallos',len(F))
# 2. De verdad, en la ventana: vacío → pieza rota → arreglar → preparar.
ck('saludo vacío',J("return [last(),chips()]"),lambda r:'paso a paso' in r[0] and 'Abrir un modelo' in r[1]); 
import random
def stl(name,tris):
    open(name,'wb').write(b'\0'*80+struct.pack('<I',len(tris))+b''.join(struct.pack('<12fH',0,0,0,*[c for v in t for c in v],0) for t in tris))
q=lambda x0,y0,z0,x1,y1,z1:[[(x1 if i&1 else x0,y1 if i&2 else y0,z1 if i&4 else z0) for i in t] for t in [(0,2,1),(1,2,3),(4,5,6),(5,7,6),(0,1,4),(1,5,4),(2,6,3),(3,6,7),(0,4,2),(2,4,6),(1,3,5),(3,7,5)]]
stl(H+'/rota.stl',q(0,0,0,40,40,20)[:-1]); stl(H+'/entera.stl',q(0,0,0,40,40,20))
D=lambda f:json.dumps((H+'/'+f).replace('\\','/'))
J(f"await drop({D('rota.stl')});await until(()=>__v.project?.objects.length);await idle();await wait(500)")
ck('saludo con pieza',J("return [last(),chips(),$('report').innerText]"),lambda r:'3 puntos' in r[0] and 'Arreglarlo' in r[1] and 'defectos' in r[2] and 'aristas abiertas' not in r[2].split('Detalle')[0]); shot('n_1')
J("btn('Ver dónde están',$('report')).click();await wait(500)"); ck('marcados',J("return __v.rulers.children.length"),2); shot('n_2')
J("await say('¿qué le pasa a mi pieza?')"); ck('diagnóstico',J("return chips()"),lambda c:c[:3]==['Arreglarlo','Ver dónde están','¿Qué significa?'])
J("await chip('¿Qué significa?')"); ck('explica',J("return [last(),chips()]"),lambda r:'cáscara' in r[0] and 'Arreglarlo' in r[1])
J("await chip('Arreglarlo');await quiet();await wait(300)"); ck('arreglada',J("return [ob()[0].parts[0].report.watertight,last(),chips()]"),lambda r:r[0] and 'reparada' in r[1] and 'Preparar la impresión' in r[2] and 'Deshacerlo' in r[2]); shot('n_3')
J("await chip('Preparar la impresión');await quiet();await wait(500)"); ck('preparada',J("return [last(),chips()]"),lambda r:'Tarda' in r[0] and 'Guardar el archivo' in r[1])
J("await say('¿necesita soportes?');await quiet();await wait(300)"); ck('soportes',J("return last()"),lambda t:'No parece' in t)
J("await say('quiero que sea más resistente')"); J("await chip([...sp.querySelectorAll('.ideas .btn')][0].textContent);await quiet()"); ck('más paredes',J("return (await inv('get_settings')).settings.process.wallLoops"),lambda n:n>=4)
# 3. Pintura: aviso, relieve y piezas.
J("document.querySelector('[data-tab=prepare]').click();await wait(200)")
J("await say('píntala toda de negro');await quiet();await wait(300)"); ck('negra',J("return [__v.project.palette,ob()[0].analysis.filaments]"),lambda r:len(r[1])==1)
ck('sin relieve lo dice',J("await say('pinta las líneas de relieve en dorado');await quiet();return [last(),chips().length]"),lambda r:'No he encontrado' in r[0] and r[1]>0)
E=js('return __err'); print('bien',P,'mal',F,'errores',E)
fin(); sys.exit(bool(F or E))
