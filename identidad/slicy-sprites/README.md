# Slicy — sprites para el asistente

Carpeta de poses y animaciones de interfaz de **Slicy**, asistente de **3D Slicer by LQTAC**.

## Contenido

- `referencia-aprobada.png`: hoja de modelo proporcionada y aprobada por el usuario. Es la fuente de identidad: ojos grandes turquesa y hocico corto.
- `poses/*.png`: ocho poses completas RGBA sobre fondo transparente.
- `keyframes-originales/*.png`: hojas 2 × 2 con cuatro dibujos de gestos diferentes por estado.
- `keyframes/<estado>/000.png` a `003.png`: dibujos separados y alineados, 512 × 512 píxeles.
- `frames/<estado>/000.png` a `023.png`: 24 fotogramas por estado, con transición entre dibujos articulados.
- `animations/<estado>.png` y `.webp`: APNG y WebP animados, 50 ms por fotograma (20 fps).
- `sheets/<estado>.png`: atlas horizontal de los 24 fotogramas.
- `build_frames.py`: separa los dibujos y reconstruye las secuencias con interpolación visual.
- `slicy.css`: estilos y animación CSS alternativa; incluye `prefers-reduced-motion`.
- `slicy.js`: API pequeña para crear el personaje y cambiar de estado.
- `manifest.json`: relación entre estados, uso y archivos.
- `vista-previa.html`: selector interactivo para inspeccionar todas las poses y animaciones.

## Estados

| Estado | Uso | Movimiento |
| --- | --- | --- |
| `reposo` | Disponible | Flotación suave |
| `saludo` | Bienvenida | Balanceo breve |
| `pensando` | Analizando una petición | Inclinación reflexiva |
| `explicando` | Guía o propuesta | Gesto lateral |
| `procesando` | Operación en curso | Pulso de luz |
| `exito` | Final correcto | Rebote breve |
| `aviso` | Atención requerida | Balanceo de aviso |
| `error` | Fallo | Descenso breve |

## Uso web

```html
<link rel="stylesheet" href="slicy.css">
<script type="module">
  import { createSlicy, setSlicyState } from './slicy.js';
  const slicy = createSlicy({ state: 'reposo', size: 260 });
  document.querySelector('#asistente').append(slicy);
  setSlicyState(slicy, 'procesando');
</script>
```

Cada estado parte de **cuatro dibujos diferentes**: cambian brazos, manos, ojos, boca o cola según la acción. Los 24 fotogramas a 20 fps incluyen esos cuatro extremos y disoluciones intermedias. Las transiciones no son un rig anatómico y pueden mostrar doble contorno durante algunos fotogramas. `saludo`, `exito` y `error` terminan en la cuarta pose; los otros estados vuelven a la primera. Para wxWidgets se pueden cargar los PNG numerados o el atlas.

## Prompts y generación

Herramienta utilizada: `image_gen` integrada. Primero se aisló la figura principal de la hoja aprobada; cada pose posterior se generó por edición del sprite maestro, conservando explícitamente ojos turquesa grandes, hocico corto, armadura, emblema y cola. Estados pedidos: reposo, saludo, pensando, explicando, procesando, éxito, aviso y error. La animación CSS y el manifiesto se escribieron como recursos del proyecto.

## Animaciones de la aplicación

`build_actions.py` genera las que usa 3D Slicer, en `ui/assets/slicy/`: los ocho estados, `durmiendo` y 22 acciones. Parte de `keyframes-originales/` y respeta su transparencia; `build_frames.py` la descartaba en `pensando`, `procesando` y `error`, y por eso esos fotogramas tienen restos de fondo.
