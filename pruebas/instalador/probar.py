"""Recorre el instalador ya creado: instala, cancela, actualiza y desinstala en una carpeta de prueba.
La carpeta de usuario es de mentira y las ventanas se abren fuera de la pantalla; solo la entrada de «Aplicaciones
instaladas» es la real, y se quita al final. No empieza si 3D Slicer ya está instalado.
  python probar.py [carpeta para las capturas]"""
import sys,os,json,time,shutil,subprocess,base64,winreg,glob,threading,ctypes
AQUI=os.path.dirname(os.path.abspath(__file__)); RAIZ=os.path.join(AQUI,'..','..')
T=os.path.join(os.path.realpath(os.environ['TEMP']),'lqtac-3d-slicer-instalador'); FOTOS=sys.argv[1] if len(sys.argv)>1 else os.path.join(T,'capturas')
CLAVE=r'Software\Microsoft\Windows\CurrentVersion\Uninstall\3D Slicer by LQTAC'
SALIDA=os.path.join(RAIZ,'output','instalador'); SETUP=glob.glob(os.path.join(SALIDA,'*-instalador.exe'))[0]
sys.path.insert(0,os.path.join(RAIZ,'pruebas','ui')); import cdp; from cdp import CDP; cdp.PORT=9334
def registro(n):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER,CLAVE) as k: return winreg.QueryValueEx(k,n)[0]
    except OSError: return None
if registro('InstallLocation'): sys.exit('3D Slicer ya está instalado en este equipo: la prueba no lo toca.')
shutil.rmtree(T,ignore_errors=True); os.makedirs(FOTOS,exist_ok=True)
CASA,ROAM,LOC,DIR,SOLO=[os.path.join(T,x) for x in('casa','casa\\AppData\\Roaming','casa\\AppData\\Local','Prueba ñ\\3D Slicer by LQTAC','solo')]
for d in(CASA+'/.codex',ROAM+'/Claude',ROAM+'/com.lqtac.slicer3d',LOC,CASA+'/Desktop',ROAM+'/Microsoft/Windows/Start Menu/Programs',SOLO): os.makedirs(d)
open(CASA+'/.claude.json','w').write('{"zeta":1,"mcpServers":{"otro":{"command":"x"}},"alfa":2}')
open(CASA+'/.codex/config.toml','w').write('modelo = "x"\n'); open(ROAM+'/com.lqtac.slicer3d/perfiles.json','w').write('{}')
shutil.copy(SETUP,SOLO); solo=os.path.join(SOLO,os.path.basename(SETUP))
ENV={**os.environ,'USERPROFILE':CASA,'APPDATA':ROAM,'LOCALAPPDATA':LOC,'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS':'--remote-debugging-port=9334'}; ENV.pop('CODEX_HOME',None)
# Las ventanas de la prueba no deben estorbar ni confundirse con el programa de verdad.
U=ctypes.windll.user32; nuestros=set()
def fuera():
    @ctypes.WINFUNCTYPE(ctypes.c_bool,ctypes.c_void_p,ctypes.c_void_p)
    def mira(h,_):
        b=ctypes.create_unicode_buffer(200); U.GetWindowTextW(ctypes.c_void_p(h),b,200); d=ctypes.c_ulong(); U.GetWindowThreadProcessId(ctypes.c_void_p(h),ctypes.byref(d))
        if b.value.startswith(('Instalar 3D Slicer','Desinstalar 3D Slicer')) or d.value in nuestros: U.SetWindowPos(ctypes.c_void_p(h),None,-6000,100,0,0,0x15)
        return True
    while True: U.EnumWindows(mira,None); time.sleep(.03)
threading.Thread(target=fuera,daemon=True).start()
mal=0
def ver(que,ok,mas=''):
    global mal; mal+=not ok; print(('ok   ' if ok else 'MAL  ')+que,mas if not ok else '',flush=True)
class Ventana:
    def __init__(s,exe,*a):
        s.p=subprocess.Popen([exe,*a],env=ENV)
        for i in range(40):
            try: s.c=CDP(); break
            except Exception: time.sleep(.5)
        s.hasta("document.querySelector('#view h1')")
    def js(s,x):
        r=s.c.call('Runtime.evaluate',expression=x,awaitPromise=True,returnByValue=True)
        if 'exceptionDetails' in r: raise RuntimeError(json.dumps(r['exceptionDetails'])[:400])
        return r['result'].get('value')
    def hasta(s,x,t=60):
        fin=time.time()+t
        while not s.js(f'!!({x})'):
            if time.time()>fin: s.foto('atasco'); raise RuntimeError('tiempo agotado: '+x+' | '+s.js('document.body.innerText'))
            time.sleep(.15)
    def pulsa(s,i): s.hasta(f"document.getElementById('{i}')&&!document.getElementById('{i}').disabled"); s.js(f"document.getElementById('{i}').click()"); time.sleep(.35)
    def titulo(s): return s.js("document.querySelector('#view h1').textContent")
    def texto(s): return s.js("document.querySelector('.content').innerText.replace(/\\s+/g,' ')")
    def foto(s,n):
        time.sleep(.5); open(f'{FOTOS}/{n}.png','wb').write(base64.b64decode(s.c.call('Page.captureScreenshot',format='png')['data']))
        # Nada se sale ni queda cortado.
        d=s.js("(()=>{const c=document.querySelector('.content');return [c.scrollHeight-c.clientHeight,c.scrollWidth-c.clientWidth,document.querySelector('.stage').scrollHeight-document.querySelector('.stage').clientHeight]})()"); ver(f'{n}: cabe en la ventana',max(d)<=0,d)
    def cierra(s,i='finish'):
        try: s.pulsa(i)
        except Exception: pass
        s.p.wait(20); time.sleep(1)
