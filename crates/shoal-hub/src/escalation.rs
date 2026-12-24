use std::{collections::HashMap, time::Duration};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{delivery_ids::DeliveryId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::AlertKind,
    approvals::ApprovalRequest,
    hub::{
        directory::{Directory, Listed},
        routing::{Told, ToldAbout, ToldRecord},
    },
    threads::Thread,
};

use crate::{Hub, daemon::Daemon, log, time::UnixTime};
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_store::{Key, Write, watches::Watch};

mod candidates;
use candidates::{Batch, Candidates, Keys};

shoal_store::stored_record! {
    pub(crate) EscalationKind(Escalated) kind hub_escalated_threads {
        fn key(escalated: &Escalated) -> Key {
            escalated.key()
        }

        fn space(escalated: &Escalated) -> Option<SpaceId> {
            Some(escalated.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = EscalationWriter;
    samples = tests::escalations();
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Escalated {
    space_id: SpaceId,
    number: u32,
    created_at: UnixTime,
}

impl Escalated {
    fn key(&self) -> Key {
        let (number, created_at) = (self.number.to_string(), self.created_at.to_string());
        Key::of(&[self.space_id.as_str(), &number, &created_at])
    }
}

const SWEEP: Duration = Duration::from_secs(60);

impl Hub {
    pub(super) async fn escalate_waiting(&self, daemon: &dyn Daemon) {
        let mut stored = self.watch_candidates();
        let mut sweep = tokio::time::interval(SWEEP);
        let mut candidates = Candidates::default();
        let mut rebuild = true;
        loop {
            let keys = tokio::select! {
                _ = sweep.tick() => {
                    let all = candidates.sweep();
                    match stored.drain() {
                        Some(changes) => candidates.affected(self, changes, all),
                        None => Some(all),
                    }
                }
                changes = stored.changed() => candidates.affected(self, changes, Keys::default()),
            };
            let keys = if rebuild { None } else { keys };
            if keys.as_ref().is_some_and(Keys::is_empty) {
                continue;
            }
            let pass = self.escalate_once(daemon, &mut candidates, &mut stored, keys);
            let result = self.slow_record.pass("hub escalation", pass).await;
            rebuild = result.is_err();
            if let Err(error) = result {
                log!("hub: could not pass on what waits for an offline coordinator: {error:#}");
            }
        }
    }

    async fn escalate_once(
        &self,
        daemon: &dyn Daemon,
        candidates: &mut Candidates,
        stored: &mut Watch,
        keys: Option<Keys>,
    ) -> Result<()> {
        let Some(settings) = self.hub_settings(daemon) else {
            return Ok(());
        };
        let mut batch = self.refresh_candidates(candidates, keys).await?;
        if batch.is_empty() {
            return Ok(());
        }
        let Ok(Some((own, directory))) = self.hub_directory(daemon).await else {
            return Ok(());
        };
        if let Some(changes) = stored.drain() {
            let keys = candidates.affected(self, changes, batch.checks());
            batch = self.refresh_candidates(candidates, keys).await?;
        }
        let deciders = Deciders {
            own: &own,
            directory: &directory,
            now: UnixTime::now(),
            after: Duration::from_secs(settings.escalate_after_minutes * 60),
        };
        self.escalate_due(daemon, &deciders, deciders.due(batch))
            .await
    }

    async fn escalate_due(
        &self,
        daemon: &dyn Daemon,
        deciders: &Deciders<'_>,
        batch: Batch,
    ) -> Result<()> {
        let approvals = daemon.approvals();
        for request in batch.requests {
            match deciders.lists(&request) {
                true => approvals.pass_past_decider(&request).await?,
                false => approvals.pass_past_removed_decider(&request).await?,
            }
        }
        for waiting in batch.waiting {
            self.pass_thread_on(daemon, &waiting).await?;
        }
        Ok(())
    }

    async fn pass_thread_on(&self, daemon: &dyn Daemon, waiting: &Waiting) -> Result<()> {
        let thread = &waiting.thread;
        let online = (self
            .deciders_elsewhere(daemon, &thread.space_id, true)
            .await)
            .unwrap_or_else(|error| {
                log!("hub: thread goes to the user: {error:#}");
                Vec::new()
            });
        match online.into_iter().next() {
            Some(above) => {
                let told = Told {
                    above,
                    about: Some(ToldAbout {
                        space: thread.space_id.clone(),
                        name: thread.space.clone(),
                    }),
                    for_user: true,
                    exact: false,
                    past_acting: false,
                    record: ToldRecord::Alert {
                        kind: AlertKind::ThreadPosted,
                        message: thread.notice(),
                        files: Vec::new(),
                        wakes: AlertKind::ThreadPosted.wakes(),
                    },
                    delivery: DeliveryId::generate(),
                };
                self.send_told(daemon, told).await?;
            }
            None => {
                let kind = AlertKind::ThreadPosted;
                let about = About::space(&thread.space, &thread.space_id);
                let alert = NewAlert::shoal(kind, about, thread.notice());
                (daemon.messages().alert(&SpaceId::root(), alert, true)).await?;
            }
        }
        let marker = waiting.escalation();
        self.store
            .write(move |tx| record_escalated(tx, marker))
            .await
    }
}

#[derive(Debug, Clone)]
struct Waiting {
    thread: Thread,
    since: UnixTime,
}

impl Waiting {
    fn of(thread: Thread) -> Option<Self> {
        let since = thread.last_turn()?.created_at;
        thread.is_waiting().then_some(Self { thread, since })
    }

    fn escalation(&self) -> Escalated {
        Escalated {
            space_id: self.thread.space_id.clone(),
            number: self.thread.number.item,
            created_at: self.since,
        }
    }
}

struct Deciders<'a> {
    own: &'a shoal_ids::member_ids::MemberId,
    directory: &'a Directory,
    now: UnixTime,
    after: Duration,
}

impl Deciders<'_> {
    fn due(&self, mut batch: Batch) -> Batch {
        batch.requests.retain(|request| {
            request
                .decider
                .as_ref()
                .is_some_and(|decider| self.unavailable(decider, request.created_at))
        });
        if batch.waiting.is_empty() {
            return batch;
        }
        let offline = offline_since(self.directory, self.now);
        batch.waiting.retain(|waiting| {
            let Some(holder) = waiting.thread.holder.space() else {
                return false;
            };
            offline.get(&holder.id).is_some_and(|since| {
                self.now.duration_since(waiting.since.max(*since)) >= self.after
            })
        });
        batch
    }

    fn listed(&self, id: &SpaceId) -> Option<&Listed> {
        (self.directory.spaces.iter()).find(|listed| &listed.space.id == id)
    }

    /// Whether the directory still lists the decider of `request`, which
    /// gives the walk past it a place in the tree to start from.
    fn lists(&self, request: &ApprovalRequest) -> bool {
        (request.decider.as_ref()).is_some_and(|decider| self.listed(decider).is_some())
    }

    fn unavailable(&self, decider: &SpaceId, created: UnixTime) -> bool {
        let Some(listed) = self.listed(decider) else {
            return true;
        };
        if &listed.machine == self.own {
            return false;
        }
        if !listed.space.agent {
            return true;
        }
        let Some(machine) = self.directory.machine(&listed.machine) else {
            return false;
        };
        (machine.away_since(self.now))
            .is_some_and(|since| self.now.duration_since(created.max(since)) >= self.after)
    }
}

fn offline_since(directory: &Directory, now: UnixTime) -> HashMap<SpaceId, UnixTime> {
    (directory.spaces.iter())
        .filter_map(|listed| {
            let since = directory.machine(&listed.machine)?.away_since(now)?;
            Some((listed.space.id.clone(), since))
        })
        .collect()
}

fn record_escalated(tx: &Write<'_>, marker: Escalated) -> Result<()> {
    tx.put(&EscalationWriter::new(), marker);
    Ok(())
}

#[cfg(test)]
mod tests;
