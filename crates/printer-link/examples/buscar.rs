//! Busca impresoras en la red y lee su estado, sin mandarles nada: `cargo run -p printer-link --example buscar`.
fn main() {
    for f in printer_link::discover(std::time::Duration::from_secs(4)) {
        println!("{} · {:?} · {}", f.name, f.kind, f.address);
        let host = serde_json::json!({ "name": f.name, "kind": f.kind, "address": f.address, "slot": f.slot, "key": "", "user": "", "password": "" });
        match serde_json::from_value::<printer_link::Host>(host) {
            Ok(h) => println!("  {:?}\n  {:?}", h.test(), h.status().map(|s| serde_json::to_string(&s))),
            Err(e) => println!("  {e}"),
        }
    }
}
