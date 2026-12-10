//! The loop that fires timer triggers and launches the queued runs whose
//! wait ended.
use std::{sync::Arc, time::Duration};

use anyhow::Result;
use shoal_core::triggers::{Source, timer::Timer};
use shoal_protocol::triggers::{RunOrigin, RunOutcome, TriggerRun};

use super::{Configured, firing::Firing, state};
use crate::{Runner, daemon::Daemon, log, time::UnixTime};

/// The longest the loop sleeps: a sleeping machine stops its clock for
/// timers but not for the wall clock, which the loop reads again after it.
const MAX_SLEEP: Duration = Duration::from_secs(30);

pub async fn run(runner: Arc<Runner>, daemon: Arc<dyn Daemon>) {
    loop {
        let passed = runner.trigger_pass(&daemon, UnixTime::now());
        let next = runner.slow_record.pass("triggers", passed).await;
        let sleep = next.map_or(MAX_SLEEP, |next| next.duration_since(UnixTime::now()));
        tokio::select! {
            _ = tokio::time::sleep(sleep.clamp(Duration::from_secs(1), MAX_SLEEP)) => {}
            _ = runner.triggers.wake.notified() => {}
        }
    }
}

impl Runner {
    /// Settle the runs a restart left launching, then launch every queued
    /// run whose wait ended, fire every active timer trigger whose time
    /// came by `now`, and, once an interval has passed since they last did,
    /// the polling triggers; returns the next time a timer comes.
    pub(super) async fn trigger_pass(
        &self,
        daemon: &Arc<dyn Daemon>,
        now: UnixTime,
    ) -> Option<UnixTime> {
        let _firing = match self.claim_firing().await {
            Ok(claim) => claim,
            Err(error) => {
                log!("triggers not fired: {error:#}");
                return None;
            }
        };
        let mut next: Option<UnixTime> = None;
        let fires_global = daemon.settings().acts_on_global_config();
        let mut triggers = self.configured_triggers(&**daemon).await;
        triggers.retain(|trigger| trigger.repository.is_some() || fires_global);
        let triggers = self.recovered_triggers(daemon, triggers, now).await;
        for trigger in &triggers {
            // A queued run whose wait ended launches before a new firing,
            // which then meets it as the trigger's last run.
            if let Err(error) = self.launch_queued(daemon, trigger, now).await {
                log!(
                    "the queued run of {} did not launch: {error:#}",
                    trigger.label()
                );
            }
            let fired = match &trigger.trigger.source {
                Source::Timer(timer) => self.fire_due(daemon, trigger, timer, now).await,
                // The webhook listener fires them as requests arrive.
                Source::Webhook(_) => Ok(None),
                // They fire below, once their issues and PRs are read.
                Source::UnownedIssue(_) | Source::PullRequest(_) => Ok(None),
            };
            match fired {
                Ok(Some(time)) => next = Some(next.map_or(time, |next| next.min(time))),
                Ok(None) => {}
                Err(error) => log!("{} did not fire: {error:#}", trigger.label()),
            }
        }
        if self.triggers.poll_due(now) {
            self.fire_unowned_issues(daemon, &triggers, now).await;
            self.fire_pull_requests(daemon, &triggers, now).await;
        }
        next
    }

    /// Fire the timer `trigger` for the newest of its times that came by
    /// `now`, once, when it is within `catch_up`, recording the older ones
    /// as skipped; returns its next time while it is active.
    async fn fire_due(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        timer: &Timer,
        now: UnixTime,
    ) -> Result<Option<UnixTime>> {
        let state = self.trigger_state(trigger, now).await?;
        if state.paused {
            return Ok(None);
        }
        let Some(due) = timer.due(state.counted_from, state.last_fired_at, now) else {
            return Ok(Some(timer.next(state.counted_from, state.last_fired_at)));
        };
        // Counted before it fires, so a crash while it launches never fires
        // the same time again.
        self.skip_missed(trigger, due.skipped, due.counted_to)
            .await?;
        if let Some(scheduled) = due.fire {
            let input = (timer.input(&trigger.name, scheduled, now, Some(state.previous()))).into();
            let firing = Firing {
                origin: RunOrigin::Source,
                input,
                at: now,
                item: None,
                consumes: false,
            };
            self.fire_trigger(daemon, trigger, firing).await?;
        }
        let state = self.trigger_state(trigger, now).await?;
        Ok(Some(timer.next(state.counted_from, state.last_fired_at)))
    }

    /// Count the trigger's times from `counted_to`, recording the times
    /// `skipped` names, too old to catch up, as one skipped run.
    async fn skip_missed(
        &self,
        trigger: &Configured,
        skipped: Option<(UnixTime, UnixTime)>,
        counted_to: UnixTime,
    ) -> Result<()> {
        let (scope, name) = (trigger.scope(), trigger.name.clone());
        let skipped = skipped.map(|(first, last)| missed_run(first, last));
        self.store
            .write(move |tx| {
                if let Some(run) = &skipped {
                    state::record(tx, &scope, &name, run, None);
                }
                state::count_from(tx, &scope, &name, counted_to);
                Ok(())
            })
            .await
    }

    /// Launch the trigger's queued run once the agent it waits for stopped,
    /// unless the trigger is paused, which holds it until it resumes.
    async fn launch_queued(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        now: UnixTime,
    ) -> Result<()> {
        if self.trigger_state(trigger, now).await?.paused {
            return Ok(());
        }
        let (scope, name) = (trigger.scope(), trigger.name.clone());
        let queued = state::queued(&self.store.state(), &scope, &name);
        let Some(queued) = queued else {
            return Ok(());
        };
        if self.still_running(&**daemon, &queued.waits_for).await? {
            return Ok(());
        }
        let firing = Firing {
            origin: RunOrigin::Source,
            input: Default::default(),
            at: now,
            item: None,
            consumes: false,
        };
        let launch = (queued.id, &firing);
        let run = (self.launch_trigger(daemon, trigger, launch, queued.waiting.clone())).await?;
        let launched = Some((&queued.waiting, now));
        (self.settle_launch(trigger, queued.id, launched, &run.into())).await
    }

    /// The runtime state of `trigger`, recorded as new at `now` the first
    /// time it is read.
    pub(super) async fn trigger_state(
        &self,
        trigger: &Configured,
        now: UnixTime,
    ) -> Result<state::State> {
        let (scope, name) = (trigger.scope(), trigger.name.clone());
        self.store
            .write(move |tx| Ok(state::state(tx, &scope, &name, now)))
            .await
    }
}

/// The skipped run that records the times from `first` to `last`, missed
/// beyond `catch_up`.
fn missed_run(first: UnixTime, last: UnixTime) -> TriggerRun {
    let reason = match first == last {
        true => format!("missed {}, beyond catch_up", first.local_minutes()),
        false => format!(
            "missed the times from {} to {}, beyond catch_up",
            first.local_minutes(),
            last.local_minutes()
        ),
    };
    TriggerRun {
        at: first,
        origin: RunOrigin::Source,
        outcome: RunOutcome::Skipped,
        reason: Some(reason),
        space_id: None,
        queue_entry: None,
        item: None,
    }
}
