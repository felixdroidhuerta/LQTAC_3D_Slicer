// Medir: reconoce vértices, aristas, círculos y caras planas en la malla y calcula distancias y ángulos.
import * as THREE from './vendor/three.module.min.js';

const V = THREE.Vector3;

/** Vértices soldados y aristas vivas de una geometría sin indexar. Se calcula una vez. */
function topology(g) {
  if (g.userData.topo) return g.userData.topo;
  const a = g.attributes.position.array, n = a.length / 9;
  const ids = new Map(), of = new Uint32Array(n * 3), pts = [];
  for (let i = 0; i < n * 3; i++) {
    const p = [a[i * 3], a[i * 3 + 1], a[i * 3 + 2]], k = p.map(v => Math.round(v * 1e4)).join();
    let id = ids.get(k);
    if (id === undefined) { ids.set(k, id = pts.length); pts.push(new V(...p)); }
    of[i] = id;
  }
  const normals = [], edges = new Map();
  for (let t = 0; t < n; t++) {
    const [p, q, r] = [0, 1, 2].map(k => pts[of[t * 3 + k]]);
    normals.push(q.clone().sub(p).cross(r.clone().sub(p)).normalize());
    for (let k = 0; k < 3; k++) {
      const [u, v] = [of[t * 3 + k], of[t * 3 + (k + 1) % 3]].sort((x, y) => x - y), key = u * 4294967 + v;
      const e = edges.get(key);
      if (e) e.tris.push(t); else edges.set(key, { u, v, tris: [t] });
    }
  }
  const sharp = new Map(); // vértice → aristas vivas
  for (const e of edges.values()) {
    e.sharp = e.tris.length !== 2 || normals[e.tris[0]].dot(normals[e.tris[1]]) < 0.96;
    if (e.sharp) for (const v of [e.u, e.v]) sharp.has(v) ? sharp.get(v).push(e) : sharp.set(v, [e]);
  }
  return g.userData.topo = { of, pts, normals, edges, sharp };
}

const edgeOf = (topo, t, k) => {
  const [u, v] = [topo.of[t * 3 + k], topo.of[t * 3 + (k + 1) % 3]].sort((x, y) => x - y);
  return topo.edges.get(u * 4294967 + v);
};

/** Triángulos coplanares contiguos. */
function region(topo, start) {
  const seen = new Set([start]), todo = [start], n = topo.normals[start];
  while (todo.length) {
    const t = todo.pop();
    for (let k = 0; k < 3; k++) for (const o of edgeOf(topo, t, k).tris) {
      if (!seen.has(o) && topo.normals[o].dot(n) > 0.99995) { seen.add(o); todo.push(o); }
    }
  }
  return seen;
}

/** Sigue una arista viva: círculo si cierra en redondo; si no, el tramo recto completo. */
function follow(topo, e) {
  const p = i => topo.pts[i], dir = p(e.v).clone().sub(p(e.u)).normalize();
  const walk = (v, from, go) => {
    const out = [v];
    for (let last = from; out.length < 20000;) {
      const next = go(out.at(-1), last);
      if (!next) break;
      const w = next.u === out.at(-1) ? next.v : next.u;
      if (w === out[0]) return { out, closed: true };
      out.push(w);
      last = next;
    }
    return { out, closed: false };
  };
  const loop = walk(e.v, e, (v, last) => { const s = topo.sharp.get(v); return s.length === 2 ? s.find(x => x !== last) : null; });
  // El recorrido vuelve a `u` y de ahí a `v`: están todos los puntos del bucle.
  if (loop.closed && loop.out.length >= 8) {
    const c = loop.out.reduce((s, i) => s.add(p(i)), new V()).divideScalar(loop.out.length);
    const d = loop.out.map(i => p(i).distanceTo(c)), r = d.reduce((a, b) => a + b) / d.length;
    const n = p(loop.out[0]).clone().sub(c).cross(p(loop.out[Math.floor(loop.out.length / 4)]).clone().sub(c)).normalize();
    if (d.every(x => Math.abs(x - r) < r * 0.01) && loop.out.every(i => Math.abs(p(i).clone().sub(c).dot(n)) < r * 0.01)) return { type: 'circle', points: loop.out.map(p), center: c, normal: n };
  }
  const straight = (v, last) => topo.sharp.get(v).find(x => x !== last && Math.abs(p(x.v).clone().sub(p(x.u)).normalize().dot(dir)) > 0.99999);
  return { type: 'edge', a: p(walk(e.u, e, straight).out.at(-1)), b: p(walk(e.v, e, straight).out.at(-1)) };
}

