//! The issues, PRs and CI runs the spaces link, through the links service.
use std::path::{Path, PathBuf};

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::callers::Requester;
use shoal_forge::transport::account::Account;
use shoal_forge_types::activity::status::PrStatus;
use shoal_forge_types::ci::run_action::Run;
use shoal_forge_types::ci::run_view::RunFilter;
use shoal_forge_types::items::action::Action;
use shoal_forge_types::items::issue::IssueDetails;
use shoal_forge_types::items::item::Item;
use shoal_forge_types::items::link::{ItemKind, LinkKind, Selection};
use shoal_forge_types::items::list::Search;
use shoal_forge_types::items::reference::{ItemInput, ItemRef};
use shoal_forge_types::{ForgeRepo, PullRequest};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_links::issue::{Assignment, Sharing};
use shoal_protocol::links::{Unlinked, issue, issue::Claim, pr};
use shoal_protocol::model::{
    MergePath, MergeWarning, Relation, ReviewMark, Selected, Space, SpaceLinks,
};
use shoal_protocol::progress::Blocker;
use shoal_protocol::protocol::{ItemContext, RepoTarget, RunsOf};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::status::IssueStatus;
use shoal_refs::BranchName;
use shoal_spaces::daemon::{Dropped, Onto, OpenIssue, PushedMerge, Restack};

use crate::config::Effective;
use crate::daemon::{Manager, scope::Caller};

impl Manager {
    /// The space `space` as a request about its items sees it.
    pub(super) async fn link_space_of(
        &self,
        space: &Space,
    ) -> Result<shoal_links::space::LinkSpace> {
        (self.links)
            .link_space(self, &SpaceSelector::id(&space.id))
            .await
    }
}

impl shoal_spaces::daemon::Items for Manager {
    fn acting_repository<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<RepositoryId>> {
        Box::pin(async move {
            let space = self.link_space_of(space).await?;
            Ok(space.repository_id().clone())
        })
    }

    fn origin_path<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<PathBuf>> {
        Box::pin(async move {
            let space = self.link_space_of(space).await?;
            Ok(space.origin_path().to_owned())
        })
    }

    fn read_pull_title<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<String>> {
        Box::pin(self.links.read_pull_title(checkout, input))
    }

    fn space_forge<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<ForgeRepo>> {
        Box::pin(async move {
            let space = self.link_space_of(space).await?;
            shoal_links::forges::of_space(&self.forges, &space).await
        })
    }

    fn linked_states<'a>(
        &'a self,
        remote: &'a Result<Option<String>>,
        pr_cleanup: Option<&'a pr::Registration>,
        issues: &'a [issue::Registration],
    ) -> BoxFuture<'a, (Vec<PrStatus>, Vec<IssueStatus>)> {
        Box::pin(Manager::linked_states(self, remote, pr_cleanup, issues))
    }

    fn explicit_item<'a>(
        &'a self,
        checkout: &'a Path,
        selection: &'a Selection,
    ) -> BoxFuture<'a, Result<Option<ItemRef>>> {
        Box::pin(self.links.explicit_item(checkout, selection))
    }

    fn issue_blockers<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Blocker>>> {
        Box::pin(self.links.issue_blockers(self, context, item, caller))
    }

    fn issue_details<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        closed: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<IssueDetails>> {
        Box::pin(
            self.links
                .issue_details(self, context, item, closed, caller),
        )
    }

    fn issue_forge<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<(ForgeRepo, ItemRef)>> {
        Box::pin(self.links.issue_forge(checkout, input))
    }

    fn pull_request<'a>(
        &'a self,
        context: &'a ItemContext,
        item: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<PullRequest>> {
        Box::pin(self.links.pull_request(self, context, item, caller))
    }

    fn launch_run<'a>(
        &'a self,
        context: &'a ItemContext,
        run: &'a ItemInput,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Run>> {
        let target = context.clone().into();
        Box::pin(async move { self.links.launch_run(self, &target, run, caller).await })
    }

    fn list_items<'a>(
        &'a self,
        context: &'a ItemContext,
        kind: ItemKind,
        search: &'a Search,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Item>>> {
        let target = context.clone().into();
        Box::pin(async move { (self.links.list_items(self, &target, kind, search, caller)).await })
    }

    fn list_runs<'a>(
        &'a self,
        context: &'a ItemContext,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<Run>>> {
        let target = context.clone().into();
        let filter = RunFilter {
            branch: None,
            workflow: None,
            commit: None,
            limit: shoal_forge::ci::run_view::MAX_RUNS,
        };
        let every = RunsOf::EveryBranch;
        Box::pin(async move {
            (self
                .links
                .list_ci_runs(self, &target, every, filter, caller))
            .await
        })
    }

    fn read_open_issue<'a>(
        &'a self,
        checkout: &'a Path,
        input: &'a ItemInput,
    ) -> BoxFuture<'a, Result<OpenIssue>> {
        Box::pin(async move {
            let shoal_links::reads::checkouts::OpenIssue { url, title, labels } =
                self.links.read_open_issue(checkout, input).await?;
            Ok(OpenIssue { url, title, labels })
        })
    }

    fn select_context_items<'a>(
        &'a self,
        target: &'a RepoTarget,
        selection: &'a Selection,
        elsewhere: bool,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Selected>> {
        Box::pin(
            self.links
                .select_context_items(self, target, selection, elsewhere, caller),
        )
    }

    fn selected_items<'a>(
        &'a self,
        space: &'a Space,
        selection: &'a Selection,
    ) -> BoxFuture<'a, Result<Vec<ItemRef>>> {
        Box::pin(async move {
            let space = self.link_space_of(space).await?;
            self.links.selected_items(&space, selection).await
        })
    }
}

