//! Conexión con impresoras: enviar trabajos, ver su estado y manejarlos.
//!
//! Los protocolos siguen lo que espera cada equipo (procedencia: NOTICE.md). No hay cuentas ni servicios
//! propios: todo va directo a la dirección que escribe la persona.

mod discover;
mod hash;
mod hosts;
pub mod http;
mod ws;

pub use discover::{discover, Found};
pub use hash::{base64, hex, md5, nonce, Sha256};
pub use hosts::{Command, Host, Info, Kind, Spool, State, Status, KINDS};

pub type Result<T> = std::result::Result<T, String>;

/// Avanza de 0 a 1. Devolver `false` cancela.
pub type Progress<'a> = &'a mut dyn FnMut(f64) -> bool;
