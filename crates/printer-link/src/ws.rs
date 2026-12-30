//! Cliente WebSocket mínimo: mensajes de texto con máscara y respuesta a los latidos.

use crate::{hash, http, Result};
use std::{
    io::{BufReader, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

pub struct Socket {
    s: BufReader<TcpStream>,
}

impl Socket {
    pub fn open(host: &str, port: u16, path: &str) -> Result<Socket> {
        let mut s = http::connect(host, port, 5)?;
        let key = hash::base64(&hash::nonce());
        let ask = format!("GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n");
        s.write_all(ask.as_bytes()).map_err(|_| "Se ha cortado la conexión con la impresora.")?;
        let mut s = BufReader::new(s);
        let (status, _) = http::read_head(&mut s)?;
        if status != 101 {
            return Err("La impresora ha rechazado la conexión: puede que ya tenga demasiadas abiertas.".into());
        }
        Ok(Socket { s })
    }

    fn frame(&mut self, op: u8, data: &[u8]) -> Result<()> {
        let mut f = vec![0x80 | op];
        match data.len() {
            n if n < 126 => f.push(0x80 | n as u8),
            n if n < 65536 => { f.push(0x80 | 126); f.extend((n as u16).to_be_bytes()) }
            n => { f.push(0x80 | 127); f.extend((n as u64).to_be_bytes()) }
        }
        let mask = &hash::nonce()[..4];
        f.extend(mask);
        f.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.s.get_mut().write_all(&f).map_err(|_| "Se ha cortado la conexión con la impresora.".into())
    }

    pub fn send(&mut self, text: &str) -> Result<()> {
        self.frame(1, text.as_bytes())
    }

    /// Lee mensajes hasta que `want` acepte uno o pase el tiempo.
    pub fn wait<T>(&mut self, seconds: f64, mut want: impl FnMut(&str) -> Option<T>) -> Result<Option<T>> {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        let mut whole = Vec::new();
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let _ = self.s.get_ref().set_read_timeout(Some(left));
            let mut h = [0; 2];
            if let Err(e) = self.s.read_exact(&mut h) {
                return if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) { Ok(None) } else { Err("La impresora ha cerrado la conexión.".into()) };
            }
            let _ = self.s.get_ref().set_read_timeout(Some(Duration::from_secs(10)));
            let mut int = |n: usize| -> std::io::Result<u64> {
                let mut b = [0; 8];
                self.s.read_exact(&mut b[8 - n..])?;
                Ok(u64::from_be_bytes(b))
            };
            let cut = |_| "La impresora ha cortado un mensaje a medias.".to_string();
            let len = match h[1] & 127 { 126 => int(2).map_err(cut)?, 127 => int(8).map_err(cut)?, n => n as u64 };
            if len + whole.len() as u64 > 16 << 20 {
                return Err("La impresora ha enviado un mensaje demasiado grande.".into());
            }
            let mut mask = [0; 4];
            if h[1] & 128 != 0 {
                self.s.read_exact(&mut mask).map_err(cut)?;
            }
            let mut data = vec![0; len as usize];
            self.s.read_exact(&mut data).map_err(cut)?;
            data.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
            match h[0] & 15 {
                8 => return Err("La impresora ha cerrado la conexión.".into()),
                9 => self.frame(10, &data)?,
                0..=2 => {
                    whole.extend(data);
                    if h[0] & 128 != 0 {
                        if let Some(v) = want(&String::from_utf8_lossy(&whole)) {
                            return Ok(Some(v));
                        }
                        whole.clear();
                    }
                }
                _ => {}
            }
        }
    }

    /// Se despide y espera a que la impresora cuelgue: cerrar con mensajes suyos sin leer corta la
    /// conexión en seco y puede perderse la última orden enviada.
    pub fn close(mut self) {
        if self.frame(8, &1000u16.to_be_bytes()).is_ok() {
            let _ = self.wait(1.5, |_| None::<()>);
        }
    }
}
