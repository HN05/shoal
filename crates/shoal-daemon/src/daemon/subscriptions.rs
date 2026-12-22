//! Subscriptions, which `docs/design/daemon.md` describes. A subscription
//! holds an operation guard only while it writes, so a daemon restart
//! closes it between writes and the client subscribes again.
mod logs;
mod open_items;
mod others;
mod sight;

use shoal_protocol::scope_tokens::ScopeToken;
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
    time::Duration,
};

use anyhow::Result;
use tokio::net::{UnixStream, unix::OwnedWriteHalf};
use tokio::sync::broadcast::{self, error::RecvError, error::TryRecvError};

use super::{
    Manager,
    answer::{self, OperationGuard},
    log,
    scope::Caller,
    view::Current,
};
use crate::protocol::{Body, ErrorCode, Response};
use open_items::OpenItemFollows;
use others::{Others, Records};
use shoal_daemon_base::slow_record::Unit;
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::subscriptions::changes::{Change, Changes};
use shoal_protocol::subscriptions::replica::{CopyKey, Replica};
use shoal_protocol::{log::LogTopic, slow_units::UnitKind, subscriptions::records::Topic};
use shoal_store::watches::Watch;
use sight::Sight;

/// Lets a burst of changes settle into one batch of sends, each of a
/// record's latest value.
const SETTLE: Duration = Duration::from_millis(200);

/// What a subscription asks for: its topics, a space's log, and the
/// repositories whose open items it follows.
pub(super) struct Asked {
    pub topics: Vec<Topic>,
    pub log: Option<LogTopic>,
    pub open_items: Vec<RepositoryId>,
}

/// Who subscribes: the caller, and the scope token it sent, which must
/// stay valid for as long as the subscription runs.
pub(super) struct Subscriber {
    pub manager: Arc<Manager>,
    pub caller: Caller,
    pub keeper: Option<shoal_protocol::hub::Machine>,
    pub scope: Option<ScopeToken>,
}

/// The view's records of `topics` that `caller` sees now, as of the
/// view's records `current`, which it returns with what the caller sees,
/// and the spaces too when `others` follows open items, which name them.
async fn seen(
    manager: &Arc<Manager>,
    caller: &Caller,
    topics: &HashSet<Topic>,
    others: &Others,
) -> Result<(Arc<Current>, Sight, Replica)> {
    let current = manager.view.current().await?;
    let sight = Sight::load(manager, caller, topics, others.follows_items()).await?;
    let mut records = Replica::default();
    records.resync(&current.records, &sight);
    Ok((current, sight, records))
}

/// What a subscription sent: the view's records its caller saw, and the
/// records of its log and open items, which the view lacks.
#[derive(Clone)]
struct Sent {
    sight: Sight,
    records: Replica,
    others: Records,
}

/// The view's changes a subscription has yet to send.
#[derive(Default)]
struct Pending {
    keys: HashSet<CopyKey>,
    /// Whether it missed some, so it must compare everything it sent.
    lagged: bool,
    /// Whether its log or open items may have changed.
    others: bool,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.keys.is_empty() && !self.lagged && !self.others
    }

    fn receive(&mut self, received: Result<Arc<Changes>, RecvError>) -> Result<()> {
        match received {
            Ok(changes) => self.add(&changes),
            Err(RecvError::Lagged(_)) => self.lagged = true,
            Err(RecvError::Closed) => anyhow::bail!("the view stopped"),
        }
        Ok(())
    }

    fn add(&mut self, changes: &Changes) {
        let machine = changes.machine.as_ref();
        let keys = (changes.changes.iter()).map(|change| CopyKey::new(machine, change.key()));
        self.keys.extend(keys);
        self.others = true;
    }

    /// Take every change received since, without waiting.
    fn drain(&mut self, changes: &mut broadcast::Receiver<Arc<Changes>>) {
        loop {
            match changes.try_recv() {
                Ok(changes) => self.add(&changes),
                Err(TryRecvError::Lagged(_)) => self.lagged = true,
                Err(TryRecvError::Empty | TryRecvError::Closed) => return,
            }
        }
    }
}

