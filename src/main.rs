//! The `shoal` command: it runs [`shoal_cli`], passing it the daemon for
//! `shoal daemon run`.

/// libc's allocator keeps what it frees; `docs/design/distribution.md` says
/// why this one replaces it, for C code too.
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
