//! The machines of the hub, for the tests on a machine in none.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::hub::placement::Placing;
use shoal_protocol::hub::pool::PooledTask;
use shoal_protocol::hub::{Machine, Member};
use shoal_protocol::placement::snapshot::{Mode, Request};

use crate::daemon::Machines;

/// A machine in no hub.
pub(crate) struct Alone;

impl Machines for Alone {
    fn machine_name(&self) -> BoxFuture<'_, String> {
        Machines::machine_name(&Absent)
    }

    fn other_machines(&self) -> BoxFuture<'_, Vec<Member>> {
        Box::pin(async { Default::default() })
    }

    fn named_machine<'a>(&'a self, named: &'a str) -> BoxFuture<'a, Result<(Member, bool)>> {
        Box::pin(
            async move { anyhow::bail!("this machine joined no network, so no machine {named}") },
        )
    }

    fn joined_machines(&self) -> BoxFuture<'_, Result<Vec<Member>>> {
        Machines::joined_machines(&Absent)
    }

    fn place_start(
        &self,
        request: Request,
        poolable: bool,
    ) -> BoxFuture<'_, Result<Option<Placing>>> {
        Machines::place_start(&Absent, request, poolable)
    }

    fn open_modes(&self, request: Request) -> BoxFuture<'_, Result<Vec<Mode>>> {
        Machines::open_modes(&Absent, request)
    }

    fn pool_task(&self, task: PooledTask) -> BoxFuture<'_, Result<SpaceNumber>> {
        Machines::pool_task(&Absent, task)
    }

    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>> {
        Box::pin(async { Ok(Default::default()) })
    }
}
