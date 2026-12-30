// Visor 3D: placa, objetos, manipuladores y vista previa de trayectorias.
import * as THREE from './vendor/three.module.min.js';
import { OrbitControls } from './vendor/OrbitControls.js';
import { TransformControls } from './vendor/TransformControls.js';
import { AxesControl } from './axes.js';
import { pick, marker } from './measure.js';

export const ROLES = [
  ['Falda', '#7f8c8d'], ['Brim', '#9aa7ad'], ['Soporte', '#5fbf6a'], ['Interfaz de soporte', '#2f8f4e'],
  ['Pared interior', '#e8c441'], ['Pared exterior', '#ff8a3c'], ['Relleno', '#b0403a'],
  ['Relleno macizo', '#9b59d0'], ['Superficie inferior', '#4a86e8'], ['Superficie superior', '#ff5566'],
  ['Puente', '#29b6d8'], ['Puente interno', '#7fd0e6'], ['Relleno de huecos', '#f2f2f2'], ['Planchado', '#ff9ecb'], ['Pared en voladizo', '#2747d9'], ['Torre de purga', '#8a6f5a'],
];

/** Marcas de la vista previa, en el orden de `gview::Mark`. */
export const MARKS = [['Retracciones', '#e04fd0'], ['Reposiciones', '#4fe08a'], ['Costuras', '#ffffff'], ['Cambio de filamento', '#ffd84a'], ['Pausa', '#ff5555'], ['Orden propia', '#0ee0e3']];
/** De menos a más: escala de colores. */
export const RAMP = ['#0b2c7a', '#135985', '#1c8891', '#04d60f', '#aaf200', '#fcf903', '#f5ce0a', '#d16830', '#c2523c', '#942616'];
const SEG = 14;

/** Turquesa para la primera pieza elegida y las demás; ámbar para la segunda de una pareja (la hembra). */
const SELECT = ['#0ee0e3', '#f89d0d'];

/** Volúmenes que no son piezas, con su color. */
export const KINDS = { negative: ['Negativo', '#c9c4ce'], modifier: ['Modificador', '#ffd84a'], supportEnforcer: ['Forzar soporte', '#4a8dff'], supportBlocker: ['Bloquear soporte', '#ff5555'] };

/** Canales de pintura, en el orden de Rust, y el color de cada estado. */
const CHANNELS = ['color', 'support', 'seam', 'fuzzy', 'texture'];
export const TINTS = { support: ['#4a8dff', '#ff5555'], seam: ['#38d27a', '#ff5555'], fuzzy: ['#b06cff'], texture: ['#f89d0d'] };

const owner = o => { while (o && o.userData.id == null) o = o.parent; return o; };
const dispose = g => { g.traverse(o => { o.geometry?.dispose(); o.material?.dispose(); }); g.clear(); };

const lines = (pts, color) => new THREE.LineSegments(
  new THREE.BufferGeometry().setAttribute('position', new THREE.Float32BufferAttribute(pts, 3)),
  new THREE.LineBasicMaterial({ color }),
);