impl shoal_spaces::daemon::Links for Manager {
    fn issue_registrations<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<issue::Registration>>> {
        Box::pin(self.links.issue_registrations(id))
    }

    fn pr_registration<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Option<pr::Registration>>> {
        Box::pin(std::future::ready(self.links.pr_registration(id)))
    }

    fn link_related_run<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        run: &'a ItemRef,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let input = ItemInput::Url(run.clone());
            let (kind, relation) = (LinkKind::Ci, Relation::Related);
            (self.links)
                .link_item(
                    self,
                    selector,
                    kind,
                    &input,
                    relation,
                    None,
                    issue::Claim::Sole,
                    caller,
                )
                .await
                .map(drop)
        })
    }

    fn relink_space<'a>(
        &'a self,
        id: &'a SpaceId,
        links: &'a SpaceLinks,
        caller: &'a Caller,
    ) -> BoxFuture<'a, Vec<String>> {
        Box::pin(self.links.relink_space(self, id, links, caller))
    }

    fn relate_subject<'a>(
        &'a self,
        id: &'a SpaceId,
        url: ItemRef,
        title: Option<String>,
        claim: Claim,
    ) -> BoxFuture<'a, Result<Vec<String>>> {
        Box::pin(self.links.relate_subject(self, id, url, title, claim))
    }

    fn set_issue<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        input: &'a ItemInput,
        (title, claim): (Option<String>, Claim),
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<String>>> {
        let assignment = Assignment {
            title,
            assigner: caller.actor(),
            origin: shoal_links::assignment::Origin::Existing,
            sharing: Sharing::Asked(claim),
        };
        Box::pin(self.links.set_issue(self, selector, input, assignment))
    }

    fn set_issue_in<'a>(
        &'a self,
        space_in: (&'a SpaceId, &'a RepositoryId),
        input: &'a ItemInput,
        (title, claim): (Option<String>, Claim),
        caller: &'a Caller,
    ) -> BoxFuture<'a, Result<Vec<String>>> {
        let assignment = Assignment {
            title,
            assigner: caller.actor(),
            origin: shoal_links::assignment::Origin::Existing,
            sharing: Sharing::Asked(claim),
        };
        Box::pin(self.links.set_issue_in(self, space_in, input, assignment))
    }

    fn check_new_plan<'a>(
        &'a self,
        url: &'a ItemRef,
        parent: &'a SpaceId,
        claim: Claim,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.links.check_new_plan(self, url, parent, claim))
    }

    fn check_new_issue_claim<'a>(
        &'a self,
        url: &'a ItemRef,
        parent: &'a SpaceId,
        claim: Claim,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.links.check_new_claim(self, url, parent, claim))
    }

    fn set_pr<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        action: pr::Action,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.links.set_pr(self, selector, action))
    }

    fn unlink_items<'a>(
        &'a self,
        selector: &'a SpaceSelector,
        relation: Relation,
        kind: Option<LinkKind>,
        input: Option<&'a ItemInput>,
    ) -> BoxFuture<'a, Result<Unlinked>> {
        Box::pin(
            self.links
                .unlink_items(self, selector, relation, kind, input),
        )
    }
}

impl shoal_spaces::daemon::Assignees for Manager {
    fn settle_agents(&self, id: &SpaceId) {
        self.links.agent_settles().request(id)
    }

