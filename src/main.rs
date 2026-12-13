use mcpfs::{handle_message, ServerConfig};
use serde_json::Value;
use std::io::{self, BufRead, Write};

fn main() {
    if let Err(e) = run() {
        eprintln!("mcpfs: {e}");
        std::process::exit(1);
    }
}
fn run() -> Result<(), String> {
    let config = ServerConfig::from_env()?;
    eprintln!("MCPFS ready; {} workspace root(s) configured", config.roots.len());
    let stdin = io::stdin();
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| format!("stdin read failed: {e}"))?;
        if line.trim().is_empty() { continue; }
        let message: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let response = serde_json::json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":format!("parse error: {e}")}});
                writeln!(stdout,"{}",response).map_err(|e| e.to_string())?;
                stdout.flush().map_err(|e| e.to_string())?;
                continue;
            }
        };
        if let Some(response) = handle_message(&config,message) {
            writeln!(stdout,"{}",response).map_err(|e| format!("stdout write failed: {e}"))?;
            stdout.flush().map_err(|e| format!("stdout flush failed: {e}"))?;
        }
    }
    Ok(())
}
