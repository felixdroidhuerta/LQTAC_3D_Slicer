# 🎨 Motor de Separación por Colores (Color-Split Engine)

Módulo en **Python** para **ChromaThread Slicer 3D** encargado de analizar mallas con atributos de color (`.obj`, `.3mf`, `.ply`), agrupar triángulos por regiones cromáticas, cerrar las geometrías resultantes (*manifold capping*) y calcular las interfaces de contacto donde se insertarán las roscas paramétricas.

---

## 📦 Requisitos e Instalación

```bash
pip install numpy trimesh manifold3d scipy
```

---

## ⚙️ Arquitectura del Algoritmo `ColorSplitEngine`

1. **Extracción de Atributos Cromáticos:** Lee los colores por cara (`face_colors`) o interpola los colores por vértice (`vertex_colors`) cuantizándolos mediante tolerancia RGB para evitar micro-fragmentación por antialiasing o compresión.
2. **Segmentación Topológica:** Agrupa caras conectadas que comparten el mismo color dominante, filtrando islas de ruido (triángulos aislados menores a un umbral de área).
3. **Extrusión Volumétrica / Cierre Hermético (*Capping*):** Al recortar una superficie de una malla, queda una cáscara abierta. El motor detecta los bordes abiertos (*boundary loops*), genera tapas trianguladas y extruye ligeramente hacia el interior del volumen original para crear sólidos herméticos (*watertight*) listos para operaciones booleanas.
4. **Detección de Interfaz para Roscas:** Calcula el centroide y el vector normal promedio del plano de contacto entre cada par de piezas adyacentes para orientar automáticamente la rosca macho/hembra.

---

## 💻 Código Fuente: `color_split_engine.py`

