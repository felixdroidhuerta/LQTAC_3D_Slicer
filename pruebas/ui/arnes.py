import base64,json,time,sys,os,socket,struct
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from cdp import CDP
# A: esta carpeta. H: archivos temporales, imágenes incluidas.
c=CDP(); A=os.path.dirname(os.path.abspath(__file__)); H=os.environ.get('PRUEBAS_TMP',A)
def js(x):
    r=c.call('Runtime.evaluate',expression='(async()=>{'+x+'})()',awaitPromise=True,returnByValue=True)
    if 'exceptionDetails' in r: raise RuntimeError(json.dumps(r['exceptionDetails'])[:600])
    return r['result'].get('value')
def m(t,x,y,mod=0,b='none',n=0,**k): c.call('Input.dispatchMouseEvent',type=t,x=x,y=y,modifiers=mod,button=b,buttons=n,**k)
def key(k,mod,code,vk):
    for t in('rawKeyDown','keyUp'): c.call('Input.dispatchKeyEvent',type=t,key=k,code=code,windowsVirtualKeyCode=vk,modifiers=mod)
def shot(n): open(f'{H}/{n}.png','wb').write(base64.b64decode(c.call('Page.captureScreenshot',format='png')['data']))
def frescos():
    # Sirve ui/ desde el disco sin recompilar.
    U=os.path.join(A,'..','..','ui','')
    c.call('Fetch.enable',patterns=[dict(urlPattern='*'+f+'*') for f in ('app.js','viewer.js','app.css','index.html','measure.js','axes.js','profiles.js','calibration.js','link.js','tools.js','mind.js','slicy.js','orders.js','sprite.js','glosario.js','guia.js','manual.js')]+[dict(urlPattern='*tauri.localhost/')])
    c.n+=1; me=c.n; d=json.dumps(dict(id=me,method='Page.reload',params=dict(ignoreCache=True))).encode(); mask=os.urandom(4)
    c.k.sendall(b'\x81'+bytes([128|len(d)])+mask+bytes(x^mask[i&3] for i,x in enumerate(d)))
    c.k.settimeout(2.5)
    try:
        while True:
            r=c.frame()
            if r.get('method')!='Fetch.requestPaused': continue
            q=r['params']; f=q['request']['url'].split('?')[0].rsplit('/',1)[-1] or 'index.html'
            if f=='index.html':
                send('Fetch.continueRequest',requestId=q['requestId']); continue
            t={'js':'text/javascript','css':'text/css'}[f.rsplit('.')[-1]]
            b=open(U+f,'rb').read()
            # Para medir solo al modelo: ninguna frase se resuelve por el camino rápido.
            if f=='slicy.js' and os.environ.get('SIN_ATAJOS'): b=b.replace(b'  function direct(text) {',b'  function direct(text) { return null;')
            send('Fetch.fulfillRequest',requestId=q['requestId'],responseCode=200,responseHeaders=[dict(name='Content-Type',value=t)],body=base64.b64encode(b).decode())
    except (TimeoutError,socket.timeout): pass
    c.k.settimeout(50); c.call('Fetch.disable')
def send(meth,**p):
    c.n+=1; d=json.dumps(dict(id=c.n,method=meth,params=p)).encode(); mask=os.urandom(4); n=len(d)
    h=b'\x81'+(bytes([128|n]) if n<126 else bytes([254])+struct.pack('>H',n) if n<65536 else bytes([255])+struct.pack('>Q',n))
    c.k.sendall(h+mask+bytes(x^mask[i&3] for i,x in enumerate(d)))
if os.environ.get('FRESCOS'): frescos()
js(open(A+'/common.js',encoding='utf8').read()+r'''
await until(()=>$('metrics')?.children.length);
const {Viewer}=await import(new URL('./viewer.js',location.href).href); const o=Viewer.prototype.draw;
Viewer.prototype.draw=function(){window.__v=this;return o.call(this)};
window.__err=[];const ce=console.error;console.error=(...a)=>{__err.push(a.map(x=>x?.stack??String(x)).join(' '));ce(...a)};addEventListener('error',e=>__err.push(e.message));addEventListener('unhandledrejection',e=>__err.push(String(e.reason?.stack??e.reason)));''')
def st():
    time.sleep(.45)
    return js('''const v=__v,[a,e]=v.angles();return {d:+v.camera.position.distanceTo(v.orbit.target).toFixed(1),t:v.orbit.target.toArray().map(x=>+x.toFixed(1)),az:Math.round(a*57.2958),el:Math.round(e*57.2958),zoomPagina:devicePixelRatio+'/'+innerWidth,sel:document.querySelectorAll('#tree .sel').length}''')
