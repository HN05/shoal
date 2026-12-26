//! A firing's launch, which its run records before it goes out, so that a
//! restart finds it, sends it at most once and ends the run once, as
//! `docs/design/runner.md` (A firing's launch is found again) says.
use std::sync::Arc;

use anyhow::{Result, anyhow};
use shoal_ids::{firing_ids::FiringId, space_ids::SpaceId};
use shoal_protocol::launches::LaunchSource;
use shoal_protocol::triggers::{RunOutcome, TriggerRun};

use super::{
    Configured, continuation,
    firing::{Firing, Ran, failed, run},
    state::{self, FiringLaunch, Launching, Waiting},
};
use crate::{Runner, daemon::Daemon, log, time::UnixTime};

mod decide;

impl Runner {
    pub(super) async fn launch_firing(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        firing: &Firing,
        waiting: Waiting,
    ) -> Result<TriggerRun> {
        let launching = run(firing, RunOutcome::Launching, None);
        let id = self.record_firing(trigger, firing, &launching).await?;
        let dispatched = self.dispatch(daemon, trigger, (id, firing), waiting.clone());
        // Nothing went out once dispatching failed.
        let ran = match dispatched.await {
            Ok(ran) => ran,
            Err(error) => failed(firing, &error).into(),
        };
        (self.settle_launch(trigger, id, Some((&waiting, firing.at)), &ran)).await?;
        Ok(ran.run)
    }

    /// Gives back the request unless the run took it, and takes the firing's
    /// delivery.
    pub(super) async fn record_firing(
        &self,
        trigger: &Configured,
        firing: &Firing,
        run: &TriggerRun,
    ) -> Result<i64> {
        let (scope, name, at, run) = (
            trigger.scope(),
            trigger.name.clone(),
            firing.at,
            run.clone(),
        );
        let taken = firing.item.clone().filter(|_| firing.consumes);
        let delivery = firing.delivery;
        self.store
            .write(move |tx| {
                state::fired(tx, &scope, &name, at);
                if let Some(delivery) = delivery {
                    state::deliveries::forget(tx, delivery);
                }
                if let Some(url) = &taken {
                    state::consumptions::take(tx, &scope, &name, url, at);
                }
                let id = state::record(tx, &scope, &name, &run, None);
                if taken.is_some() {
                    state::consumptions::settle_run(tx, &scope, &name, &run);
                }
                Ok(id)
            })
            .await
    }

    /// Launches under a new firing ID, which the run records first.
    pub(super) async fn launch_trigger(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        (id, firing): (i64, &Firing),
        waiting: Waiting,
    ) -> Result<TriggerRun> {
        let launch = FiringLaunch {
            firing: FiringId::generate(),
            waiting,
        };
        let begun = launch.clone();
        self.store
            .write(move |tx| {
                state::begin_launch(tx, id, &begun);
                Ok(())
            })
            .await?;
        Ok(self.send_launch(daemon, trigger, firing, launch).await)
    }

    async fn send_launch(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        firing: &Firing,
        launch: FiringLaunch,
    ) -> TriggerRun {
        let FiringLaunch {
            firing: id,
            waiting,
        } = launch;
        let source = LaunchSource::Trigger {
            name: trigger.name.clone(),
            firing: id,
        };
        match daemon
            .clone()
            .launches()
            .launch(waiting.launch, source)
            .await
        {
            Ok(space) => started(firing, space),
            Err(error) => failed(firing, &error),
        }
    }

    /// Gives back the request a run that did not take it took.
    pub(super) async fn settle_launch(
        &self,
        trigger: &Configured,
        id: i64,
        launched: Option<(&Waiting, UnixTime)>,
        ran: &Ran,
    ) -> Result<()> {
        let kept = launched.map(|(waiting, at)| {
            let subject = continuation::kept_subject(trigger, &waiting.launch);
            let expires_at = at + trigger.trigger.key_window.duration();
            decide::kept(&ran.run, (waiting.key.clone(), expires_at), subject)
        });
        let decide::Kept { key, subject } = kept.unwrap_or_default();
        let (scope, name) = (trigger.scope(), trigger.name.clone());
        let (run, waiting) = (ran.run.clone(), ran.waiting.clone());
        self.store
            .write(move |tx| {
                if let Some(settled) = state::settle(tx, id, &run, waiting.as_ref()) {
                    state::consumptions::settle_run(tx, &scope, &name, &settled);
                }
                if let Some((key, expires_at)) = &key {
                    state::keep_key(tx, &scope, &name, key, *expires_at);
                }
                if let Some((subject, space)) = &subject {
                    state::keep_subject(tx, &scope, &name, subject, space);
                }
                Ok(())
            })
            .await
    }

    /// A pass fires them once it can tell what their launches did.
    pub(super) async fn recovered_triggers(
        &self,
        daemon: &Arc<dyn Daemon>,
        triggers: Vec<Configured>,
        now: UnixTime,
    ) -> Vec<Configured> {
        let mut recovered = Vec::with_capacity(triggers.len());
        for trigger in triggers {
            match self.recover_launches(daemon, &trigger, now).await {
                Ok(()) => recovered.push(trigger),
                Err(error) => log!(
                    "{} did not fire: its launch is unknown: {error:#}",
                    trigger.label()
                ),
            }
        }
        recovered
    }

    pub(super) async fn recover_launches(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        now: UnixTime,
    ) -> Result<()> {
        let (scope, name) = (trigger.scope(), trigger.name.clone());
        for launching in state::launching(&self.store.state(), &scope, &name) {
            self.recover_launch(daemon, trigger, launching, now).await?;
        }
        Ok(())
    }

    /// The run ends started in the space its firing's launch opened, else by
    /// sending that launch now, or failed when Shoal stopped before the run
    /// recorded a launch.
    async fn recover_launch(
        &self,
        daemon: &Arc<dyn Daemon>,
        trigger: &Configured,
        launching: Launching,
        now: UnixTime,
    ) -> Result<()> {
        let Launching { id, run, launch } = launching;
        let firing = Firing::recorded(&run);
        let Some(launch) = launch else {
            let error = anyhow!("Shoal stopped before the firing recorded its launch");
            let ran = failed(&firing, &error).into();
            return self.settle_launch(trigger, id, None, &ran).await;
        };
        let found = daemon.clone().launches();
        let run = match found.firing_launch(&launch.firing).await? {
            Some(space) => started(&firing, space),
            None => (self.send_launch(daemon, trigger, &firing, launch.clone())).await,
        };
        let launched = Some((&launch.waiting, now));
        self.settle_launch(trigger, id, launched, &run.into()).await
    }
}

fn started(firing: &Firing, space: SpaceId) -> TriggerRun {
    TriggerRun {
        space_id: Some(space),
        ..run(firing, RunOutcome::Started, None)
    }
}

#[cfg(test)]
mod tests;
