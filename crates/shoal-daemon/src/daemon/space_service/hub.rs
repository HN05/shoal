//! The hub, for the spaces: the spaces of other machines, moves and
//! takeovers, and the packages the hub keeps.
use shoal_daemon_base::callers::reach::Question;
use std::path::Path;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::repository::ChildRepository;
use shoal_ids::member_ids::MemberId;
use shoal_ids::move_tickets::MoveTicket;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::hub::directory::Keeps;
use shoal_protocol::hub::directory::{HubView, Listed};
use shoal_protocol::hub::packages::KeptPackage;
use shoal_protocol::hub::placement::Placing;
use shoal_protocol::hub::pool::PooledTask;
use shoal_protocol::hub::routing::Vouched;
use shoal_protocol::hub::worktrees::WorktreeHome;
use shoal_protocol::hub::{Machine, Member};
use shoal_protocol::model::{SpaceRef, WorktreeSelector};
use shoal_protocol::placement::snapshot::{Mode, Request};
use shoal_protocol::protocol::{Body, Operation};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_spaces::daemon::{BelowElsewhere, ClaimFailure};

use crate::daemon::{Manager, scope::Caller};
use shoal_core::launches::SpaceRepository;

/// The spaces' claim failure the hub's `failure` is.
pub(super) fn claim_failure(failure: shoal_hub::ClaimFailure) -> ClaimFailure {
    match failure {
        shoal_hub::ClaimFailure::Refused(error) => ClaimFailure::Refused(error),
        shoal_hub::ClaimFailure::Unreachable(error) => ClaimFailure::Unreachable(error),
        shoal_hub::ClaimFailure::Unknown(error) => ClaimFailure::Unknown(error),
    }
}

impl shoal_spaces::daemon::Hub for Manager {
    fn coordinator_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(self.hub.coordinator_elsewhere(self, id))
    }

    fn children_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceRef>>> {
        Box::pin(self.hub.child_refs_elsewhere(self, id))
    }

    fn descendants_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<SpaceRef>>> {
        Box::pin(self.hub.descendants_elsewhere(self, id))
    }

    fn below_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.hub.below_elsewhere(self, id))
    }

    fn machines_below<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<Member>>> {
        Box::pin(self.hub.machines_below(self, id))
    }

    fn ensure_parent_elsewhere<'a>(
        &'a self,
        space: Option<&'a SpaceId>,
        repository: ChildRepository<'a>,
        parent: &'a SpaceId,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(
            self.hub
                .ensure_parent_elsewhere(self, space, repository, parent),
        )
    }

    fn hub_view<'a>(
        &'a self,
        caller: &'a Caller,
        question: Question,
    ) -> BoxFuture<'a, Result<Option<HubView>>> {
        Box::pin(self.hub.hub_view(self, caller, question))
    }

    fn answered_in<'a>(
        &'a self,
        caller: &'a Caller,
        view: &'a HubView,
        question: Question,
    ) -> BoxFuture<'a, Result<std::collections::HashSet<SpaceId>>> {
        Box::pin(self.hub.answered_in(self, caller, view, question))
    }

    fn kept_package<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<KeptPackage>>> {
        Box::pin(self.hub.kept_package(self, id))
    }

    fn listed<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(self.hub.listed(id))
    }

    fn reported_now(&self) -> BoxFuture<'_, bool> {
        Box::pin(self.hub.reported_now())
    }

    fn worktree_home<'a>(
        &'a self,
        selector: &'a WorktreeSelector,
    ) -> BoxFuture<'a, Result<Option<WorktreeHome>>> {
        Box::pin(self.hub.worktree_home(self, selector))
    }

    fn report_removals<'a>(&'a self, ids: &'a [SpaceId]) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.hub.report_removals(ids))
    }

    fn kept_number<'a>(
        &'a self,
        id: &'a SpaceId,
        number: SpaceNumber,
    ) -> BoxFuture<'a, Result<SpaceNumber>> {
        Box::pin(self.hub.kept_number(self, id, number))
    }

    fn reopened_number<'a>(
        &'a self,
        id: &'a SpaceId,
        number: SpaceNumber,
    ) -> BoxFuture<'a, Result<SpaceNumber>> {
        Box::pin(self.hub.reopened_number(self, id, number))
    }

    fn waiting_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, usize> {
        Box::pin(self.hub.waiting_elsewhere(self, id))
    }

    fn machine_of<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<(Member, Listed)>>> {
        Box::pin(self.hub.machine_of(self, selector))
    }

    fn record_keeper<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<Member>>> {
        Box::pin(self.hub.keeper_of(self, selector, Keeps::Record))
    }

    fn origin_url_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(self.hub.origin_url_elsewhere(self, id))
    }

    fn parent_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceRef>>> {
        Box::pin(self.hub.parent_elsewhere(self, id))
    }

    fn refuse_live_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.hub.refuse_live_elsewhere(self, id))
    }

    fn claim_restored<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.hub.claim_restored(self, id))
    }

    fn repository_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<SpaceRepository>> {
        Box::pin(self.hub.repository_elsewhere(self, id))
    }

    fn space_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Option<SpaceRef>> {
        Box::pin(self.hub.space_elsewhere(self, id))
    }

    fn reached_through_elsewhere<'a>(&'a self, root: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(self.hub.reached_through_elsewhere(self, root))
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.hub.reaches_elsewhere(self, caller, id, question))
    }
}

