//! The ForgeBrainStorm server.
//!
//! Usage: `forgebrain [--print-config]`. Every setting comes from the
//! environment (see [`forgebrain_app::server::Config`]) so the same binary runs
//! in development, in the container and behind the reverse proxy.

use forgebrain_app::server::{run, Config};

fn main() {
    let config = Config::from_env();
    if std::env::args().any(|argument| argument == "--print-config") {
        println!("{:#?}", config);
        return;
    }
    if let Err(error) = run(config) {
        eprintln!("[forgebrain] fatal: {error}");
        std::process::exit(1);
    }
}
