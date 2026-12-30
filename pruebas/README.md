# Pruebas de interfaz

Manejan la aplicación compilada de verdad, con datos propios en la carpeta temporal. Hacen falta Python 3 y el ejecutable de `target/release`.

```powershell
pruebas\ui\correr.ps1 principiante.py
pruebas\ui\correr.ps1 paneles.py
pruebas\ui\correr.ps1 slicy.py
```

| Prueba | Qué comprueba |
| --- | --- |
| `principiante.py` | 73 frases de alguien que no conoce el programa, sin modelo de lenguaje, y un recorrido completo con los botones: abrir una pieza rota, entender qué le pasa, arreglarla, prepararla y pintarla |
| `slicy.py` | Slicy con un modelo de mentira que se equivoca: nombres de objeto mal escritos, casillas a cero, llamadas sueltas en el texto y órdenes que fallan sin parar |
| `vocabulario.py` | El botón «Abrir mi vocabulario» crea y abre el archivo, y lo que se escribe cuenta al volver |
| `manual.py` | No es una prueba: escribe `docs/MANUAL_SLICY.md` a partir de la propia aplicación |
| `impresora.py` | Con una impresora real encendida: buscarla, añadirla y leer su estado, sin enviarle nada |
| `paneles.py` | Buscar líneas en relieve, repetir la búsqueda con otra sensibilidad y convertir lo pintado en piezas |

`python pruebas/instalador/probar.py` recorre el instalador entero: instalar, cancelar, actualizar y desinstalar. Usa una carpeta de usuario de mentira y no empieza si 3D Slicer ya está instalado.

Con `-Fresco` se usa la carpeta `ui/` del disco sin recompilar. Las pruebas del núcleo se pasan con `cargo test -p slicer-core`.
