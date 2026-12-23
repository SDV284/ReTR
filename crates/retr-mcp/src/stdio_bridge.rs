//! Stdio-мост MCP (`retr --mcp-stdio --endpoint <url> --token <tok>`).
//!
//! Читает JSON-RPC 2.0 сообщения построчно из `stdin`, проксирует на локальный Streamable HTTP MCP
//! с `Authorization: Bearer <token>` и пишет ответы в `stdout`.

use std::io::{self, BufRead, Write};

pub async fn run_stdio_bridge(endpoint_url: &str, bearer_token: &str) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))?;

    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|e| format!("stdin read error: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let resp = client
            .post(endpoint_url)
            .bearer_auth(bearer_token)
            .header("Content-Type", "application/json")
            .body(trimmed.to_string())
            .send()
            .await
            .map_err(|e| format!("MCP HTTP bridge error: {e}"))?;
        let text = resp
            .text()
            .await
            .map_err(|e| format!("MCP HTTP bridge body error: {e}"))?;
        if !text.trim().is_empty() {
            writeln!(stdout, "{}", text.trim()).map_err(|e| format!("stdout write error: {e}"))?;
            stdout
                .flush()
                .map_err(|e| format!("stdout flush error: {e}"))?;
        }
    }
    Ok(())
}
