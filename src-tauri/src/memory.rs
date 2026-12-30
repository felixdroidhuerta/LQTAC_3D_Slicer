//! Lo que Slicy aprende y los procesos guardados. Todo queda en este equipo.

use crate::{load, store, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use tauri::AppHandle;

const MEMORY: &str = "memoria.json";
const PROCESSES: &str = "procesos.json";
const WORDS: &str = include_str!("../../ui/vocabulario.md");
const VOCABULARY: &str = "VOCABULARIO.md";
const OWN_WORDS: &str = "# Mi vocabulario para Slicy

Escribe aquí tu forma de decir las cosas. Una línea por idea, empezando con un guion:
a la izquierda lo que Slicy entiende y a la derecha cómo lo dices tú, separado por comas.

Estas dos líneas son de muestra. Quítales la barra del principio para que cuenten:

/ - escala = apequeñura, hazlo mini
/ - infillDensity = tripas, chicha

## Expresiones

## Ajustes

## Opciones

## Herramientas

## Ejemplos
";
/// Un proceso corto deja demasiado a la imaginación de quien lo ejecuta.
pub const MIN_PROMPT: usize = 1000;
const MAX_PROMPT: usize = 30_000;

const BUILT_IN: &str = include_str!("../../ui/procesos.json");

/// Memoria: notas escritas y costumbres contadas. La interfaz decide su contenido.
#[tauri::command]
pub fn memory_load(handle: AppHandle) -> Value {
    load(&handle, MEMORY).unwrap_or_else(|| serde_json::json!({}))
}

/// El vocabulario de serie y, detrás, el que ha escrito la persona.
#[tauri::command]
pub fn vocabulary_load(handle: AppHandle) -> [String; 2] {
    let own = crate::config_path(&handle, VOCABULARY).ok().filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() < 1 << 20)).and_then(|p| std::fs::read(p).ok()).map_or_else(String::new, |b| String::from_utf8_lossy(&b).into_owned());
    [WORDS.into(), own]
}

