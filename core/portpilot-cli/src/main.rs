use portpilot_core::engine::PortPilotEngine;
use std::env;

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("status");

    let engine = match PortPilotEngine::new(None).await {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Init failed: {}", e);
            std::process::exit(1);
        }
    };

    match cmd {
        "status" => match engine.get_dashboard().await {
            Ok(d) => println!("{}", serde_json::to_string_pretty(&d).unwrap()),
            Err(e) => {
                eprintln!("Error: {}", e);
                std::process::exit(1);
            }
        },
        "tun" => match engine.get_tun_diagnostics().await {
            Ok(d) => println!("{}", serde_json::to_string_pretty(&d).unwrap()),
            Err(e) => {
                eprintln!("Error: {}", e);
                std::process::exit(1);
            }
        },
        "proxies" => match engine.list_proxies().await {
            Ok(p) => println!("Found {} proxies/groups", p.len()),
            Err(e) => {
                eprintln!("Error: {}", e);
                std::process::exit(1);
            }
        },
        "rules" => match engine.get_rules().await {
            Ok(r) => println!("Found {} rules", r.len()),
            Err(e) => {
                eprintln!("Error: {}", e);
                std::process::exit(1);
            }
        },
        _ => {
            println!("Usage: portpilot-cli [status|tun|proxies|rules]");
        }
    }
}