def accesos():
    return [os.path.join(d,'3D Slicer by LQTAC.lnk') for d in(CASA+'\\Desktop',ROAM+'\\Microsoft\\Windows\\Start Menu\\Programs')]
leer=lambda f: open(f,encoding='utf8').read()
exe=os.path.join(DIR,'3D Slicer.exe'); IA=os.path.join(DIR,'slicy')
FIN="/instalado|al día|ha frenado/.test(document.querySelector('h1').textContent)"

print('— Instalar; la IA de Slicy se copia de otra aplicación y se cancela')
v=Ventana(solo); v.foto('1-bienvenida'); v.pulsa('next'); v.hasta("document.getElementById('dir')")
v.js("(()=>{const d=document.getElementById('dir');d.value='C:\\\\Windows\\\\System32\\\\x';d.dispatchEvent(new Event('change'))})()"); v.hasta("document.querySelector('.alert')"); ver('no deja instalar donde no se puede escribir',v.js("document.getElementById('next').disabled"))
v.js(f"(()=>{{const d=document.getElementById('dir');d.value={json.dumps(DIR)};d.dispatchEvent(new Event('change'))}})()"); v.hasta("!document.querySelector('.alert')"); v.foto('2-carpeta'); v.pulsa('next')
ver('la IA de Slicy viene sin marcar',v.js("!document.getElementById('slicy-on').checked")); fuente=v.js('status.source&&status.source.from'); print('     origen:',fuente)
v.pulsa('slicy-on'); v.foto('3-componente'); v.pulsa('next'); v.foto('4-conexiones'); ver('detecta los tres clientes',v.js("document.querySelectorAll('.chip.ok').length")==3)
v.pulsa('next')
if fuente:
    v.hasta("document.getElementById('stop')&&/de 1,/.test(document.querySelector('.content').innerText)"); v.foto('5-instalando'); v.pulsa('stop')
v.hasta(FIN,400); v.foto('6-cancelada'); ver('avisa de que se canceló','cancelada' in v.texto(),v.texto())
ver('al cancelar no queda nada a medias',not os.path.exists(IA) and not os.path.exists(DIR+'/.component-slicy.download'),os.listdir(DIR))
v.js("document.getElementById('open').click()"); v.cierra()
ver('archivos',{'3D Slicer.exe','desinstalar.exe','docs'}<=set(os.listdir(DIR)),os.listdir(DIR)); ver('registro',registro('InstallLocation')==DIR and registro('EstimatedSize')>30000,registro('EstimatedSize'))
lnk=accesos(); ver('accesos directos',all(map(os.path.exists,lnk)))
destino=subprocess.run(['powershell','-NoProfile','-Command',f"[Console]::OutputEncoding=[Text.Encoding]::UTF8;(New-Object -ComObject WScript.Shell).CreateShortcut('{lnk[0]}').TargetPath"],capture_output=True,text=True,encoding='utf8').stdout.strip(); ver('el acceso lleva al programa',destino.lower()==exe.lower(),destino)
c=json.loads(leer(CASA+'/.claude.json')); ver('Claude Code',c['mcpServers']['lqtac-3d-slicer']['command']==exe and c['mcpServers']['otro'] and list(c)==['zeta','mcpServers','alfa'],c)
ver('Claude Desktop y Codex',json.loads(leer(ROAM+'/Claude/claude_desktop_config.json'))['mcpServers']['lqtac-3d-slicer']['command']==exe and f"command = '{exe}'" in leer(CASA+'/.codex/config.toml') and 'modelo = "x"' in leer(CASA+'/.codex/config.toml'))

