use anyhow::Result;
use shoal_daemon_base::signals::Wake;
use shoal_protocol::hub::{
    link::{Call, Reply},
    notices::{Notice, NoticeId},
    routing::ToldRecord,
};
use shoal_store::Write;

use crate::{Hub, daemon::Daemon, membership, outbox};

pub(crate) mod admission;
pub(crate) mod cursor;
pub(crate) mod routing;

pub fn record(tx: &Write<'_>, hub: bool, mut notice: Notice) -> Result<Option<Wake>> {
    let member = if hub {
        None
    } else {
        let Some(joined) = membership::load(&tx.state()).filter(|joined| !joined.revoked) else {
            return Ok(None);
        };
        mark_files(&mut notice, &joined.membership.name);
        Some(joined.membership.member)
    };
    let call = Call::SubmitNotice {
        member,
        number: cursor::issue(tx),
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

pub fn take_thread_change(tx: &Write<'_>, id: NoticeId) -> bool {
    cursor::advance(tx, cursor::Channel::Applied(id.sender), id.number)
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
