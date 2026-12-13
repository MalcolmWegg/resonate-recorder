//! `rr-daemon` binary entry point for standalone out-of-process execution.

use std::env;
use std::process::ExitCode;

use rr_daemon::{crate_name, default_ipc_endpoint, PROTOCOL_VERSION};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!(
            "{} {} (protocol v{})",
            crate_name(),
            env!("CARGO_PKG_VERSION"),
            PROTOCOL_VERSION
        );
        return ExitCode::SUCCESS;
    }

    let session_id = args
        .windows(2)
        .find(|w| w[0] == "--session")
        .map(|w| w[1].as_str())
        .unwrap_or("default");
    let endpoint = default_ipc_endpoint(session_id);
    println!("rr-daemon ready (session={session_id}, endpoint={endpoint})");
    ExitCode::SUCCESS
}
