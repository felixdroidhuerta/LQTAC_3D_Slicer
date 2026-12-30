"""Animaciones de Slicy para la aplicación: ocho estados y una por cada acción.

El personaje no se redibuja: se usan los dibujos aprobados de `keyframes-originales/` con su propia
transparencia, y la acción se cuenta con un holograma sobre la mano.

    python build_actions.py [carpeta de salida] [nombre…]     (necesita Pillow, NumPy y SciPy)

Sin argumentos escribe todas en `ui/assets/slicy/`, que es lo que usa la aplicación.
Salida: `<nombre>.webp` animado y `quieto/<nombre>.webp` para quien pide menos movimiento.
"""
import math
import sys
from multiprocessing import Pool
from pathlib import Path
import numpy as np
from scipy import ndimage
from PIL import Image, ImageChops, ImageDraw, ImageEnhance, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent
W, H, N, STEP = 720, 512, 30, 60           # lienzo, fotogramas y duración en ms
OUT = (274, 195)
CX, CY, SS = 566, 150, 2                   # centro del holograma y sobremuestreo
CYAN, AMBER, CORAL, WHITE = (14, 224, 227), (248, 157, 13), (250, 125, 112), (225, 255, 255)
TAU = math.tau
sin, cos = math.sin, math.cos


def ease(t): t = max(0.0, min(1.0, t)); return t * t * (3 - 2 * t)
def span(t, a, b): return ease((t - a) / (b - a))