impl shoal_spaces::daemon::Machines for Manager {
    fn machine_name(&self) -> BoxFuture<'_, String> {
        Box::pin(self.hub.machine_name(self))
    }

    fn other_machines(&self) -> BoxFuture<'_, Vec<Member>> {
        Box::pin(self.hub.other_machines(self))
    }

    fn named_machine<'a>(&'a self, named: &'a str) -> BoxFuture<'a, Result<(Member, bool)>> {
        Box::pin(async move {
            let named = self.hub.named_machine(self, named).await?;
            Ok((named.machine, named.own))
        })
    }

    fn joined_machines(&self) -> BoxFuture<'_, Result<Vec<Member>>> {
        Box::pin(self.hub.joined_machines(self))
    }

    fn place_start(
        &self,
        request: Request,
        poolable: bool,
    ) -> BoxFuture<'_, Result<Option<Placing>>> {
        Box::pin(self.hub.place(self, request, poolable))
    }

    fn open_modes(&self, request: Request) -> BoxFuture<'_, Result<Vec<Mode>>> {
        Box::pin(self.hub.open_modes(self, request))
    }

    fn pool_task(&self, task: PooledTask) -> BoxFuture<'_, Result<SpaceNumber>> {
        Box::pin(self.hub.pool_task(self, task))
    }

    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>> {
        Box::pin(self.hub.this_machine(self))
    }
}

impl shoal_spaces::daemon::Relay for Manager {
    fn vouch<'a>(&'a self, caller: &'a Caller) -> BoxFuture<'a, Result<Vouched>> {
        Box::pin(self.hub.vouch(self, caller))
    }

    fn deliver_file<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
        file: &'a Path,
    ) -> BoxFuture<'a, Result<Body>> {
        Box::pin(async move {
            let opened = self.hub.open_duplex(self, machine, operation, caller);
            let (incoming, outgoing) = opened.await?;
            crate::daemon::hub_service::sending::deliver_file(file, incoming, outgoing).await
        })
    }

    fn fetch_package<'a>(&'a self, id: &'a SpaceId, file: &'a Path) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.hub.fetch_package(self, id, file))
    }

    fn files_stay_here(&self, elsewhere: &str) -> anyhow::Error {
        shoal_hub::files_stay_here(elsewhere)
    }

    fn never_sent(&self, error: &anyhow::Error) -> bool {
        error.is::<shoal_hub::session::Unsent>()
    }

    fn remove_children_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
        below: BelowElsewhere<'a>,
    ) -> BoxFuture<'a, Result<Vec<SpaceName>>> {
        let below = shoal_hub::BelowElsewhere {
            confirmed: below.confirmed,
            cause: below.cause,
            announced: below.announced,
        };
        Box::pin(self.hub.remove_children_elsewhere(self, id, below))
    }

    fn ask_machine<'a>(
        &'a self,
        machine: &'a Member,
        operation: Operation,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Body>> {
        Box::pin(self.hub.ask_machine(self, machine, operation, caller))
    }
}

impl shoal_spaces::daemon::Claims for Manager {
    fn claim_moved<'a>(
        &'a self,
        id: &'a SpaceId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<(), ClaimFailure>> {
        Box::pin(async move {
            self.hub
                .claim_moved(self, id, ticket)
                .await
                .map_err(claim_failure)
        })
    }

    fn claim_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.hub.claim_space(self, id))
    }

    fn claim_taken_over<'a>(
        &'a self,
        id: &'a SpaceId,
        package_sequence: u64,
    ) -> BoxFuture<'a, Result<(), ClaimFailure>> {
        Box::pin(async move {
            self.hub
                .claim_taken_over(self, id, package_sequence)
                .await
                .map_err(claim_failure)
        })
    }

    fn settle_move<'a>(
        &'a self,
        id: &'a SpaceId,
        machine: &'a MemberId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.hub.settle_move(self, id, machine, ticket))
    }

    fn move_kept(&self) -> BoxFuture<'_, ()> {
        Box::pin(self.hub.move_kept(self))
    }
}
