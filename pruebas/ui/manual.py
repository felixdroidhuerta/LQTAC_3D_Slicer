# Escribe docs/MANUAL_SLICY.md con todas las herramientas y ajustes, leídos de la propia aplicación.
#   .\correr.ps1 manual.py [-Fresco]
from arnes import *
c.k.settimeout(60)
t=js("const {createManual}=await import(new URL('./manual.js',location.href).href);const {createTools}=await import(new URL('./tools.js',location.href).href);const a=await import(new URL('./app.js',location.href).href);await a.manual.ready;return a.manual.markdown()")
p=os.path.join(os.path.dirname(os.path.abspath(__file__)),'..','..','docs','MANUAL_SLICY.md')
open(p,'w',encoding='utf8',newline='\n').write(t+'\n'); print(len(t),'caracteres')
fin()