/** Elemento más cercano a donde se ha hecho clic. `screen` proyecta un punto del mundo a píxeles. */
export function pick(hit, mouse, screen) {
  const g = hit.object.geometry, m = hit.object.matrixWorld, world = v => v.clone().applyMatrix4(m);
  const topo = topology(g), tris = region(topo, hit.faceIndex);
  let vertex = [10], edge = [8];
  for (const t of tris) for (let k = 0; k < 3; k++) {
    const e = edgeOf(topo, t, k);
    if (!e.sharp) continue;
    const [a, b] = [screen(world(topo.pts[e.u])), screen(world(topo.pts[e.v]))];
    for (const [s, v] of [[a, e.u], [b, e.v]]) {
      const d = s.distanceTo(mouse), around = topo.sharp.get(v);
      // Los puntos intermedios de una curva no son esquinas.
      const dirs = around.map(x => topo.pts[x.u === v ? x.v : x.u].clone().sub(topo.pts[v]).normalize());
      if (d < vertex[0] && !(dirs.length === 2 && dirs[0].dot(dirs[1]) < -0.9)) vertex = [d, v];
    }
    const l = b.clone().sub(a), t01 = THREE.MathUtils.clamp(mouse.clone().sub(a).dot(l) / Math.max(l.lengthSq(), 1e-9), 0, 1);
    const d = a.addScaledVector(l, t01).distanceTo(mouse);
    if (d < edge[0]) edge = [d, e];
  }
  if (vertex.length > 1) return { type: 'vertex', p: world(topo.pts[vertex[1]]) };
  if (edge.length > 1) {
    const f = follow(topo, edge[1]);
    if (f.type === 'edge') return { type: 'edge', a: world(f.a), b: world(f.b) };
    const points = f.points.map(world), center = world(f.center);
    return { type: 'circle', points, center, r: points.reduce((s, p) => s + p.distanceTo(center), 0) / points.length };
  }
  let area = 0;
  const shape = [];
  for (const t of tris) {
    const [a, b, c] = [0, 1, 2].map(k => world(topo.pts[topo.of[t * 3 + k]]));
    area += b.clone().sub(a).cross(c.clone().sub(a)).length() / 2;
    shape.push(a, b, c);
  }
  const normal = shape[1].clone().sub(shape[0]).cross(shape[2].clone().sub(shape[0])).normalize();
  return { type: 'face', p: hit.point.clone(), normal, area, shape };
}

const f2 = n => n.toLocaleString('es', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
const deg = c => THREE.MathUtils.radToDeg(Math.acos(Math.min(1, Math.abs(c))));

export function describe(f) {
  if (f.type === 'vertex') return ['Vértice', ''];
  if (f.type === 'edge') return ['Arista', `${f2(f.a.distanceTo(f.b))} mm`];
  if (f.type === 'circle') return ['Círculo', `Ø ${f2(f.r * 2)} mm`];
  return ['Cara', `${f2(f.area)} mm²`];
}

/** Medidas entre dos elementos y la línea que las representa. */
export function between(a, b) {
  const point = f => f.type === 'vertex' ? f.p : f.type === 'circle' ? f.center : null;
  const rank = f => point(f) ? 0 : f.type === 'edge' ? 1 : 2;
  if (rank(a) > rank(b)) [a, b] = [b, a];
  const out = [], pa = point(a), pb = point(b);
  const dist = (p, q, label = 'Distancia') => { out.push([label, `${f2(p.distanceTo(q))} mm`]); return [p, q]; };
  const dir = f => f.b.clone().sub(f.a).normalize();
  const onLine = (p, f) => f.a.clone().addScaledVector(dir(f), p.clone().sub(f.a).dot(dir(f)));
  const onPlane = (p, f) => p.clone().addScaledVector(f.normal, f.p.clone().sub(p).dot(f.normal));
  let line;
  if (pa && pb) {
    line = dist(pa, pb, a.type === 'circle' && b.type === 'circle' ? 'Entre centros' : 'Distancia');
    const d = pb.clone().sub(pa);
    'XYZ'.split('').forEach((k, i) => out.push([`En ${k}`, `${f2(Math.abs(d.getComponent(i)))} mm`]));
  } else if (pa) line = dist(pa, b.type === 'edge' ? onLine(pa, b) : onPlane(pa, b));
  else if (a.type === 'edge' && b.type === 'edge') {
    const [u, v] = [dir(a), dir(b)], n = u.clone().cross(v);
    out.push(['Ángulo', `${f2(deg(u.dot(v)))}°`]);
    const mid = a.a.clone().add(a.b).divideScalar(2);
    if (n.length() < 1e-3) line = dist(mid, onLine(mid, b));
    else {
      const w = b.a.clone().sub(a.a), k = n.lengthSq();
      const p = a.a.clone().addScaledVector(u, w.clone().cross(v).dot(n) / k), q = b.a.clone().addScaledVector(v, w.clone().cross(u).dot(n) / k);
      if (p.distanceTo(q) > 1e-3) line = dist(p, q);
    }
  } else if (a.type === 'edge') {
    const s = dir(a).dot(b.normal), mid = a.a.clone().add(a.b).divideScalar(2);
    out.push(['Ángulo', `${f2(90 - deg(s))}°`]);
    if (Math.abs(s) < 1e-3) line = dist(mid, onPlane(mid, b));
  } else {
    const c = a.normal.dot(b.normal);
    out.push(['Ángulo', `${f2(deg(c))}°`]);
    if (Math.abs(c) > 0.99999) line = dist(a.p, onPlane(a.p, b));
  }
  return { rows: out, line };
}

/** Lo que se dibuja sobre la pieza para marcar un elemento. */
export function marker(f, color) {
  const mat = o => new THREE.LineBasicMaterial({ color, depthTest: false, transparent: true, ...o });
  const lines = pts => new THREE.LineLoop(new THREE.BufferGeometry().setFromPoints(pts), mat());
  const dot = p => new THREE.Points(new THREE.BufferGeometry().setFromPoints([p]), new THREE.PointsMaterial({ color, size: 11, sizeAttenuation: false, depthTest: false, transparent: true }));
  const all = f.type === 'vertex' ? [dot(f.p)] : f.type === 'edge' ? [lines([f.a, f.b]), dot(f.a), dot(f.b)] : f.type === 'circle' ? [lines(f.points), dot(f.center)]
    : [new THREE.Mesh(new THREE.BufferGeometry().setFromPoints(f.shape), new THREE.MeshBasicMaterial({ color, transparent: true, opacity: 0.45, depthTest: false, side: THREE.DoubleSide }))];
  all.forEach(o => o.renderOrder = 9);
  return all;
}
