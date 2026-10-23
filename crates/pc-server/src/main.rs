//! Headless LAN host.
//!
//! ```text
//! playcard-server [--port 7878] [--name 房间名] [--web apps/client/dist] [--no-mdns] [--token T]
//! ```
//! Prints a host link (carrying the host token) to open in a browser to
//! configure the table, and the join link for everyone else.

use std::path::PathBuf;

use pc_net::{start_host, HostConfig};

#[tokio::main]
async fn main() {
    let mut cfg = HostConfig::new("PlayCard 牌桌");
    cfg.port = 7878;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => cfg.port = args.next().and_then(|p| p.parse().ok()).expect("--port <n>"),
            "--name" => cfg.room_name = args.next().expect("--name <room>"),
            "--web" => cfg.web_root = Some(PathBuf::from(args.next().expect("--web <dir>"))),
            "--no-mdns" => cfg.advertise = false,
            // Fixed host token (tests / scripted setups); random by default.
            "--token" => cfg.host_token = args.next().expect("--token <token>"),
            _ => {
                eprintln!("usage: playcard-server [--port N] [--name ROOM] [--web DIR] [--no-mdns] [--token T]");
                std::process::exit(2);
            }
        }
    }
    if cfg.web_root.is_none() {
        let default = PathBuf::from("apps/client/dist");
        if default.join("index.html").exists() {
            cfg.web_root = Some(default);
        }
    }
    let host = start_host(cfg).await.expect("failed to start host");
    println!("PlayCard 主机已启动，端口 {}", host.port);
    for url in host.urls() {
        println!("  加入:   {url}");
        println!("  房主:   {url}?host={}", host.token);
    }
    tokio::signal::ctrl_c().await.ok();
    host.stop();
}
