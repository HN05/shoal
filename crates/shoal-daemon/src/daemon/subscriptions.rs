//! Subscriptions, which `docs/design/daemon.md` describes. A subscription
//! holds an operation guard only while it writes, so a daemon restart
//! closes it between writes and the client subscribes again.
mod agents;
mod logs;
mod open_items;
mod snapshot;

use shoal_protocol::scope_tokens::ScopeToken;
use std::{sync::Arc, time::Duration};

use anyhow::Result;
use tokio::net::{UnixStream, unix::OwnedWriteHalf};

use super::{
    Manager,
    answer::{self, OperationGuard},
    log,
    scope::Caller,
};
use crate::protocol::{Body, ErrorCode, Response};
use open_items::OpenItemFollows;
use shoal_daemon_base::slow_record::{self, Unit};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{log::LogTopic, slow_units::UnitKind, subscriptions::records::Topic};
use snapshot::{Records, Topics};

/// Lets a burst of state changes settle into one comparison.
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
    pub caller: Option<Caller>,
    pub scope: Option<ScopeToken>,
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
        // Watch before reading, so a change in between still wakes it.
        let mut stored = manager.store.watch_changes();
        let mut agents = manager.signals.watch_agents();
        let (mut reader, mut writer) = stream.into_split();
        let taken = async {
            let log = match log {
                Some(log) => Some(manager.pin_log(log).await?),
                None => None,
            };
            let topics = Topics::new(&topics, log);
            let follows =
                OpenItemFollows::start(manager, self.caller.as_ref(), &open_items).await?;
            let records = snapshot::take(manager, self.caller.as_ref(), &topics, &follows).await?;
            anyhow::Ok((topics, follows, records))
        };
        let (topics, mut follows, mut sent) = match taken.await {
            Ok(taken) => taken,
            Err(error) => {
                let body = answer::failure(&error);
                return answer::write_frames(&mut writer, Response::new(id, body)).await;
            }
        };
        let records = sent.values().map(|(record, _)| record.clone()).collect();
        answer::write_frames(&mut writer, Response::new(id, Body::Records(records))).await?;
        drop(startup);
        loop {
            tokio::select! {
                result = stored.changed() => result?,
                result = agents.changed() => result?,
                result = follows.changed() => result?,
                () = answer::hangup(&mut reader) => return Ok(()),
            }
            tokio::time::sleep(SETTLE).await;
            stored.borrow_and_update();
            agents.borrow_and_update();
            if !manager
                .coordination
                .still_scoped(&**manager, self.scope.as_ref())
                .await?
            {
                let body =
                    Body::error(ErrorCode::ScopeDenied, "expired or unknown workspace scope");
                return self.refuse(&mut writer, id, body).await;
            }
            let taken = snapshot::take(manager, self.caller.as_ref(), &topics, &follows);
            let current = match slow_record::timed(self.refresh_unit(), &None, taken).await {
                Ok(records) => records,
                // The next change compares again.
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
            for body in changes(&sent, &current) {
                answer::write_frames(&mut writer, Response::new(id, body)).await?;
            }
            sent = current;
        }
    }

    /// A refresh of the subscription, as a unit of work of its caller.
    fn refresh_unit(&self) -> Unit {
        let space = self.caller.as_ref().map(|caller| caller.space_id.clone());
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

/// What changed from `before` to `after`: each new or changed record, then
/// each removed one.
fn changes(before: &Records, after: &Records) -> Vec<Body> {
    let changed = after
        .iter()
        .filter(|(key, (_, value))| before.get(*key).is_none_or(|(_, sent)| sent != value))
        .map(|(_, (record, _))| Body::RecordChanged(record.clone()));
    let removed = before
        .keys()
        .filter(|key| !after.contains_key(*key))
        .map(|key| Body::RecordRemoved(key.clone()));
    changed.chain(removed).collect()
}

#[cfg(test)]
mod tests;
