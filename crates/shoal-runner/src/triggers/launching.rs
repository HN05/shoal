//! A firing's launch, which its run records before it goes out.
use std::sync::Arc;

use anyhow::Result;
use shoal_ids::{firing_ids::FiringId, space_ids::SpaceId};
use shoal_protocol::launches::LaunchSource;
use shoal_protocol::triggers::{RunOutcome, TriggerRun};

use super::{
    Configured, continuation,
    firing::{Firing, Ran, failed, run},
    state::{self, FiringLaunch, Waiting},
};
use crate::{Runner, daemon::Daemon, time::UnixTime};

mod decide;

impl Runner {
    /// Launch what `waiting` names for `firing`, whose run records that it
    /// launches before anything goes out: the run it ended in.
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

    /// Record `run` of `firing`, with the firing and the request it takes
    /// and, unless the run took it, gives back: the run's ID.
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
        self.store
            .write(move |tx| {
                state::fired(tx, &scope, &name, at);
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

    /// Launch what `waiting` names for the run `id` of `firing`, as a new
    /// firing ID the run records first: the run it ended in.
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

    /// Launch `launch` as the user, from its firing: the run of `firing`
    /// it ended in.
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

    /// Record how the launching run `id` ended, as `ran` did, with what
    /// it keeps of `launched`, its launch at a time: its key and the
    /// space it opened for its subject. Gives back the request a run that
    /// did not take it took.
    pub(super) async fn settle_launch(
        &self,
        trigger: &Configured,
        id: i64,
        launched: Option<(&Waiting, UnixTime)>,
        ran: &Ran,
    ) -> Result<()> {
        let kept = launched.map(|(waiting, at)| {
            let subject = continuation::started_subject(trigger, &waiting.launch);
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

}

/// The run of `firing` that started `space`.
fn started(firing: &Firing, space: SpaceId) -> TriggerRun {
    TriggerRun {
        space_id: Some(space),
        ..run(firing, RunOutcome::Started, None)
    }
}

#[cfg(test)]
mod tests;