    fn hand_over_assignees<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.links.hand_over_assignees(id))
    }

    fn release_assignees(&self, dropped: Vec<Dropped>) -> BoxFuture<'_, Vec<String>> {
        let dropped = (dropped.into_iter())
            .map(|Dropped { url, login }| shoal_links::issue::assignees::Dropped { url, login })
            .collect();
        Box::pin(self.links.release_assignees(dropped))
    }

    fn settle_removed_agents<'a>(
        &'a self,
        space: &'a Space,
        issues: &'a [ItemRef],
    ) -> BoxFuture<'a, Result<Vec<String>>> {
        Box::pin(self.links.settle_removed_agents(self, space, issues))
    }
}

impl shoal_spaces::daemon::PullRequests for Manager {
    fn apply_own<'a>(
        &'a self,
        id: &'a SpaceId,
        forge: &'a ForgeRepo,
        account: &'a Account,
        item: (shoal_forge_types::items::link::ItemKind, u64, String),
        action: &'a Action,
    ) -> BoxFuture<'a, Result<()>> {
        let (kind, number, url) = item;
        let target = shoal_links::actions::Target { kind, number, url };
        Box::pin(async move {
            (self
                .links
                .apply_own(self, id, forge, account, target, action, Caller::root()))
            .await?;
            Ok(())
        })
    }

    fn check_conventions<'a>(
        &'a self,
        space: &'a Space,
        settings: &'a Effective,
        marks: &'a mut [ReviewMark],
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let Ok(space) = self.link_space_of(space).await else {
                return;
            };
            self.links.check_conventions(&space, settings, marks).await
        })
    }

    fn claim_change_items<'a>(
        &'a self,
        id: &'a SpaceId,
        others: &'a [&'a SpaceId],
    ) -> BoxFuture<'a, Result<shoal_daemon_base::claims::Claim>> {
        Box::pin(self.links.claim_change_items(id, others))
    }

    fn restack<'a>(
        &'a self,
        stacked: &'a SpaceId,
        restack: &'a Restack<'_>,
    ) -> BoxFuture<'a, Result<()>> {
        let restack = shoal_links::stack::Restack {
            base: restack.base,
            head: restack.head,
            merged_heads: restack.merged_heads,
            target: restack.target,
            onto: match restack.onto {
                Onto::Remote => shoal_links::stack::Onto::Remote,
                Onto::Local => shoal_links::stack::Onto::Local,
                Onto::Held => shoal_links::stack::Onto::Held,
            },
            new_base: restack.new_base.clone(),
            cause: restack.cause,
            account: restack.account,
        };
        Box::pin(async move { self.links.restack(self, stacked, &restack).await })
    }

    fn set_draft<'a>(
        &'a self,
        space: &'a Space,
        urls: &'a [ItemRef],
        draft: bool,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let space = self.link_space_of(space).await?;
            self.links.set_draft(self, &space, urls, draft).await
        })
    }
}

impl shoal_spaces::daemon::Merges for Manager {
    fn branch_merge_warning<'a>(
        &'a self,
        selector: &'a SpaceSelector,
    ) -> BoxFuture<'a, Result<Option<MergeWarning>>> {
        Box::pin(Manager::branch_merge_warning(self, selector))
    }

    fn follow_pushed_merge(&self, pushed: PushedMerge) -> BoxFuture<'_, Result<()>> {
        let PushedMerge {
            space,
            remotes,
            branch,
            commit,
        } = pushed;
        let pushed = shoal_links::wait::merge_lookups::PushedMerge {
            space,
            remotes,
            branch,
            commit,
        };
        Box::pin(self.links.follow_pushed_merge(self, pushed))
    }

    fn merged_unseen<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.links.merged_unseen(self, id))
    }

    fn merge_path<'a>(&'a self, selector: &'a SpaceSelector) -> BoxFuture<'a, Result<MergePath>> {
        Box::pin(self.links.merge_path(self, selector))
    }
}

impl shoal_spaces::daemon::Watches for Manager {
    fn queue_branch_conflict<'a>(
        &'a self,
        id: &'a SpaceId,
        branch: &'a BranchName,
        message: String,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.links.queue_branch_conflict(self, id, branch, message))
    }

    fn record_shoal_edit<'a>(
        &'a self,
        url: &'a ItemRef,
        edited: shoal_forge::updates::Edited,
    ) -> BoxFuture<'a, ()> {
        Box::pin(self.links.record_shoal_edit(url, edited))
    }

    fn record_space_edit<'a>(
        &'a self,
        id: &'a SpaceId,
        url: &'a ItemRef,
        edited: shoal_forge::updates::Edited,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.links.record_space_edit(self, id, url, edited))
    }
}
