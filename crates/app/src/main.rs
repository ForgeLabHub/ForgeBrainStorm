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
    let argument = flag();
    if argument.as_deref() == Some("--print-config") {
        println!("{:#?}", config);
        return;
    }
    if argument.as_deref() == Some("--health-check") {
        std::process::exit(health_check(&config));
    }
    if let Err(error) = run(config) {
        eprintln!("[forgebrain] fatal: {error}");
        std::process::exit(1);
    }
}

/// The first recognised flag on the command line, if any.
fn flag() -> Option<String> {
    std::env::args()
        .skip(1)
        .find(|argument| argument == "--print-config" || argument == "--health-check")
}

/// The port the server is bound to, parsed back out of `0.0.0.0:PORT`.
fn port_of(address: &str) -> Option<u16> {
    let (_, port) = address.rsplit_once(':')?;
    port.parse().ok()
}

/// Probe the running server. Returns the process exit code.
fn health_check(config: &Config) -> i32 {
    // The server binds `0.0.0.0`, which is not a connectable destination
    // everywhere; probe loopback on the same port.
    let port = match port_of(&config.address) {
        Some(port) => port,
        None => {
            let address = &config.address;
            eprintln!("[forgebrain] health: no port in {address:?}");
            return 1;
        }
    };
    let deadline = Duration::from_secs(5);
    let target = ("127.0.0.1", port);
    let mut addresses = match target.to_socket_addrs() {
        Ok(addresses) => addresses,
        Err(error) => {
            eprintln!("[forgebrain] health: resolve: {error}");
            return 1;
        }
    };
    let address = match addresses.next() {
        Some(address) => address,
        None => {
            eprintln!("[forgebrain] health: nothing to connect to on {port}");
            return 1;
        }
    };
    let mut stream = match TcpStream::connect_timeout(&address, deadline) {
        Ok(stream) => stream,
        Err(error) => {
            eprintln!("[forgebrain] health: connect on {port}: {error}");
            return 1;
        }
    };
    let _ = stream.set_read_timeout(Some(deadline));
    let _ = stream.set_write_timeout(Some(deadline));
    let mut request = String::from("GET /api/health HTTP/1.1\r\n");
    request.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    request.push_str("Connection: close\r\n\r\n");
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
    let healthy = status.contains(" 200") && response.contains("\"status\":\"ok\"");
    if healthy {
        println!("[forgebrain] health: ok");
        return 0;
    }
    eprintln!("[forgebrain] health: unhealthy: {status}");
    1
}