print('— Actualizar con el programa en uso por Claude; la IA sale del paquete')
fondo=subprocess.Popen([exe,'--mcp'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,env=ENV); time.sleep(1)
v=Ventana(SETUP); ver('reconoce la instalación',v.titulo()=='Actualizar 3D Slicer',v.titulo()); v.pulsa('next'); v.pulsa('next'); print('     origen:',v.js('status.source&&status.source.from'))
v.pulsa('slicy-on'); v.pulsa('next'); v.pulsa('next'); t=time.time(); v.hasta(FIN,500); v.foto('7-actualizado'); print('     tardó',round(time.time()-t),'s'); ver('todo instalado',v.js("document.querySelectorAll('.list li').length")==3,v.texto()); ver('recuerda dar permiso a Claude','Permitir que Claude' in v.texto())
v.js("document.getElementById('open').click()"); v.cierra(); ver('cerró el que estaba en segundo plano',fondo.poll() is not None)
r=subprocess.run([IA+'/runtime/llama-server.exe','--version'],capture_output=True); ver('el motor de Slicy arranca',r.returncode==0); ver('modelo y licencias',len(os.listdir(IA+'/models'))==1 and any('llama' in x for x in os.listdir(IA+'/licenses')))

print('— Abrir lo instalado')
E2={**ENV,'LQTAC_SLICER_DATA':T+'/datos','WEBVIEW2_USER_DATA_FOLDER':T+'/web'}; os.makedirs(T+'/datos',exist_ok=True)
p=subprocess.Popen([exe],env=E2,cwd=DIR); nuestros.add(p.pid); time.sleep(6)
class App(Ventana):
    def __init__(s,p): s.p=p; s.c=CDP()
a=App(p); a.hasta("document.getElementById('metrics')?.children.length"); b=a.js("window.__TAURI__.core.invoke('brain_status')"); ver('encuentra su IA junto al programa',b['ready'] and os.path.normcase(b['place'])==os.path.normcase(IA),b)
r=subprocess.run(['powershell','-NoProfile','-Command',f"(Get-Process -Id {p.pid}).MainWindowHandle -ne 0"],capture_output=True,text=True).stdout.strip(); ver('la ventana está abierta',r=='True',r)
subprocess.run(['taskkill','/PID',str(p.pid)],capture_output=True)
try: p.wait(10)
except subprocess.TimeoutExpired: p.kill()
time.sleep(1.5)

def quitar(borrar,foto):
    v=Ventana.__new__(Ventana); q=subprocess.Popen([os.path.join(DIR,'desinstalar.exe'),'--desinstalar'],env=ENV); q.wait(20)
    for i in range(40):
        try: v.c=CDP(); break
        except Exception: time.sleep(.5)
    v.p=q; v.hasta("document.getElementById('go')")
    if borrar: v.pulsa('data')
    v.foto(foto); v.pulsa('go'); v.hasta("/desinstalado|No se pudo/.test(document.querySelector('h1').textContent)",90); v.foto(foto+'-fin'); ver('desinstalado',v.titulo()=='3D Slicer se ha desinstalado',v.texto())
    try: v.pulsa('finish')
    except Exception: pass
    time.sleep(6)
print('— Desinstalar y conservar los ajustes'); quitar(False,'8-desinstalar')
ver('no queda la carpeta',not os.path.exists(DIR),os.path.exists(DIR) and os.listdir(DIR)); ver('ni registro ni accesos',registro('DisplayName') is None and not any(map(os.path.exists,lnk))); ver('ajustes conservados',os.path.exists(ROAM+'/com.lqtac.slicer3d/perfiles.json'))
c=json.loads(leer(CASA+'/.claude.json')); ver('conexiones quitadas',c['mcpServers']=={'otro':{'command':'x'}} and 'slicer' not in leer(CASA+'/.codex/config.toml')); ver('sin restos temporales',not glob.glob(os.environ['TEMP']+'/desinstalar-3d-slicer-*'),glob.glob(os.environ['TEMP']+'/desinstalar-3d-slicer-*'))
print('— Lo básico y borrarlo todo')
v=Ventana(solo); v.pulsa('next'); v.js(f"(()=>{{const d=document.getElementById('dir');d.value={json.dumps(DIR)};d.dispatchEvent(new Event('change'))}})()"); time.sleep(.5); v.pulsa('desktop'); v.pulsa('next'); v.pulsa('next')
for i in range(3): v.js("document.querySelector('input[data-client]:checked').click()")
t=time.time(); v.pulsa('next'); v.hasta(FIN); print('     tardó',round(time.time()-t,1),'s'); v.foto('9-basico'); v.js("document.getElementById('open').click()"); v.cierra(); ver('sin IA, sin conexiones y sin acceso en el escritorio',not os.path.exists(IA) and 'slicer' not in leer(CASA+'/.claude.json') and not os.path.exists(lnk[0]) and os.path.exists(lnk[1]))
quitar(True,'10-borrar'); ver('ajustes borrados',not os.path.exists(ROAM+'/com.lqtac.slicer3d')); ver('no queda nada',registro('DisplayName') is None and not os.path.exists(DIR) and not any(map(os.path.exists,lnk)))
print('FALLOS:',mal); sys.exit(bool(mal))