impl Subscriber {
    /// Send the snapshot of what `asked` asks for under `startup`, then
    /// each change.
    pub(super) async fn run(
        self,
        stream: UnixStream,
        id: u64,
        asked: Asked,
        startup: OperationGuard,
    ) -> Result<()> {
        let Asked {
            topics,
            log,
            open_items,
        } = asked;
        let manager = &self.manager;
        let topics: HashSet<Topic> = topics.into_iter().collect();
        // Receive before reading, so a change in between still arrives.
        let mut changes = manager.view.changes();
        let mut logged = manager.store.watch_log();
        // A revoked token changes no record of the view, so a scoped
        // subscription also checks its token after its scope changes, and
        // once after its snapshot for a revocation since the request's
        // check.
        let mut revoked = self.scope.as_ref().map(|token| {
            let interest = manager.coordination.scope_interest(token);
            manager.store.watch_records([interest])
        });
        let (mut reader, mut writer) = stream.into_split();
        let taken = async {
            let log = match log {
                Some(log) => Some(manager.pin_log(log).await?),
                None => None,
            };
            let follows = OpenItemFollows::start(manager, &open_items).await?;
            let copies = topics.contains(&Topic::Alerts);
            let copies = copies.then(|| manager.notifications.watch());
            let listing = (!follows.is_empty())
                .then(|| shoal_agents::queued_starts::watch_listing(&manager.agents, &**manager));
            let others = Others::new(log, self.keeper.clone(), follows, copies, listing);
            let sent = self.first(&topics, &others).await?;
            anyhow::Ok((others, sent))
        };
        let (mut others, mut sent) = match taken.await {
            Ok(taken) => taken,
            Err(error) => {
                let body = answer::failure(&error);
                return answer::write_frames(&mut writer, Response::new(id, body)).await;
            }
        };
        let mut records: Vec<_> = (sent.records.members())
            .map(|member| member.record.clone())
            .collect();
        records.extend(sent.others.values().map(|(record, _)| record.clone()));
        answer::write_frames(&mut writer, Response::new(id, Body::Records(records))).await?;
        drop(startup);
        let follows_log = others.follows_log();
        let mut snapshot_unchecked = self.scope.is_some();
        // What a refresh that fails leaves unsent, the next one sends.
        let mut pending = Pending::default();
        loop {
            tokio::select! {
                received = changes.recv() => pending.receive(received)?,
                () = std::future::ready(()), if snapshot_unchecked => {}
                () = revocation(&mut revoked) => {}
                result = logged.changed(), if follows_log => {
                    result?;
                    pending.others = true;
                }
                result = others.changed() => {
                    result?;
                    pending.others = true;
                }
                () = answer::hangup(&mut reader) => return Ok(()),
            }
            tokio::time::sleep(SETTLE).await;
            pending.drain(&mut changes);
            logged.borrow_and_update();
            snapshot_unchecked = false;
            if let Some(revoked) = &mut revoked {
                revoked.drain();
            }
            if !manager
                .coordination
                .still_scoped(&**manager, self.scope.as_ref())
                .await?
            {
                let body =
                    Body::error(ErrorCode::ScopeDenied, "expired or unknown workspace scope");
                return self.refuse(&mut writer, id, body).await;
            }
            if pending.is_empty() {
                continue;
            }
            let sends = self.sends(&topics, &others, &sent, &pending);
            let (bodies, now) = match manager
                .slow_record
                .timed(self.refresh_unit(), &None, sends)
                .await
            {
                Ok(sends) => sends,
                Err(error) => {
                    log!("subscription: {error:#}");
                    continue;
                }
            };
            // A restarting daemon closes the subscription instead, and the
            // client subscribes again on its replacement.
            let Some(_operation) = manager.gates.try_operation() else {
                return Ok(());
            };
            for body in bodies {
                answer::write_frames(&mut writer, Response::new(id, body)).await?;
            }
            (sent, pending) = (now, Pending::default());
        }
    }

