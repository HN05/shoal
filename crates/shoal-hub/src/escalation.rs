use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{delivery_ids::DeliveryId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::AlertKind,
    approvals::DecisionStatus,
    hub::{
        directory::Directory,
        routing::{Told, ToldAbout, ToldRecord},
    },
    threads::Thread,
};

use crate::{Hub, daemon::Daemon, log, time::UnixTime};
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_store::{Key, State, Write};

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

const SETTLE: Duration = Duration::from_secs(1);

impl Hub {
    pub(super) async fn escalate_waiting(&self, daemon: &dyn Daemon) {
        let mut stored = self.store.watch_changes();
        let mut sweep = tokio::time::interval(SWEEP);
        loop {
            tokio::select! {
                _ = sweep.tick() => {}
                changed = stored.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    tokio::time::sleep(SETTLE).await;
                    stored.borrow_and_update();
                }
            }
            if let Err(error) = self
                .slow_record
                .pass("hub escalation", self.escalate_once(daemon))
                .await
            {
                log!("hub: could not pass on what waits for an offline coordinator: {error:#}");
            }
        }
    }

    async fn escalate_once(&self, daemon: &dyn Daemon) -> Result<()> {
        let Some(settings) = self.hub_settings(daemon) else {
            return Ok(());
        };
        let after = Duration::from_secs(settings.escalate_after_minutes * 60);
        // Not in a hub, or cut off from it, a machine cannot tell who is
        // offline.
        let Ok(Some((own, directory))) = self.hub_directory(daemon).await else {
            return Ok(());
        };
        let now = UnixTime::now();
        let deciders = Deciders {
            own: &own,
            directory: &directory,
            now,
            after,
        };
        for request in daemon.approvals().approval_requests(None).await? {
            let Some(decider) = request.decider.as_ref() else {
                continue;
            };
            // This machine's own rules cover a decider here, which the hub
            // may not list yet.
            if request.status != DecisionStatus::Pending
                || daemon.spaces().find_space(decider).await?.is_some()
            {
                continue;
            }
            if deciders.unavailable(decider, request.created_at) {
                daemon.approvals().pass_past_decider(&request).await?;
            }
        }
        let offline = offline_since(&directory, now);
        let waited = |created: UnixTime, decider: &SpaceId| {
            (offline.get(decider))
                .is_some_and(|since| now.duration_since(created.max(*since)) >= after)
        };
        let waiting: Vec<Waiting> = (daemon.threads().open_threads().await?.into_iter())
            .filter_map(Waiting::of)
            .collect();
        let kept = waiting.clone();
        self.store
            .write(move |tx| forget_answered(tx, &kept))
            .await?;
        for waiting in waiting {
            let Some(holder) = waiting.thread.holder.space() else {
                continue;
            };
            if waited(waiting.since, &holder.id) && !self.escalated(&waiting) {
                self.pass_thread_on(daemon, &waiting).await?;
            }
        }
        Ok(())
    }

    async fn pass_thread_on(&self, daemon: &dyn Daemon, waiting: &Waiting) -> Result<()> {
        let thread = &waiting.thread;
        let online = self
            .deciders_elsewhere(daemon, &thread.space_id, true)
            .await;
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
                    record: ToldRecord::Alert {
                        kind: AlertKind::ThreadPosted,
                        message: thread.notice(),
                        files: Vec::new(),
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
        let waiting = waiting.clone();
        self.store
            .write(move |tx| record_escalated(tx, &waiting))
            .await
    }

    fn escalated(&self, waiting: &Waiting) -> bool {
        let key = waiting.escalation().key();
        (self.store.state()).get::<EscalationKind>(&key).is_some()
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
    fn unavailable(&self, decider: &SpaceId, created: UnixTime) -> bool {
        let listed = (self.directory.spaces.iter()).find(|listed| &listed.space.id == decider);
        let Some(listed) = listed else {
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

fn record_escalated(tx: &Write<'_>, waiting: &Waiting) -> Result<()> {
    tx.put(&EscalationWriter::new(), waiting.escalation());
    Ok(())
}

fn forget_answered(tx: &Write<'_>, waiting: &[Waiting]) -> Result<()> {
    let waiting: HashSet<_> = waiting.iter().map(Waiting::escalation).collect();
    for answered in escalations(&tx.state()).difference(&waiting) {
        tx.remove(&EscalationWriter::new(), &answered.key());
    }
    Ok(())
}

fn escalations(state: &State) -> HashSet<Escalated> {
    state.all::<EscalationKind>().cloned().collect()
}

#[cfg(test)]
mod tests;
