//! Ferry: an MCP server that lets AI agents see and control an Android phone, with safety guards.
//! Speaks MCP over stdin/stdout, one JSON message per line.

use ferry::{backend, guard, mcp, registry};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "agent") {
        match registry::command(&guard::home_dir(), &args[1..]) {
            Ok(text) => println!("{text}"),
            Err(text) => {
                eprintln!("{text}");
                std::process::exit(2);
            }
        }
        return;
    }
    if args.first().is_some_and(|a| a == "daemon") {
        ferry::agents::run_daemon(guard::home_dir());
        return;
    }
    let cfg = guard::Settings::from_env();
    let phone = backend(&cfg);
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(req) => mcp::handle(&req, &*phone, &cfg),
            Err(_) => Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}})),
        };
        if let Some(r) = reply {
            let _ = writeln!(out, "{r}");
            let _ = out.flush();
        }
    }
}
