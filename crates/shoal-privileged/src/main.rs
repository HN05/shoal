//! The `shoal-privileged` executable, which systemd starts as root when a
//! caller connects to its socket.
use std::process::ExitCode;

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    shoal_privileged::run(std::env::args_os().skip(1))
}

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("shoal-privileged: the service runs on Linux only");
    ExitCode::FAILURE
}
