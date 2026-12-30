//! Conexión MCP con Claude Code (~/.claude.json), Claude Desktop
//! (%APPDATA%\Claude\claude_desktop_config.json) y Codex (~/.codex/config.toml).
//! La pide el instalador: `--mcp-register=claude,codex` y `--mcp-unregister=…`.

use crate::Result;
use serde_json::{json, Value};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

const NAME: &str = "lqtac-3d-slicer";

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map_or_else(|| ".".into(), PathBuf::from)
}

fn file(target: &str) -> Result<PathBuf> {
    Ok(match target {
        "claude" => home().join(".claude.json"),
        "claude-desktop" => std::env::var_os("APPDATA").map_or_else(|| home().join(".config"), PathBuf::from).join("Claude").join("claude_desktop_config.json"),
        "codex" => std::env::var_os("CODEX_HOME").map_or_else(|| home().join(".codex"), PathBuf::from).join("config.toml"),
        _ => return Err("Cliente MCP no válido.".into()),
    })
}

/// Vacío si no existe. Si existe y no se puede leer, no se sigue: se perdería lo que tuviera.
fn read(file: &Path) -> Result<String> {
    match fs::read_to_string(file) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        r => r.map_err(|e| format!("No se puede leer {}: {e}", file.display())),
    }
}

/// Guarda una copia de lo anterior y sustituye el archivo de una vez.
fn write(file: &Path, text: &str) -> Result<()> {
    let near = |end: &str| PathBuf::from(format!("{}.{end}", file.display()));
    let work = || {
        if let Some(d) = file.parent() {
            fs::create_dir_all(d)?;
        }
        if file.exists() {
            fs::copy(file, near("bak-3dslicer"))?;
        }
        fs::write(near("tmp-3dslicer"), text)?;
        fs::rename(near("tmp-3dslicer"), file)
    };
    work().map_err(|e: std::io::Error| format!("No se puede cambiar {}: {e}", file.display()))
}

/// Pone la entrada o, sin `entry`, la quita si es de `own`. `None`: no hay nada que cambiar.
fn edit_json(text: &str, entry: Option<Value>, own: &str) -> Result<Option<String>> {
    let bad = || "su configuración no es JSON válido; no se ha tocado.".to_string();
    let mut data: Value = if text.trim().is_empty() { json!({}) } else { serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| bad())? };
    let root = data.as_object_mut().ok_or_else(bad)?;
    match entry {
        Some(e) => {
            let servers = root.entry("mcpServers").or_insert_with(|| json!({}));
            servers.as_object_mut().ok_or_else(bad)?.insert(NAME.into(), e);
        }
        None => {
            let Some(servers) = root.get_mut("mcpServers").and_then(Value::as_object_mut) else { return Ok(None) };
            if servers.get(NAME).is_none_or(|e| e["command"] != own) {
                return Ok(None);
            }
            servers.shift_remove(NAME);
        }
    }
    serde_json::to_string_pretty(&data).map(Some).map_err(|e| e.to_string())
}

/// Cadena TOML: literal, o con escapes si lleva comillas simples.
fn toml(s: &str) -> String {
    if s.contains('\'') { json!(s).to_string() } else { format!("'{s}'") }
}

/// Lo mismo en el TOML de Codex. Solo toca su bloque; sus subtablas (`….env`) se conservan al poner y se quitan al quitar.
fn edit_codex(text: &str, put: bool, own: &str) -> Option<String> {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let (head, sub) = (format!("[mcp_servers.{NAME}]"), format!("[mcp_servers.{NAME}."));
    let command = format!("command = {}", toml(own));
    let start = lines.iter().position(|l| l.trim() == head);
    let next = |lines: &[String], from: usize, mine: bool| (from..lines.len()).find(|&i| lines[i].trim_start().starts_with('[') && !(mine && lines[i].trim_start().starts_with(&sub))).unwrap_or(lines.len());
    if put {
        let block = [head, command, "args = ['--mcp']".into(), "startup_timeout_sec = 30".into(), "tool_timeout_sec = 180".into(), String::new()];
        match start {
            Some(a) => { let b = next(&lines, a + 1, false); lines.splice(a..b, block); }
            None => {
                if lines.last().is_some_and(|l| !l.trim().is_empty()) { lines.push(String::new()); }
                lines.extend(block);
            }
        }
    } else {
        let a = start?;
        let b = next(&lines, a + 1, true);
        if !lines[a..b].iter().any(|l| l.trim() == command) {
            return None;
        }
        lines.drain(a..b);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) { lines.pop(); }
    lines.push(String::new());
    Some(lines.join(eol))
}

