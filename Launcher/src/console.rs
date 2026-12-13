//! Console du serveur de monde : WebSocket ws://127.0.0.1:5000/ws/commands (celle de la page console.html).
//! Requête : {"message": "<commande>", "character": ""} ; réponses : {"text": …, "type": "info" | "error"}.

use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};
use tungstenite::Message;

#[derive(Clone, Debug)]
pub struct ConsoleLine {
    pub time: String,
    /// "cmd" (envoyée), "info", "error"
    pub kind: String,
    pub text: String,
}

/// Envoie une commande et recueille les réponses jusqu'à un silence de `idle` (ou `total` au plus).
pub fn send(command: &str, idle: Duration, total: Duration) -> Result<Vec<ConsoleLine>, String> {
    let addr: SocketAddr = ([127, 0, 0, 1], crate::paths::WORLD_WEB_PORT).into();
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| format!("console injoignable : {e}"))?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let url = format!("ws://127.0.0.1:{}/ws/commands", crate::paths::WORLD_WEB_PORT);
    let (mut ws, _) = tungstenite::client::client(url.as_str(), stream).map_err(|e| format!("console : {e}"))?;
    ws.get_mut().set_read_timeout(Some(Duration::from_millis(250))).ok();
    let payload = serde_json::json!({ "message": command, "character": "" }).to_string();
    ws.send(Message::Text(payload.into())).map_err(|e| format!("console : {e}"))?;

    let mut out = Vec::new();
    let start = Instant::now();
    let mut last = Instant::now();
    while start.elapsed() < total && last.elapsed() < idle {
        match ws.read() {
            Ok(Message::Text(t)) => {
                last = Instant::now();
                let v: serde_json::Value = serde_json::from_str(t.as_str()).unwrap_or_default();
                let text = v["text"].as_str().unwrap_or(t.as_str()).to_string();
                let kind = v["type"].as_str().unwrap_or("info").to_string();
                out.push(ConsoleLine { time: crate::util::time_hms(), kind, text });
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(e) => return if out.is_empty() { Err(format!("console : {e}")) } else { Ok(out) },
        }
    }
    let _ = ws.close(None);
    Ok(out)
}
