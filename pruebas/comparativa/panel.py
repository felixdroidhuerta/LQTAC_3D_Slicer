# Panel en vivo de la comparación de modelos. Lee los resultados de la prueba y los sirve solo en este equipo.
# Cada columna sale de un archivo de la carpeta resultados.
import re,json,os
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
AQUI=os.path.dirname(os.path.abspath(__file__))
COLUMNAS=[('qwen3-1.7b','Qwen3 1,7B','El que usa Slicy ahora'),('qwen3-4b','Qwen3 4B','El de Qbit'),('lfm3','LFM3 1,7B','Especialista en herramientas')]
def leer(): return [dict(nombre=n,nota=t,rondas=[una(f),una(f+'-ajustado'),una(f+'-manual')],nuevas=una(f+'-nuevas')) for f,n,t in COLUMNAS]
def una(f):
    m=dict(frases=[],fin=False)
    try: t=open(f'{AQUI}/resultados/{f}.txt',encoding='utf-8',errors='replace').read()
    except OSError: return {**m,'espera':True}
    for l in t.splitlines():
        if x:=re.match(r'(BIEN|MAL )\s+(\d+)s (\(preguntó\) )?(.*?) \| (.*?) \| (.*)',l): m['frases'].append(dict(bien=x[1]=='BIEN',s=int(x[2]),frase=x[4],hizo=x[5],dijo=x[6]))
        elif l.startswith('ACIERTOS'): m['fin']=True
        elif 'Traceback' in l: m['error']=True
    return m
class H(BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        d,t=(json.dumps(leer(),ensure_ascii=False).encode(),'application/json') if s.path.startswith('/datos') else (open(AQUI+'/panel.html','rb').read(),'text/html')
        s.send_response(200); s.send_header('Content-Type',t+'; charset=utf-8'); s.send_header('Cache-Control','no-store'); s.send_header('Content-Length',str(len(d))); s.end_headers(); s.wfile.write(d)
ThreadingHTTPServer(('127.0.0.1',4517),H).serve_forever()
