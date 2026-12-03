//! The `shoal` command: it runs [`shoal_cli`], passing it the daemon for
//! `shoal daemon run`.

/// musl's own allocator grows without bound in a place watcher;
/// `docs/design/distribution.md` says why this one replaces it.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    shoal_cli::run(|paths, env, managed, handoff| {
        Box::pin(shoal_daemon::run(paths, env, managed, handoff))
    });
}

#[cfg(test)]
mod tests;
