use shoal_daemon_base::callers::Caller;
use shoal_daemon_base::claims::{Claim, ClaimKind};
use shoal_store::{State, Write, operations::OperationId};
use std::{
    collections::{HashMap, HashSet},
    convert::Infallible,
    future::Future,
    time::Duration,
};

use tokio::time::Instant;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::{
        availability::Availability,
        link::{Call, Reply},
    },
    model::Space,
    state::{AgentState, WorkspaceState},
};

use crate::{Hub, daemon::Daemon, log, session::Calls, time::UnixTime};

mod decide;
mod schedule;

use decide::{Conditions, Event, Look, look};
use schedule::{HeldBack, Wakes};
pub(crate) use states::Sends;
#[cfg(test)]
pub(crate) use states::sends_samples;
pub(super) use states::{sent_state, unsent};

impl Hub {
    pub(crate) async fn keep_packaging(&self, daemon: &dyn Daemon, calls: &Calls) -> Infallible {
        let mut wakes = Wakes::new(
            daemon.signals().watch_agents(),
            self.risk.watch(),
            self.reported.watch(),
        );
        let mut turns = HashMap::new();
        // The availability changes counted at its last forgetting, since the
        // hub may drop packages while the machine is `always_on`.
        let mut synced = None;
        loop {
            let woke = wakes.next().await;
            let changes = self.member.availability_changes();
            let intermittent = self.member.has_availability(Availability::Intermittent);
            if self.risk.causes().going || !intermittent {
                wakes.release();
                continue;
            }
            let resynced = synced != Some(changes)
                && self
                    .slow_record
                    .pass(
                        "hub package resync",
                        self.forget_packages_the_hub_lacks(calls),
                    )
                    .await;
            if resynced {
                synced = Some(changes);
            }
            let at_risk = self.at_risk();
            let every_space = wakes.every_space(woke, at_risk, Instant::now()) || resynced;
            let looked = (every_space, !at_risk);
            let changed = self.package_changed(daemon, calls, looked, &mut turns);
            let held = self.slow_record.pass("hub packages", changed).await;
            wakes.held_back(held, every_space);
        }
    }

    /// What this machine sent of a space another machine took over stays,
    /// for the retirement that compares its copy with it.
    pub(super) async fn forget_packages_the_hub_lacks(&self, calls: &Calls) -> bool {
        let lacking = match calls.call(Call::PackagesLacking).await {
            Ok(Reply::PackagesLacking(lacking)) => lacking,
            Ok(reply) => {
                log!("hub: the hub answered with an unexpected {reply:?}");
                return false;
            }
            Err(error) => {
                log!("hub: could not ask which packages the hub keeps: {error:#}");
                return false;
            }
        };
        let now = UnixTime::now();
        let forgotten = self
            .store
            .write(move |tx| states::lacking(tx, &lacking, now));
        match forgotten.await {
            Ok(()) => true,
            Err(error) => {
                log!("hub: could not forget the packages the hub lacks: {error:#}");
                false
            }
        }
    }

    async fn package_changed(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
        (every_space, spaced): (bool, bool),
        turns: &mut HashMap<SpaceId, UnixTime>,
    ) -> HeldBack {
        match self.spaces_to_package(daemon, every_space, turns).await {
            Ok(spaces) => (self.send_changed_packages(daemon, calls, spaces, spaced)).await,
            Err(error) => {
                log!("hub: could not look at the spaces to send: {error:#}");
                HeldBack::default()
            }
        }
    }

    async fn spaces_to_package(
        &self,
        daemon: &dyn Daemon,
        every_space: bool,
        turns: &mut HashMap<SpaceId, UnixTime>,
    ) -> Result<Vec<Space>> {
        let spaces = daemon.spaces().listed_spaces(Caller::root()).await?;
        let spaces = self.packaged(daemon, spaces).await;
        Ok((spaces.into_iter())
            .filter(|space| {
                let idle = space.space_state.agent.turn() == Some(AgentState::Idle);
                let ended = (space.agent_state.as_ref())
                    .filter(|_| idle)
                    .map(|status| status.since);
                let new = ended.is_some_and(|ended| turns.get(&space.id) != Some(&ended));
                if let Some(ended) = ended {
                    turns.insert(space.id.clone(), ended);
                }
                every_space || new
            })
            .collect())
    }

    async fn send_changed_packages(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
        spaces: Vec<Space>,
        spaced: bool,
    ) -> HeldBack {
        let now = UnixTime::now();
        let mut sending = Vec::new();
        let mut due: Option<Duration> = None;
        let mut unlisted = HashSet::new();
        for space in spaces {
            match self.look_at_package(daemon, &space, now, spaced).await {
                Ok(Look::Current | Look::Sending) => {}
                Ok(Look::Send(state)) => sending.push((space, state)),
                Ok(Look::Wait(wait)) => due = Some(due.map_or(wait, |due| due.min(wait))),
                Ok(Look::Unlisted) => {
                    unlisted.insert(space.id);
                }
                Err(error) => log!(
                    "hub: could not tell whether {} changed since its package: {error:#}",
                    space.name
                ),
            }
        }
        let sends =
            (sending.iter()).map(|(space, state)| self.send_package(daemon, calls, space, state));
        let sent = futures_util::future::join_all(sends).await;
        let due = decide::retry_due(due, sent.contains(&false));
        HeldBack {
            due: due.map(|wait| Instant::now() + wait),
            unlisted,
        }
    }

    async fn look_at_package(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        now: UnixTime,
        spaced: bool,
    ) -> Result<Look> {
        let state = daemon.packages().package_state(space).await?;
        let listed = self.reported.lists(&space.id);
        let at = Conditions { spaced, listed };
        self.record_look(&space.id, state, now, at).await
    }

