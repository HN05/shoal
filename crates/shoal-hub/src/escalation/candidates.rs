use std::collections::{HashMap, HashSet};

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::approvals::ApprovalRequest;
use shoal_store::{
    Key, Read, State,
    kinds::Kind,
    space_records::{ChangedIdentity, SpaceKind},
    spaces,
    thread_numbers::ThreadNumberKind,
    watches::{Changes, Interest, Watch},
};

use super::{EscalationKind, EscalationWriter, Waiting};
use crate::{Hub, daemon::WaitingRecords};

#[derive(Default)]
pub(super) struct Candidates {
    requests: HashSet<Key>,
    threads: HashMap<i64, Key>,
    turns: HashMap<Key, i64>,
}

#[derive(Default)]
pub(super) struct Keys {
    requests: HashSet<Key>,
    threads: HashSet<i64>,
}

impl Keys {
    fn include_space(&mut self, records: &dyn WaitingRecords, state: &State, space: SpaceId) {
        self.requests.extend(records.decided_by(state, &space));
        self.threads
            .extend(records.threads_involving(state, &space));
    }

    pub(super) fn is_empty(&self) -> bool {
        self.requests.is_empty() && self.threads.is_empty()
    }
}

impl Hub {
    pub(super) fn watch_candidates(&self) -> Watch {
        let mut interests = self.records.waiting().interests();
        interests.push(Interest::all::<ChangedIdentity>());
        interests.push(Interest::all::<EscalationKind>());
        self.store.watch_records(interests)
    }

    pub(super) async fn refresh_candidates(
        &self,
        candidates: &mut Candidates,
        keys: Option<Keys>,
    ) -> Result<Batch> {
        let records = self.records.clone();
        let mut index = std::mem::take(candidates);
        let (updated, batch, answered) = self
            .store
            .read(move |read| {
                let mut batch = Batch::read(records.waiting(), read, keys.as_ref())?;
                let answered = index.update(keys, &mut batch, read.state());
                Ok((index, batch, answered))
            })
            .await?;
        *candidates = updated;
        if !answered.0.is_empty() {
            self.store.write(move |tx| answered.forget(tx)).await?;
        }
        Ok(batch)
    }
}

pub(super) struct Batch {
    pub(super) requests: Vec<ApprovalRequest>,
    pub(super) waiting: Vec<Waiting>,
}

impl Batch {
    fn read(
        records: &dyn WaitingRecords,
        read: &Read<'_>,
        selected: Option<&Keys>,
    ) -> Result<Self> {
        let state = read.state();
        let mut requests = records.pending_requests(read, selected.map(|keys| &keys.requests))?;
        requests.retain(|request| {
            request
                .decider
                .as_ref()
                .is_some_and(|id| !spaces::exists(state, id))
        });
        let threads = records.waiting_threads(read, selected.map(|keys| &keys.threads))?;
        let waiting = threads.into_iter().filter_map(Waiting::of).collect();
        Ok(Self { requests, waiting })
    }

    pub(super) fn is_empty(&self) -> bool {
        self.requests.is_empty() && self.waiting.is_empty()
    }

    pub(super) fn checks(&self) -> Keys {
        Keys {
            requests: self
                .requests
                .iter()
                .map(|r| Key::new(r.key.as_str()))
                .collect(),
            threads: self.waiting.iter().map(|w| w.thread.id).collect(),
        }
    }
}

impl Candidates {
    pub(super) fn sweep(&self) -> Keys {
        Keys {
            requests: self.requests.clone(),
            threads: self.threads.keys().copied().collect(),
        }
    }

    pub(super) fn affected(&self, hub: &Hub, changes: Changes, mut keys: Keys) -> Option<Keys> {
        let Changes::Keys(changes) = changes else {
            return None;
        };
        let state = hub.store.state();
        for (kind, key) in changes {
            match kind {
                SpaceKind::NAME => keys.include_space(
                    hub.records.waiting(),
                    &state,
                    SpaceId::from(key.as_str().to_owned()),
                ),
                ThreadNumberKind::NAME => {
                    keys.threads
                        .insert(key.as_str().parse().expect("thread ID"));
                }
                EscalationKind::NAME => {
                    if state.get::<EscalationKind>(&key).is_none() {
                        keys.threads.extend(self.turns.get(&key));
                    }
                }
                _ => {
                    keys.requests.insert(key);
                }
            }
        }
        Some(keys)
    }

    fn update(&mut self, keys: Option<Keys>, batch: &mut Batch, state: &State) -> Answered {
        let previous = match keys {
            None => {
                *self = Self::default();
                state
                    .all::<EscalationKind>()
                    .map(|marker| marker.key())
                    .collect()
            }
            Some(keys) => self.remove(keys),
        };
        self.requests.extend(
            batch
                .requests
                .iter()
                .map(|request| Key::new(request.key.as_str())),
        );
        for waiting in &batch.waiting {
            let key = waiting.escalation().key();
            self.threads.insert(waiting.thread.id, key.clone());
            self.turns.insert(key, waiting.thread.id);
        }
        batch.waiting.retain(|w| {
            w.thread.holder.space().is_some()
                && state.get::<EscalationKind>(&w.escalation().key()).is_none()
        });
        Answered(
            previous
                .into_iter()
                .filter(|key| {
                    !self.turns.contains_key(key) && state.get::<EscalationKind>(key).is_some()
                })
                .collect(),
        )
    }

    fn remove(&mut self, keys: Keys) -> HashSet<Key> {
        for key in keys.requests {
            self.requests.remove(&key);
        }
        let mut previous = HashSet::new();
        for id in keys.threads {
            if let Some(key) = self.threads.remove(&id) {
                self.turns.remove(&key);
                previous.insert(key);
            }
        }
        previous
    }
}

struct Answered(Vec<Key>);

impl Answered {
    fn forget(self, tx: &shoal_store::Write<'_>) -> Result<()> {
        for key in self.0 {
            tx.remove(&EscalationWriter::new(), &key);
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests;
