# Slicy frente a un modelo que se equivoca: servidor de mentira que devuelve las llamadas mal escritas que hacen los modelos pequeños.
from arnes import *
import threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
P=0;F=[]
def ck(n,r,ok=True):
    global P
    if (ok(r) if callable(ok) else r==ok): P+=1
    else: F.append(n); print('✕',n,json.dumps(r,ensure_ascii=False)[:700])
# ── Modelo de mentira ──
TURNS=[]; ASKED=[]
class M(BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def log_message(s,*a): pass
    def out(s,b):
        b=json.dumps(b).encode(); s.send_response(200); s.send_header('Content-Type','application/json'); s.send_header('Content-Length',str(len(b))); s.end_headers(); s.wfile.write(b)
    def do_GET(s): s.out({'data':[{'id':'falso'}],'status':'ok'})
    def do_POST(s):
        ASKED.append(json.loads(s.rfile.read(int(s.headers.get('Content-Length',0)))))
        t=TURNS.pop(0) if len(TURNS)>1 else TURNS[0]
        m={'role':'assistant','content':t} if isinstance(t,str) else {'role':'assistant','content':'','tool_calls':[{'id':f'c{len(ASKED)}','type':'function','function':{'name':'slicer_'+t[0],'arguments':json.dumps(t[1])}}]}
        s.out({'choices':[{'index':0,'message':m,'finish_reason':'stop'}]})
srv=ThreadingHTTPServer(('127.0.0.1',0),M); threading.Thread(target=srv.serve_forever,daemon=True).start()
Q=C+"""const sp=$('slicy-panel');if(sp.hidden){$('slicy-open').click();await wait(100)}
const last=()=>[...sp.querySelectorAll('.msg')].at(-1)?.innerText;const chips=()=>[...sp.querySelectorAll('.ideas .btn')].map(b=>b.textContent);const dims=(i=0)=>{const b=ob()[i].bounds;return b.max.map((v,k)=>Math.round((v-b.min[k])*10)/10)};const mid=(i=0)=>{const b=ob()[i].bounds;return b.max.map((v,k)=>Math.round((v+b.min[k])*5)/10)};
const say=async t=>{const a=sp.querySelector('.chat-in textarea');a.value=t;sp.querySelector('.chat-in .btn').click();await wait(150);await until(()=>sp.querySelector('.chat-in .btn').textContent==='Enviar',1200);await wait(150)};const did=()=>[...sp.querySelectorAll('.did')].map(e=>e.querySelector('summary').innerText);"""
def J(x): return js(Q+x)
def ask(t,*turns):
    TURNS[:]=turns or ['No debería haberme llegado.']; ASKED.clear()
    n=J("return did().length"); r=J(f"await say({json.dumps(t)});return [last(),did().slice({n}),ob().length?dims():null,ob().length?mid():null]")
    return dict(dice=r[0],hace=r[1],mide=r[2],centro=r[3],llamadas=len(ASKED))
def stl(name,tris): open(name,'wb').write(b'\0'*80+struct.pack('<I',len(tris))+b''.join(struct.pack('<12fH',0,0,0,*[c for v in t for c in v],0) for t in tris))
q=lambda x1,y1,z1:[[(x1 if i&1 else 0,y1 if i&2 else 0,z1 if i&4 else 0) for i in t] for t in [(0,2,1),(1,2,3),(4,5,6),(5,7,6),(0,1,4),(1,5,4),(2,6,3),(3,6,7),(0,4,2),(2,4,6),(1,3,5),(3,7,5)]]
# Las medidas con las que llegó el archivo del que salió esta prueba: 1,8 metros de alto.
stl(H+'/Groot.stl',q(1507.3,1259.2,1804.3)[:-1])
back=js("return JSON.stringify((await window.__TAURI__.core.invoke('assistant_config')).config)")
try:
    # Se guarda y se recarga: Slicy lee su configuración al arrancar.
    js("const i=window.__TAURI__.core.invoke,c=(await i('assistant_config')).config;await i('save_assistant',{config:{...c,url:'http://127.0.0.1:%d',model:'falso',compact:true,ask:false}})"%srv.server_port)
    if os.environ.get('FRESCOS'): frescos()
    else:
        send('Page.reload'); time.sleep(4)
        while True:
            try: c.k.settimeout(1); c.frame()
            except Exception: break
        c.k.settimeout(60)
    js(open(A+'/common.js',encoding='utf8').read()+"await until(()=>$('metrics')?.children.length);const {Viewer}=await import(new URL('./viewer.js',location.href).href);const o=Viewer.prototype.draw;Viewer.prototype.draw=function(){window.__v=this;return o.call(this)};window.__err=[];const ce=console.error;console.error=(...a)=>{__err.push(a.map(x=>x?.stack??String(x)).join(' '));ce(...a)};dispatchEvent(new Event('resize'));document.querySelector('#home').click();await wait(900)")
    f=json.dumps((H+'/Groot.stl').replace('\\','/'))
    J(f"await drop({f});await until(()=>__v.project?.objects.length);await idle();await wait(500)")
    big=J("return dims()"); ck('llega enorme',big,[1507.3,1259.2,1804.3])
    ck('avisa primero del tamaño',J("return [last(),chips()]"),lambda r:'tu impresora admite' in r[0] and 'Ajustarla a la cama' in r[1][0])
    undo="btn('Deshacer',$('menubar')).click();await idle();await wait(200);return dims()"
    # ── Las dos frases de la conversación que falló: se resuelven sin modelo y se deshacen de una vez ──
    for t in ['ajusta la pieza a la cama y dale 15 cm de alto','escalar el objeto groot a 15cm de alto y centrar en cama 1']:
        r=ask(t); ck(t,r,lambda r:r['mide'][2]==150 and r['llamadas']==0 and len(r['hace'])==1 and r['centro'][0]==J("return Math.round((await inv('get_settings')).settings.printer.bedX*5)/10")); ck('se deshace de una vez: '+t,J(undo),big)
    r=ask('ajusta la pieza a la cama'); ck('ajustar a la cama',r,lambda r:max(r['mide'])<=250 and r['llamadas']==0 and 'quepa' in r['dice']); J(undo)
    r=ask('hazla de 12 cm'); ck('pregunta de qué es la medida',[r['dice'],J("return chips()")],lambda x:'de alto, de ancho o de fondo' in x[0] and x[1]==['De alto','De ancho','De fondo'])
    J("btn('De alto',sp.querySelector('.ideas')).click();await idle();await wait(400)"); ck('y la aplica',J("return dims()[2]"),120); J(undo)
    # ── Lo que escribió el modelo aquel día ──
    bad=dict(depth=1507.3,height=1804.3,move_x=0,move_y=0,move_z=0,rotate_x=0,rotate_y=0,rotate_z=0,scale=0.15,width=0)
    t='necesito que el muñeco me quede en 15 cm de alto, porfa'
    r=ask(t,('transform',bad),'Listo, mide 15 cm.'); ck('manda la medida de la persona',r,lambda r:r['mide'][2]==150 and len(r['hace'])==1 and r['hace'][0].startswith('✓')); J(undo)
    r=ask(t,json.dumps({'name':'slicer_transform','arguments':bad}),'Listo.'); ck('llamada escrita como texto',r,lambda r:r['mide'][2]==150 and 'slicer_' not in r['dice'] and '{' not in r['dice']); J(undo)
    r=ask(t,'```json\n{"name":"slicer_transform","parameters":{"height":"15 cm"}}\n```','Listo.'); ck('en bloque de código y en cm',r,lambda r:r['mide'][2]==150); J(undo)
    for ref in ['2 «Groot»','id 2: «Groot»','«Groot»','Groot.stl','el objeto Groot','la pieza','#2','Groot (id 2)']:
        i=J("return ob()[0].id"); r=ask('achica un poquito el muñeco de forma que esté bien',('transform',dict(objects=ref.replace('2',str(i)),scale=0.5)),'Hecho.'); ck('nombre: '+ref,r,lambda r:abs(r['mide'][2]-902.15)<.1); J(undo)
    r=ask('lleva el muñeco a la primera de las camas',('plate',dict(action='move',objects='%d «Groot»'%i,plate=1)),'Movido.'); ck('mover de cama',r,lambda r:r['hace'][0].startswith('✓ Mover «Groot» a la cama 1'))
    # ── Frases con las que se equivocó el modelo de verdad: ahora no lo necesitan ──
    r=ask('ajusta la pieza a la cama'); undo2="while(__v.project.undo!==U){btn('Deshacer',$('menubar')).click();await idle()}"; U="const U="+json.dumps(J("return __v.project.undo"))+";"
    x0=r['centro'][0]
    r=ask('muevelo un par de centimetros hacia la derecha'); ck('dos centímetros son 20 mm',r,lambda r:abs(r['centro'][0]-x0-20)<.2 and r['llamadas']==0); J(undo)
    r=ask('empújalo dos centímetros a un lado',('transform',dict(move_x=2)),'Movido.'); ck('también si lo hace el modelo',r,lambda r:abs(r['centro'][0]-x0-20)<.2 and r['llamadas']==1); J(undo)
    r=ask('me gustaría tener tres iguales'); ck('tres en total',J("return [ob().length,__v.project.plates.length>0]")[0],3); J(U+undo2)
    r=ask('añade otra cama y pon ahí el muñeco'); ck('y llamándolo muñeco',[J("return [__v.project.plates.length,ob()[0].plate]"),r],lambda x:x[0]==[2,1] and x[1]['llamadas']==0); J(U+undo2)
    r=ask('añade otra cama y ponlo ahí'); ck('cama nueva con la pieza',[J("return [__v.project.plates.length,ob()[0].plate]"),r],lambda x:x[0]==[2,1] and x[1]['llamadas']==0); J(U+undo2)
    r=ask('quiero pintar de rojo la parte de arriba, a partir de 100 mm'); ck('rojo de verdad',[J("return __v.project.palette"),r],lambda x:'#D93A34' in x[0] and x[1]['llamadas']==0); J(U+undo2)
    S0="return JSON.stringify((s=>[s.process.support,s.process.supportStyle,s.filament.material])((await inv('get_settings')).settings))"
    ask('quiero que use soportes de esos de árbol'); ck('soportes de árbol',json.loads(J(S0))[:2],['everywhere','tree'])
    ask('voy a usar petg, cambialo'); ck('petg',json.loads(J(S0))[2],'PETG')
    ask('le meto otro plástico, el flexible',('settings_set',dict(values=dict(filament='PLA'))),'x'); ck('material como ajuste',json.loads(J(S0))[2],'PLA')
    r=ask('que sea de muchas vueltas de pared',('settings_set',dict(values=dict(wallLoops=5))),'He puesto 9 paredes.'); ck('cuenta lo que ha pasado',r,lambda r:'5' in r['dice'] and '9' not in r['dice'] and r['llamadas']==1)
    r=ask('que tenga la piel más gorda, la pared de seis',('settings_set',dict(values=dict(wallThickness=6))),'x'); ck('paredes',json.loads(J("return JSON.stringify((await inv('get_settings')).settings.process.wallLoops)")),6)
    r=ask('que quede mirando hacia el otro lado, 180 grados',('transform',dict(rotate_x=180)),'x'); ck('gira de pie',r,lambda r:'en Z' in r['hace'][0]); J(undo)
    r=ask('cuántos triángulos tiene la pieza?'); ck('triángulos de verdad',r,lambda r:' 12 triángulos' in r['dice'] or ' 11 triángulos' in r['dice'])
    J("if(!ob()[0].parts[0].report.watertight){await say('arréglalo')}"); h=r['mide'][2]; r=ask('haz algo para separarla por la mitad y luego déjala a 12 cm de alto',('cut',dict(axis='z',at=7)),'x')
    ck('corta por la mitad de verdad y sigue con lo demás',[h,r,J("return ob().length")],lambda x:x[2]==2 and len(x[1]['hace'])==2 and x[1]['llamadas']==0)
    V="return JSON.stringify((p=>[p.wallLoops,p.brimWidth])((await inv('get_settings')).settings.process))"
    ask('las paredes las quiero más gordas, pon unas cinco'); ask('haz que la parte de abajo se agarre mejor a la cama con un borde ancho de 8 mm'); ck('ajustes dichos de cualquier manera',[json.loads(J(V)),len(ASKED)],[[5,8],0])
    r=ask('hazme un cilindro de 3 cm de ancho y 5 de alto para usarlo de peana'); ck('cilindro',[r['llamadas'],J("return dims(ob().length-1)")],[0,[30,30,50]]); J(undo)
    # Si el modelo elige algo que no viene a cuento, se pregunta antes de tocar nada.
    TURNS[:]=[('settings_set',dict(values=dict(brimWidth=3))),'x']; J("const a=sp.querySelector('.chat-in textarea');a.value='dale un toque especial al muñeco';sp.querySelector('.chat-in .btn').click();await until(()=>$('slicy-ask'),400);btn('No',$('slicy-ask')).click();await wait(600)"); ck('pregunta si no viene a cuento',[json.loads(J(V)),J("return last()")],lambda x:x[0]==[5,8] and 'lo dejo como está' in x[1])
    r=ask('ponle una textura de escamas suavecita por todo el cuerpo'); ck('textura',r,lambda r:r['llamadas']==0 and r['hace'][0].startswith('✓ Aplicar una textura')); J(undo)
    # ── Cuando no hay manera: se para, dice la verdad y ofrece salidas ──
    r=ask('hazle algo raro al muñeco',('object',dict(action='duplicate',objects='perro')),('object',dict(action='duplicate',objects='perro')),('object',dict(action='duplicate',objects='perro')))
    ck('no insiste',r,lambda r:r['llamadas']<=2 and len(r['hace'])<=1 and 'no he cambiado nada' in r['dice'] and 'slicer_' not in r['dice']); ck('ofrece salidas',J("return chips().length"),lambda n:n>0)
    r=ask('hazle algo raro al muñeco',('transform',dict(foo=3)),'El objeto está mal escrito, verifica el nombre.'); ck('no culpa a la persona',r,lambda r:'verifica' not in r['dice'] and 'no he cambiado nada' in r['dice'] and 'foo' not in r['dice'])
    r=ask('hazle algo raro al muñeco','{"name": "slicer_transform", "arguments": {"height": '); ck('JSON a medias no se enseña',r,lambda r:'{' not in r['dice'] and 'slicer_' not in r['dice'])
    ck('el modelo ve pocas casillas',sorted(k for t in ASKED[0].get('tools',[]) if t['function']['name']=='slicer_transform' for k in t['function']['parameters']['properties']),lambda k:k and 'rotate_x' not in k and 'move_x' not in k)
    shot('s_fin'); ck('sin errores en la ventana',J("return __err"),[])
finally:
    js("await window.__TAURI__.core.invoke('save_assistant',{config:JSON.parse(%s)})"%json.dumps(back)); fin(); srv.shutdown()
print('bien',P,'fallos',len(F),F); sys.exit(bool(F))
