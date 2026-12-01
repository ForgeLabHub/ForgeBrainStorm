//! The ForgeBrainStorm server.
//!
//! Usage: `forgebrain [--print-config | --health-check]`. Every setting comes
//! from the environment (see [`forgebrain_app::server::Config`]) so the same
//! binary runs in development, in the container and behind the reverse proxy.
//!
//! `--health-check` makes one HTTP request to `/api/health` on the configured
//! port and exits 0 only if the server answers. It is what the container
//! `HEALTHCHECK` runs, so an image that boots but cannot serve traffic is
//! reported unhealthy instead of healthy-by-process-existence.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use forgebrain_app::server::{run, Config};

fn main() {
    let config = Config::from_env();
    let arguments: Vec<String> = std::env::args().collect();
    if arguments
        .iter()
        .any(|argument| argument == "--print-config")
    {
        println!("{:#?}", config);
        return;
    }
    if arguments
        .iter()
        .any(|argument| argument == "--health-check")
    {
        std::process::exit(health_check(&config));
    }
    if let Err(error) = run(config) {
        eprintln!("[forgebrain] fatal: {error}");
        std::process::exit(1);
    }
}

/// Probe the running server. Returns the process exit code.
fn health_check(config: &Config) -> i32 {
    // `address` is `host:port` and the server binds `0.0.0.0`, which is not a
    // connectable destination everywhere; probe loopback on the same port.
    let port = match config
        .address
        .rsplit_once(':')
        .and_then(|(_, port)| port.parse::<u16>().ok())
    {
        Some(port) => port,
        None => {
            eprintln!(
                "[forgebrain] health: cannot parse a port from {:?}",
                config.address
            );
            return 1;
        }
    };
    let deadline = Duration::from_secs(5);
    let address = match ("127.0.0.1", port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut it| it.next())
    {
        Some(address) => address,
        None => {
            eprintln!("[forgebrain] health: cannot resolve 127.0.0.1:{port}");
            return 1;
        }
    };
    let mut stream = match TcpStream::connect_timeout(&address, deadline) {
        Ok(stream) => stream,
        Err(error) => {
            eprintln!("[forgebrain] health: connect 127.0.0.1:{port}: {error}");
            return 1;
        }
    };
    let _ = stream.set_read_timeout(Some(deadline));
    let _ = stream.set_write_timeout(Some(deadline));
    let request =
        format!("GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if let Err(error) = stream.write_all(request.as_bytes()) {
        eprintln!("[forgebrain] health: write: {error}");
        return 1;
    }
    let mut response = String::new();
    if let Err(error) = stream.read_to_string(&mut response) {
        eprintln!("[forgebrain] health: read: {error}");
        return 1;
    }
    // The status line is the first line: `HTTP/1.1 200 OK`.
    let status = response.lines().next().unwrap_or("");
    if status.contains(" 200") && response.contains("\"status\":\"ok\"") {
        println!("[forgebrain] health: ok");
        return 0;
    }
    eprintln!("[forgebrain] health: unhealthy response: {status}");
    1
}
