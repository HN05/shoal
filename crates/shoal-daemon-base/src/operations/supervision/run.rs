use std::time::Duration;

use anyhow::{Result, ensure};
use backon::ExponentialBuilder;

use super::RecordedStep;
use crate::claims::ClaimId;
use crate::protocol::operations::Ended;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Running,
    Recovering,
    Waiting,
    Finished,
}

pub(crate) struct Run {
    pub(crate) claim: ClaimId,
    pub(crate) attempt: u64,
    pub(crate) phase: Phase,
    pub(crate) decided: Option<Ended>,
    pub(crate) cancelled: bool,
    pub(crate) advanced: bool,
    pub(crate) losses: u32,
}

impl Run {
    pub(crate) fn first(claim: ClaimId) -> Self {
        Self {
            claim,
            attempt: 1,
            phase: Phase::Running,
            decided: None,
            cancelled: false,
            advanced: false,
            losses: 0,
        }
    }

    pub(crate) fn check(&self, attempt: u64) -> Result<()> {
        ensure!(
            self.phase == Phase::Running && self.attempt == attempt,
            "the operation no longer runs this worker"
        );
        Ok(())
    }

    pub(crate) fn record(
        &mut self,
        attempt: u64,
        claim: ClaimId,
        step: RecordedStep,
    ) -> Result<()> {
        self.check(attempt)?;
        ensure!(claim == self.claim, "the operation has a different claim");
        ensure!(self.decided.is_none(), "the operation already ended");
        match step {
            RecordedStep::Finished(end) => self.decided = Some(end),
            RecordedStep::Advanced => self.advance(),
        }
        Ok(())
    }

    pub(crate) fn advance(&mut self) {
        self.advanced = true;
    }

    pub(crate) fn lost(&mut self) -> Option<Ended> {
        self.phase = if self.decided.is_some() {
            Phase::Finished
        } else {
            Phase::Recovering
        };
        self.decided.clone()
    }

    pub(crate) fn cancel(&mut self) -> bool {
        if !self.cancelled && self.phase != Phase::Finished {
            self.cancelled = true;
            if self.phase == Phase::Waiting {
                self.phase = Phase::Recovering;
            }
            return true;
        }
        false
    }

    pub(crate) fn retry(&mut self) -> Duration {
        self.phase = Phase::Waiting;
        if std::mem::take(&mut self.advanced) {
            self.losses = 0;
        }
        self.losses = self.losses.saturating_add(1);
        match self.losses {
            1 => Duration::ZERO,
            losses => shoal_retry::delay_before(replacement_delays(), losses - 1),
        }
    }

    pub(crate) fn assigned(&mut self) {
        self.attempt += 1;
        if self.phase == Phase::Waiting {
            self.phase = Phase::Running;
        }
    }

    pub(crate) fn finish(&mut self) {
        self.phase = Phase::Finished;
    }
}

fn replacement_delays() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_max_delay(Duration::from_secs(60))
}