r=js("const a=document.querySelector('#viewport>canvas').getBoundingClientRect(),b=document.querySelector('.axes').getBoundingClientRect();return [a.left+a.width/2,a.top+a.height/2,b.left+56,b.top+56]")
X,Y,AX,AY=r
def ball(i): return js(f"const b=__v.axes.balls.find(b=>b.id==='{i}');return [b.x-56,b.y-56]")



C=open(A+'/common.js',encoding='utf8').read()+"""
const tabp=t=>[...document.querySelectorAll('#process-tabs button')].find(b=>b.textContent===t).click();
const fld=l=>[...document.querySelectorAll('#process .field')].find(f=>f.querySelector('.name').firstChild.textContent===l)?.querySelector('input,select');
const put=async(t,l,v)=>{tabp(t);await wait(60);const e=fld(l);if(!e)throw new Error('falta '+l);if(e.type==='checkbox')e.checked=v;else e.value=v;e.onchange();await wait(250)};
const cut=async()=>{document.querySelector('[data-tab=prepare]').click();await wait(100);$('slice').click();await wait(300);await idle();await until(()=>!$('layerbox').hidden);await wait(300)};
const lay=(n,solo)=>{const l=$('layer');l.value=n;l.oninput();$('single').checked=solo;$('single').onchange()};
const leg=()=>[...document.querySelectorAll('#legend label')].map(l=>l.innerText.replace(/\\s+/g,' ')).join(' | ');
const menu=t=>btn(t,$("menubar")).click();const tl=t=>btn(t,$("rail")).click();const pn=()=>[...document.querySelectorAll(".floatbox")].filter(e=>!e.hidden).map(e=>e.innerText.replace(/\\s+/g," ")).join(" || ");const dlg=async t=>{await wait(150);btn(t,$("dialog")).click();await idle()};const ob=()=>__v.project.objects;const rows=()=>[...document.querySelectorAll("#tree .row")];const sc=t=>btn(t,$("scope")).click();const inv=window.__TAURI__.core.invoke;
"""
old=js("return JSON.stringify((await window.__TAURI__.core.invoke('get_settings')).settings)")
open(H+'/ajustes-previos2.json','w',encoding='utf8').write(old)
def T(n,x,s=None):
    try: print(n,js(C+x))
    except Exception as e: print(n,'FALLO',str(e)[:500])
    if s: time.sleep(.6); shot(s)
def click(x,y):
    m('mouseMoved',x,y); m('mousePressed',x,y,0,'left',1,clickCount=1); m('mouseReleased',x,y,0,'left',0,clickCount=1); time.sleep(.5)
def drag(pts,mod=0):
    m('mouseMoved',*pts[0],mod); m('mousePressed',*pts[0],mod,'left',1,clickCount=1)
    for p in pts[1:]: m('mouseMoved',*p,mod,'left',1); time.sleep(.03)
    m('mouseReleased',*pts[-1],mod,'left',0,clickCount=1); time.sleep(.6)
def at(expr,i=0): return js("const v=__v,O=v.project.objects[%d],b=O.bounds,V=v.orbit.target.constructor,L=(x,y,z)=>new V(b.min[0]+(b.max[0]-b.min[0])*x,b.min[1]+(b.max[1]-b.min[1])*y,b.min[2]+(b.max[2]-b.min[2])*z).add(v.origin(0));const p=("%i+expr+").project(v.camera),r=v.renderer.domElement.getBoundingClientRect();return [r.left+(p.x+1)/2*r.width,r.top+(1-p.y)/2*r.height]")
cam=lambda dx=.5,dy=-1,dz=.7,d=70,i=0: js("const v=__v,b=v.project.objects[%d].bounds,c=b.min.map((q,i)=>(q+b.max[i])/2);v.orbit.target.set(...c);v.camera.position.set(c[0]+%f,c[1]+%f,c[2]+%f);v.orbit.update();v.draw()"%(i,d*dx,d*dy,d*dz))
def fin(): print('restaurado',js("const s=JSON.parse("+json.dumps(old)+");await window.__TAURI__.core.invoke('set_settings',{settings:s});return JSON.stringify((await window.__TAURI__.core.invoke('get_settings')).settings)")==old)
