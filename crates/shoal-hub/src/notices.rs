use anyhow::Result;
use shoal_daemon_base::signals::Wake;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{
    link::{Call, Reply},
    notices::{Notice, NoticeId},
    routing::ToldRecord,
};
use shoal_store::{State, Write};

use crate::{Hub, daemon::Daemon, membership, outbox};

pub(crate) mod admission;
pub(crate) mod cursor;
pub(crate) mod routing;

pub fn record(tx: &Write<'_>, hub: bool, mut notice: Notice) -> Result<Option<Wake>> {
    let joined = (!hub)
        .then(|| membership::load(&tx.state()))
        .flatten()
        .filter(|joined| !joined.revoked);
    let standalone = !hub && joined.is_none();
    if standalone && !matches!(notice, Notice::Threads { .. }) {
        return Ok(None);
    }
    let number = cursor::issue(tx)?;
    if let Notice::Threads { opener, .. } = &notice {
        cursor::advance(tx, cursor::Channel::Applied(opener.clone()), number);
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
        number,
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

pub fn sequence(state: &State) -> u64 {
    cursor::Channel::Issued.last(state)
}

pub fn continue_sequence(tx: &Write<'_>, number: u64) -> Result<()> {
    anyhow::ensure!(
        number <= i64::MAX as u64,
        "the package's notice sequence is out of range"
    );
    cursor::advance(tx, cursor::Channel::Issued, number);
    Ok(())
}

pub fn take_thread_change(tx: &Write<'_>, opener: &SpaceId, number: u64) -> bool {
    cursor::advance(tx, cursor::Channel::Applied(opener.clone()), number)
}

impl Hub {
    pub(crate) async fn deliver_notice(
        &self,
        daemon: &dyn Daemon,
        id: NoticeId,
        notice: Notice,
    ) -> Result<Reply> {
        match notice {
            Notice::Event { told, .. } => self.deliver_event(daemon, told).await,
            Notice::Threads { opener, change } => {
                match daemon.threads().apply_change(id, opener, change).await {
                    Ok(()) => Ok(Reply::Delivered),
                    Err(error) => {
                        crate::log!("hub: could not commit a thread notice: {error:#}");
                        Ok(Reply::RetryNotice)
                    }
                }
            }
            Notice::PassOnMoved { moved } => {
                let request = pass_on_moved(moved)?;
                Ok(Reply::Answered(
                    self.serve_forwarded(daemon, request).await?,
                ))
            }
        }
    }
}

fn pass_on_moved(
    moved: shoal_ids::space_ids::SpaceId,
) -> Result<shoal_protocol::hub::routing::Forwarded> {
    use shoal_protocol::{
        hub::routing::{Forwarded, Vouched},
        protocol::{ApprovalMethod, Operation},
    };
    let operation = Operation::Approval(ApprovalMethod::PassOnMoved { moved });
    Ok(Forwarded {
        caller: Vouched::User,
        method: serde_json::to_value(operation)?,
        summary: "pass on requests after a move".into(),
        space: None,
        unheard: true,
    })
}

#[cfg(test)]
mod tests;
