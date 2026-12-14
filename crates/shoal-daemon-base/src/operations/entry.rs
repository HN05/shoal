use std::{
    collections::VecDeque,
    sync::{Mutex, PoisonError},
};

use anyhow::{Context, Result, ensure};
use shoal_ids::space_ids::SpaceId;
use tokio::sync::watch;

use super::supervision::{RecordedStep, run::Run};
use super::worker;
use crate::callers::Caller;
use crate::claims::ClaimId;
use crate::protocol::operations::{
    Ended, Failure, OperationEvent, OperationKind, Progress, Report, Step, Stream,
};

/// The most events an operation keeps; older output goes first.
const KEPT_EVENTS: usize = 10_000;

/// One operation's progress, as its followers read it.
pub struct Entry {
    /// The ID of the workspace it works in.
    pub workspace: SpaceId,
    pub kind: OperationKind,
    /// The space of the scoped caller that started it, whose processes
    /// follow it whatever became of the space it works in.
    starter: Option<SpaceId>,
    state: Mutex<State>,
    changed: watch::Sender<()>,
}

#[derive(Default)]
struct State {
    run: Option<Run>,
    events: VecDeque<OperationEvent>,
    next: u64,
    /// Interrupts the worker, until it exits.
    interrupt: Option<worker::Interrupt>,
    /// The end the worker reported, which takes effect once it exits.
    reported: Option<Ended>,
    ended: Option<Ended>,
}

impl Entry {
    pub(super) fn new(workspace: SpaceId, kind: OperationKind, starter: Option<SpaceId>) -> Self {
        Self {
            workspace,
            kind,
            starter,
            state: Default::default(),
            changed: watch::Sender::new(()),
        }
    }

    pub(super) fn supervise(&self, run: Run) {
        self.update(|state| state.run = Some(run));
    }

    pub(super) fn run<T>(&self, change: impl FnOnce(&mut Run) -> T) -> T {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        change(state.run.as_mut().expect("the operation is supervised"))
    }

    pub(super) fn recorded_step(
        &self,
        attempt: u64,
        claim: ClaimId,
        step: RecordedStep,
    ) -> Result<()> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let run = state
            .run
            .as_mut()
            .context("the operation has no supervised worker")?;
        run.record(attempt, claim, step)
    }

    pub(super) fn attach(&self, worker: &mut worker::Worker, cancelling: bool) {
        self.update(|state| {
            state.interrupt = worker.interrupt.take();
            if !cancelling
                && state.run.as_ref().is_some_and(|run| run.cancelled)
                && let Some(interrupt) = &state.interrupt
            {
                interrupt();
            }
        });
    }

    pub(super) fn exited(&self) {
        self.update(|state| state.interrupt = None);
    }

    pub(super) fn finish(&self, ended: Ended) {
        self.update(|state| state.ended = Some(ended));
    }

    fn update(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.send_replace(());
    }

    fn push(&self, progress: Progress) {
        self.update(|state| state.push(progress));
    }

    /// Record a line the worker's processes wrote to `stream`.
    pub(super) fn output(&self, stream: Stream, line: &[u8]) {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let line = String::from_utf8_lossy(line).into_owned();
        self.push(Progress::Output { stream, line });
    }

    /// Whether a process of `caller`'s space started it.
    pub fn started_by(&self, caller: &Caller) -> bool {
        self.starter.as_ref() == Some(&caller.space_id)
    }

    pub fn check_worker(&self, attempt: Option<u64>) -> Result<()> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.check_worker(attempt)
    }

    pub fn worker_report(&self, attempt: Option<u64>, report: &Report) -> Result<bool> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.check_worker(attempt)?;
        if state.run.is_none() {
            return Ok(false);
        }
        if let Report::Step(step) = report {
            state.push(Progress::Step { step: *step });
            drop(state);
            self.changed.send_replace(());
        }
        Ok(true)
    }

    pub fn report_step(&self, step: Step) {
        self.push(Progress::Step { step });
    }

    pub fn report_end(&self, ended: Ended) {
        self.update(|state| state.reported = Some(ended));
    }

    pub fn interrupt(&self) {
        self.update(|state| {
            if let Some(run) = &mut state.run
                && !run.cancel()
            {
                return;
            }
            if let Some(interrupt) = &state.interrupt {
                interrupt();
            }
        });
    }

    /// End the operation as its worker reported, or, when it exited with
    /// `code` without a report, as failed.
    pub(super) fn end(&self, code: i32) {
        self.update(|state| {
            let ended = state.reported.take().unwrap_or_else(|| {
                Ended::Failed(Failure::Failed {
                    message: format!("the operation's worker exited with status {code}"),
                })
            });
            state.ended = Some(ended);
            state.interrupt = None;
        });
    }

    /// How it ended, or how its worker reported it ends, once either came.
    pub fn ending(&self) -> Option<Ended> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.ended.clone().or_else(|| state.reported.clone())
    }

    /// Whether its worker has yet to end it.
    pub fn running(&self) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.ended.is_none()
    }

    /// The kept events from the `after`th on, and the end once it came.
    pub fn events_from(&self, after: u64) -> (Vec<OperationEvent>, Option<Ended>) {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let events = state
            .events
            .iter()
            .filter(|event| event.index >= after)
            .cloned()
            .collect();
        (events, state.ended.clone())
    }

    /// Notified on each change.
    pub fn watch(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }
}

impl State {
    fn check_worker(&self, attempt: Option<u64>) -> Result<()> {
        let Some(run) = &self.run else {
            ensure!(
                attempt.is_none(),
                "the operation has no replacement workers"
            );
            return Ok(());
        };
        run.check(attempt.context("the report lacks its worker attempt")?)
    }

    fn push(&mut self, progress: Progress) {
        if self.events.len() == KEPT_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(OperationEvent {
            index: self.next,
            progress,
        });
        self.next += 1;
    }
}
