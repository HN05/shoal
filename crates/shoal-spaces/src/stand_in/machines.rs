//! The machines of the hub, for the tests.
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

/// This machine, `laptop`, with one other machine, `desk`, joined to the
/// hub.
pub(crate) struct Desk;

impl Desk {
    pub(crate) fn member() -> Member {
        Member::unlisted(shoal_ids::member_ids::MemberId::from("desk".to_owned()))
    }
}

impl Machines for Desk {
    fn machine_name(&self) -> BoxFuture<'_, String> {
        Box::pin(async { "laptop".to_owned() })
    }

    fn other_machines(&self) -> BoxFuture<'_, Vec<Member>> {
        Box::pin(async { vec![Desk::member()] })
    }

    fn named_machine<'a>(&'a self, named: &'a str) -> BoxFuture<'a, Result<(Member, bool)>> {
        Alone.named_machine(named)
    }

    fn joined_machines(&self) -> BoxFuture<'_, Result<Vec<Member>>> {
        Alone.joined_machines()
    }

    fn place_start(
        &self,
        request: Request,
        poolable: bool,
    ) -> BoxFuture<'_, Result<Option<Placing>>> {
        Alone.place_start(request, poolable)
    }

    fn open_modes(&self, request: Request) -> BoxFuture<'_, Result<Vec<Mode>>> {
        Alone.open_modes(request)
    }

    fn pool_task(&self, task: PooledTask) -> BoxFuture<'_, Result<SpaceNumber>> {
        Alone.pool_task(task)
    }

    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>> {
        Alone.this_machine()
    }
}

/// A machine named `laptop` in a hub, which otherwise acts as [`Alone`].
pub(crate) struct Laptop;

impl Machines for Laptop {
    fn machine_name(&self) -> BoxFuture<'_, String> {
        Box::pin(async { "laptop".to_owned() })
    }

    fn other_machines(&self) -> BoxFuture<'_, Vec<Member>> {
        Alone.other_machines()
    }

    fn named_machine<'a>(&'a self, named: &'a str) -> BoxFuture<'a, Result<(Member, bool)>> {
        Alone.named_machine(named)
    }

    fn joined_machines(&self) -> BoxFuture<'_, Result<Vec<Member>>> {
        Alone.joined_machines()
    }

    fn place_start(
        &self,
        request: Request,
        poolable: bool,
    ) -> BoxFuture<'_, Result<Option<Placing>>> {
        Alone.place_start(request, poolable)
    }

    fn open_modes(&self, request: Request) -> BoxFuture<'_, Result<Vec<Mode>>> {
        Alone.open_modes(request)
    }

    fn pool_task(&self, task: PooledTask) -> BoxFuture<'_, Result<SpaceNumber>> {
        Alone.pool_task(task)
    }

    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>> {
        Alone.this_machine()
    }
}
