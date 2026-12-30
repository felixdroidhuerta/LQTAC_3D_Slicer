"""Cliente CDP mínimo (solo biblioteca estándar). Uso: cdp.py archivo.js [captura.png]"""
import base64, json, os, socket, struct, sys, urllib.request
PORT = 9333
class CDP:
    def __init__(s):
        t = [x for x in json.load(urllib.request.urlopen(f'http://127.0.0.1:{PORT}/json', timeout=5)) if x['type'] == 'page'][0]
        path = t['webSocketDebuggerUrl'].split(str(PORT), 1)[1]
        s.k = socket.create_connection(('127.0.0.1', PORT), 50); s.n = 0; s.b = b''
        s.k.sendall(f'GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {base64.b64encode(os.urandom(16)).decode()}\r\nSec-WebSocket-Version: 13\r\n\r\n'.encode())
        while b'\r\n\r\n' not in s.b: s.b += s.k.recv(4096)
        s.b = s.b.split(b'\r\n\r\n', 1)[1]
    def rd(s, n):
        while len(s.b) < n:
            d = s.k.recv(1 << 20)
            if not d: raise EOFError
            s.b += d
        r, s.b = s.b[:n], s.b[n:]; return r
    def frame(s):
        out = b''
        while True:
            a, b = s.rd(2); n = b & 127
            if n == 126: n = struct.unpack('>H', s.rd(2))[0]
            elif n == 127: n = struct.unpack('>Q', s.rd(8))[0]
            d = s.rd(n)
            if a & 15 in (0, 1, 2): out += d
            if a & 128 and a & 15 < 8: return json.loads(out)
    def call(s, m, **p):
        s.n += 1; d = json.dumps(dict(id=s.n, method=m, params=p)).encode(); mask = os.urandom(4)
        h = b'\x81' + (bytes([128 | len(d)]) if len(d) < 126 else bytes([254]) + struct.pack('>H', len(d)) if len(d) < 65536 else bytes([255]) + struct.pack('>Q', len(d)))
        s.k.sendall(h + mask + bytes(c ^ mask[i & 3] for i, c in enumerate(d)))
        while True:
            r = s.frame()
            if r.get('id') == s.n:
                if 'error' in r: raise RuntimeError(r['error'])
                return r['result']
if __name__ == '__main__':
    c = CDP()
    r = c.call('Runtime.evaluate', expression='(async()=>{' + open(sys.argv[1], encoding='utf8').read() + '})()', awaitPromise=True, returnByValue=True)
    if 'exceptionDetails' in r: print('EXCEPCIÓN', json.dumps(r['exceptionDetails'], ensure_ascii=False)[:1500])
    else: print(json.dumps(r['result'].get('value'), ensure_ascii=False, indent=1))
    if len(sys.argv) > 2: open(sys.argv[2], 'wb').write(base64.b64decode(c.call('Page.captureScreenshot', format='png')['data']))