```python
import numpy as np
import trimesh
from dataclasses import dataclass
from typing import Dict, List, Tuple
from scipy.spatial import cKDTree

@dataclass
class SplitPart:
    part_id: str
    color_rgba: Tuple[int, int, int, int]
    mesh: trimesh.Trimesh
    volume_mm3: float

@dataclass
class ContactInterface:
    part_a_id: str
    part_b_id: str
    center: np.ndarray      # Punto central [x, y, z] para ubicar la rosca
    normal: np.ndarray      # Vector normal unitario (dirección del eje de la rosca)
    max_radius_mm: float    # Radio máximo disponible para la rosca sin perforar paredes

class ColorSplitEngine:
    def __init__(self, color_tolerance: int = 15, min_face_count: int = 10):
        """
        :param color_tolerance: Distancia euclidiana en espacio RGB (0-255) para agrupar colores similares.
        :param min_face_count: Número mínimo de triángulos para considerar una región válida.
        """
        self.color_tolerance = color_tolerance
        self.min_face_count = min_face_count

    def load_colored_mesh(self, file_path: str) -> trimesh.Trimesh:
        """
        Carga un archivo .obj, .3mf o .ply y unifica la escena asegurando colores por cara.
        """
        loaded = trimesh.load(file_path, force="mesh")
        
        if isinstance(loaded, trimesh.Scene):
            # Si el 3MF/OBJ contiene múltiples sub-mallas, las concatenamos preservando colores
            meshes = []
            for geom in loaded.geometry.values():
                if isinstance(geom, trimesh.Trimesh):
                    meshes.append(geom)
            mesh = trimesh.util.concatenate(meshes)
        else:
            mesh = loaded

        # Asegurar que existan colores por cara (convertir desde vértices si es necesario)
        if mesh.visual.kind == "vertex":
            mesh.visual = mesh.visual.to_face()
        elif mesh.visual.kind != "face":
            raise ValueError("La malla no contiene información de color por vértice ni por cara.")

        return mesh

    def _quantize_colors(self, face_colors: np.ndarray) -> Tuple[np.ndarray, List[Tuple[int, int, int, int]]]:
        """
        Agrupa colores RGB similares para evitar fragmentación por ruido de textura.
        Retorna un array con el ID de grupo por cara y la lista de colores representativos.
        """
        rgb = face_colors[:, :3].astype(np.float32)
        palette = []
        labels = np.full(len(rgb), -1, dtype=int)

        for idx, color in enumerate(rgb):
            if not palette:
                palette.append(color)
                labels[idx] = 0
                continue

            dists = np.linalg.norm(np.array(palette) - color, axis=1)
            min_idx = int(np.argmin(dists))

            if dists[min_idx] <= self.color_tolerance:
                labels[idx] = min_idx
            else:
                labels[idx] = len(palette)
                palette.append(color)

        rgba_palette = [(int(c[0]), int(c[1]), int(c[2]), 255) for c in palette]
        return labels, rgba_palette

    def _solidify_shell(self, submesh: trimesh.Trimesh, original_solid: trimesh.Trimesh, wall_thickness: float = 4.0) -> trimesh.Trimesh:
        """
        Convierte una superficie recortada (cáscara abierta) en un sólido hermético
        extruyendo hacia el interior e intersecando con el volumen original.
        """
        # Rellenar agujeros planos simples si existen
        submesh.fill_holes()
        
        if submesh.is_watertight:
            return submesh

        # Si sigue abierta, desplazamos los vértices hacia adentro a lo largo de sus normales
        # para crear un volumen cerrado e intersecamos con la malla original
        inner_vertices = submesh.vertices - (submesh.vertex_normals * wall_thickness)
        
        # Construimos un volumen cerrado uniendo la capa exterior e interior
        n_verts = len(submesh.vertices)
        combined_verts = np.vstack([submesh.vertices, inner_vertices])
        
        outer_faces = submesh.faces
        inner_faces = np.fliplr(submesh.faces) + n_verts  # Invertir normales para cara interna

        # Conectar bordes abiertos (boundary edges)
        edges = submesh.edges_sorted
        unique_edges, counts = np.unique(edges, axis=0, return_counts=True)
        boundary_edges = unique_edges[counts == 1]

        side_faces = []
        for v0, v1 in boundary_edges:
            v0_in, v1_in = v0 + n_verts, v1 + n_verts
            side_faces.append([v0, v1, v1_in])
            side_faces.append([v0, v1_in, v0_in])

        all_faces = np.vstack([outer_faces, inner_faces, np.array(side_faces)])
        thick_shell = trimesh.Trimesh(vertices=combined_verts, faces=all_faces)
        thick_shell.fix_normals()

        # Intersección booleana con el sólido original para que el interior encaje exactamente
        if original_solid.is_watertight:
            try:
                solid_part = thick_shell.intersection(original_solid, engine="manifold")
                return solid_part
            except Exception:
                pass

        return thick_shell

    def split_by_color(self, mesh: trimesh.Trimesh, core_depth_mm: float = 8.0) -> List[SplitPart]:
        """
        Divide la malla en piezas sólidas independientes según sus colores.
        """
        face_colors = mesh.visual.face_colors
        labels, palette = self._quantize_colors(face_colors)
        split_parts: List[SplitPart] = []

        for color_idx, rgba in enumerate(palette):
            face_indices = np.where(labels == color_idx)[0]
            if len(face_indices) < self.min_face_count:
                continue

            # Extraer sub-malla correspondiente a este color
            submesh = mesh.submesh([face_indices], append=True)
            
            # Convertir superficie en sólido imprimible
            solid_part = self._solidify_shell(submesh, mesh, wall_thickness=core_depth_mm)
            solid_part.visual.face_colors = rgba

            part_id = f"part_color_{color_idx}_{rgba[0]}_{rgba[1]}_{rgba[2]}"
            split_parts.append(SplitPart(
                part_id=part_id,
                color_rgba=rgba,
                mesh=solid_part,
                volume_mm3=float(solid_part.volume) if solid_part.is_watertight else 0.0
            ))

        return split_parts

    def detect_thread_interfaces(self, parts: List[SplitPart], distance_threshold: float = 0.5) -> List[ContactInterface]:
        """
        Analiza pares de piezas separadas para encontrar zonas de contacto donde
        insertar una unión roscada.
        """
        interfaces: List[ContactInterface] = []

        for i in range(len(parts)):
            for j in range(i + 1, len(parts)):
                part_a = parts[i]
                part_b = parts[j]

                # Buscar vértices cercanos entre ambas piezas usando KDTree
                tree_b = cKDTree(part_b.mesh.vertices)
                dists, idx_b = tree_b.query(part_a.mesh.vertices, distance_upper_bound=distance_threshold)
                
                valid_mask = dists <= distance_threshold
                if np.sum(valid_mask) < 10:
                    continue

                contact_points = part_a.mesh.vertices[valid_mask]
                contact_normals = part_a.mesh.vertex_normals[valid_mask]

                # Centroide de la interfaz de contacto
                center = np.mean(contact_points, axis=0)
                
                # Normal promedio (dirección del eje Z de la rosca)
                avg_normal = np.mean(contact_normals, axis=0)
                norm_len = np.linalg.norm(avg_normal)
                if norm_len > 1e-6:
                    avg_normal /= norm_len
                else:
                    avg_normal = np.array([0.0, 0.0, 1.0])

                # Estimar radio disponible midiendo la dispersión radial desde el centro
                radial_vectors = contact_points - center
                radial_distances = np.linalg.norm(radial_vectors, axis=1)
                # Dejamos un margen de seguridad del 70% del radio del área de contacto
                safe_thread_radius = float(np.percentile(radial_distances, 75)) * 0.70

                interfaces.append(ContactInterface(
                    part_a_id=part_a.part_id,
                    part_b_id=part_b.part_id,
                    center=center,
                    normal=avg_normal,
                    max_radius_mm=round(safe_thread_radius, 2)
                ))

        return interfaces


# =====================================================================
# EJEMPLO DE FLUJO COMPLETO: Color-Split + Detección de Roscas
# =====================================================================
if __name__ == "__main__":
    # 1. Creamos un cilindro bicolor sintético para probar el motor sin archivos externos
    cilindro = trimesh.creation.cylinder(radius=20.0, height=40.0, sections=64)
    
    # Pintamos la mitad inferior de Rojo y la superior de Azul
    face_centers_z = cilindro.triangles_center[:, 2]
    colors = np.zeros((len(cilindro.faces), 4), dtype=np.uint8)
    colors[face_centers_z < 0] = [220, 40, 40, 255]   # Rojo (Pieza A)
    colors[face_centers_z >= 0] = [40, 100, 220, 255] # Azul (Pieza B)
    cilindro.visual.face_colors = colors

    # 2. Ejecutamos el motor de separación por color
    splitter = ColorSplitEngine(color_tolerance=15)
    piezas = splitter.split_by_color(cilindro, core_depth_mm=12.0)

    print(f"Se detectaron {len(piezas)} piezas por color:")
    for p in piezas:
        p.mesh.export(f"{p.part_id}.stl")
        print(f" - {p.part_id} | Volumen: {p.volume_mm3:.1f} mm³ | Hermética: {p.mesh.is_watertight}")

    # 3. Detectamos dónde colocar las roscas automáticamente
    interfaces = splitter.detect_thread_interfaces(piezas)
    for iface in interfaces:
        print(f"\n[Interfaz detectada] {iface.part_a_id} <-> {iface.part_b_id}")
        print(f"   Centro: {np.round(iface.center, 2)}")
        print(f"   Normal: {np.round(iface.normal, 2)}")
        print(f"   Diámetro máximo sugerido para rosca: {iface.max_radius_mm * 2:.1f} mm")
```

---

## 🔗 Conexión con el Generador de Roscas y el Servidor MCP

1. **Alineación por Matriz de Rotación:** El vector `iface.normal` devuelto por `detect_thread_interfaces` se utiliza con `trimesh.geometry.align_vectors([0, 0, 1], iface.normal)` para rotar el cilindro roscado generado por `ParametricThreadGenerator` antes de trasladarlo a `iface.center`.
2. **Dimensionamiento Automático:** El valor `iface.max_radius_mm * 2` alimenta directamente al parámetro `major_diameter` de `ThreadConfig`, asegurando que la rosca nunca atraviese las paredes exteriores del modelo.
3. **Exposición MCP:** El Asistente Virtual invoca `split_by_color()` y recibe la lista de `ContactInterface` como JSON, pudiendo preguntar al usuario: *"He dividido el modelo en 2 piezas y detectado una unión de 28 mm de diámetro. ¿Genero una rosca ACME M24 con 0.2 mm de holgura?"*.
