# El botón «Abrir mi vocabulario» crea el archivo, lo abre, y lo que se escribe cuenta al volver a la ventana.
from arnes import *
import subprocess
c.k.settimeout(60); f=os.environ['LQTAC_SLICER_DATA']+'/VOCABULARIO.md'; bad=[]
def ck(n,ok): print('BIEN' if ok else 'MAL ',n); ok or bad.append(n)
if os.path.exists(f): os.remove(f)
try:
    r=js(C+"if($('slicy-panel').hidden)$('slicy-open').click();await wait(500);const p=$('slicy-panel'),t=[...p.querySelectorAll('button')].find(b=>/ajustes/i.test(`${b.title}${b.ariaLabel}${b.innerText}`));t?.click();await wait(700);const b=[...p.querySelectorAll('button')].find(b=>/Abrir mi vocabulario/.test(b.innerText));b?.click();await wait(1500);return [!!t,!!b]")
    ck('el botón está en Ajustes',r==[True,True]); ck('crea el archivo',os.path.exists(f))
    q=subprocess.run(['powershell','-NoProfile','-Command',"Get-CimInstance Win32_Process -Filter \"Name='notepad.exe'\" | ? CommandLine -match 'lqtac-3d-slicer-pruebas.*VOCABULARIO' | % { $_.ProcessId; Stop-Process -Id $_.ProcessId }"],capture_output=True,text=True)
    ck('lo abre en el editor',q.stdout.strip()!='')
    s=open(f,encoding='utf-8-sig').read(); open(f,'w',encoding='utf-8-sig').write(s.replace('## Expresiones\n','## Expresiones\n\n- escala = apequeñura\n- mal\n'))
    r=js("const {manual}=await import(new URL('./app.js',location.href).href);dispatchEvent(new Event('focus'));await new Promise(r=>setTimeout(r,800));return [manual.translate('apequeñura la pieza al 50 %'),manual.bad]"); print(r)
    ck('mis palabras cuentan',r[0]=='escala la pieza al 50 %'); ck('avisa de la línea mal escrita',r[1]==['- mal']); ck('sin errores',js('return __err')==[])
finally:
    if os.path.exists(f): os.remove(f)
    print('fallos',bad); fin()
