from arnes import *
P=0;F=[]
def ck(n,r,ok=True):
    global P
    if (ok(r) if callable(ok) else r==ok): P+=1
    else: F.append(n); print('✕',n,json.dumps(r,ensure_ascii=False)[:700])
import math
# Placa de 60x60x8 con dos nervios que sobresalen 1,5 mm (sólido cerrado por perfil extruido).
prof=[(0,0),(60,0),(60,8),(43,8),(43,9.5),(37,9.5),(37,8),(23,8),(23,9.5),(17,9.5),(17,8),(0,8)]
T=[]
def quad(a,b,c,d): T.extend([[a,b,c],[a,c,d]])
n=len(prof)
xs=[(0,17,8),(17,23,9.5),(23,37,8),(37,43,9.5),(43,60,8)]
import itertools
# tapas trianguladas con los mismos vértices del perfil
cap=[(0,1,10),(0,10,11),(1,2,3),(1,3,6),(3,4,5),(3,5,6),(1,6,7),(1,7,10),(7,8,9),(7,9,10)]
N=30
for k in range(N):
    y0,y1=60*k/N,60*(k+1)/N
    for i in range(n):
        (x0,z0),(x1,z1)=prof[i],prof[(i+1)%n]
        quad((x0,y0,z0),(x1,y0,z1),(x1,y1,z1),(x0,y1,z0)) if False else quad((x0,y0,z0),(x0,y1,z0),(x1,y1,z1),(x1,y0,z1))
for a,b,c_ in cap:
    f=lambda i,y:(prof[i][0],y,prof[i][1]); T.append([f(a,0),f(b,0),f(c_,0)]); T.append([f(a,60),f(c_,60),f(b,60)])
open(H+'/nervios.stl','wb').write(b'\0'*80+struct.pack('<I',len(T))+b''.join(struct.pack('<12fH',0,0,0,*[c for v in t for c in v],0) for t in T))
D=json.dumps((H+'/nervios.stl').replace('\\','/'))
r=js(C+f"await drop({D});await until(()=>window.__v?.project?.objects.length);await idle();return ob()[0].parts[0].report"); ck('sólido',r['watertight'])
js(C+"tl('Color');await wait(400)")
shot('p_0')
r=js(C+"const b=btn('Buscar y pintar');if(!b)return 'sin botón';b.closest('details').open=true;b.click();await wait(300);await idle();return [ob()[0].analysis.class,ob()[0].analysis.filaments,__v.project.undo,!!btn('Volver a buscar')]"); ck('relieve',r,lambda r:r[0]=='paintedSurface' and r[3]); shot('p_1')
r=js(C+"const a=ob()[0].parts[0].paint[0];const s=document.querySelector('.relief input[type=range]');s.value=70;s.dispatchEvent(new Event('input'));s.dispatchEvent(new Event('change'));await wait(400);await idle();const b=ob()[0].parts[0].paint[0];return [a!==b,__v.project.undo,(await inv('act',{action:{type:'undo'}})).project.objects[0].analysis.class,(await inv('act',{action:{type:'redo'}})).project.objects[0].analysis.class]"); ck('rehace la prueba, un solo deshacer',r,lambda r:r[0] and r[2]!='paintedSurface' and r[3]=='paintedSurface')
js(C+"tl('Seleccionar');await wait(200);[...document.querySelectorAll('#tree *')].find(e=>e.children.length===0&&/nervios/.test(e.textContent)).click();await wait(300)")
t0=time.time(); r=js(C+"const b=btn('Comprobar qué se puede separar');if(!b)return $('joint-section')?.innerText??'nada';b.click();await wait(200);await idle();return $('joint-section').innerText"); print('comprobar en',round(time.time()-t0,1),'s'); ck('comprobar',r,lambda t:'Saldrían 2 piezas' in t)
r=js(C+"btn('Ver las piezas',$('joint-section')).click();await until(()=>ob().length===4).catch(()=>{});await idle();return [$('pending-title').textContent,ob().length]"); ck('vista previa',r,lambda r:r[0] and r[1]==4); shot('p_2')
r=js(C+"$('pending').querySelector('.primary,.amber,button:last-child');btn('Aplicar',$('pending')).click();await wait(300);await idle();return [__v.project.pending,ob().map(o=>[o.name,o.plate,o.parts.every(p=>p.kind!=='solid'||p.report.watertight)])]"); ck('aplicada',r,lambda r:not r[0] and len(r[1])==4 and all(x[2] for x in r[1]))
E=js('return __err'); print('bien',P,'mal',F,'errores',E); fin(); sys.exit(bool(F or E))