export class Viewer {
  constructor(el, { loadPaint, ...events }) {
    Object.assign(this, { el, loadPaint, ...events });
    THREE.Object3D.DEFAULT_UP.set(0, 0, 1);
    this.renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: false });
    this.renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
    el.prepend(this.renderer.domElement);
    this.scene = new THREE.Scene();
    this.camera = new THREE.PerspectiveCamera(38, 1, 1, 8000);
    this.scene.add(new THREE.HemisphereLight('#f6f2f7', '#2f2d33', 1.7));
    const sun = new THREE.DirectionalLight('#ffffff', 2.1);
    sun.position.set(-0.6, -1, 1.6);
    const fill = new THREE.DirectionalLight('#ffd9a8', 0.6);
    fill.position.set(1, 0.8, 0.4);
    this.scene.add(sun, fill);
    this.bed = new THREE.Group();
    this.models = new THREE.Group();
    this.paths = new THREE.Group();
    this.marks = new THREE.Group(); // esquinas y huella de lo seleccionado
    this.cutter = new THREE.Group(); // plano de corte
    this.section = new THREE.Group(); // contorno y conectores
    this.rulers = new THREE.Group(); // lo que se está midiendo
    this.clip = new THREE.Plane();
    this.renderer.localClippingEnabled = true;
    this.scene.add(this.bed, this.models, this.paths, this.marks, this.cutter, this.section, this.rulers);
    this.setupOutline();

    this.orbit = new OrbitControls(this.camera, this.renderer.domElement);
    // Izquierdo gira, central y derecho desplazan.
    this.orbit.mouseButtons = { LEFT: THREE.MOUSE.ROTATE, MIDDLE: THREE.MOUSE.PAN, RIGHT: THREE.MOUSE.PAN };
    this.orbit.minDistance = 5;
    this.orbit.maxDistance = 4000;
    this.orbit.addEventListener('change', () => this.draw());
    this.gizmo = new TransformControls(this.camera, this.renderer.domElement);
    this.gizmo.addEventListener('change', () => { if (this.gizmo.object === this.cutter) this.updateClip(); this.draw(); });
    this.gizmo.addEventListener('dragging-changed', e => {
      this.orbit.enabled = !e.value;
      if (e.value) { this.dragged = true; this.marks.visible = false; return; }
      this.marks.visible = true;
      const o = this.gizmo.object;
      if (!o) return;
      if (o === this.cutter) {
        const n = new THREE.Vector3(0, 0, 1).applyQuaternion(o.quaternion), p = o.position.clone().sub(this.origin(this.cutPlate));
        return this.onCut(p.toArray(), n.toArray());
      }
      if (o.userData.part != null) {
        o.updateMatrix();
        return this.onPart(o.userData.part, o.matrix.clone().multiply(new THREE.Matrix4().makeTranslation(o.userData.center.clone().negate())).toArray());
      }
      // Soltar la pieza sobre otra cama la lleva a ella.
      const from = this.plateOf(o.userData.id);
      const c = new THREE.Box3().setFromObject(o).getCenter(new THREE.Vector3());
      const to = this.gizmo.mode === 'translate' ? this.plateAt(c.x, c.y) ?? from : from;
      o.updateMatrix();
      this.onTransform(o.userData.id, this.toLocal(o.matrix, to), this.gizmo.mode, to === from ? null : to);
    });
    this.scene.add(this.gizmo.getHelper());

    this.cache = new Map(); // id de parte → geometría
    this.skins = new Map(); // `parte:canal` → { rev, geometry } de lo pintado
    this.setupBrush();
    this.tool = 'select';
    this.selection = new Set();
    const c = this.renderer.domElement;
    let down;
    c.addEventListener('pointerdown', e => { down = [e.clientX, e.clientY]; this.dragged = false; });
    c.addEventListener('pointerup', e => {
      const from = down;
      down = null;
      if (e.button || !from || this.dragged || Math.hypot(e.clientX - from[0], e.clientY - from[1]) > 4) return;
      this.click(e);
    });
    this.setupPan();
    this.axes = new AxesControl(el, this);
    new ResizeObserver(() => this.resize()).observe(el);
    this.resize();
  }

  resize() {
    const { clientWidth: w, clientHeight: h } = this.el;
    if (!w || !h) return;
    this.renderer.setSize(w, h);
    const k = this.renderer.getPixelRatio();
    this.mask.setSize(Math.round(w * k), Math.round(h * k));
    this.outline.uniforms.px.value.set(1 / w, 1 / h);
    this.camera.aspect = w / h;
    this.camera.updateProjectionMatrix();
    this.draw();
  }

  draw() {
    if (this.queued) return;
    this.queued = true;
    requestAnimationFrame(() => { this.queued = false; this.render(); this.axes.draw(); });
  }

  render() {
    const r = this.renderer;
    r.render(this.scene, this.camera);
    if (!this.models.visible || !this.maskScene.children.length) return;
    r.setRenderTarget(this.mask);
    r.clear();
    r.render(this.maskScene, this.camera);
    r.setRenderTarget(null);
    r.autoClear = false;
    r.render(this.outlineScene, this.camera);
    r.autoClear = true;
  }

  /** Contorno de lo seleccionado: se dibuja su silueta aparte y se pinta el borde encima. */
  setupOutline() {
    this.mask = new THREE.WebGLRenderTarget(4, 4, { samples: 4 });
    this.maskScene = new THREE.Scene();
    this.maskMaterials = SELECT.map(c => new THREE.MeshBasicMaterial({ color: c, side: THREE.DoubleSide }));
    this.outline = new THREE.ShaderMaterial({
      uniforms: { mask: { value: this.mask.texture }, px: { value: new THREE.Vector2() } },
      transparent: true, depthTest: false, depthWrite: false,
      vertexShader: 'varying vec2 vUv; void main(){ vUv=uv; gl_Position=vec4(position.xy,0.,1.); }',
      fragmentShader: `uniform sampler2D mask; uniform vec2 px; varying vec2 vUv;
        void main(){
          vec4 best=vec4(0.);
          for(int i=0;i<16;i++){
            float a=float(i)*.3926991; vec2 d=vec2(cos(a),sin(a))*px;
            vec4 s=texture2D(mask,vUv+d*3.), n=texture2D(mask,vUv+d*1.5);
            if(s.a>best.a) best=s; if(n.a>best.a) best=n;
          }
          float k=best.a*(1.-texture2D(mask,vUv).a);
          if(k<.02) discard;
          gl_FragColor=vec4(best.rgb/best.a,k);
#include <colorspace_fragment>
        }`,
    });
    const quad = new THREE.Mesh(new THREE.PlaneGeometry(2, 2), this.outline);
    quad.frustumCulled = false;
    this.outlineScene = new THREE.Scene();
    this.outlineScene.add(quad);
  }

  // ── Camas en rejilla. Las matrices del proyecto son relativas a cada cama.

  get plates() { return this.project?.plates.length ?? 1; }

  origin(i) {
    const [x, y] = this.size ?? [0, 0], cols = Math.ceil(Math.sqrt(this.plates));
    return new THREE.Vector3((i % cols) * x * 1.2, -Math.floor(i / cols) * y * 1.2, 0);
  }

  plateOf(id) { return this.project.objects.find(o => o.id === id).plate; }

  plateAt(x, y) {
    for (let i = 0; i < this.plates; i++) {
      const o = this.origin(i);
      if (x >= o.x && y >= o.y && x <= o.x + this.size[0] && y <= o.y + this.size[1]) return i;
    }
    return null;
  }

  toLocal(matrix, plate) { return new THREE.Matrix4().makeTranslation(this.origin(plate).negate()).multiply(matrix).toArray(); }

  plateBox(i) {
    const o = this.origin(i);
    return new THREE.Box3(o, o.clone().add(new THREE.Vector3(this.size[0], this.size[1], 1)));
  }

  /** Ctrl+Mayús y mover el ratón desplaza la cámara, con o sin botón pulsado. */
  setupPan() {
    const c = this.renderer.domElement;
    const chord = e => (e.ctrlKey || e.metaKey) && e.shiftKey;
    let last, held = false; // `held`: el arrastre empezó como desplazamiento
    // En captura y sobre el contenedor, para adelantarse a la órbita y a los manipuladores.
    this.el.addEventListener('pointerdown', e => {
      this.stopTurn();
      if (e.target !== c || !chord(e)) return;
      e.stopPropagation();
      held = true;
      last = [e.clientX, e.clientY];
      c.setPointerCapture(e.pointerId);
    }, true);
    this.el.addEventListener('pointermove', e => {
      if (!held && (e.target !== c || !chord(e) || e.buttons)) { last = null; c.style.cursor = ''; return; }
      e.stopPropagation();
      c.style.cursor = 'move';
      if (last) this.pan(e.clientX - last[0], e.clientY - last[1]);
      last = [e.clientX, e.clientY];
    }, true);
    const end = e => { if (!held) return; e.stopPropagation(); held = false; last = null; c.style.cursor = ''; };
    this.el.addEventListener('pointerup', end, true);
    this.el.addEventListener('pointercancel', end, true);
    this.el.addEventListener('pointerleave', () => { if (!held) last = null; });
    // Rueda y touchpad: con Mayús (o Ctrl+Mayús) desplazan; si no, acercan y alejan.
    this.el.addEventListener('wheel', e => {
      if (e.target !== c) return;
      e.preventDefault();
      e.stopPropagation();
      const unit = [1, 16, 100][e.deltaMode], limit = v => THREE.MathUtils.clamp(v * unit, -240, 240);
      if (e.shiftKey) return this.pan(-limit(e.deltaX), -limit(e.deltaY));
      if (e.deltaY) this.zoom(Math.pow(0.95, -limit(e.deltaY) * 0.02));
    }, { capture: true, passive: false });
  }

  /** Desplaza la cámara en el plano de la pantalla; la escena sigue al ratón. */
  pan(dx, dy) {
    this.stopTurn();
    const d = this.camera.position.distanceTo(this.orbit.target);
    const k = 2 * d * Math.tan(THREE.MathUtils.degToRad(this.camera.fov / 2)) / this.el.clientHeight;
    const move = new THREE.Vector3(-dx * k, dy * k, 0).applyQuaternion(this.camera.quaternion);
    this.camera.position.add(move);
    this.orbit.target.add(move);
    this.orbit.update();
    this.draw();
  }

  /** Giro alrededor del objetivo: acimut y elevación en radianes. */
  angles() {
    const o = this.camera.position.clone().sub(this.orbit.target);
    return [Math.atan2(o.y, o.x), Math.asin(THREE.MathUtils.clamp(o.z / o.length(), -1, 1))];
  }

  setAngles(az, el) {
    const max = Math.PI / 2 - 0.001;
    el = THREE.MathUtils.clamp(el, -max, max);
    const d = this.camera.position.distanceTo(this.orbit.target);
    this.camera.position.set(Math.cos(el) * Math.cos(az), Math.cos(el) * Math.sin(az), Math.sin(el)).multiplyScalar(d).add(this.orbit.target);
    this.orbit.update();
    this.draw();
  }

  turn(dAz, dEl) {
    const [az, el] = this.angles();
    this.setAngles(az + dAz, el + dEl);
  }

  stopTurn() { cancelAnimationFrame(this.turning); }

  /** Mira desde un eje sin cambiar el objetivo; si ya se mira desde ahí, pasa al lado opuesto. */
  lookFrom(dir) {
    this.stopTurn();
    const now = this.camera.position.clone().sub(this.orbit.target).normalize();
    const to = new THREE.Vector3(...dir);
    if (now.dot(to) > 0.9999) to.negate();
    const [az, el] = this.angles();
    const goal = to.z ? [-Math.PI / 2, to.z * Math.PI / 2] : [Math.atan2(to.y, to.x), 0];
    const dAz = THREE.MathUtils.euclideanModulo(goal[0] - az + Math.PI, 2 * Math.PI) - Math.PI;
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return this.setAngles(...goal);
    const start = performance.now();
    const step = t => {
      const k = THREE.MathUtils.smoothstep(t - start, 0, 260);
      this.setAngles(az + dAz * k, el + (goal[1] - el) * k);
      if (k < 1) this.turning = requestAnimationFrame(step);
    };
    this.turning = requestAnimationFrame(step);
  }

  setBed(x, y, z, names, active, areas = {}) {
    const key = JSON.stringify([x, y, names, active, areas]);
    if (this.bedKey === key) return;
    const refit = this.size?.[0] !== x || this.size[1] !== y || this.bedCount !== names.length;
    Object.assign(this, { bedKey: key, size: [x, y, z], bedCount: names.length, active });
    this.bed.traverse(o => { o.geometry?.dispose(); o.material?.map?.dispose(); o.material?.dispose(); });
    this.bed.clear();
    names.forEach((name, i) => {
      const g = this.drawBed(x, y, i === active, areas);
      if (names.length > 1) g.add(this.bedLabel(`${i + 1}${name ? ` · ${name}` : ''}`, x, i === active), ...(i === active ? [this.bedFrame(x, y)] : []));
      g.position.copy(this.origin(i));
      this.bed.add(g);
    });
    if (refit) { this.place(); this.view('default'); } else this.draw();
  }

  drawBed(x, y, active, { shape = [], excluded = [] }) {
    const group = new THREE.Group();
    const plane = new THREE.Mesh(
      new THREE.PlaneGeometry(x, y),
      new THREE.MeshBasicMaterial({ color: active ? '#303035' : '#26262a', transparent: true, opacity: 0.86, side: THREE.DoubleSide, polygonOffset: true, polygonOffsetFactor: 2, polygonOffsetUnits: 2 }),
    );
    plane.position.set(x / 2, y / 2, -0.03);
    const minor = [], major = [];
    for (let i = 0; i <= x; i += 10) (i % 50 ? minor : major).push(i, 0, 0, i, y, 0);
    for (let j = 0; j <= y; j += 10) (j % 50 ? minor : major).push(0, j, 0, x, j, 0);
    major.push(0, y, 0, x, y, 0, x, 0, 0, x, y, 0);
    const axes = new THREE.AxesHelper(22);
    axes.position.z = 0.1;
    // Contorno real de la placa y zona en la que no se puede imprimir.
    const ring = (pts, z, color) => lines(pts.flatMap((p, i) => [...p, z, ...pts[(i + 1) % pts.length], z]), color);
    if (shape.length > 2) group.add(ring(shape, 0.06, active ? '#0ee0e3' : '#7d7983'));
    if (excluded.length > 2) {
      const m = new THREE.Mesh(new THREE.ShapeGeometry(new THREE.Shape(excluded.map(p => new THREE.Vector2(...p)))), new THREE.MeshBasicMaterial({ color: '#fa7d70', transparent: true, opacity: 0.22, side: THREE.DoubleSide, depthWrite: false }));
      m.position.z = 0.04;
      group.add(m, ring(excluded, 0.07, '#fa7d70'));
    }
    group.add(plane, lines(minor, active ? '#45444b' : '#37363c'), lines(major, active ? '#7d7983' : '#56535c'), axes);
    return group;
  }

  /** Marco de la cama en uso. */
  bedFrame(x, y) {
    const s = new THREE.Shape([[-2, -2], [x + 2, -2], [x + 2, y + 2], [-2, y + 2]].map(p => new THREE.Vector2(...p)));
    s.holes.push(new THREE.Path([[-0.5, -0.5], [-0.5, y + 0.5], [x + 0.5, y + 0.5], [x + 0.5, -0.5]].map(p => new THREE.Vector2(...p))));
    return new THREE.Mesh(new THREE.ShapeGeometry(s), new THREE.MeshBasicMaterial({ color: '#0ee0e3', side: THREE.DoubleSide }));
  }

  /** Número y nombre, tumbados delante de la cama. */
  bedLabel(text, x, active) {
    const c = document.createElement('canvas'), k = c.getContext('2d');
    [c.width, c.height] = [1024, 96];
    k.font = '600 66px Oxanium, "Segoe UI"';
    k.textBaseline = 'middle';
    k.fillStyle = active ? '#5df3f3' : '#b5afb8';
    k.fillText(text, 4, 50, 1016);
    const map = new THREE.CanvasTexture(c);
    map.colorSpace = THREE.SRGBColorSpace;
    map.anisotropy = 8;
    const m = new THREE.Mesh(new THREE.PlaneGeometry(x, x * 96 / 1024), new THREE.MeshBasicMaterial({ map, transparent: true, depthWrite: false }));
    m.position.set(x / 2, -4 - x * 48 / 1024, 0);
    return m;
  }

  view(name) {
    this.stopTurn();
    // En la vista previa interesa la cama laminada; si no, todas.
    const box = this.plateBox(this.active);
    if (this.models.visible) {
      for (let i = 0; i < this.plates; i++) box.union(this.plateBox(i));
    }
    const c = box.getCenter(new THREE.Vector3()).setZ(0);
    if (this.models.visible) box.union(new THREE.Box3().setFromObject(this.models));
    else box.max.z = Math.max(1, this.pathTop ?? 1);
    const dir = new THREE.Vector3(...{
      default: [-0.35, -1, 0.75], top: [0, -0.001, 1], bottom: [0, -0.001, -1], front: [0, -1, 0.02],
      back: [0, 1, 0.02], left: [-1, 0, 0.02], right: [1, 0, 0.02],
    }[name]).normalize();
    // Distancia mínima a la que caben la cama entera y las piezas.
    const right = new THREE.Vector3(0, 0, 1).cross(dir).normalize(), up = dir.clone().cross(right);
    const ty = Math.tan(THREE.MathUtils.degToRad(this.camera.fov / 2)) * 0.88, tx = ty * this.camera.aspect;
    let d = 0;
    for (const px of [box.min.x, box.max.x]) for (const py of [box.min.y, box.max.y]) for (const pz of [box.min.z, box.max.z]) {
      const p = new THREE.Vector3(px, py, pz).sub(c);
      d = Math.max(d, p.dot(dir) + Math.max(Math.abs(p.dot(right)) / tx, Math.abs(p.dot(up)) / ty));
    }
    this.camera.position.copy(c).addScaledVector(dir, d);
    this.orbit.target.copy(c);
    this.orbit.update();
    this.draw();
  }

  /** Encuadra lo seleccionado o, si no hay nada, las piezas de la cama en uso. */
  frame() {
    this.stopTurn();
    const box = new THREE.Box3();
    for (const g of this.models.children) {
      const id = g.userData.id;
      if (this.selection.size ? this.selection.has(id) : this.plateOf(id) === this.active) box.expandByObject(g);
    }
    if (box.isEmpty()) return this.view('default');
    const s = box.getBoundingSphere(new THREE.Sphere());
    const dir = this.camera.position.clone().sub(this.orbit.target).normalize();
    this.orbit.target.copy(s.center);
    this.camera.position.copy(s.center).addScaledVector(dir, Math.max(s.radius, 15) * 3.6);
    this.orbit.update();
    this.draw();
  }

  /** Acerca o aleja. Al acercarse frena ante la primera superficie, para no entrar en las piezas. */
  zoom(f) {
    this.stopTurn();
    const offset = this.camera.position.clone().sub(this.orbit.target), d = offset.length();
    let step = d * (1 - f);
    if (step > 0 && this.models.visible) {
      const ray = new THREE.Raycaster(this.camera.position, offset.clone().normalize().negate());
      const hit = ray.intersectObjects(this.models.children.filter(g => g.visible), true)[0];
      if (hit) step = Math.min(step, Math.max(0, (hit.distance - 3) * (1 - f)));
    }
    this.camera.position.copy(this.orbit.target).addScaledVector(offset, (d - step) / d);
    this.orbit.update();
    this.draw();
  }

  async sync(project, load) {
    const token = this.token = {};
    const wanted = new Set(project.objects.flatMap(o => o.parts.map(p => p.id)));
    await Promise.all([...wanted].filter(id => !this.cache.has(id)).map(async id => {
      const buf = await load(id);
      const g = new THREE.BufferGeometry();
      g.setAttribute('position', new THREE.BufferAttribute(new Float32Array(buf), 3));
      g.computeVertexNormals();
      this.cache.set(id, g);
    }));
    if (this.token !== token) return; // ha llegado un estado más nuevo
    await this.loadSkins(project);
    if (this.token !== token) return;
    for (const [id, g] of this.cache) if (!wanted.has(id)) { g.dispose(); this.cache.delete(id); }
    this.project = project;
    this.gizmo.detach();
    this.models.traverse(o => o.material?.dispose());
    this.models.clear();
    for (const o of project.objects) {
      const group = new THREE.Group();
      group.userData.id = o.id;
      for (const p of o.parts) {
        const g = this.cache.get(p.id);
        const solid = p.kind === 'solid';
        const mesh = new THREE.Mesh(g, solid ? new THREE.MeshStandardMaterial({ color: project.palette[p.filament - 1] ?? '#888888', roughness: 0.55, metalness: 0.08, side: THREE.DoubleSide })
          : new THREE.MeshStandardMaterial({ color: KINDS[p.kind][1], transparent: true, opacity: 0.38, depthTest: false, depthWrite: false, side: THREE.DoubleSide }));
        Object.assign(mesh.userData, { part: p.id, solid });
        mesh.renderOrder = solid ? 0 : 1;
        // El pivote en el centro permite girar y escalar la parte sobre sí misma.
        g.boundingBox ?? g.computeBoundingBox();
        const pivot = new THREE.Group(), center = g.boundingBox.getCenter(new THREE.Vector3());
        pivot.position.copy(center);
        mesh.position.copy(center).negate();
        Object.assign(pivot.userData, { part: p.id, center });
        pivot.add(mesh);
        group.add(pivot);
      }
      this.models.add(group);
    }
    this.wear();
    this.place();
    this.select(this.selection);
  }

  /** Coloca los objetos en la placa o montados, con separación opcional. */
  place(mode = this.mode ?? 'plate', explode = this.explode ?? 0) {
    Object.assign(this, { mode, explode });
    if (!this.project) return;
    const centers = [], split = mode === 'assembly' && this.project.objects.some(o => o.assembly);
    this.models.children.forEach((g, i) => {
      const o = this.project.objects[i];
      // El montaje se muestra sobre la cama en uso, aunque las piezas estén repartidas.
      const mounted = mode === 'assembly' && o.assembly;
      const m = new THREE.Matrix4().fromArray(mounted ? o.assembly : o.matrix);
      // En el montaje solo sale lo que se monta: el original taparía sus piezas.
      g.visible = !split || !!o.assembly;
      m.decompose(g.position, g.quaternion, g.scale);
      g.position.add(this.origin(mounted ? this.active ?? 0 : o.plate));
      g.updateMatrixWorld(true);
      centers.push(new THREE.Box3().setFromObject(g).getCenter(new THREE.Vector3()));
    });
    if (mode === 'assembly' && explode && centers.length) {
      const mid = centers.reduce((a, c) => a.add(c), new THREE.Vector3()).divideScalar(centers.length);
      this.models.children.forEach((g, i) => {
        if (!this.project.objects[i].assembly) return;
        const d = centers[i].clone().sub(mid);
        if (d.length() > 0.01) g.position.addScaledVector(d.normalize(), explode);
      });
      // Nada por debajo de la placa: se sube el conjunto.
      this.models.children.forEach(g => g.updateMatrixWorld(true));
      const low = new THREE.Box3().setFromObject(this.models).min.z;
      if (low < 0) this.models.children.forEach(g => { g.position.z -= low; });
    }
    this.mark();
    this.attach();
    this.draw();
  }

  // ── Pintura: cada canal se dibuja como una capa pegada a la malla.

  get channels() { return this.brush && this.brush.channel !== 'color' ? ['color', this.brush.channel] : ['color']; }

  async loadSkins(project) {
    const parts = new Map(project.objects.flatMap(o => o.parts).map(p => [p.id, p]));
    for (const [key, s] of this.skins) if (!parts.has(+key.split(':')[0])) { s.geometry?.dispose(); this.skins.delete(key); }
    await Promise.all([...parts.values()].flatMap(p => this.channels.map(async c => {
      const rev = p.paint[CHANNELS.indexOf(c)], key = `${p.id}:${c}`, s = this.skins.get(key);
      if (s?.rev === null) return void (s.rev = rev); // la acaba de devolver el pincel
      if ((s?.rev ?? 0) === rev) return;
      this.setSkin(p.id, c, rev ? await this.loadPaint(p.id, c) : null, rev);
    })));
  }

  /** Sustituye lo pintado de una parte: 9 float por triángulo y un byte de estado. */
  setSkin(id, channel, buf, rev = null) {
    const key = `${id}:${channel}`, n = (buf?.byteLength ?? 0) / 37;
    this.skins.get(key)?.geometry?.dispose();
    const s = { rev, geometry: null };
    if (n) {
      s.geometry = new THREE.BufferGeometry();
      s.geometry.setAttribute('position', new THREE.BufferAttribute(new Float32Array(buf, 0, n * 9), 3));
      s.geometry.computeVertexNormals();
      s.states = new Uint8Array(buf, n * 36, n);
    }
    this.skins.set(key, s);
    if (rev === null) { this.wear(id); this.draw(); }
  }

  /** Viste las piezas con la pintura visible en este momento. */
  wear(only = null) {
    for (const pivot of this.models.children.flatMap(g => g.children)) {
      const id = pivot.userData.part;
      if (only != null && id !== only) continue;
      for (const old of pivot.children.slice(1)) { old.material.dispose(); pivot.remove(old); }
      const base = pivot.children[0];
      if (!base.userData.solid) continue;
      this.channels.forEach((c, k) => {
        const s = this.skins.get(`${id}:${c}`);
        if (!s?.geometry) return;
        const colors = new Float32Array(s.states.length * 9), tones = c === 'color' ? this.project.palette : TINTS[c], known = new Map();
        s.states.forEach((v, t) => {
          if (!known.has(v)) known.set(v, new THREE.Color(tones[v - 1] ?? '#888888'));
          for (let q = 0; q < 3; q++) known.get(v).toArray(colors, t * 9 + q * 3);
        });
        s.geometry.setAttribute('color', new THREE.BufferAttribute(colors, 3));
        const m = new THREE.Mesh(s.geometry, new THREE.MeshStandardMaterial({ vertexColors: true, roughness: 0.55, metalness: 0.08, side: THREE.DoubleSide, polygonOffset: true, polygonOffsetFactor: -1 - k, polygonOffsetUnits: -1 - k, clippingPlanes: base.material.clippingPlanes }));
        m.raycast = () => {};
        m.position.copy(base.position);
        m.material.emissive.copy(base.material.emissive);
        pivot.add(m);
      });
    }
  }

  /** Activa el pincel (o lo quita con null). `brush`: { channel, kind, radius }. */
  async setBrush(brush) {
    const before = this.brush?.channel;
    this.brush = brush;
    if (!brush) this.ring.hidden = true;
    if (before !== brush?.channel && this.project) { await this.loadSkins(this.project); this.wear(); this.draw(); }
  }

  setupBrush() {
    this.ring = document.createElement('div');
    this.ring.className = 'brush';
    this.ring.hidden = true;
    this.el.append(this.ring);
    const c = this.renderer.domElement;
    let stroke = null;
    const cast = (x, y) => {
      const r = c.getBoundingClientRect(), ray = new THREE.Raycaster();
      ray.setFromCamera(new THREE.Vector2(((x - r.left) / r.width) * 2 - 1, 1 - ((y - r.top) / r.height) * 2), this.camera);
      const hit = ray.intersectObjects(this.solids(), false)[0];
      if (!hit) return null;
      const id = owner(hit.object).userData.id;
      return { part: hit.object.userData.part, tri: hit.faceIndex, distance: hit.distance, point: hit.point.sub(this.origin(this.plateOf(id))).toArray(), dir: ray.ray.direction.toArray() };
    };
    const px = d => this.el.clientHeight / (2 * d * Math.tan(THREE.MathUtils.degToRad(this.camera.fov / 2)));
    const on = e => this.tool === 'paint' && this.brush && this.models.visible && !this.locked && this.mode !== 'assembly' && e.target === c && !(e.ctrlKey || e.metaKey);
    const dab = () => ['sphere', 'circle'].includes(this.brush.kind);
    const show = (e, hit) => {
      this.ring.hidden = !hit || !dab();
      if (this.ring.hidden) return;
      const r = this.el.getBoundingClientRect(), size = 2 * this.brush.radius * px(hit.distance);
      Object.assign(this.ring.style, { width: `${size}px`, height: `${size}px`, left: `${e.clientX - r.left}px`, top: `${e.clientY - r.top}px` });
      this.ring.classList.toggle('erase', e.shiftKey);
    };
    // Los pasos se envían de uno en uno: lo recorrido mientras tanto se agrupa en el siguiente.
    const pump = async s => {
      if (s.busy) return;
      s.busy = true;
      while (s.hits.length) {
        const part = s.hits[0].part, now = s.hits.filter(h => h.part === part);
        s.hits = s.hits.filter(h => h.part !== part);
        try { await this.onPaint({ part, hits: now.map(h => [h.tri, h.point]), dir: now[0].dir, erase: s.erase, stroke: s.id }); } catch { s.hits = []; }
      }
      s.busy = false;
      if (s.done) this.onPainted();
    };
    this.el.addEventListener('pointerdown', e => {
      if (e.button || !on(e)) return;
      const hit = cast(e.clientX, e.clientY);
      if (!hit) return; // fuera de la pieza se gira la cámara
      e.stopPropagation();
      c.setPointerCapture(e.pointerId);
      stroke = { id: Date.now(), erase: e.shiftKey, hits: [hit], at: [e.clientX, e.clientY], gap: Math.max(2, this.brush.radius * px(hit.distance) * 0.45) };
      pump(stroke);
    }, true);
    this.el.addEventListener('pointermove', e => {
      if (!stroke && (!on(e) || e.buttons)) { this.ring.hidden = true; return; }
      const s = stroke;
      if (!s) return void show(e, cast(e.clientX, e.clientY));
      e.stopPropagation();
      if (!dab() && this.brush.kind !== 'height') return;
      const [x, y] = s.at, dx = e.clientX - x, dy = e.clientY - y, n = Math.min(24, Math.floor(Math.hypot(dx, dy) / s.gap));
      if (!n) return;
      let last;
      for (let i = 1; i <= n; i++) { const hit = cast(x + dx * i / n, y + dy * i / n); if (hit) s.hits.push(last = hit); }
      s.at = [e.clientX, e.clientY];
      show(e, last);
      pump(s);
    }, true);
    const end = e => {
      if (!stroke) return;
      e.stopPropagation();
      const s = stroke;
      stroke = null;
      s.done = true;
      if (!s.busy) this.onPainted();
    };
    this.el.addEventListener('pointerup', end, true);
    this.el.addEventListener('pointercancel', end, true);
    this.el.addEventListener('pointerleave', () => { this.ring.hidden = true; });
  }

  meshes(group) { return group.children.map(p => p.children[0]); }

  /** Solo la pieza real: las medidas y las caras no cuentan los modificadores. */
  solids(id) { return this.models.children.filter(g => id == null || g.userData.id === id).flatMap(g => this.meshes(g)).filter(m => m.userData.solid); }

  selectPart(id) { this.part = id; this.select(this.selection); }

  select(ids) {
    this.selection = new Set([...ids].filter(id => this.project?.objects.some(o => o.id === id)));
    for (const g of this.models.children) for (const p of g.children) for (const m of p.children) m.material.emissive.set(!this.selection.has(g.userData.id) || this.brush ? '#000000' : p.userData.part === this.part ? '#0f6e74' : '#0c3b3f');
    this.mark();
    this.attach();
    this.draw();
  }

  /** Contorno, esquinas y huella en la cama de cada pieza seleccionada. */
  mark() {
    this.marks.children.forEach(m => { m.geometry.dispose(); m.material.dispose(); });
    this.marks.clear();
    this.maskScene.clear();
    if (!this.project) return;
    const ids = [...this.selection];
    ids.forEach((id, k) => {
      const g = this.models.children.find(g => g.userData.id === id), o = this.project.objects.find(o => o.id === id);
      if (!g || !o) return;
      const tone = ids.length === 2 ? k : 0;
      g.updateMatrixWorld(true);
      const all = this.meshes(g), one = all.filter(m => m.userData.part === this.part);
      for (const m of one.length ? one : all) {
        const s = new THREE.Mesh(m.geometry, this.maskMaterials[tone]);
        s.matrixAutoUpdate = s.matrixWorldAutoUpdate = false;
        s.matrixWorld = m.matrixWorld; // la misma matriz: el contorno sigue a la pieza al arrastrarla
        this.maskScene.add(s);
      }
      if (this.mode === 'assembly' || !o.bounds) return;
      const at = this.origin(o.plate), lo = new THREE.Vector3(...o.bounds.min).add(at).subScalar(1), hi = new THREE.Vector3(...o.bounds.max).add(at).addScalar(1);
      const size = hi.clone().sub(lo), pts = [];
      for (const x of [0, 1]) for (const y of [0, 1]) for (const z of [0, 1]) {
        const p = [x ? hi.x : lo.x, y ? hi.y : lo.y, z ? hi.z : lo.z];
        [x, y, z].forEach((v, a) => {
          const q = [...p];
          q[a] += (v ? -1 : 1) * Math.min(size.getComponent(a) * 0.25, 12);
          pts.push(...p, ...q);
        });
      }
      this.marks.add(lines(pts, SELECT[tone]));
      const foot = new THREE.Mesh(new THREE.PlaneGeometry(size.x + 4, size.y + 4), new THREE.MeshBasicMaterial({ color: SELECT[tone], transparent: true, opacity: 0.3, depthWrite: false, side: THREE.DoubleSide }));
      foot.position.set((lo.x + hi.x) / 2, (lo.y + hi.y) / 2, 0.05);
      this.marks.add(foot);
    });
  }

  setTool(tool) {
    this.tool = tool;
    if (tool !== 'cut') this.setCut(null);
    if (tool !== 'measure') this.showMeasure([]);
    if (tool !== 'paint') this.setBrush(null);
    this.select(this.selection);
    this.attach();
    this.draw();
  }

  // ── Corte: plano móvil; la mitad superior se oculta para ver la sección.

  setCut(cut) {
    dispose(this.cutter);
    dispose(this.section);
    for (const m of this.solids()) for (const q of m.parent.children) q.material.clippingPlanes = null;
    this.cutting = cut;
    if (!cut) { if (this.gizmo.object === this.cutter) this.attach(); return this.draw(); }
    const { id, point, normal, size, radius, spots, outline } = cut;
    this.cutPlate = this.plateOf(id);
    const at = this.origin(this.cutPlate), n = new THREE.Vector3(...normal);
    this.cutter.position.fromArray(point).add(at);
    // Conserva el giro del manipulador si ya mira hacia donde toca.
    const now = new THREE.Vector3(0, 0, 1).applyQuaternion(this.cutter.quaternion);
    if (now.dot(n) < 0.999999) this.cutter.quaternion.setFromUnitVectors(new THREE.Vector3(0, 0, 1), n);
    this.cutter.add(new THREE.Mesh(new THREE.PlaneGeometry(size, size), new THREE.MeshBasicMaterial({ color: '#0ee0e3', transparent: true, opacity: 0.13, side: THREE.DoubleSide, depthWrite: false })));
    this.section.position.copy(at);
    for (const ring of outline ?? []) {
      const l = lines(ring.flatMap((p, i) => i ? [...ring[i - 1], ...p] : []), '#5df3f3');
      l.material.depthTest = false;
      this.section.add(l);
    }
    for (const s of spots ?? []) {
      const c = new THREE.Mesh(new THREE.CircleGeometry(radius, 32), new THREE.MeshBasicMaterial({ color: '#f89d0d', side: THREE.DoubleSide, depthTest: false, transparent: true, opacity: 0.9 }));
      c.position.fromArray(s);
      c.quaternion.setFromUnitVectors(new THREE.Vector3(0, 0, 1), n);
      this.section.add(c);
    }
    for (const m of this.solids(id)) for (const q of m.parent.children) q.material.clippingPlanes = [this.clip];
    this.updateClip();
    this.attach();
    this.draw();
  }

  updateClip() {
    const n = new THREE.Vector3(0, 0, -1).applyQuaternion(this.cutter.quaternion);
    this.clip.setFromNormalAndCoplanarPoint(n, this.cutter.position);
  }

  /** Dibuja los elementos medidos y la línea entre ellos. */
  showMeasure(list, line) {
    dispose(this.rulers);
    list.forEach((f, i) => this.rulers.add(...marker(f, SELECT[i])));
    if (line) {
      const l = lines(line.flatMap(p => p.toArray()), '#ffffff');
      Object.assign(l.material, { depthTest: false, transparent: true });
      l.renderOrder = 10;
      this.rulers.add(l);
    }
    this.draw();
  }

  /** Señala defectos de la malla: `list` son [id de la parte, puntos por pares en coordenadas de la pieza]. */
  showDefects(list) {
    const pts = [];
    for (const [id, a] of list) {
      const pivot = this.models.children.flatMap(g => g.children).find(p => p.userData.part === id);
      if (!pivot) continue;
      pivot.updateWorldMatrix(true, true);
      const base = pivot.children[0];
      for (let i = 0; i < a.length; i += 3) pts.push(...base.localToWorld(new THREE.Vector3(a[i], a[i + 1], a[i + 2])).toArray());
    }
    this.showMeasure([]);
    if (!pts.length) return 0;
    const l = lines(pts, '#ff4438'), dots = new THREE.Points(l.geometry, new THREE.PointsMaterial({ color: '#ff4438', size: 9, sizeAttenuation: false, transparent: true, depthTest: false }));
    Object.assign(l.material, { depthTest: false, transparent: true });
    l.renderOrder = dots.renderOrder = 10;
    this.rulers.add(l, dots);
    this.draw();
    return pts.length / 6;
  }

  setLocked(v) { this.locked = v; this.attach(); this.draw(); }

  attach() {
    if (this.cutting && !this.locked) {
      this.gizmo.setMode(this.cutMode ?? 'translate');
      this.gizmo.setSpace('local');
      return void this.gizmo.attach(this.cutter);
    }
    const mode = { move: 'translate', rotate: 'rotate', scale: 'scale' }[this.tool];
    const [id] = this.selection;
    const g = this.models.children.find(g => g.userData.id === id);
    if (!mode || !g || this.selection.size !== 1 || this.mode === 'assembly' || this.locked) return void this.gizmo.detach();
    this.gizmo.setMode(mode);
    this.gizmo.setSpace(mode === 'scale' ? 'local' : 'world');
    this.gizmo.setRotationSnap(null);
    this.gizmo.attach(g.children.find(p => p.userData.part === this.part) ?? g);
  }

  click(e) {
    const r = this.renderer.domElement.getBoundingClientRect();
    const ray = new THREE.Raycaster();
    ray.setFromCamera(new THREE.Vector2(((e.clientX - r.left) / r.width) * 2 - 1, 1 - ((e.clientY - r.top) / r.height) * 2), this.camera);
    if (this.models.visible && !this.locked && this.mode !== 'assembly') {
      if (this.cutting) {
        const n = new THREE.Vector3(0, 0, 1).applyQuaternion(this.cutter.quaternion);
        const p = ray.ray.intersectPlane(new THREE.Plane().setFromNormalAndCoplanarPoint(n, this.cutter.position), new THREE.Vector3());
        return p && this.onPick({ type: 'cut', point: p.sub(this.origin(this.cutPlate)).toArray() });
      }
      let hit = ['measure', 'relief'].includes(this.tool) && ray.intersectObjects(this.solids(), false)[0];
      // Una esquina del contorno se suele pulsar un poco por fuera.
      for (let i = 0; !hit && this.tool === 'measure' && i < 8; i++) {
        const [x, y] = [e.clientX - r.left + 6 * Math.cos(i * Math.PI / 4), e.clientY - r.top + 6 * Math.sin(i * Math.PI / 4)];
        ray.setFromCamera(new THREE.Vector2(x / r.width * 2 - 1, 1 - y / r.height * 2), this.camera);
        hit = ray.intersectObjects(this.solids(), false)[0];
      }
      if (hit && this.tool === 'measure') {
        const mouse = new THREE.Vector2(e.clientX - r.left, e.clientY - r.top);
        const screen = v => { const q = v.project(this.camera); return new THREE.Vector2((q.x + 1) / 2 * r.width, (1 - q.y) / 2 * r.height); };
        return this.onPick({ type: 'measure', feature: pick(hit, mouse, screen) });
      }
      if (hit) {
        const id = owner(hit.object).userData.id;
        const n = hit.face.normal.clone().applyNormalMatrix(new THREE.Matrix3().getNormalMatrix(hit.object.matrixWorld)).normalize();
        // Las caras se dibujan por los dos lados: la que se ve es la exterior.
        return this.onPick({ type: 'relief', id, point: hit.point.sub(this.origin(this.plateOf(id))).toArray(), normal: n.toArray() });
      }
      if (this.tool === 'measure') return this.onPick({ type: 'measure', feature: null });
    }
    const hits = this.models.visible ? ray.intersectObjects(this.models.children.filter(g => g.visible), true) : [];
    const hit = this.tool === 'flatten' ? hits.find(h => h.object.userData.solid) : hits[0];
    if (!hit && !e.ctrlKey) {
      const p = ray.ray.intersectPlane(new THREE.Plane(new THREE.Vector3(0, 0, 1), 0), new THREE.Vector3());
      const plate = p && this.plateAt(p.x, p.y);
      if (plate != null && plate !== this.active) this.onPlate(plate);
    }
    if (!this.models.visible) return;
    const id = hit ? owner(hit.object).userData.id : undefined;
    if (hit && this.tool === 'flatten' && this.mode !== 'assembly' && !this.locked) {
      const n = hit.face.normal.clone().applyNormalMatrix(new THREE.Matrix3().getNormalMatrix(hit.object.matrixWorld)).normalize();
      return this.onFace(id, this.toLocal(this.flatten(owner(hit.object), n), this.plateOf(id)));
    }
    this.onSelect(id, e.ctrlKey);
  }

  /** Matriz que lleva la normal `n` hacia abajo girando alrededor del centro. */
  flatten(g, n) {
    const c = new THREE.Box3().setFromObject(g).getCenter(new THREE.Vector3());
    const q = new THREE.Quaternion().setFromUnitVectors(n, new THREE.Vector3(0, 0, -1));
    g.updateMatrix();
    return new THREE.Matrix4().makeTranslation(c).multiply(new THREE.Matrix4().makeRotationFromQuaternion(q))
      .multiply(new THREE.Matrix4().makeTranslation(c.negate())).multiply(g.matrix);
  }

  /** Compone una matriz a partir de los campos numéricos (grados y factores). */
  static compose(pos, deg, scale) {
    const q = new THREE.Quaternion().setFromEuler(new THREE.Euler(...deg.map(THREE.MathUtils.degToRad), 'ZYX'));
    return new THREE.Matrix4().compose(new THREE.Vector3(...pos), q, new THREE.Vector3(...scale)).toArray();
  }

  static decompose(m) {
    const p = new THREE.Vector3(), q = new THREE.Quaternion(), s = new THREE.Vector3();
    new THREE.Matrix4().fromArray(m).decompose(p, q, s);
    const e = new THREE.Euler().setFromQuaternion(q, 'ZYX');
    return { pos: p.toArray(), deg: [e.x, e.y, e.z].map(THREE.MathUtils.radToDeg), scale: s.toArray() };
  }

  /** Cordones como prismas instanciados: 14 float por tramo, ver `gview.rs`. */
  setPaths(buf, plate, layers, palette) {
    this.pathTop = layers.at(-1)?.z ?? 1;
    this.paths.position.copy(this.origin(plate));
    dispose(this.paths);
    this.uniforms = null;
    if (!buf) return this.draw();
    const [ns, nt, nm] = new Uint32Array(buf, 0, 3), all = new Float32Array(buf, 12);
    this.segments = all.subarray(0, ns * SEG);
    this.travels = all.subarray(ns * SEG, ns * SEG + nt * 6);
    this.markers = all.subarray(ns * SEG + nt * 6, ns * SEG + nt * 6 + nm * 4);
    this.layers = layers;
    const time = new Float32Array(ns);
    layers.forEach((l, i) => time.fill(l.timeS, i ? layers[i - 1].segments : 0, l.segments));
    this.layerTime = time;
    const data = new THREE.InstancedInterleavedBuffer(this.segments, SEG);
    const g = new THREE.InstancedBufferGeometry();
    // Sección en rombo a lo largo de X: cuatro caras, sin tapas.
    const ring = [[1, 0], [0, 1], [-1, 0], [0, -1]], pos = [];
    for (let i = 0; i < 4; i++) {
      const [a, b] = [ring[i], ring[(i + 1) % 4]];
      pos.push(0, ...a, 1, ...a, 1, ...b, 0, ...a, 1, ...b, 0, ...b);
    }
    g.setAttribute('position', new THREE.Float32BufferAttribute(pos, 3));
    g.setAttribute('p0', new THREE.InterleavedBufferAttribute(data, 3, 0));
    g.setAttribute('p1', new THREE.InterleavedBufferAttribute(data, 3, 3));
    g.setAttribute('info', new THREE.InterleavedBufferAttribute(data, 4, 6));
    g.setAttribute('vals', new THREE.InterleavedBufferAttribute(data, 4, 10));
    g.setAttribute('time', new THREE.InstancedBufferAttribute(time, 1));
    const color = c => new THREE.Color(c);
    this.uniforms = {
      zMin: { value: 0 }, colors: { value: ROLES.map(r => color(r[1])) }, shown: { value: ROLES.map(() => 1) },
      tools: { value: Array.from({ length: 16 }, (_, i) => color(palette[i] ?? '#888888')) }, ramp: { value: RAMP.map(color) },
      mode: { value: 0 }, range: { value: new THREE.Vector2(0, 1) },
    };
    const mat = new THREE.ShaderMaterial({
      uniforms: this.uniforms, side: THREE.DoubleSide,
      vertexShader: `attribute vec3 p0,p1; attribute vec4 info,vals; attribute float time;
        uniform float zMin; uniform int mode; uniform vec2 range;
        uniform vec3 colors[${ROLES.length}]; uniform float shown[${ROLES.length}]; uniform vec3 tools[16]; uniform vec3 ramp[${RAMP.length}];
        varying vec3 vColor;
        void main(){
          int role=int(info.z+.5);
          vec2 d=p1.xy-p0.xy; float l=length(d); d=l>0.?d/l:vec2(1.,0.); vec2 n=vec2(-d.y,d.x);
          float e=position.x*2.-1.;
          vec3 c=mix(p0,p1,position.x);
          vec3 p=vec3(c.xy+d*e*info.y*.25+n*position.y*info.y*.5, c.z-info.x*.5+position.z*info.x*.5);
          float light=.62+.3*max(position.z,0.)+.16*abs(n.x);
          if(mode==0) vColor=colors[role];
          else if(mode==1) vColor=tools[clamp(int(info.w+.5)-1,0,15)];
          else {
            float v=mode==2?info.x:mode==3?info.y:mode==4?vals.x:mode==5?vals.y:mode==6?vals.z:mode==7?vals.w:time;
            float t=clamp((v-range.x)/max(range.y-range.x,1e-6),0.,1.)*${(RAMP.length - 1).toFixed(1)};
            int i=int(min(floor(t),${(RAMP.length - 2).toFixed(1)}));
            vColor=mix(ramp[i],ramp[i+1],t-float(i));
          }
          vColor*=light;
          gl_Position=(shown[role]<.5||c.z<zMin)?vec4(2.,2.,2.,1.):projectionMatrix*modelViewMatrix*vec4(p,1.);
        }`,
      fragmentShader: `varying vec3 vColor; void main(){ gl_FragColor=vec4(vColor,1.);
#include <colorspace_fragment>
        }`,
    });
    const mesh = new THREE.Mesh(g, mat);
    mesh.frustumCulled = false;
    const travel = new THREE.LineSegments(new THREE.BufferGeometry().setAttribute('position', new THREE.BufferAttribute(this.travels, 3)), new THREE.LineBasicMaterial({ color: '#4fb3ff', transparent: true, opacity: 0.55 }));
    travel.frustumCulled = false;
    travel.visible = false;
    this.paths.add(mesh, travel);
    // Retirar, reponer, costura, cambio de filamento, pausa y orden propia.
    this.marked = MARKS.map(([, c], kind) => {
      const pts = [], ends = [];
      let k = 0;
      for (const l of layers) {
        for (; k < l.marks; k++) if (this.markers[k * 4 + 3] === kind) pts.push(...this.markers.subarray(k * 4, k * 4 + 3));
        ends.push(pts.length / 3);
      }
      const p = new THREE.Points(new THREE.BufferGeometry().setAttribute('position', new THREE.Float32BufferAttribute(pts, 3)), new THREE.PointsMaterial({ color: c, size: 5, sizeAttenuation: false, depthTest: kind !== 2 }));
      p.frustumCulled = false;
      p.visible = false;
      this.paths.add(p);
      return { p, ends };
    });
    this.nozzle = new THREE.Mesh(new THREE.ConeGeometry(1.6, 5, 24).rotateX(-Math.PI / 2).translate(0, 0, 2.5), new THREE.MeshStandardMaterial({ color: '#f89d0d', roughness: 0.4 }));
    this.paths.add(this.nozzle);
    this.draw();
  }

  /** Mínimo y máximo de una magnitud: 2 alto, 3 ancho, 4 velocidad, 5 caudal, 6 ventilador, 7 temperatura, 8 tiempo de capa. */
  range(mode) {
    const at = { 2: 6, 3: 7, 4: 10, 5: 11, 6: 12, 7: 13 }[mode], v = at == null ? this.layerTime : this.segments, step = at == null ? 1 : SEG;
    let lo = Infinity, hi = -Infinity;
    for (let i = at ?? 0; i < v.length; i += step) { if (v[i] < lo) lo = v[i]; if (v[i] > hi) hi = v[i]; }
    return lo <= hi ? [lo, hi] : [0, 0];
  }

  /** Longitud extruida de cada tipo de línea. */
  lengths() {
    const v = this.segments, out = ROLES.map(() => 0);
    for (let i = 0; i < v.length; i += SEG) out[v[i + 8]] += Math.hypot(v[i + 3] - v[i], v[i + 4] - v[i + 1]);
    return out;
  }

  colorBy(mode) {
    if (!this.uniforms) return;
    this.uniforms.mode.value = mode;
    if (mode > 1) this.uniforms.range.value.set(...this.range(mode));
    this.draw();
  }

  /** Muestra hasta la capa `i` y, de ella, `moves` tramos; con `single` se ocultan las demás. */
  showLayers(i, moves, single) {
    if (!this.uniforms) return;
    const l = this.layers[i], prev = this.layers[i - 1], from = prev?.segments ?? 0, end = Math.min(l.segments, from + moves), full = end === l.segments;
    const [mesh, travel] = this.paths.children;
    mesh.geometry.instanceCount = end;
    this.uniforms.zMin.value = single ? l.z - 1e-3 : -1;
    const t0 = single ? prev?.travels ?? 0 : 0;
    // De los viajes de una capa a medias se muestra la misma proporción.
    const part = (a, b) => a + Math.round((b - a) * (full ? 1 : (end - from) / Math.max(1, l.segments - from)));
    travel.geometry.setDrawRange(t0 * 2, (part(prev?.travels ?? 0, l.travels) - t0) * 2);
    for (const { p, ends } of this.marked) { const a = single ? ends[i - 1] ?? 0 : 0; p.geometry.setDrawRange(a, part(ends[i - 1] ?? 0, ends[i]) - a); }
    const q = Math.max(0, end - 1) * SEG;
    this.nozzle.position.fromArray(this.segments, q + 3);
    this.nozzle.visible = !full;
    this.draw();
  }

  showRole(i, on) { this.uniforms.shown.value[i] = on ? 1 : 0; this.draw(); }

  showTravels(on) { this.paths.children[1].visible = on; this.draw(); }

  showMarks(kinds, on) { kinds.forEach(k => { this.marked[k].p.visible = on; }); this.draw(); }

  /** Imagen PNG de las piezas de una cama, en base64 y con fondo transparente. */
  /** Lo que se ve ahora en la ventana, como imagen JPEG en base64. */
  picture(width) {
    const c = this.renderer.domElement, k = Math.min(1, width / c.width), out = document.createElement('canvas');
    [out.width, out.height] = [Math.max(1, Math.round(c.width * k)), Math.max(1, Math.round(c.height * k))];
    this.render();
    const g = out.getContext('2d');
    g.fillStyle = '#35343a'; g.fillRect(0, 0, out.width, out.height);
    g.imageSmoothingQuality = 'high';
    g.drawImage(c, 0, 0, out.width, out.height);
    return { data: out.toDataURL('image/jpeg', 0.85).split(',')[1], width: out.width, height: out.height };
  }

  thumbnail(plate, w, h) {
    const r = this.renderer, size = r.getSize(new THREE.Vector2()), ratio = r.getPixelRatio();
    const parts = [this.bed, this.models, this.paths, this.marks, this.cutter, this.section, this.rulers, this.gizmo.getHelper()], was = parts.map(p => p.visible), box = new THREE.Box3();
    parts.forEach(p => p.visible = p === this.models);
    const shown = this.models.children.map(g => [g, g.visible]);
    for (const [g] of shown) if (g.visible = this.plateOf(g.userData.id) === plate) box.expandByObject(g);
    const out = document.createElement('canvas'), k = 2;
    [out.width, out.height] = [w, h];
    if (!box.isEmpty()) {
      const s = box.getBoundingSphere(new THREE.Sphere()), cam = new THREE.PerspectiveCamera(30, w / h, s.radius / 10, s.radius * 20);
      cam.position.copy(s.center).addScaledVector(new THREE.Vector3(-0.55, -1, 0.75).normalize(), s.radius * 1.02 / Math.sin(Math.PI / 12) / Math.min(1, w / h));
      cam.lookAt(s.center);
      r.setPixelRatio(1); r.setSize(w * k, h * k, false);
      r.render(this.scene, cam);
      const c = out.getContext('2d');
      c.imageSmoothingQuality = 'high';
      c.drawImage(r.domElement, 0, 0, w, h);
      r.setPixelRatio(ratio); r.setSize(size.x, size.y, false);
    }
    shown.forEach(([g, v]) => g.visible = v);
    parts.forEach((p, i) => p.visible = was[i]);
    this.render();
    return out.toDataURL('image/png').split(',')[1];
  }

  setPreview(on) {
    this.models.visible = this.marks.visible = this.cutter.visible = this.section.visible = this.rulers.visible = !on;
    this.paths.visible = on;
    this.gizmo.getHelper().visible = !on && !!this.gizmo.object;
    this.gizmo.enabled = !on;
    this.draw();
  }
}
