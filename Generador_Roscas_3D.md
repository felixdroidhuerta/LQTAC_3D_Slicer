# 🔩 Generador Paramétrico de Roscas 3D (ChromaThread Core)

Implementación base en **Python** utilizando `numpy`, `trimesh` y `manifold3d` para generar uniones roscadas herméticas (*watertight*) con tolerancias específicas para impresión 3D FDM/SLA.

---

## 📦 Requisitos e Instalación

```bash
pip install numpy trimesh manifold3d
```

---

## 💻 Código Fuente: `thread_generator.py`

```python
import numpy as np
import trimesh
from dataclasses import dataclass

@dataclass
class ThreadConfig:
    major_diameter: float = 20.0   # Diámetro nominal en mm (ej. M20)
    pitch: float = 2.5             # Paso de rosca en mm
    length: float = 15.0           # Longitud total de la rosca en mm
    clearance: float = 0.20        # Holgura radial para FDM en mm (0.15 - 0.30)
    profile: str = "ACME"          # "ISO" (60°) o "ACME" (29° - óptimo para FDM)
    segments_per_turn: int = 64    # Resolución radial de la hélice
    lead_in_chamfer: float = 1.5   # Chaflán de entrada (mm) contra pata de elefante

class ParametricThreadGenerator:
    def __init__(self, config: ThreadConfig):
        self.cfg = config

    def _get_profile_radii(self, z_local: float, is_male: bool) -> float:
        """
        Calcula el radio de la hélice en función de la fase axial (z_local)
        aplicando truncamiento de cresta y holgura radial.
        """
        # Fase normalizada dentro de un paso [0.0, 1.0)
        phase = (z_local % self.cfg.pitch) / self.cfg.pitch
        
        # Altura teórica del diente según el perfil
        angle_deg = 60.0 if self.cfg.profile == "ISO" else 29.0
        half_angle_rad = np.radians(angle_deg / 2.0)
        h_tooth = (self.cfg.pitch / 2.0) / np.tan(half_angle_rad)

        # Perfil trapezoidal truncado (evita puntas afiladas imposibles de imprimir)
        # 0.0 - 0.15: Valle | 0.15 - 0.40: Flanco subida | 0.40 - 0.60: Cresta | 0.60 - 0.85: Flanco bajada
        if phase < 0.15 or phase >= 0.85:
            norm_height = 0.0
        elif 0.15 <= phase < 0.40:
            norm_height = (phase - 0.15) / 0.25
        elif 0.40 <= phase < 0.60:
            norm_height = 1.0
        else:
            norm_height = 1.0 - ((phase - 0.60) / 0.25)

        # Cálculo de radio base y aplicación de holgura radial
        r_nominal = self.cfg.major_diameter / 2.0
        
        if is_male:
            # El tornillo (macho) reduce su radio según la holgura
            r_outer = r_nominal - self.cfg.clearance
            r_inner = r_outer - (h_tooth * 0.75)
        else:
            # La tuerca (hembra) mantiene el diámetro nominal para que el macho entre suave
            r_outer = r_nominal
            r_inner = r_outer - (h_tooth * 0.75)

        return r_inner + norm_height * (r_outer - r_inner)

    def generate_thread_mesh(self, is_male: bool = True) -> trimesh.Trimesh:
        """
        Genera una malla sólida y hermética (watertight) de la rosca con chaflanes de entrada.
        """
        turns = self.cfg.length / self.cfg.pitch
        total_steps = int(turns * self.cfg.segments_per_turn)
        z_layers = np.linspace(0, self.cfg.length, total_steps)
        angles = np.linspace(0, 2 * np.pi * turns, total_steps)

        vertices = []
        faces = []
        
        # Número de subdivisiones axiales por anillo para definir el perfil del diente
        profile_samples = 16
        ring_offsets = np.linspace(0, self.cfg.pitch, profile_samples, endpoint=False)

        # Construcción de la nube de vértices helicoidal
        for step_idx, (z_base, theta) in enumerate(zip(z_layers, angles)):
            for p_idx, dz in enumerate(ring_offsets):
                z = z_base + dz
                if z > self.cfg.length:
                    z = self.cfg.length

                r = self._get_profile_radii(z - (theta / (2 * np.pi)) * self.cfg.pitch, is_male)

                # Aplicar chaflán de entrada (Lead-in Chamfer) en ambos extremos
                dist_to_end = min(z, self.cfg.length - z)
                if dist_to_end < self.cfg.lead_in_chamfer:
                    chamfer_factor = dist_to_end / self.cfg.lead_in_chamfer
                    r_base = (self.cfg.major_diameter / 2.0) - (self.cfg.pitch * 0.6)
                    r = r_base + chamfer_factor * (r - r_base)

                x = r * np.cos(theta)
                y = r * np.sin(theta)
                vertices.append([x, y, z])

        vertices = np.array(vertices)
        
        # Triangulación de la superficie lateral
        for i in range(total_steps - 1):
            for j in range(profile_samples):
                next_j = (j + 1) % profile_samples
                
                v0 = i * profile_samples + j
                v1 = i * profile_samples + next_j
                v2 = (i + 1) * profile_samples + j
                v3 = (i + 1) * profile_samples + next_j

                faces.append([v0, v2, v1])
                faces.append([v1, v2, v3])

        # Cerrar tapas inferior y superior para garantizar malla manifold
        center_bottom = len(vertices)
        vertices = np.vstack([vertices, [0.0, 0.0, 0.0]])
        for j in range(profile_samples):
            next_j = (j + 1) % profile_samples
            faces.append([center_bottom, next_j, j])

        center_top = len(vertices)
        last_ring_start = (total_steps - 1) * profile_samples
        vertices = np.vstack([vertices, [0.0, 0.0, self.cfg.length]])
        for j in range(profile_samples):
            next_j = (j + 1) % profile_samples
            faces.append([center_top, last_ring_start + j, last_ring_start + next_j])

        mesh = trimesh.Trimesh(vertices=vertices, faces=faces)
        mesh.fix_normals()
        return mesh

    def apply_joint_to_parts(self, part_a: trimesh.Trimesh, part_b: trimesh.Trimesh, joint_center: np.ndarray):
        """
        Une la rosca macho a la Pieza A y sustrae la rosca hembra de la Pieza B
        utilizando el motor booleano Manifold.
        """
        male_thread = self.generate_thread_mesh(is_male=True)
        female_cutter = self.generate_thread_mesh(is_male=False)

        # Posicionar ambas roscas en el centro de la interfaz de corte
        male_thread.apply_translation(joint_center)
        female_cutter.apply_translation(joint_center)

        # Operaciones booleanas exactas (requiere manifold3d instalado)
        part_a_threaded = part_a.union(male_thread, engine="manifold")
        part_b_threaded = part_b.difference(female_cutter, engine="manifold")

        return part_a_threaded, part_b_threaded


# =====================================================================
# EJEMPLO DE USO: Dividir un cilindro en dos piezas unidas por rosca
# =====================================================================
if __name__ == "__main__":
    # 1. Creamos dos piezas de ejemplo (simulando el resultado del Color-Split)
    pieza_inferior = trimesh.creation.cylinder(radius=16.0, height=20.0, sections=64)
    pieza_inferior.apply_translation([0, 0, 10.0])  # Z de 0 a 20 mm

    pieza_superior = trimesh.creation.cylinder(radius=16.0, height=20.0, sections=64)
    pieza_superior.apply_translation([0, 0, 30.0])  # Z de 20 a 40 mm

    # 2. Configuramos una rosca ACME M20 con 0.20 mm de holgura para impresión FDM
    config = ThreadConfig(
        major_diameter=20.0,
        pitch=2.5,
        length=12.0,
        clearance=0.20,
        profile="ACME"
    )

    generator = ParametricThreadGenerator(config)

    # 3. Aplicamos la unión en el plano de contacto (Z = 20.0 mm)
    # La rosca sobresale de la pieza inferior y se incrusta en la superior
    pieza_inf_final, pieza_sup_final = generator.apply_joint_to_parts(
        part_a=pieza_inferior,
        part_b=pieza_superior,
        joint_center=np.array([0.0, 0.0, 20.0])
    )

    # 4. Exportar resultados listos para laminar
    pieza_inf_final.export("pieza_inferior_macho.stl")
    pieza_sup_final.export("pieza_superior_hembra.stl")
    print("Piezas generadas con éxito: 'pieza_inferior_macho.stl' y 'pieza_superior_hembra.stl'")
```

---

## 🛠️ Claves Técnicas de la Implementación

1. **Motor Booleano `manifold`:** Al pasar `engine="manifold"` en `trimesh`, se evita el clásico problema de triángulos degenerados o mallas abiertas (*non-manifold*) que suelen romper los laminadores tradicionales.
2. **Desacoplamiento Macho/Hembra:** En lugar de escalar toda la pieza hembra (lo que deformaría el paso de rosca *pitch* y haría que los hilos no encajaran tras varias vueltas), el algoritmo **solo desplaza el radio** (`r_nominal - self.cfg.clearance`), manteniendo el paso axial idéntico en ambas piezas.
3. **Chaflán de entrada dinámico:** Al interpolar el radio hacia el núcleo en los primeros `1.5 mm` (`lead_in_chamfer`), la primera capa de la pieza impresa en cama caliente no obstruye el inicio de la rosca.
