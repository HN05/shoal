//! Timing Shoal's own work, which a `shoal` process also does for each
//! subprocess it runs.
pub use shoal_protocol::profile::*;

/// Time every subprocess run from now on: as a step of the unit of work
/// that runs it, and with a timing line when `env` asks for profiling.
pub fn start(env: &crate::env::Environment) {
    enable(env);
    crate::subprocess::observe(|command, elapsed| {
        step(Kind::Subprocess, elapsed, || {
            Source::Text(command.to_owned())
        });
        if enabled() {
            line("run", elapsed, command);
        }
    });
}