    async fn record_look(
        &self,
        id: &SpaceId,
        state: String,
        now: UnixTime,
        at: Conditions,
    ) -> Result<Look> {
        let id = id.clone();
        let look = move |tx: &Write<'_>| {
            let looked = Event::Looked { state: &state, now };
            let standing = states::change(tx, &id, looked)?;
            Ok(look(&standing, state, now, at))
        };
        self.store.write(look).await
    }

    async fn send_package(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
        space: &Space,
        state: &str,
    ) -> bool {
        let delivered = self.deliver_package(daemon, calls, space);
        let sent = self.upload(&space.id, state, delivered).await;
        if let Err(error) = &sent {
            log!(
                "hub: could not send the package of {}: {error:#}",
                space.name
            );
        }
        sent.is_ok()
    }

    /// Records the send before `deliver` starts.
    pub(super) async fn upload<T>(
        &self,
        id: &SpaceId,
        state: &str,
        deliver: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let (_upload, operation) = self.try_upload(id).await?;
        let delivered = deliver.await;
        let (id, state, kept) = (id.clone(), state.to_owned(), delivered.is_ok());
        let ended = self.store.write(move |tx| {
            let event = match kept {
                true => Event::Kept { state: &state },
                false => Event::Failed,
            };
            states::end(tx, &id, operation, event)
        });
        let ended = ended.await;
        let delivered = delivered?;
        ended?;
        Ok(delivered)
    }

    /// A shutdown's or a hand-over's final package waits for an upload under
    /// way, so it arrives last whatever the second its build time names.
    async fn try_upload(&self, id: &SpaceId) -> Result<(Claim, OperationId)> {
        let upload = self.claim(ClaimKind::PackageUpload, id.as_str()).await?;
        let (id, claim, now) = (id.clone(), upload.id(), UnixTime::now());
        let began = move |tx: &Write<'_>| states::begin(tx, &id, now, claim);
        let operation = self.store.write(began).await?;
        Ok((upload, operation))
    }

    async fn deliver_package(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
        space: &Space,
    ) -> Result<()> {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("package.shoal");
        let built_at = UnixTime::now();
        let packaged = daemon.packages().write_package(space, &file).await?;
        let start = match daemon.packages().package_start(space, &packaged).await {
            Ok(start) => Some(start),
            Err(error) => {
                log!(
                    "hub: no machine can continue {} from its package: {error:#}",
                    space.name
                );
                None
            }
        };
        let keep = Call::Keep {
            space: space.id.clone(),
            built_at,
            start: start.clone(),
        };
        let (mut kept, mut package) = calls.duplex(keep).await?;
        package.write_file(&file).await?;
        package.end(None).await;
        // The hub ends its side once it kept the package, with why not.
        while kept.next().await?.is_some() {}
        Ok(())
    }
}

impl Hub {
    pub(super) async fn send_current_packages(
        &self,
        daemon: &dyn Daemon,
        calls: &Calls,
        spaces: Vec<Space>,
        every: bool,
    ) {
        let sends = spaces.iter().map(|space| async move {
            if !self.listed_on_hub(&space.id).await {
                return log!(
                    "hub: the hub does not list {} under this machine, so it would refuse its package",
                    space.name
                );
            }
            let state = match daemon.packages().package_state(space).await {
                Ok(state) => state,
                Err(error) => {
                    return log!(
                        "hub: could not tell whether {} changed since its package: {error:#}",
                        space.name
                    );
                }
            };
            let sent = sent_state(&self.store.state(), &space.id);
            if every || sent.ok().flatten().as_ref() != Some(&state) {
                self.send_package(daemon, calls, space, &state).await;
            }
        });
        futures_util::future::join_all(sends).await;
    }

    async fn listed_on_hub(&self, id: &SpaceId) -> bool {
        self.reported.lists(id) || self.listed(id).await
    }

    /// On an intermittent machine, since when the hub's package of the
    /// space `id` lacks its changes.
    pub(crate) fn unsent_since(&self, state: &State, id: &SpaceId) -> Result<Option<UnixTime>> {
        if !self.member.has_availability(Availability::Intermittent) {
            return Ok(None);
        }
        states::unsent_since(state, id)
    }
}

impl Hub {
    /// Those of `spaces` that packages hold.
    pub(super) async fn packaged(&self, daemon: &dyn Daemon, spaces: Vec<Space>) -> Vec<Space> {
        let recording = self.recording_here().await;
        let preparing =
            (daemon.packages().carried_preparations(&spaces).await).unwrap_or_else(|error| {
                log!("hub: could not tell which preparations packages carry: {error:#}");
                HashSet::new()
            });
        (spaces.into_iter())
            .filter(|space| packages_hold(space, (&recording, &preparing)))
            .collect()
    }
}

/// Recovery records a pooled claim's space in `recording` again from the
/// hub's grant. A workspace still preparing goes once a package carries
/// its preparation, as `preparing` says.
pub(super) fn packages_hold(
    space: &Space,
    (recording, preparing): (&HashSet<SpaceId>, &HashSet<SpaceId>),
) -> bool {
    packageable(space, preparing) && !recording.contains(&space.id)
}

fn packageable(space: &Space, preparing: &HashSet<SpaceId>) -> bool {
    space.task().is_none()
        && space.worktree().is_none_or(|worktree| {
            worktree.state == WorkspaceState::Ready || preparing.contains(&space.id)
        })
}

mod states;
#[cfg(test)]
mod tests;
