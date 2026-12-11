//! The changes Shoal makes to PRs, for the tests that take their gates.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_forge::transport::account::Account;
use shoal_forge_types::ForgeRepo;
use shoal_forge_types::items::action::Action;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::{ReviewMark, Space, WorkspaceRef};

use crate::config::Effective;
use crate::daemon::{PullRequests, Restack};
use crate::stand_in::Recorded;

/// The gates of the fixture's spaces, which a change through Shoal takes.
impl PullRequests for Recorded {
    fn apply_own<'a>(
        &'a self,
        id: &'a SpaceId,
        forge: &'a ForgeRepo,
        account: &'a Account,
        item: (shoal_forge_types::items::link::ItemKind, u64, String),
        action: &'a Action,
    ) -> BoxFuture<'a, Result<()>> {
        PullRequests::apply_own(&Absent, id, forge, account, item, action)
    }

    fn check_conventions<'a>(
        &'a self,
        space: &'a Space,
        settings: &'a Effective,
        marks: &'a mut [ReviewMark],
    ) -> BoxFuture<'a, ()> {
        PullRequests::check_conventions(&Absent, space, settings, marks)
    }

    fn claim_change_items<'a>(
        &'a self,
        id: &'a SpaceId,
        others: &'a [&'a SpaceId],
    ) -> BoxFuture<'a, Result<shoal_daemon_base::claims::Claim>> {
        Box::pin(async move {
            let owned = id.to_owned();
            let subtree = (self.store)
                .read(move |db| Ok(shoal_store::tree::subtree(db.state(), &owned)))
                .await?;
            let ids = subtree.iter().chain(others.iter().copied());
            self.claims.space_items(ids).await
        })
    }

    fn restack<'a>(
        &'a self,
        stacked: &'a WorkspaceRef,
        restack: &'a Restack<'_>,
    ) -> BoxFuture<'a, Result<()>> {
        PullRequests::restack(&Absent, stacked, restack)
    }

    fn set_draft<'a>(
        &'a self,
        space: &'a Space,
        urls: &'a [ItemRef],
        draft: bool,
    ) -> BoxFuture<'a, Result<()>> {
        PullRequests::set_draft(&Absent, space, urls, draft)
    }
}

/// The gates of the fixture's spaces, which opened no PR: a merged base
/// retargets none, and a draft mark changes and checks none.
pub(crate) struct Unopened(pub(crate) Recorded);

impl PullRequests for Unopened {
    fn claim_change_items<'a>(
        &'a self,
        id: &'a SpaceId,
        others: &'a [&'a SpaceId],
    ) -> BoxFuture<'a, Result<shoal_daemon_base::claims::Claim>> {
        PullRequests::claim_change_items(&self.0, id, others)
    }

    fn apply_own<'a>(
        &'a self,
        id: &'a SpaceId,
        forge: &'a ForgeRepo,
        account: &'a Account,
        item: (shoal_forge_types::items::link::ItemKind, u64, String),
        action: &'a Action,
    ) -> BoxFuture<'a, Result<()>> {
        PullRequests::apply_own(&Absent, id, forge, account, item, action)
    }

    fn set_draft<'a>(
        &'a self,
        _: &'a Space,
        _: &'a [ItemRef],
        _: bool,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn check_conventions<'a>(
        &'a self,
        _: &'a Space,
        _: &'a Effective,
        _: &'a mut [ReviewMark],
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn restack<'a>(&'a self, _: &'a WorkspaceRef, _: &'a Restack<'_>) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}
