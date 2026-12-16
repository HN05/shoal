use anyhow::Result;
use shoal_daemon_base::signals::Wake;
use shoal_protocol::hub::{
    link::Call,
    notices::{Notice, NoticeId},
    routing::ToldRecord,
};
use shoal_store::Write;

use crate::{membership, outbox};

pub(crate) mod cursor;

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

#[cfg(test)]
mod tests;
