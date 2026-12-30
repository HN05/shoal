use anyhow::Result;
use shoal_daemon_base::signals::Wake;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{
    link::{Call, Reply},
    notices::{Fallback, HandBack, Notice, NoticeId, ThreadChange},
    routing::ToldRecord,
};
use shoal_store::Write;

use crate::{Hub, daemon::Daemon, membership, outbox};

pub(crate) mod admission;
pub mod carried;
pub(crate) mod history;
pub(crate) mod ownership;
pub(crate) mod provisional;
pub(crate) mod reservations;
pub(crate) mod routing;
pub(crate) mod sequence;
pub use sequence::{continue_sequence, sequence};

pub(crate) fn floor(state: &shoal_store::State) -> u64 {
    history::Channel::Issued.last(state)
}

pub(crate) fn observe(tx: &Write<'_>, number: u64) {
    history::advance(tx, history::Channel::Issued, number);
}

pub fn record(tx: &Write<'_>, hub: bool, mut notice: Notice) -> Result<Option<Wake>> {
    let joined = (!hub)
        .then(|| membership::load(&tx.state()))
        .flatten()
        .filter(|joined| !joined.revoked);
    let standalone = !hub && joined.is_none();
    if standalone && !matches!(notice, Notice::Threads { .. }) {
        return Ok(None);
    }
    if hub && let Notice::Threads { opener, change, .. } = &mut notice {
        reservations::reserve_inherited(tx, opener, change)?;
    }
    let number = history::issue(tx)?;
    let deferred = joined.is_some() && outbox::defer(&tx.state(), &mut notice, number);
    if let Notice::Threads { opener, change, .. } = &notice {
        if deferred || (standalone && reservations::record_standalone(tx, opener, number)) {
            provisional::record(tx, opener, number, *change);
        } else {
            record_local_change(tx, opener, number, *change);
        }
    }
    if standalone {
        return Ok(None);
    }
    let member = joined.map(|joined| {
        mark_files(&mut notice, &joined.membership.name);
        joined.membership.member
    });
    let call = Call::SubmitNotice {
        member,
        number: (!deferred).then_some(number),
        notice,
    };
    outbox::push_outbox(tx, &call)?;
    Ok(Some(Wake::HubOutbox))
}

fn mark_files(notice: &mut Notice, machine: &str) {
    if let Notice::Event { told, .. } = notice {
        let (ToldRecord::Alert { files, .. } | ToldRecord::Thread { files, .. }) = &mut told.record;
        for file in files {
            file.copy.kept_on(machine);
        }
    }
}

pub(crate) fn record_local_change(
    tx: &Write<'_>,
    opener: &SpaceId,
    number: u64,
    change: ThreadChange,
) {
    if record_receipt(tx, opener, number, change)
        && matches!(change, ThreadChange::Completed | ThreadChange::Undone)
    {
        history::advance(tx, history::Channel::Authored(opener.clone()), number);
    }
}

pub fn take_carried_completion(tx: &Write<'_>, opener: &SpaceId) -> Option<ThreadChange> {
    let mut pending = provisional::Provisional::read(&tx.state(), opener);
    if pending.completion.is_some() {
        let change = pending.take_completion()?;
        pending.save(tx, opener);
        return Some(change);
    }
    let Some(previous) = sequence::completion(&tx.state(), opener) else {
        return sequence::take_superseded_completion(tx, opener);
    };
    record_receipt(tx, opener, previous.number(), previous.change()).then_some(previous.change())
}

pub fn take_thread_change(
    tx: &Write<'_>,
    opener: &SpaceId,
    number: u64,
    change: ThreadChange,
) -> anyhow::Result<bool> {
    anyhow::ensure!(
        !provisional::Provisional::read(&tx.state(), opener).pending(change),
        "space {opener} still awaits its thread change order"
    );
    Ok(record_receipt(tx, opener, number, change))
}

fn record_receipt(tx: &Write<'_>, opener: &SpaceId, number: u64, change: ThreadChange) -> bool {
    let receipts = history::Receipts::read(&tx.state(), opener);
    let Some(next) = receipts.take(opener, number, change) else {
        return false;
    };
    observe(tx, number);
    sequence::remember(tx, opener, number, change);
    history::save(tx, next);
    true
}

impl Hub {
    pub(crate) async fn deliver_notice(
        &self,
        daemon: &dyn Daemon,
        id: NoticeId,
        notice: Notice,
    ) -> Result<Reply> {
        match notice {
            Notice::Event {
                fallback: Fallback::RefusedAnnouncement(refused),
                ..
            } => Ok(hand_back(daemon, *refused).await),
            Notice::Event { told, .. } => self.deliver_event(daemon, told).await,
            Notice::Threads {
                opener,
                order,
                change,
            } => {
                if provisional::Provisional::read(&self.store.state(), &opener).pending(change) {
                    return Ok(Reply::RetryNotice);
                }
                match daemon
                    .spaces()
                    .apply_change(order.unwrap_or(id.number), opener, change)
                    .await
                {
                    Ok(()) => Ok(Reply::Delivered),
                    Err(error) => {
                        crate::log!("hub: could not commit a thread notice: {error:#}");
                        Ok(Reply::RetryNotice)
                    }
                }
            }
        }
    }
}

/// A store failure leaves the hand back for the hub to send again.
async fn hand_back(daemon: &dyn Daemon, refused: HandBack) -> Reply {
    match daemon.approvals().hand_back_refused(refused).await {
        Ok(()) => Reply::Delivered,
        Err(error) => {
            crate::log!("hub: could not give back a refused approval request: {error:#}");
            Reply::RetryNotice
        }
    }
}

#[cfg(test)]
mod tests;
