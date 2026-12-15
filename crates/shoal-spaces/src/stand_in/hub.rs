//! The hub's directory, for the tests whose spaces are all on this machine.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::launches::SpaceRepository;
use shoal_core::repository::ChildRepository;
use shoal_daemon_base::Absent;
use shoal_daemon_base::callers::reach::Question;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::hub::Member;
use shoal_protocol::hub::directory::{HubView, Listed};
use shoal_protocol::hub::packages::KeptPackage;
use shoal_protocol::model::SpaceRef;
use shoal_protocol::space_names::SpaceSelector;

use crate::daemon::Hub;
use crate::scope::Caller;

/// A machine in no hub: no other machine runs a space.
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

    /// No hub lists the spaces of a machine in none.
    fn listed<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }

    fn report_removals<'a>(&'a self, ids: &'a [SpaceId]) -> BoxFuture<'a, Result<()>> {
        Hub::report_removals(&Absent, ids)
    }

    /// A machine in no hub numbers its spaces itself.
    fn kept_number<'a>(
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
