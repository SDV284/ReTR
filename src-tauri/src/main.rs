#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Режим stdio-моста MCP для CLI-harness'ов:
    // `retr --mcp-stdio --endpoint http://127.0.0.1:<port>/mcp --token <tok>`
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mcp-stdio") {
        let endpoint = arg_value(&args, "--endpoint").unwrap_or_default();
        let token = arg_value(&args, "--token").unwrap_or_default();
        if endpoint.is_empty() || token.is_empty() {
            eprintln!("Usage: retr --mcp-stdio --endpoint <url> --token <token>");
            std::process::exit(2);
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("failed to build tokio runtime");
        if let Err(e) = rt.block_on(retr_mcp::stdio_bridge::run_stdio_bridge(&endpoint, &token)) {
            eprintln!("ReTR MCP stdio bridge error: {e}");
            std::process::exit(1);
        }
        return;
    }

    retr_app_lib::run()
}

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}