# ───────────── Personaje ─────────────
_cells = {}
def cell(state, i):
    """Dibujo `i` del estado, a la misma escala y con los pies en el mismo sitio en todos."""
    if state not in _cells:
        sheet = Image.open(ROOT / 'keyframes-originales' / f'{state}.png')
        if sheet.mode == 'RGBA' and sheet.getchannel('A').getextrema()[0] == 0:
            w, h = sheet.size
            cut = [sheet.crop(b) for b in ((0, 0, w//2, h//2), (w//2, 0, w, h//2), (0, h//2, w//2, h), (w//2, h//2, w, h))]
        else:
            cut = [Image.open(ROOT / 'keyframes' / state / f'{k:03}.png').convert('RGBA') for k in range(4)]
        clean = []
        for im in cut:
            a = im.getchannel('A').point(lambda v: 0 if v < 24 else v)
            # Solo la figura: fuera los trozos del dibujo vecino.
            tag, _ = ndimage.label(np.asarray(a) > 60, np.ones((3, 3))); big = tag == np.bincount(tag.ravel())[1:].argmax() + 1
            near = ndimage.binary_dilation(big, iterations=3)
            a = Image.fromarray(np.where(near, np.asarray(a), 0).astype('uint8'))
            im = im.copy(); im.putalpha(a)
            clean.append(im.crop(a.point(lambda v: 255 if v > 60 else 0).getbbox()))
        scale = 436 / clean[0].height
        _cells[state] = [c.resize((round(c.width * scale), round(c.height * scale)), Image.Resampling.LANCZOS) for c in clean]
    return _cells[state][i]


def body(state, i, breath=0.0, lean=0.0, dx=0.0, dy=0.0):
    im = cell(state, i)
    im = im.resize((im.width, round(im.height * (1 + 0.014 * breath))), Image.Resampling.BICUBIC)
    out = Image.new('RGBA', (W, H))
    out.alpha_composite(im, (max(0, 14 + round(dx)), max(0, 498 - im.height + round(dy))))
    return out.rotate(lean, Image.Resampling.BICUBIC, center=(210, 498)) if lean else out


def pose(keys, t):
    """`keys`: [(instante, estado, dibujo)]. Cambia de golpe, con un pequeño rebote: un fundido dejaría doble contorno."""
    now = [k for k in keys if k[0] <= t][-1]
    hop = max(0, 1 - (t - now[0]) / .1) if len(keys) > 1 else 0
    return body(now[1], now[2], sin(t * TAU) - 2.2 * hop)


# ───────────── Holograma ─────────────
class Holo:
    def __init__(self, yaw=0.6, pitch=0.5, size=1.0):
        self.im = Image.new('RGBA', (W * SS, H * SS)); self.d = ImageDraw.Draw(self.im, 'RGBA')
        self.yaw, self.pitch, self.size, self.at = yaw, pitch, size, (0, 0)

    def p(self, x, y, z=0.0):
        """Punto 3D (z hacia arriba) a píxeles."""
        u, v = x * cos(self.yaw) - y * sin(self.yaw), x * sin(self.yaw) + y * cos(self.yaw)
        return ((CX + self.at[0] + u * self.size) * SS, (CY + self.at[1] + (v * sin(self.pitch) - z * cos(self.pitch)) * self.size) * SS)

    def q(self, x, y): return ((CX + self.at[0] + x) * SS, (CY + self.at[1] + y) * SS)
    def line(self, pts, c=CYAN, w=3.2, a=255): self.d.line(pts, fill=(*c, int(a)), width=max(1, round(w * SS)), joint='curve')
    def fill(self, pts, c=CYAN, a=70): self.over([('p', pts)], c, a)
    def over(self, shapes, c, a):
        lay = Image.new('RGBA', self.im.size); d = ImageDraw.Draw(lay)
        for k, pts in shapes: d.polygon(pts, fill=(*c, int(a))) if k == 'p' else d.ellipse(pts, fill=(*c, int(a)))
        self.im.alpha_composite(lay); self.d = ImageDraw.Draw(self.im, 'RGBA')
    def dot(self, p, r, c=CYAN, a=255): self.d.ellipse([p[0]-r*SS, p[1]-r*SS, p[0]+r*SS, p[1]+r*SS], fill=(*c, int(a)))

    def box(self, r, z0=None, z1=None, c=CYAN, a=60, off=(0, 0, 0), faces=None, w=3.2, edge=255):
        z0, z1 = -r if z0 is None else z0, r if z1 is None else z1
        ox, oy, oz = off
        k = [(-r, -r), (r, -r), (r, r), (-r, r)]
        P = lambda i, z: self.p(k[i][0] + ox, k[i][1] + oy, z + oz)
        side = sorted(range(4), key=lambda i: (P(i, 0)[1] + P((i+1) % 4, 0)[1]))
        for n, i in enumerate(side):
            j = (i+1) % 4
            col = (faces or {}).get(i, c)
            self.fill([P(i, z0), P(j, z0), P(j, z1), P(i, z1)], col, a * (0.4 if n < 2 else 1.3))
        self.fill([P(i, z1) for i in range(4)], (faces or {}).get('top', c), a * 1.8)
        for i in range(4):
            j = (i+1) % 4
            back = side.index(i) < 2
            self.line([P(i, z1), P(j, z1)], c, w, edge); self.line([P(i, z0), P(j, z0)], c, w if not back else w * .55, edge * (1 if not back else .45))
            hidden = side.index(i) < 2 and side.index((i-1) % 4) < 2
            self.line([P(i, z0), P(i, z1)], c, w if not hidden else w * .55, edge * (1 if not hidden else .45))

    def ring(self, r, z=0, c=CYAN, w=3, a=255, fill=0, k=40):
        pts = [self.p(r * cos(i / k * TAU), r * sin(i / k * TAU), z) for i in range(k + 1)]
        if fill: self.fill(pts, c, fill)
        self.line(pts, c, w, a)

    def text(self, xy, s, size, c=WHITE, a=255):
        self.d.text(self.q(*xy), s, font=font(size * SS), fill=(*c, int(a)), anchor='mm')

    def flat(self):
        """Resplandor y líneas de barrido, a tamaño normal."""
        im = self.im.resize((W, H), Image.Resampling.LANCZOS)
        glow = im.filter(ImageFilter.GaussianBlur(9)); glow.putalpha(glow.getchannel('A').point(lambda v: min(255, int(v * 1.5))))
        glow.alpha_composite(im)
        return glow


def font(size):
    for f in ('C:/Windows/Fonts/segoeuib.ttf', 'C:/Windows/Fonts/arialbd.ttf', 'DejaVuSans-Bold.ttf'):
        try: return ImageFont.truetype(f, int(size))
        except OSError: pass
    return ImageFont.load_default(int(size))


def beam(hand, t, w=74, c=CYAN):
    """Cono de luz de la mano al holograma."""
    lay = Image.new('RGBA', (W, H)); d = ImageDraw.Draw(lay)
    a = 52 + 14 * sin(t * TAU * 2)
    d.polygon([(hand[0]-9, hand[1]), (hand[0]+9, hand[1]), (CX + w, CY + 62), (CX - w, CY + 62)], fill=(*c, int(a)))
    lay = lay.filter(ImageFilter.GaussianBlur(6))
    mask = Image.new('L', (W, H)); md = ImageDraw.Draw(mask)
    for y in range(H): md.line([(0, y), (W, y)], fill=max(0, min(255, int((y - CY - 8) * 2.4))))
    lay.putalpha(ImageChops.multiply(lay.getchannel('A'), mask))
    d = ImageDraw.Draw(lay); d.ellipse([hand[0]-15, hand[1]-5, hand[0]+15, hand[1]+5], fill=(*c, 150))
    return lay.filter(ImageFilter.GaussianBlur(2))


# ───────────── Acciones ─────────────
def abrir(h, t):
    up = span(t, .1, .55); out = 1 - span(t, .88, 1)
    for y, c in ((-16, .5),): h.fill([h.q(-66, y), h.q(-26, y), h.q(-14, y+13), h.q(66, y+13), h.q(66, 66), h.q(-66, 66)], CYAN, 60); h.line([h.q(-66, 66), h.q(-66, y), h.q(-26, y), h.q(-14, y+13), h.q(66, y+13), h.q(66, 66)], CYAN, 3)
    h.at = (0, 28 - 66 * up); h.yaw = .6 + t * TAU / 4
    h.box(25 * (.4 + .6 * up), c=AMBER, a=70, edge=255 * out * min(1, up * 3 + .1)); h.at = (0, 0)
    h.fill([h.q(-66, 66), h.q(-50, 18), h.q(82, 18), h.q(66, 66)], CYAN, 110); h.line([h.q(-66, 66), h.q(-50, 18), h.q(82, 18), h.q(66, 66), h.q(-66, 66)], CYAN, 3.4)

def guardar(h, t):
    k = span(t, .05, .5); ok = span(t, .55, .68) * (1 - span(t, .92, 1))
    r = 58
    h.fill([h.q(-r, -r), h.q(r-18, -r), h.q(r, -r+18), h.q(r, r), h.q(-r, r)], CYAN, 60); h.line([h.q(-r, -r), h.q(r-18, -r), h.q(r, -r+18), h.q(r, r), h.q(-r, r), h.q(-r, -r)], CYAN, 3.6)
    h.line([h.q(-28, -r), h.q(-28, -26), h.q(24, -26), h.q(24, -r)], CYAN, 2.6); h.line([h.q(-38, r), h.q(-38, 6), h.q(38, 6), h.q(38, r)], CYAN, 2.6)
    if ok < .05: y = -96 + 90 * k; h.line([h.q(0, y-34), h.q(0, y)], AMBER, 7); h.line([h.q(-17, y-16), h.q(0, y+2), h.q(17, y-16)], AMBER, 7)
    else: h.line([h.q(-24, 32), h.q(-6, 48), h.q(28, 14)], AMBER, 8, 255 * ok)

def vase(z): return 34 + 13 * sin(z * 3.4 + .4)
def laminar(h, t):
    n, k = 15, min(1, t / .82); full = k * n; h.pitch = .42
    for i in range(int(full) + 1):
        z = i / n; part = min(1, full - i)
        if part <= 0: continue
        h.ring(vase(z), -58 + z * 104, CYAN, 3.4, 235, fill=36)
    if t < .82:
        z = int(full) / n; a = full * TAU * 1.0; r = vase(z); x, y = h.p(r * cos(a), r * sin(a), -58 + z * 104)
        h.d.polygon([(x, y), (x - 11*SS, y - 18*SS), (x - 11*SS, y - 40*SS), (x + 11*SS, y - 40*SS), (x + 11*SS, y - 18*SS)], fill=(*AMBER, 235)); h.dot((x, y), 5, WHITE)

def imprimir(h, t):
    k = min(1, t / .85); n = 9; h.line([h.q(-66, 62), h.q(-66, -66), h.q(66, -66), h.q(66, 62)], CYAN, 5); h.line([h.q(-76, 62), h.q(76, 62)], CYAN, 6); h.line([h.q(-46, 50), h.q(46, 50)], AMBER, 4)
    done = k * n; y = 46
    for i in range(int(done) + 1):
        f = 1 if i < int(done) else done - int(done); w = 30 - abs(i - 3) * 2.2
        y = 44 - i * 8
        h.line([h.q(-w, y), h.q(-w + 2 * w * max(.03, f), y)], CORAL, 6.5)
    x = (-1 + 2 * (done - int(done))) * 30; h.line([h.q(-66, y - 34), h.q(66, y - 34)], CYAN, 4)
    h.d.polygon([h.q(x-11, y-42), h.q(x+11, y-42), h.q(x+11, y-20), h.q(x, y-7), h.q(x-11, y-20)], fill=(*AMBER, 240))

def cortar(h, t):
    s = span(t, .08, .42); gap = 15 * span(t, .45, .6) * (1 - span(t, .88, 1)); r = 42; h.yaw = .62
    h.box(r, -r, 0, off=(0, 0, -gap)); h.box(r, 0, r, off=(0, 0, gap), c=CYAN if gap < 1 else AMBER)
    if t < .47:
        q, e = r + 22, -r - 22 + (2 * r + 44) * s
        pts = [h.p(-q, -q), h.p(e, -q), h.p(e, q), h.p(-q, q)]; h.fill(pts, AMBER, 70); h.line([h.p(e, -q), h.p(e, q)], WHITE, 5)

def unir(h, t):
    k = span(t, .05, .62); up = 62 * (1 - k); turn = k * 3 * TAU; h.pitch = .42
    def hexa(r, z0, z1, c, a, spin=0):
        P = lambda i, z: h.p(r * cos(i / 6 * TAU + spin), r * sin(i / 6 * TAU + spin), z)
        for i in range(6): h.fill([P(i, z0), P(i+1, z0), P(i+1, z1), P(i, z1)], c, a * .5); h.line([P(i, z0), P(i, z1)], c, 2.2, 150)
        for z in (z0, z1): h.line([P(i, z) for i in range(7)], c, 3.2)
        h.fill([P(i, z1) for i in range(6)], c, a)
    hexa(48, -58, -22, CYAN, 60); h.ring(24, -22, CYAN, 3)
    z0 = -52 + up; h.line([h.p(19 * cos(turn - i / 24 * TAU), 19 * sin(turn - i / 24 * TAU), z0 + i / 24 * 15) for i in range(24 * 4 + 1)], AMBER, 4.4)
    hexa(34, 8 + up, 30 + up, AMBER, 90, turn)
    if .62 < t < .85: h.ring(52 + 40 * span(t, .62, .85), -16, WHITE, 3, 220 * (1 - span(t, .62, .85)))

def mover(h, t):
    a = t * TAU; h.yaw = .62; h.at = (8 * sin(a), 0); z = 7 * sin(a * 2); yaw = h.yaw; h.yaw += .5 * sin(a)
    h.box(27, off=(0, 0, z)); h.yaw = yaw
    for v, c in (((1, 0, 0), CORAL), ((0, -1, 0), AMBER), ((0, 0, 1), WHITE)):
        p, q = h.p(*(32 * x for x in v)), h.p(*(82 * x for x in v)); dx, dy = q[0]-p[0], q[1]-p[1]; l = math.hypot(dx, dy); ux, uy = dx / l, dy / l
        h.line([p, q], c, 5); h.d.polygon([(q[0]+ux*17*SS, q[1]+uy*17*SS), (q[0]-uy*10*SS, q[1]+ux*10*SS), (q[0]+uy*10*SS, q[1]-ux*10*SS)], fill=(*c, 255))

def pintar(h, t):
    cs = [CORAL, AMBER, (150, 120, 255)]; h.yaw = .62; i = int(t * 3) % 3; k = ease((t * 3) % 1 * 1.5); r = 42
    f = {0: cs[i-1], 1: cs[(i) % 3-2], 2: cs[i-1], 3: cs[i-2], 'top': cs[i-3]}
    h.box(r, faces=f, a=105); P = lambda u, z: h.p(-r + 2 * r * u, r, z)
    h.fill([P(0, -r), P(k, -r), P(k, r), P(0, r)], cs[i], 215); x, y = P(k, r * .3 * sin(t * TAU * 6))
    h.d.polygon([(x, y), (x + 9*SS, y - 22*SS), (x + 22*SS, y - 12*SS)], fill=(*cs[i], 255)); h.line([(x + 15*SS, y - 17*SS), (x + 44*SS, y - 56*SS)], WHITE, 6)

def grabar(h, t):
    h.yaw, h.pitch = .5, .75; h.box(56, -10, 4, a=55); pts = [(-30, 30), (0, -32), (30, 30)]; bar = [(-17, 6), (17, 6)]
    path = [(pts[0], pts[1]), (pts[1], pts[2]), bar]; k = min(1, t / .78) * 3
    for i, (a, b) in enumerate(path):
        f = max(0, min(1, k - i))
        if f <= 0: continue
        e = (a[0] + (b[0]-a[0]) * f, a[1] + (b[1]-a[1]) * f); h.line([h.p(*a, 5), h.p(*e, 5)], AMBER, 8)
        if f < 1: x, y = h.p(*e, 5); h.line([(x, y), (x + 16*SS, y - 74*SS)], WHITE, 3, 220); h.dot((x, y), 7, WHITE)

def textura(h, t):
    r, k = 40, span(t, .05, .8); h.pitch = .4; h.ring(r, -56, CYAN, 3); top = -56 + 112 * k
    m = lambda s, j: [h.p(r * cos(a), r * sin(a), z) for i in range(15) for z in [-56 + 112 * i / 14] if z <= top + 1 for a in [j / 9 * TAU + s * i / 14 * 2.6 + t * TAU / 9] if sin(a + h.yaw) > -.25]
    for j in range(9):
        for s in (1, -1):
            p = m(s, j)
            if len(p) > 1: h.line(p, AMBER, 3)
    for s in (-1, 1): h.line([h.q(s * r, -56 * -cos(h.pitch)), h.q(s * r, -56 * cos(h.pitch))], CYAN, 3)
    h.ring(r, 56, CYAN, 3.4, fill=70); h.ring(r + 8, top, WHITE, 3, 220 if t < .82 else 0)

def reparar(h, t):
    r = 44; h.yaw = .62; k = span(t, .3, .6); bad = t < .3 or t > .96; h.box(r, a=38)
    P = lambda u, z: h.p(-r + 2 * r * u, r, z); hole = [P(.2, -.3*r), P(.42, .55*r), P(.62, .2*r), P(.85, .5*r), P(.72, -.5*r), P(.45, -.2*r)]
    if bad: h.fill(hole, (30, 20, 24), 210); h.line([*hole, hole[0]], CORAL, 4.5, 170 + 85 * sin(t * TAU * 5))
    else:
        c = [sum(p[i] for p in hole) / 6 for i in (0, 1)]; h.fill(hole, (30, 20, 24), 190 * (1 - k)); h.fill([(c[0] + (p[0]-c[0]) * k, c[1] + (p[1]-c[1]) * k) for p in hole], AMBER, 210); h.line([*hole, hole[0]], AMBER, 3.6)
        if .6 < t < .85:
            q = span(t, .6, .85)
            for i in range(8): a = i / 8 * TAU; h.line([(c[0] + cos(a) * (24 + 26*q) * SS, c[1] + sin(a) * (24 + 26*q) * SS), (c[0] + cos(a) * (32 + 38*q) * SS, c[1] + sin(a) * (32 + 38*q) * SS)], WHITE, 4, 255 * (1 - q))

def ajustar(h, t):
    for i, (y, c, f) in enumerate(((-42, CYAN, 1), (0, AMBER, 2), (42, CORAL, 1))):
        v = .5 + .38 * sin(t * TAU * f + i * 2.1); x = -66 + 132 * v
        h.line([h.q(-66, y), h.q(66, y)], CYAN, 4, 110); h.line([h.q(-66, y), h.q(x, y)], c, 6.5); h.dot(h.q(x, y), 13, c); h.dot(h.q(x, y), 5.5, WHITE)

def calibrar(h, t):
    c = h.q(0, 34); R = 72
    arc = lambda a, b, r=R: [(c[0] + cos(math.radians(d)) * r * SS, c[1] + sin(math.radians(d)) * r * SS) for d in range(a, b + 1, 4)]
    h.line(arc(180, 232), CORAL, 9); h.line(arc(240, 300), CYAN, 9); h.line(arc(308, 360), CORAL, 9)
    a = math.radians(270 + 72 * cos(t * TAU * 3) * (1 - span(t, 0, .8))) if t < .97 else math.radians(270 + 72 * (t - .97) / .03)
    h.line([c, (c[0] + cos(a) * 60 * SS, c[1] + sin(a) * 60 * SS)], AMBER, 6.5); h.dot(c, 10, AMBER)
    for d in range(180, 361, 20): e = math.radians(d); h.line([(c[0] + cos(e) * 56 * SS, c[1] + sin(e) * 56 * SS), (c[0] + cos(e) * 62 * SS, c[1] + sin(e) * 62 * SS)], WHITE, 2, 170)

def medir(h, t):
    r = 38; h.yaw = .62; h.box(r); k = span(t, .05, .4) * (1 - span(t, .9, 1))
    for a, b, o in (((-r, r, -r), (r, r, -r), (0, 20, 0)), ((r, -r, -r), (r, r, -r), (20, 0, 0)), ((-r, r, -r), (-r, r, r), (-16, 10, 0))):
        m = [(x + y) / 2 for x, y in zip(a, b)]; P = lambda e: h.p(*[mm + (q - mm) * k + oo for mm, q, oo in zip(m, e, o)]); u, v = P(a), P(b)
        h.line([u, v], AMBER, 4); 
        for e in (u, v): h.dot(e, 5.5, AMBER)

def buscar(h, t):
    h.yaw = .5 + t * TAU / 4; h.box(36, a=50); a = t * TAU; x, y = 24 * cos(a), 15 * sin(a); c = h.q(x, y); r = 32
    h.over([('e', [c[0]-r*SS, c[1]-r*SS, c[0]+r*SS, c[1]+r*SS])], WHITE, 46); h.d.ellipse([c[0]-r*SS, c[1]-r*SS, c[0]+r*SS, c[1]+r*SS], outline=(*AMBER, 255), width=6*SS); h.line([(c[0]+r*.72*SS, c[1]+r*.72*SS), (c[0]+(r+27)*.75*SS, c[1]+(r+27)*.75*SS)], AMBER, 10)

def recordar(h, t):
    h.fill([h.q(-46, -62), h.q(46, -62), h.q(46, 62), h.q(-46, 62)], CYAN, 55); h.line([h.q(-46, -62), h.q(46, -62), h.q(46, 62), h.q(-46, 62), h.q(-46, -62)], CYAN, 3.6)
    for i in range(3): f = span(t, .08 + i * .15, .24 + i * .15); f and h.line([h.q(-30, 14 + i * 16), h.q(-30 + 60 * f * (1 if i < 2 else .6), 14 + i * 16)], WHITE, 5)
    k = span(t, .55, .7); s = 25 * (.75 + .25 * k + .12 * sin(min(1, max(0, (t - .55) / .25)) * math.pi)); pts = [h.q(cos(-math.pi/2 + i * math.pi/5) * (s if i % 2 == 0 else s * .44), -28 + sin(-math.pi/2 + i * math.pi/5) * (s if i % 2 == 0 else s * .44)) for i in range(10)]
    h.fill(pts, AMBER, 60 + 195 * k * (1 - span(t, .93, 1))); h.line([*pts, pts[0], pts[1]], AMBER, 3.4)

def borrar(h, t):
    k = span(t, .2, .9); r = 40; h.yaw = .62
    if k < .55: h.box(r, c=CORAL, a=60 * (1 - k * 1.8), edge=255 * (1 - k * 1.8))
    for i in range(5):
        for j in range(5):
            for l in range(5):
                if 0 < i < 4 and 0 < j < 4 and 0 < l < 4: continue
                s = (i * 7 + j * 13 + l * 29) % 11 / 11; d = max(0, min(1, k * 1.7 - s * .7))
                if 0 < k and d < 1: h.dot(h.p((i-2) * r/2 * (1 + d * .9), (j-2) * r/2 * (1 + d * .9), (l-2) * r/2 + d * (34 + 50 * s)), 4.6 * (1 - d * .5), CORAL if s < .6 else AMBER, 255 * (1 - d) * min(1, k * 8))

def deshacer(h, t):
    h.yaw = .62 - 0; h.box(23, a=60); a0 = -t * TAU; R = 60
    pts = [h.q(cos(a0 + i / 40 * TAU * .78) * R, sin(a0 + i / 40 * TAU * .78) * R) for i in range(41)]; h.line(pts, AMBER, 8)
    x, y = cos(a0) * R, sin(a0) * R; tx, ty = sin(a0), -cos(a0); nx, ny = cos(a0), sin(a0)
    h.d.polygon([h.q(x + tx * 26, y + ty * 26), h.q(x + nx * 18, y + ny * 18), h.q(x - nx * 18, y - ny * 18)], fill=(*AMBER, 255))

def ordenar(h, t):
    h.yaw, h.pitch = .62, .72; q = 66; pl = [h.p(-q, -q), h.p(q, -q), h.p(q, q), h.p(-q, q)]; h.fill(pl, CYAN, 45); h.line([*pl, pl[0]], CYAN, 3)
    k = span(t, .1, .5) * (1 - span(t, .88, 1)); mess = [(-14, 10), (10, -18), (24, 22), (-34, -30)]
    for i, (m, g) in enumerate(zip(mess, [(-32, -32), (32, -32), (-32, 32), (32, 32)])): h.box(17, 0, 34, off=(m[0] + (g[0]-m[0]) * k, m[1] + (g[1]-m[1]) * k, 0), c=(CYAN, AMBER, CORAL, WHITE)[i], a=75, w=2.6)

def enviar(h, t):
    h.at = (0, 40); h.box(30, -16, 16, a=70); h.at = (0, 0)
    for i in range(3):
        k = (t * 1.5 + i / 3) % 1; r = 20 + k * 74; c = h.q(0, 14)
        h.line([(c[0] + cos(math.radians(d)) * r * SS, c[1] + sin(math.radians(d)) * r * SS) for d in range(222, 319, 4)], AMBER, 6.5, 255 * (1 - k) ** .7)

def escuchando(h, t):
    for i in range(7): v = .28 + .72 * abs(sin(t * TAU + i * 1.13)) * (1 - abs(i - 3) * .17); h.line([h.q((i-3) * 19, -48 * v), h.q((i-3) * 19, 48 * v)], (CYAN, AMBER)[i % 2], 9)

def hablando(h, t):
    r = [(-60, -42), (60, -42), (60, 28), (-14, 28), (-42, 56), (-38, 28), (-60, 28)]; h.fill([h.q(*p) for p in r], CYAN, 70); h.line([h.q(*p) for p in [*r, r[0]]], CYAN, 4)
    for i in range(3): h.dot(h.q((i-1) * 30, -7 - 9 * max(0, sin(t * TAU * 2 - i * .9))), 8, AMBER)

PALM, OPEN, POINT = ('explicando', 3), ('saludo', 3), ('explicando', 1)
ACTIONS = {
    'abrir': (abrir, [(0, *OPEN)]), 'guardar': (guardar, [(0, *PALM)]), 'laminar': (laminar, [(0, *PALM)]), 'imprimir': (imprimir, [(0, *OPEN)]),
    'cortar': (cortar, [(0, *PALM)]), 'unir': (unir, [(0, *PALM)]), 'mover': (mover, [(0, *OPEN)]), 'pintar': (pintar, [(0, *OPEN)]),
    'grabar': (grabar, [(0, *PALM)]), 'textura': (textura, [(0, *PALM)]), 'reparar': (reparar, [(0, *PALM), (.6, *OPEN)]), 'ajustar': (ajustar, [(0, *PALM)]),
    'calibrar': (calibrar, [(0, *PALM)]), 'medir': (medir, [(0, *PALM)]), 'buscar': (buscar, [(0, *PALM)]), 'recordar': (recordar, [(0, *PALM), (.55, *OPEN)]),
    'borrar': (borrar, [(0, *PALM)]), 'deshacer': (deshacer, [(0, *PALM)]), 'ordenar': (ordenar, [(0, *OPEN)]), 'enviar': (enviar, [(0, *OPEN)]),
    'escuchando': (escuchando, [(0, 'saludo', 0)]), 'hablando': (hablando, [(0, *OPEN), (.5, *PALM)]),
}
STATES = {
    'reposo': [(0, 'reposo', 0), (.72, 'reposo', 2), (.8, 'reposo', 0)],
    'saludo': [(0, 'saludo', 1), (.25, 'saludo', 2), (.5, 'saludo', 1), (.75, 'saludo', 2)],
    'pensando': [(0, 'pensando', 0), (.4, 'pensando', 1), (.75, 'pensando', 3)],
    'explicando': [(0, 'explicando', 3), (.35, 'explicando', 1), (.7, 'explicando', 0)],
    'procesando': [(0, 'procesando', 0), (.25, 'procesando', 1), (.5, 'procesando', 2), (.78, 'procesando', 3)],
    'exito': [(0, 'exito', 1), (.3, 'exito', 2), (.7, 'exito', 3)],
    'aviso': [(0, 'aviso', 1), (.5, 'aviso', 2)],
    'error': [(0, 'error', 0), (.35, 'error', 1), (.7, 'error', 3)],
}


def sleep(t):
    im = body('reposo', 2, 1.6 * sin(t * TAU)); im = ImageEnhance.Brightness(im).enhance(.72)
    h = Holo()
    for i in range(3): k = (t + i / 3) % 1; h.text((-60 + k * 60 + 8 * sin(k * TAU), 46 - k * 120), 'Z', 26 + 26 * k, CYAN, 255 * sin(k * math.pi))
    im.alpha_composite(h.flat()); return im


HANDS = {}
def hand(state, i):
    """La palma: el punto más a la derecha del dibujo, en su mitad superior."""
    if (state, i) not in HANDS:
        a = body(state, i).getchannel('A').point(lambda v: 255 if v > 128 else 0).crop((0, 0, W, 400)); b = a.getbbox()
        col = a.crop((b[2]-16, 0, b[2], 400)).getbbox(); HANDS[state, i] = (b[2] - 22, col[1])
    return HANDS[state, i]


def frame(name, t):
    if name == 'durmiendo': return sleep(t)
    if name in STATES: return pose(STATES[name], t)
    draw, keys = ACTIONS[name]
    im = pose(keys, t); now = [k for k in keys if k[0] <= t][-1]; h = Holo()
    draw(h, t)
    if name != 'escuchando': im.alpha_composite(beam(hand(*now[1:]), t))
    im.alpha_composite(h.flat()); return im


def build(job):
    name, out = job
    fs = [frame(name, i / N).resize(OUT, Image.Resampling.LANCZOS) for i in range(N)]
    fs[0].save(out / f'{name}.webp', save_all=True, append_images=fs[1:], duration=STEP, loop=0, quality=72, alpha_quality=80, method=4)
    fs[N * 4 // 10].save(out / 'quieto' / f'{name}.webp', quality=82, method=6)
    return f"{name} {round((out / f'{name}.webp').stat().st_size / 1024)} KB"


def main():
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT.parent.parent / 'ui' / 'assets' / 'slicy'
    names = sys.argv[2:] or [*STATES, 'durmiendo', *ACTIONS]
    (out / 'quieto').mkdir(parents=True, exist_ok=True)
    with Pool(6) as pool:
        for line in pool.imap_unordered(build, [(n, out) for n in names]): print(line, flush=True)


if __name__ == '__main__': main()
