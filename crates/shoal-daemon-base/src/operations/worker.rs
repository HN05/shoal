//! An operation's worker, which runs this binary detached from the daemon
//! and reads its order on standard input. What it and its processes write
//! becomes the operation's output.
use shoal_protocol::scope_tokens::ScopeToken;
use std::{collections::BTreeMap, sync::Arc, time::Duration};

use futures_util::future::BoxFuture;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

use super::Entry;
use crate::protocol::operations::{Order, Stream};
use shoal_protocol::paths::Paths;

#[cfg(any(test, feature = "test-support"))]
pub mod fake;

/// How long output keeps arriving after the worker exited, from processes
/// it left behind, before the operation ends without it.
const DRAIN: Duration = Duration::from_secs(1);
/// The longest output line an event holds, so every event fits a frame.
const LINE_BYTES: usize = 8 * 1024;

type Output = Box<dyn AsyncRead + Send + Unpin>;
/// Interrupts a worker that has not exited.
pub(super) type Interrupt = Box<dyn Fn() + Send + Sync>;

/// A started worker: its standard output and error, its exit status, and
/// what interrupts it.
pub(super) struct Worker {
    stdout: Output,
    stderr: Output,
    exit: BoxFuture<'static, i32>,
    pub interrupt: Option<Interrupt>,
}

/// Start the worker of `order` in a new session, in `env` instead of the
/// daemon's environment when given, as the user or, with `token`, with that
/// scope.
pub(super) fn spawn(
    paths: &Paths,
    order: &Order,
    env: Option<BTreeMap<String, String>>,
    token: Option<&ScopeToken>,
) -> anyhow::Result<Worker> {
    use anyhow::Context as _;
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt as _;

    use shoal_core::workers::{Worker as Internal, detached_command, internal_command};

    let argv = internal_command(paths, false, Internal::Operation)?;
    let mut command = detached_command(&argv);
    command
        .current_dir(&paths.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(env) = env {
        command.env_clear().envs(env);
        // The caller's environment lacks what the daemon hands down.
        command.envs(shoal_core::env::git::system_config_variable());
    }
    // The worker can outlive its caller and runs outside the caller's process
    // tree and work scope.
    command
        .env_remove(shoal_core::env::EXECUTION_ID)
        .env_remove(shoal_core::env::ADMITTED_RUN);
    match token {
        Some(token) => command.env(shoal_core::env::SCOPE_TOKEN, token.expose()),
        None => command.env_remove(shoal_core::env::SCOPE_TOKEN),
    };
    let mut child = command.spawn().context("start the operation's worker")?;
    let (Some(mut stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        anyhow::bail!("the operation's worker has no standard streams");
    };
    // Signalled only while its birth matches, so a cancel that races the
    // worker's reaping cannot reach a process that took over its ID.
    let identity = child
        .id()
        .map(shoal_core::process::identity::capture)
        .transpose()?
        .flatten()
        .context("the operation's worker cannot be identified")?;
    let order = serde_json::to_vec(order)?;
    // The worker reads its order, then its processes find standard input at
    // its end.
    tokio::spawn(async move {
        let _ = stdin.write_all(&order).await;
    });
    Ok(Worker {
        stdout: Box::new(stdout),
        stderr: Box::new(stderr),
        exit: Box::pin(async move {
            match child.wait().await {
                Ok(status) => shoal_core::execution::exit_code(status),
                Err(_) => 1,
            }
        }),
        // The worker's tracked executions stop their commands on SIGTERM.
        interrupt: Some(Box::new(move || {
            let _ = shoal_core::process::identity::signal(
                &identity,
                shoal_core::process::identity::Signal::TERM,
            );
        })),
    })
}

pub(super) async fn wait(entry: Arc<Entry>, worker: Worker) -> i32 {
    let output = futures_util::future::join(
        relay(entry.clone(), worker.stdout, Stream::Stdout),
        relay(entry.clone(), worker.stderr, Stream::Stderr),
    );
    tokio::pin!(output);
    let mut exit = worker.exit;
    let (code, drained) = tokio::select! {
        code = &mut exit => (code, false),
        _ = &mut output => (exit.await, true),
    };
    entry.exited();
    if !drained {
        let _ = tokio::time::timeout(DRAIN, output).await;
    }
    code
}

/// Record each line `output` holds as written to `stream`, until it closes.
/// A line longer than [`LINE_BYTES`] arrives in parts of that size, so an
/// unterminated one cannot grow without bound.
async fn relay(entry: Arc<Entry>, output: Output, stream: Stream) {
    let mut output = BufReader::new(output);
    let mut line = Vec::new();
    loop {
        let read = match output.fill_buf().await {
            Ok([]) | Err(_) => break,
            Ok(read) => read,
        };
        let room = LINE_BYTES - line.len();
        let (taken, ended) = match read.iter().take(room).position(|byte| *byte == b'\n') {
            Some(end) => (end + 1, true),
            None => (read.len().min(room), line.len() + read.len() >= LINE_BYTES),
        };
        line.extend_from_slice(&read[..taken]);
        output.consume(taken);
        if ended {
            entry.output(stream, &line);
            line.clear();
        }
    }
    if !line.is_empty() {
        entry.output(stream, &line);
    }
}