    /// What the subscription sends first: the view's records `topics`
    /// covers that the caller sees, and its log and open items.
    async fn first(&self, topics: &HashSet<Topic>, others: &Others) -> Result<Sent> {
        let (current, sight, records) = seen(&self.manager, &self.caller, topics, others).await?;
        let others = (others.records(&self.manager, &self.caller, &current, &sight)).await?;
        Ok(Sent {
            sight,
            records,
            others,
        })
    }

    /// The bodies that bring what `sent` holds to what the caller sees now
    /// of the view's records, with what the subscription holds once it
    /// sent them: for each key `pending` names, its latest record, or every
    /// record where the caller's reach changed or the subscription fell
    /// behind.
    async fn sends(
        &self,
        topics: &HashSet<Topic>,
        others: &Others,
        sent: &Sent,
        pending: &Pending,
    ) -> Result<(Vec<Body>, Sent)> {
        let manager = &self.manager;
        let current = manager.view.current().await?;
        let follows_items = others.follows_items();
        let sight = Sight::load(manager, &self.caller, topics, follows_items).await?;
        let mut sent = sent.clone();
        let changed = match pending.lagged || sight != sent.sight {
            true => sent.records.resync(&current.records, &sight),
            false => (latest(&current, &pending.keys).into_iter())
                .map(|mut changes| {
                    changes.changes = sent.records.apply(&changes, &sight);
                    changes
                })
                .collect(),
        };
        let mut bodies: Vec<Body> = (changed.into_iter())
            .flat_map(|changes| changes.changes)
            .map(|change| match change {
                Change::Put(member) => Body::RecordChanged(member.record),
                Change::Remove(key) => Body::RecordRemoved(key),
            })
            .collect();
        if pending.others {
            let now = others
                .records(manager, &self.caller, &current, &sight)
                .await?;
            bodies.extend(others::changes(&sent.others, &now));
            sent.others = now;
        }
        sent.sight = sight;
        Ok((bodies, sent))
    }

    /// A refresh of the subscription, as a unit of work of its caller.
    fn refresh_unit(&self) -> Unit {
        let space = self.caller.space_id.clone().unless_root();
        Unit::new(UnitKind::Refresh, "subscribe").acting_for(space)
    }

    /// End the subscription with `body`, unless a daemon update quiesces
    /// operations, which closes the connection unanswered.
    async fn refuse(&self, writer: &mut OwnedWriteHalf, id: u64, body: Body) -> Result<()> {
        let Some(_operation) = self.manager.gates.try_operation() else {
            return Ok(());
        };
        answer::write_frames(writer, Response::new(id, body)).await
    }
}

/// The latest record `current` holds of each of `keys`, or its removal,
/// as one batch per machine.
fn latest(current: &Current, keys: &HashSet<CopyKey>) -> Vec<Changes> {
    let mut by_machine: BTreeMap<Option<&MemberId>, Vec<Change>> = BTreeMap::new();
    for key in keys {
        let change = match current.records.get(key) {
            Some(member) => Change::Put(Box::new(member.clone())),
            None => Change::Remove(key.record.clone()),
        };
        (by_machine.entry(key.machine.as_ref()).or_default()).push(change);
    }
    (by_machine.into_iter())
        .map(|(machine, changes)| Changes {
            machine: machine.cloned(),
            sequence: (current.records.cursor(machine)).unwrap_or(current.sequence),
            changes,
        })
        .collect()
}

/// The next change of the subscription's scope; never without a scope.
async fn revocation(revoked: &mut Option<Watch>) {
    match revoked {
        Some(revoked) => revoked.ready().await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;