/// Abre el vocabulario de la persona en su editor de texto; la primera vez lo crea con las secciones vacías.
#[tauri::command(async)]
pub fn vocabulary_open(handle: AppHandle) -> Result<()> {
    let path = crate::config_path(&handle, VOCABULARY)?;
    if !path.exists() {
        std::fs::write(&path, format!("\u{feff}{OWN_WORDS}")).map_err(|e| e.to_string())?;
    }
    let editor = if cfg!(windows) { "notepad.exe" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    std::process::Command::new(editor).arg(&path).spawn().map(|_| ()).map_err(|e| format!("No se puede abrir {}: {e}", path.display()))
}

#[tauri::command(async)]
pub fn memory_save(handle: AppHandle, memory: Value) -> Result<()> {
    if memory.to_string().len() > 4 << 20 {
        return Err("La memoria es demasiado grande: borra lo que ya no sirva.".into());
    }
    store(&handle, MEMORY, &memory)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Process {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Instrucciones completas para quien lo ejecute.
    pub prompt: String,
    /// Órdenes exactas, si se grabaron: se repiten sin necesidad de modelo.
    pub steps: Vec<Step>,
    pub runs: u32,
    /// Viene con el programa.
    #[serde(skip_deserializing)]
    pub built_in: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Step {
    pub tool: String,
    pub args: Value,
    /// Qué hace, para enseñarlo.
    #[serde(default)]
    pub text: String,
}

impl Process {
    fn validate(&self) -> Result<()> {
        let name = self.name.trim().chars().count();
        if !(3..=80).contains(&name) {
            return Err("El nombre del proceso debe tener entre 3 y 80 letras.".into());
        }
        let n = self.prompt.trim().chars().count();
        if n < MIN_PROMPT {
            return Err(format!("Las instrucciones tienen {n} caracteres y hacen falta al menos {MIN_PROMPT}: explica el objetivo, los pasos, los valores, las comprobaciones y qué hacer si algo falla."));
        }
        if n > MAX_PROMPT || self.steps.len() > 200 || self.description.chars().count() > 400 {
            return Err(format!("El proceso es demasiado largo: como mucho {MAX_PROMPT} caracteres, 200 órdenes y 400 letras de descripción."));
        }
        if let Some(s) = self.steps.iter().find(|s| !s.tool.starts_with("slicer_") || !s.args.is_object()) {
            return Err(format!("La orden «{}» del proceso no es válida.", s.tool));
        }
        Ok(())
    }
}

/// Nombre corto para usar como orden: sin acentos ni espacios.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        let c = match c { 'á' | 'à' | 'ä' => 'a', 'é' | 'è' | 'ë' => 'e', 'í' | 'ï' => 'i', 'ó' | 'ò' | 'ö' => 'o', 'ú' | 'ü' => 'u', 'ñ' => 'n', 'ç' => 'c', c => c };
        if c.is_ascii_alphanumeric() { out.push(c) } else if !out.is_empty() && !out.ends_with('-') { out.push('-') }
    }
    let s: String = out.trim_end_matches('-').chars().take(48).collect();
    if s.is_empty() { "proceso".into() } else { s }
}

/// Los de serie y los propios; uno propio con el mismo identificador sustituye al de serie.
fn together(own: Vec<Process>) -> Vec<Process> {
    let mut list: Vec<Process> = serde_json::from_str(BUILT_IN).unwrap_or_default();
    list.iter_mut().for_each(|p| p.built_in = true);
    list.retain(|p| !own.iter().any(|q| q.id == p.id));
    let mut out = own;
    out.append(&mut list);
    out
}

/// Para el servidor MCP, que no tiene ventana.
pub fn read_processes(dir: &Path) -> Vec<Process> {
    let own = std::fs::read(dir.join(PROCESSES)).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
    together(own)
}

#[tauri::command]
pub fn processes_load(handle: AppHandle) -> Vec<Process> {
    together(load(&handle, PROCESSES).unwrap_or_default())
}

/// Añade un proceso o sustituye el que tenga su identificador.
#[tauri::command(async)]
pub fn process_save(handle: AppHandle, process: Process) -> Result<Vec<Process>> {
    let own = put(load(&handle, PROCESSES).unwrap_or_default(), process)?;
    store(&handle, PROCESSES, &own)?;
    Ok(together(own))
}

fn put(mut own: Vec<Process>, mut p: Process) -> Result<Vec<Process>> {
    p.name = p.name.trim().into();
    p.prompt = p.prompt.trim().into();
    p.validate()?;
    if p.id.is_empty() {
        let (base, taken) = (slug(&p.name), together(own.clone()));
        p.id = (1..).map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") }).find(|id| !taken.iter().any(|q| q.id == *id)).unwrap_or(base);
    }
    match own.iter_mut().find(|q| q.id == p.id) {
        Some(q) => *q = p,
        None => own.push(p),
    }
    Ok(own)
}

#[tauri::command(async)]
pub fn process_delete(handle: AppHandle, id: String) -> Result<Vec<Process>> {
    let mut own: Vec<Process> = load(&handle, PROCESSES).unwrap_or_default();
    let n = own.len();
    own.retain(|p| p.id != id);
    if own.len() == n {
        return Err("Los procesos de serie no se pueden borrar.".into());
    }
    store(&handle, PROCESSES, &own)?;
    Ok(together(own))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procesos() {
        let all = together(vec![]);
        assert!(all.len() >= 5);
        for p in &all {
            p.validate().unwrap_or_else(|e| panic!("{}: {e}", p.name));
            assert!(p.built_in && slug(&p.id) == p.id && !p.description.is_empty());
        }
        let mut p = Process { name: " Caja de pilas AA, año 2 ".into(), prompt: "ñ".repeat(999), ..Default::default() };
        assert!(put(vec![], p.clone()).unwrap_err().contains("999"));
        // Los espacios de relleno no cuentan.
        p.prompt += "        ";
        assert!(put(vec![], p.clone()).is_err());
        p.prompt = "ñ".repeat(1000);
        let own = put(vec![], p.clone()).unwrap();
        assert_eq!(own[0].id, "caja-de-pilas-aa-ano-2");
        let own = put(own, p.clone()).unwrap();
        assert_eq!(own[1].id, "caja-de-pilas-aa-ano-2-2");
        p.id = own[1].id.clone();
        p.name = "Otro".into();
        let own = put(own, p.clone()).unwrap();
        assert!(own.len() == 2 && own[1].name == "Otro");
        // Cambiar uno de serie crea una versión propia que lo tapa.
        p.id = all[0].id.clone();
        let own = put(own, p.clone()).unwrap();
        assert!(together(own.clone()).len() == all.len() + 2 && own[2].id == all[0].id);
        p.steps = vec![Step { tool: "borrar".into(), args: Value::Null, text: String::new() }];
        assert!(put(own, p).is_err());
    }
}
