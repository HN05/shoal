mod failures;

use std::future::Future;

use anyhow::Result;
use tokio::signal::unix::{SignalKind, signal};

use crate::{
    client::{
        connection::CommandPaths,
        operations::{Followed, Following},
    },
    protocol::operations::{Ended, OperationRef, OperationSpec, Outcome, Progress, Step, Stream},
};
pub(crate) use failures::failure;
pub use failures::{Failed, error};

pub trait Display {
    fn step(&mut self, step: Step);

    fn clear(&mut self);

    /// Never completes for a display that draws none.
    fn tick(&mut self) -> impl Future<Output = ()>;
}

pub struct Quiet;

impl Display for Quiet {
    fn step(&mut self, _: Step) {}

    fn clear(&mut self) {}

    fn tick(&mut self) -> impl Future<Output = ()> {
        std::future::pending()
    }
}

#[derive(Clone, Copy)]
pub enum Lines {
    /// Keeps stdout for the result with JSON output.
    Command,
    /// Standard output carries what the process writes there.
    Aside,
}

pub struct Shown<'a> {
    pub operation: &'a OperationRef,
    pub lines: Lines,
    pub json: bool,
}

/// Starts the operation without the environment's secrets.
pub async fn run<T>(
    paths: &CommandPaths,
    (json, inherited): (bool, &crate::env::Environment),
    display: &mut impl Display,
    spec: OperationSpec,
) -> Result<T>
where
    T: TryFrom<Outcome, Error = anyhow::Error>,
{
    let env = crate::env::without_secrets(inherited);
    let space = spec.machine_space().cloned();
    let id = crate::client::operations::start(paths, spec, Some(env)).await?;
    follow_started(paths, json, display, OperationRef { id, space }).await
}

pub async fn follow_started<T>(
    paths: &CommandPaths,
    json: bool,
    display: &mut impl Display,
    operation: OperationRef,
) -> Result<T>
where
    T: TryFrom<Outcome, Error = anyhow::Error>,
{
    let mut following = Following::open(paths, operation.clone(), 0).await?;
    let shown = Shown {
        operation: &operation,
        lines: Lines::Command,
        json,
    };
    match show(paths, shown, display, async || following.next().await).await? {
        Ended::Succeeded(outcome) => T::try_from(*outcome),
        Ended::Failed(failure) => Err(error(failure)),
    }
}

/// Each report runs to its end while the display ticks, so a slow one is never
/// restarted. An interrupt or termination cancels the operation; a second one
/// stops following and leaves it running.
pub async fn show<E>(
    paths: &CommandPaths,
    shown: Shown<'_>,
    display: &mut impl Display,
    mut next: impl AsyncFnMut() -> Result<Followed<E>>,
) -> Result<E> {
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut cancelled = false;
    loop {
        let mut reported = std::pin::pin!(next());
        let followed = loop {
            tokio::select! {
                followed = &mut reported => break followed?,
                _ = interrupt.recv() => {
                    display.clear();
                    cancelled = cancel(paths, shown.operation, cancelled).await?;
                }
                _ = terminate.recv() => {
                    display.clear();
                    cancelled = cancel(paths, shown.operation, cancelled).await?;
                }
                () = display.tick() => {}
            }
        };
        match followed {
            Followed::Event(event) => show_progress(&shown, display, event.progress),
            Followed::Ended(ended) => return Ok(ended),
        }
    }
}

async fn cancel(paths: &CommandPaths, operation: &OperationRef, cancelled: bool) -> Result<bool> {
    anyhow::ensure!(
        !cancelled,
        "stopped following operation {}, which continues",
        operation.id
    );
    crate::client::operations::cancel(paths, operation.clone()).await?;
    eprintln!("Cancelling; interrupt again to stop following and leave it running");
    Ok(true)
}

fn show_progress(shown: &Shown<'_>, display: &mut impl Display, progress: Progress) {
    let (stream, line) = match progress {
        Progress::Step { step } => return display.step(step),
        Progress::Output { stream, line } => (stream, line),
    };
    display.clear();
    match (stream, shown.lines) {
        (Stream::Stdout, Lines::Command) if !shown.json => shoal_core::outln!("{line}"),
        _ => eprintln!("{line}"),
    }
}