fn change(target: &str, put: bool, own: &str) -> Result<()> {
    let file = file(target)?;
    let text = read(&file)?;
    let entry = match target {
        "claude" => json!({ "type": "stdio", "command": own, "args": ["--mcp"], "env": {} }),
        _ => json!({ "command": own, "args": ["--mcp"] }),
    };
    let new = if target == "codex" { edit_codex(&text, put, own) } else { edit_json(&text, put.then_some(entry), own)? };
    new.map_or(Ok(()), |t| write(&file, &t))
}

/// Una línea JSON por cliente. `true` si el argumento era para esto.
pub fn cli(arg: &str) -> bool {
    let (put, list) = match (arg.strip_prefix("--mcp-register="), arg.strip_prefix("--mcp-unregister=")) {
        (Some(l), _) => (true, l),
        (_, Some(l)) => (false, l),
        _ => return false,
    };
    let own = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    for target in list.split(',') {
        let r = change(target, put, &own);
        println!("{}", json!({ "target": target, "ok": r.is_ok(), "error": r.err() }));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_conserva_lo_demas() {
        let before = r#"{"theme":"dark","mcpServers":{"otro":{"command":"x"}}}"#;
        let with = edit_json(before, Some(json!({ "command": "a.exe" })), "a.exe").unwrap().unwrap();
        let v: Value = serde_json::from_str(&with).unwrap();
        assert_eq!((v["mcpServers"][NAME]["command"].as_str(), v["mcpServers"]["otro"]["command"].as_str()), (Some("a.exe"), Some("x")));
        // Otra copia del programa no quita la conexión de esta.
        assert!(edit_json(&with, None, "b.exe").unwrap().is_none());
        let without: Value = serde_json::from_str(&edit_json(&with, None, "a.exe").unwrap().unwrap()).unwrap();
        assert_eq!(without, serde_json::from_str::<Value>(before).unwrap());
        // Ni al poner ni al quitar cambia el orden de las claves.
        let mixed = r#"{"zeta":1,"mcpServers":{"zorro":{},"lqtac-3d-slicer":{"command":"a"},"beta":{},"alfa":{}},"alfa":2}"#;
        let order = |t: &str| ["zeta", "mcpServers", "zorro", "beta", "\"alfa\": {", "\"alfa\": 2"].map(|k| t.find(k).unwrap()).is_sorted();
        assert!(order(&edit_json(mixed, Some(json!({ "command": "a" })), "a").unwrap().unwrap()));
        assert!(order(&edit_json(mixed, None, "a").unwrap().unwrap()));
        assert!(edit_json("{roto", Some(json!({})), "a").is_err());
        assert!(edit_json(r#"{"mcpServers":[]}"#, Some(json!({})), "a").is_err());
        assert!(edit_json("", None, "a").unwrap().is_none());
    }

    #[test]
    fn codex_solo_toca_su_bloque() {
        let text = "a = 1\r\n\r\n[mcp_servers.lqtac-3d-slicer]\r\ncommand = 'viejo.exe'\r\n\r\n[mcp_servers.lqtac-3d-slicer.env]\r\nX = '1'\r\n\r\n[final]\r\nb = 2\r\n";
        let with = edit_codex(text, true, r"C:\3D Slicer.exe").unwrap();
        assert!(with.contains("command = 'C:\\3D Slicer.exe'\r\n") && !with.contains("viejo") && with.contains("X = '1'") && with.ends_with("\r\n[final]\r\nb = 2\r\n"));
        assert!(edit_codex(&with, false, "otro.exe").is_none());
        assert_eq!(edit_codex(&with, false, r"C:\3D Slicer.exe").unwrap(), "a = 1\r\n\r\n[final]\r\nb = 2\r\n");
        assert_eq!(edit_codex("a = 1", true, "s.exe").unwrap().matches(NAME).count(), 1);
        assert!(edit_codex("a = 1\n", false, "s.exe").is_none());
        assert_eq!(toml("C:\\o'x"), "\"C:\\\\o'x\"");
    }
}
