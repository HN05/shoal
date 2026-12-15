//! The worker the daemon starts for an operation. It reads its order on
//! standard input and does the work with the caller's scope.
mod merge;
mod open_pull;
mod prepare;
mod push;
mod revert;
mod unmerge;

use std::io::Write as _;

use anyhow::{Context as _, Result, ensure};
use tokio::{
    signal::unix::{SignalKind, signal},
    sync::watch,
};

use crate::{
    caller::Caller,
    client::connection::CommandPaths,
    protocol::operations::{Ended, OperationSpec, Order, Outcome, Report, Step},
};
pub use merge::merge_worker;
pub use unmerge::unmerge_worker;

/// Reports the steps of one operation, and whether it was cancelled.
struct Reporter<'a> {
    paths: &'a CommandPaths,
    id: &'a str,
    cancelled: watch::Receiver<bool>,
}

impl Reporter<'_> {
    /// Report `step`, which starts only while the operation is not cancelled.
    async fn step(&self, step: Step) -> Result<()> {
        self.ensure_running()?;
        self.report(Report::Step(step)).await
    }

    /// Report `step`, a change already made, which a cancel arriving
    /// meanwhile does not take back.
    async fn reached(&self, step: Step) -> Result<()> {
        self.report(Report::Step(step)).await
    }

    /// Refuse to go on once the operation is cancelled, as before a change
    /// that cannot be taken back.
    fn ensure_running(&self) -> Result<()> {
        ensure!(!*self.cancelled.borrow(), "the operation was cancelled");
        Ok(())
    }

    /// Complete once the operation is cancelled.
    async fn cancelled(&self) {
        let mut cancelled = self.cancelled.clone();
        let _ = cancelled.wait_for(|cancelled| *cancelled).await;
    }

    async fn report(&self, report: Report) -> Result<()> {
        crate::client::operations::report(self.paths, self.id.to_owned(), report).await
    }
}

/// Do the operation whose order arrives on standard input, and report its end.
pub async fn run(caller: Caller<'_>) -> Result<i32> {
    let paths = caller.paths;
    let order: Order =
        serde_json::from_reader(std::io::stdin().lock()).context("read the operation's order")?;
    let reporter = Reporter {
        paths,
        id: &order.id,
        cancelled: cancellation()?,
    };
    let ended = match work(caller, order.spec, &reporter).await {
        Ok(Some(outcome)) => Ended::Succeeded(Box::new(outcome)),
        Ok(None) => return Ok(0),
        Err(error) => Ended::Failed(crate::following::failure(error)),
    };
    reporter.report(Report::Ended(ended)).await?;
    Ok(0)
}

/// Cancel this process's work once the daemon cancels the operation, which
/// it does with SIGTERM, or the worker is interrupted: tracked commands
/// stop, and the steps between them stop here.
fn cancellation() -> Result<watch::Receiver<bool>> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    tokio::spawn(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        crate::execution::cancel();
        // The operation shows this as its output, once nothing starts anew.
        let _ = writeln!(std::io::stderr(), "Operation cancelled; stopping its work");
    });
    Ok(crate::execution::cancellation())
}

async fn work(
    caller: Caller<'_>,
    spec: OperationSpec,
    reporter: &Reporter<'_>,
) -> Result<Option<Outcome>> {
    let outcome = match spec {
        OperationSpec::Prepare { workspace, steps } => {
            prepare::prepare(caller, workspace, steps, reporter)
                .await
                .map(|prepared| Outcome::Prepared(Box::new(prepared)))
        }
        OperationSpec::OpenPull { workspace, options } => {
            open_pull::push_and_open(caller, workspace, options, reporter)
                .await
                .map(Outcome::Opened)
        }
        OperationSpec::Merge { workspace, options } => {
            merge::merge_branch(caller, workspace, options, reporter)
                .await
                .map(Outcome::Merged)
        }
        OperationSpec::Unmerge { workspace } => {
            unmerge::unmerge_branch(caller, workspace, reporter)
                .await
                .map(Outcome::Unmerged)
        }
        OperationSpec::Push {
            workspace,
            approval,
            push,
        } => push::push_approved(caller, workspace, approval, push, reporter)
            .await
            .map(Outcome::Decided),
        OperationSpec::Move { order } => crate::moves::run(caller, *order, reporter)
            .await
            .map(Outcome::Moved),
        OperationSpec::FinishMove { record } => crate::moves::finish(caller, *record, reporter)
            .await
            .map(Outcome::Moved),
        OperationSpec::Revert { revert } => {
            revert::revert(caller, revert, reporter).await?;
            return Ok(None);
        }
    }?;
    Ok(Some(outcome))
}

/// A move reports its steps for followers only, so a daemon that restarted
/// and lost the operation, whose worker goes on with the move, stops none.
impl crate::moves::Steps for Reporter<'_> {
    async fn reached(&self, step: Step) {
        let _ = self.reached(step).await;
    }

    fn ensure_running(&self) -> Result<()> {
        Reporter::ensure_running(self)
    }

    fn worker(&self) -> &str {
        self.id
    }
}
