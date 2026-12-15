use anyhow::{Result, bail};
use shoal_protocol::model::Located;
use shoal_protocol::protocol::{Body, Operation, ThreadMethod};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::{Thread, ThreadNumber};

use crate::{
    Coordination,
    daemon::Daemon,
    item_numbers::ItemNumber,
    refusal::{Reason, Refusal},
    scope::Caller,
};

pub(crate) struct LocatedThread {
    pub thread: Thread,
    pub location: ThreadLocation,
}

pub(crate) enum ThreadLocation {
    Here,
    Elsewhere,
}

impl Coordination {
    /// Read a thread for an operation that must stay on this machine.
    pub(crate) async fn thread_anywhere(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        number: ItemNumber,
    ) -> Result<LocatedThread> {
        let local = self.readable_thread(daemon, caller, ThreadNumber::Full(number));
        match local.await {
            Err(error) if Refusal::absent_space(&error).is_some() => {
                thread_elsewhere(daemon, caller, number)
                    .await
                    .map(|thread| LocatedThread {
                        thread,
                        location: ThreadLocation::Elsewhere,
                    })
                    .map_err(keep_request_here)
            }
            read => read.map(|thread| LocatedThread {
                thread,
                location: ThreadLocation::Here,
            }),
        }
    }
}

fn keep_request_here(error: anyhow::Error) -> anyhow::Error {
    if Refusal::absent_space(&error).is_some() {
        Refusal::wrap(Reason::NotFound, error)
    } else {
        error
    }
}

/// The thread `number`, which `caller` reads, from the machine of the hub
/// that has its space.
async fn thread_elsewhere(
    daemon: &dyn Daemon,
    caller: &Caller,
    number: ItemNumber,
) -> Result<Thread> {
    let located = daemon
        .spaces()
        .space_anywhere(&SpaceSelector::Number(number.space))
        .await?;
    let Located::Elsewhere { machine, .. } = located else {
        bail!("no thread {} here", number.thread());
    };
    let operation = Operation::Thread(ThreadMethod::ShowThread {
        thread: ThreadNumber::Full(number),
    });
    match daemon
        .relay()
        .ask_machine(&machine, operation, caller)
        .await?
    {
        Body::SpaceThread(thread) => Ok(*thread),
        body => bail!("machine {} answered a thread with {body:?}", machine.name),
    }
}
