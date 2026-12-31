use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::hub::placement::Placing;
use shoal_protocol::hub::pool::PooledTask;
use shoal_protocol::hub::{Machine, Member};
use shoal_protocol::placement::snapshot::{Mode, Request};

use crate::daemon::Machines;
use crate::replicas::records::{StoredReplica, record_replica};
use crate::stand_in::Fixture;
use shoal_ids::worktree_ids::WorktreeId;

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

pub(crate) struct Desk;

impl Desk {
    pub(crate) fn member() -> Member {
        Member::unlisted(shoal_ids::member_ids::MemberId::from("desk".to_owned()))
    }

    /// Records the worktree as a replica whose home is `desk`.
    pub(crate) async fn replica(manager: &Fixture, worktree: &WorktreeId) {
        let replica: StoredReplica = serde_json::from_value(serde_json::json!({
            "worktree_id": worktree, "home": "desk", "head": "a".repeat(40), "files": "b".repeat(40),
        }))
        .unwrap();
        (manager.store)
            .write(move |tx| {
                record_replica(tx, replica);
                Ok(())
            })
            .await
            .unwrap();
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

/// [`Desk`] while the machine `desk` is connected.
pub(crate) struct DeskOnline;

impl DeskOnline {
    pub(crate) fn member() -> Member {
        let mut desk = Desk::member();
        desk.connected = true;
        desk
    }
}

impl Machines for DeskOnline {
    fn machine_name(&self) -> BoxFuture<'_, String> {
        Desk.machine_name()
    }

    fn other_machines(&self) -> BoxFuture<'_, Vec<Member>> {
        Box::pin(async { vec![DeskOnline::member()] })
    }

    fn named_machine<'a>(&'a self, named: &'a str) -> BoxFuture<'a, Result<(Member, bool)>> {
        Desk.named_machine(named)
    }

    fn joined_machines(&self) -> BoxFuture<'_, Result<Vec<Member>>> {
        Desk.joined_machines()
    }

    fn place_start(
        &self,
        request: Request,
        poolable: bool,
    ) -> BoxFuture<'_, Result<Option<Placing>>> {
        Desk.place_start(request, poolable)
    }

    fn open_modes(&self, request: Request) -> BoxFuture<'_, Result<Vec<Mode>>> {
        Desk.open_modes(request)
    }

    fn pool_task(&self, task: PooledTask) -> BoxFuture<'_, Result<SpaceNumber>> {
        Desk.pool_task(task)
    }

    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>> {
        Desk.this_machine()
    }
}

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
