use anyhow::{Context as _, Result};
use futures_util::future::BoxFuture;
use shoal_core::launches::SpaceRepository;
use shoal_core::repository::ChildRepository;
use shoal_daemon_base::Absent;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::hub::Member;
use shoal_protocol::hub::directory::{HubView, Listed};
use shoal_protocol::hub::packages::KeptPackage;
use shoal_protocol::hub::worktrees::WorktreeHome;
use shoal_protocol::model::{SpaceRef, WorktreeSelector};
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::Hub;
use crate::scope::Caller;

pub(crate) struct Alone;

impl Hub for Alone {
    fn coordinator_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async { Default::default() })
    }

    fn children_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceRef>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn descendants_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceRef>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn below_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    fn machines_below<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Vec<Member>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn ensure_parent_elsewhere<'a>(
        &'a self,
        space: Option<&'a SpaceId>,
        repository: ChildRepository<'a>,
        parent: &'a SpaceId,
    ) -> BoxFuture<'a, Result<()>> {
        Hub::ensure_parent_elsewhere(&Absent, space, repository, parent)
    }

    fn hub_view<'a>(
        &'a self,
        _: &'a Caller,
        _: Question,
    ) -> BoxFuture<'a, Result<Option<HubView>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn answered_in<'a>(
        &'a self,
        _: &'a Caller,
        _: &'a HubView,
        _: Question,
    ) -> BoxFuture<'a, Result<std::collections::HashSet<SpaceId>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn kept_package<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<KeptPackage>>> {
        Hub::kept_package(&Absent, id)
    }

    fn listed<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    fn reported_now(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { true })
    }

    fn worktree_home<'a>(
        &'a self,
        _: &'a WorktreeSelector,
    ) -> BoxFuture<'a, Result<Option<WorktreeHome>>> {
        Box::pin(async { Ok(None) })
    }

    fn report_removals<'a>(&'a self, ids: &'a [SpaceId]) -> BoxFuture<'a, Result<()>> {
        Hub::report_removals(&Absent, ids)
    }

    fn kept_number<'a>(
        &'a self,
        _: &'a SpaceId,
        number: SpaceNumber,
    ) -> BoxFuture<'a, Result<SpaceNumber>> {
        Box::pin(async move { Ok(number) })
    }

    fn reopened_number<'a>(
        &'a self,
        _: &'a SpaceId,
        number: SpaceNumber,
    ) -> BoxFuture<'a, Result<SpaceNumber>> {
        Box::pin(async move { Ok(number) })
    }

    fn waiting_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, usize> {
        Box::pin(async { Default::default() })
    }

    fn machine_of<'a>(
        &'a self,
        _: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<(Member, Listed)>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn record_keeper<'a>(&'a self, _: &'a SpaceSelector) -> BoxFuture<'a, Result<Option<Member>>> {
        Box::pin(async { Ok(None) })
    }

    fn origin_url_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Hub::origin_url_elsewhere(&Absent, id)
    }

    fn parent_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceRef>>> {
        Box::pin(async { Ok(Default::default()) })
    }

    fn refuse_live_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn claim_restored<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn repository_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<SpaceRepository>> {
        Hub::repository_elsewhere(&Absent, id)
    }

    fn space_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Option<SpaceRef>> {
        Box::pin(async { Default::default() })
    }

    fn reached_through_elsewhere<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Box::pin(async { Default::default() })
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        Hub::reaches_elsewhere(&Absent, caller, id, question)
    }
}

pub(crate) struct ListedOn(pub(crate) Member);

impl Hub for ListedOn {
    fn coordinator_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Alone.coordinator_elsewhere(id)
    }

    fn children_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<SpaceRef>>> {
        Alone.children_elsewhere(id)
    }

    fn descendants_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<SpaceRef>>> {
        Alone.descendants_elsewhere(id)
    }

    fn below_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Alone.below_elsewhere(id)
    }

    fn machines_below<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Vec<Member>>> {
        Alone.machines_below(id)
    }

    fn ensure_parent_elsewhere<'a>(
        &'a self,
        space: Option<&'a SpaceId>,
        repository: ChildRepository<'a>,
        parent: &'a SpaceId,
    ) -> BoxFuture<'a, Result<()>> {
        Alone.ensure_parent_elsewhere(space, repository, parent)
    }

    fn hub_view<'a>(
        &'a self,
        caller: &'a Caller,
        question: Question,
    ) -> BoxFuture<'a, Result<Option<HubView>>> {
        Alone.hub_view(caller, question)
    }

    fn answered_in<'a>(
        &'a self,
        caller: &'a Caller,
        view: &'a HubView,
        question: Question,
    ) -> BoxFuture<'a, Result<std::collections::HashSet<SpaceId>>> {
        Alone.answered_in(caller, view, question)
    }

    fn kept_package<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<KeptPackage>>> {
        Alone.kept_package(id)
    }

    fn listed<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, bool> {
        Alone.listed(id)
    }

    fn reported_now(&self) -> BoxFuture<'_, bool> {
        Alone.reported_now()
    }

    fn worktree_home<'a>(
        &'a self,
        selector: &'a WorktreeSelector,
    ) -> BoxFuture<'a, Result<Option<WorktreeHome>>> {
        Alone.worktree_home(selector)
    }

    fn report_removals<'a>(&'a self, ids: &'a [SpaceId]) -> BoxFuture<'a, Result<()>> {
        Alone.report_removals(ids)
    }

    fn kept_number<'a>(
        &'a self,
        id: &'a SpaceId,
        number: SpaceNumber,
    ) -> BoxFuture<'a, Result<SpaceNumber>> {
        Alone.kept_number(id, number)
    }

    fn reopened_number<'a>(
        &'a self,
        id: &'a SpaceId,
        number: SpaceNumber,
    ) -> BoxFuture<'a, Result<SpaceNumber>> {
        Alone.reopened_number(id, number)
    }

    fn waiting_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, usize> {
        Alone.waiting_elsewhere(id)
    }

    fn machine_of<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<(Member, Listed)>>> {
        Box::pin(async move {
            let id = selector.given_id().context("a space listed by its ID")?;
            let listed = serde_json::from_value(serde_json::json!({
                "machine": self.0.id, "id": id, "number": 1, "name": "listed",
                "status": "inactive", "reported_at": 0, "parent": "0",
            }))?;
            Ok(Some((self.0.clone(), listed)))
        })
    }

    fn record_keeper<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<Member>>> {
        Alone.record_keeper(selector)
    }

    fn origin_url_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Alone.origin_url_elsewhere(id)
    }

    fn parent_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<SpaceRef>>> {
        Alone.parent_elsewhere(id)
    }

    fn refuse_live_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Alone.refuse_live_elsewhere(id)
    }

    fn claim_restored<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Alone.claim_restored(id)
    }

    fn repository_elsewhere<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<SpaceRepository>> {
        Alone.repository_elsewhere(id)
    }

    fn space_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Option<SpaceRef>> {
        Alone.space_elsewhere(id)
    }

    fn reached_through_elsewhere<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Vec<SpaceId>> {
        Alone.reached_through_elsewhere(id)
    }

    fn reaches_elsewhere<'a>(
        &'a self,
        caller: &'a Caller,
        id: &'a SpaceId,
        question: Question,
    ) -> BoxFuture<'a, Result<bool>> {
        Alone.reaches_elsewhere(caller, id, question)
    }
}
