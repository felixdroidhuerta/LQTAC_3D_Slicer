// Control de ejes: arrastrar gira la cámara libremente; pulsar un eje la alinea con él.
const AXES = [['X', '#ff6b74', [1, 0, 0]], ['Y', '#74d680', [0, 1, 0]], ['Z', '#58a6ff', [0, 0, 1]]];
const SIZE = 112, MID = SIZE / 2, ARM = 38, BALL = 10;

export class AxesControl {
  constructor(el, viewer) {
    this.viewer = viewer;
    const c = this.canvas = document.createElement('canvas');
    c.className = 'axes';
    c.title = 'Arrastra para girar la vista. Pulsa un eje para alinearla.';
    c.setAttribute('aria-label', 'Control de ejes de la cámara');
    this.ratio = Math.min(devicePixelRatio, 2);
    c.width = c.height = SIZE * this.ratio;
    el.append(c);
    let down;
    const at = e => { const r = c.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
    c.addEventListener('pointerdown', e => {
      if (e.button) return;
      c.setPointerCapture(e.pointerId);
      down = { x: e.clientX, y: e.clientY, moved: false };
      viewer.stopTurn();
    });
    c.addEventListener('pointermove', e => {
      if (!down) return this.hover(this.hit(at(e)));
      const dx = e.clientX - down.x, dy = e.clientY - down.y;
      if (!down.moved && Math.hypot(dx, dy) < 4) return;
      Object.assign(down, { x: e.clientX, y: e.clientY, moved: true });
      this.hover(null);
      viewer.turn(-dx * 0.012, dy * 0.012);
    });
    c.addEventListener('pointerup', e => {
      const axis = down && !down.moved && this.hit(at(e));
      down = null;
      if (axis) viewer.lookFrom(axis.dir);
    });
    c.addEventListener('pointercancel', () => { down = null; });
    c.addEventListener('pointerleave', () => this.hover(null));
    // La rueda también acerca y aleja sobre el control.
    c.addEventListener('wheel', e => { e.preventDefault(); viewer.zoom(e.deltaY < 0 ? 0.9 : 1.1); }, { passive: false });
  }

  hover(ball) {
    const id = ball?.id ?? null;
    this.canvas.classList.toggle('over', !!id);
    if (id !== this.hot) { this.hot = id; this.draw(); }
  }

  /** Bola más cercana al observador bajo el puntero. */
  hit([x, y]) {
    return this.balls?.findLast(b => Math.hypot(b.x - x, b.y - y) <= BALL + 2);
  }

  draw() {
    const g = this.canvas.getContext('2d');
    const m = this.viewer.camera.matrixWorldInverse.elements;
    this.balls = AXES.flatMap(([name, color, v]) => [1, -1].map(s => {
      const [x, y, z] = [0, 1, 2].map(r => s * (m[r] * v[0] + m[r + 4] * v[1] + m[r + 8] * v[2]));
      return { id: (s > 0 ? '+' : '-') + name, name, color, s, dir: v.map(k => k * s), x: MID + x * ARM, y: MID - y * ARM, z };
    })).sort((a, b) => a.z - b.z);
    g.setTransform(this.ratio, 0, 0, this.ratio, 0, 0);
    g.clearRect(0, 0, SIZE, SIZE);
    g.fillStyle = '#35343ac8';
    g.beginPath(); g.arc(MID, MID, MID - 1, 0, 7); g.fill();
    g.textAlign = 'center'; g.textBaseline = 'middle'; g.font = '700 11px "Segoe UI",sans-serif'; g.lineWidth = 2;
    for (const b of this.balls) {
      g.globalAlpha = 0.65 + 0.35 * (b.z + 1) / 2;
      g.strokeStyle = b.color;
      if (b.s > 0) { g.beginPath(); g.moveTo(MID, MID); g.lineTo(b.x, b.y); g.stroke(); }
      g.beginPath(); g.arc(b.x, b.y, b.s > 0 ? BALL : BALL - 2, 0, 7);
      g.fillStyle = b.s > 0 || this.hot === b.id ? b.color : '#2a292e';
      g.fill(); g.stroke();
      if (this.hot === b.id) { g.strokeStyle = '#ffffff'; g.stroke(); }
      if (b.s > 0) { g.fillStyle = '#1b1b1e'; g.fillText(b.name, b.x, b.y + 0.5); }
    }
    g.globalAlpha = 1;
  }
}
