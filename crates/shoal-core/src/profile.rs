pub use shoal_protocol::profile::*;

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
