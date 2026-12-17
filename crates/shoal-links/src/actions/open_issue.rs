use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context as _, Result, bail};
use shoal_core::config::Effective;
use shoal_daemon_base::callers::{Caller, Requester};
use shoal_forge::{
    conventions,
    items::{
        attach::AttachRequests,
        create::{CreateRequests, Created},
    },
    transport::account::Account,
};
use shoal_forge_types::{
    ForgeRepo,
    items::{
        create::NewIssue,
        item::{Item, Opened},
        link::ItemKind,
    },
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    config::permissions::{Opening, OtherRepositories, PermissionKey, Permissions},
    links::OpenOutcome,
    model::Space,
    protocol::{ItemContext, RepoTarget},
};

use super::{IssueOptions, OpenOutcomeExt, Proposer, proposer};
use crate::{Links, daemon::Daemon, forges, space::LinkSpace};

const LINK_NEEDS_SPACE: &str =
    "--link needs a workspace or chat to assign the issue to; run this in one or pass --space";
const LINK_NEEDS_REPOSITORY: &str =
    "a chat without a repository links no issues; open the issue without --link";

impl Links {
    pub async fn open_issue(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        target: &RepoTarget,
        issue: NewIssue,
        options: IssueOptions<'_>,
        caller: &Caller,
    ) -> Result<OpenOutcome> {
        let link = options.link;
        anyhow::ensure!(!issue.title.trim().is_empty(), "the issue needs a title");
        let repository = target.repository.clone();
        let context = match &target.context {
            Some(ItemContext::Checkout(id)) => {
                anyhow::ensure!(!link, "{LINK_NEEDS_SPACE}");
                let account = self.forges.user_account();
                return (self.open_checkout_issue(daemon, id, issue, repository, account)).await;
            }
            Some(context) => context,
            None => {
                anyhow::ensure!(!link, "{LINK_NEEDS_SPACE}");
                return self
                    .open_outside_issue(daemon, issue, repository, caller)
                    .await;
            }
        };
        match self
            .issue_space(daemon, context, repository.as_deref())
            .await?
        {
            Some(space) => {
                (self.open_space_issue(daemon, space, issue, repository, options, caller)).await
            }
            None => {
                anyhow::ensure!(!link, "{LINK_NEEDS_REPOSITORY}");
                self.open_outside_issue(daemon, issue, repository, caller)
                    .await
            }
        }
    }

    async fn issue_space(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        context: &ItemContext,
        named: Option<&str>,
    ) -> Result<Option<LinkSpace>> {
        match self.outside_repositories(daemon, context).await? {
            Some(chat) => Ok((self.registered_named(daemon, named).await?)
                .map(|checkout| LinkSpace::acting_in(chat, checkout))),
            None => self.context_space(daemon, context).await.map(Some),
        }
    }

    async fn outside_repositories(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        context: &ItemContext,
    ) -> Result<Option<Space>> {
        let ItemContext::Space {
            space,
            repository: None,
        } = context
        else {
            return Ok(None);
        };
        let space = daemon.spaces().space(space).await.ok();
        Ok(space.filter(|space| space.repository_id().is_none()))
    }

    /// A scoped `caller` is refused where its permission would propose,
    /// since a proposal belongs to a registered repository.
    async fn open_outside_issue(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        issue: NewIssue,
        repository: Option<String>,
        caller: &Caller,
    ) -> Result<OpenOutcome> {
        let named = repository.context("name the repository the issue opens in with --repo")?;
        let forge = (self.forges.forge(&named).await)
            .with_context(|| format!("{named} is not registered; name it by its URL"))?;
        let destination = IssueDestination {
            forge,
            elsewhere: true,
        };
        let permissions = daemon
            .permissions()
            .caller_permissions(caller, None)
            .await?;
        anyhow::ensure!(
            destination.opening(&permissions)? == Opening::Direct,
            "agents propose issues only in registered repositories from a chat without a \
             repository, and {}; ask the user to open it",
            permissions
                .issue_other_repositories
                .cited("issue_other_repositories")
        );
        let account = self.forges.account(caller.actor());
        let Created { item, unfinished } =
            (destination.forge).create_issue(&account, &issue).await?;
        Ok(OpenOutcome::opened(Opened {
            item,
            created: true,
            linked: false,
            warnings: unfinished.into_iter().collect(),
            blockers: Vec::new(),
        }))
    }

    async fn open_space_issue(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: LinkSpace,
        issue: NewIssue,
        repository: Option<String>,
        options: IssueOptions<'_>,
        caller: &Caller,
    ) -> Result<OpenOutcome> {
        let link = options.link;
        anyhow::ensure!(!link || space.keeps_links(), "{LINK_NEEDS_REPOSITORY}");
        let proposer = proposer(daemon, caller).await;
        // Cleanup claims the space's items, so it cannot remove the space
        // between opening the issue and linking it, nor a link take its
        // issue's place meanwhile.
        let _claim = self.claims.space_items([&space.id]).await?;
        let directory = self.issue_directory(daemon, &space).await?;
        let settings = daemon.settings().acting_settings(&space).await?;
        let own = self.forges.origin_forge(&directory).await?;
        let destination = self.issue_destination(own, repository.as_deref()).await?;
        anyhow::ensure!(
            !link || !destination.elsewhere,
            "an issue in another repository cannot be linked; open it without --link"
        );
        let permissions = daemon
            .permissions()
            .caller_permissions(caller, Some(space.repository_id()));
        let opening = destination.opening(&permissions.await?)?;
        let required = destination.required(&settings);
        if opening != Opening::Direct {
            return (self.propose_issue_at(
                daemon,
                &space,
                &destination,
                required,
                issue,
                options,
                proposer,
            ))
            .await;
        }
        let account = self.forges.agent_account();
        let created = destination.create(&account, &directory, &issue, required);
        let (item, warnings) = created.await?;
        (self.keep_opened_issue(daemon, &space, item, warnings, link, caller)).await
    }

    async fn keep_opened_issue(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        item: Item,
        warnings: Vec<String>,
        link: bool,
        caller: &Caller,
    ) -> Result<OpenOutcome> {
        let (linked, kept) = match space.keeps_links() {
            true => {
                let assigner = caller.actor();
                (self.keep_created(daemon, &space.id, ItemKind::Issue, &item, link, assigner))
                    .await?
            }
            false => (false, Vec::new()),
        };
        Ok(OpenOutcome::opened(Opened {
            item,
            created: true,
            linked,
            warnings: kept.into_iter().chain(warnings).collect(),
            blockers: Vec::new(),
        }))
    }

    /// A workspace is read again, under the gate the caller holds.
    async fn issue_directory(&self, daemon: &dyn Daemon, space: &LinkSpace) -> Result<PathBuf> {
        if space.worktree().is_none() {
            let checkout = daemon.repositories().repository(space.repository_id());
            return Ok(checkout.await?.path);
        }
        let workspace = daemon.spaces().workspace_by_id(&space.id).await?;
        daemon.spaces().verify_worktree(&workspace).await?;
        // Refuse before creating anything that could not then be recorded
        // or linked.
        anyhow::ensure!(
            workspace.state.accepts_links(),
            "workspace cannot accept an issue in its current state"
        );
        Ok(workspace.path.clone())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the issue and where it opens, beside the daemon and its proposer"
    )]
    async fn propose_issue_at(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        destination: &IssueDestination,
        required: &[String],
        issue: NewIssue,
        options: IssueOptions<'_>,
        proposer: Proposer,
    ) -> Result<OpenOutcome> {
        let (forge, account) = (&destination.forge, self.forges.agent_account());
        conventions::require(forge, &account, ItemKind::Issue, required, &issue.labels).await?;
        forge.check_uploads(&account, &issue.attachments).await?;
        let repository = destination.repository();
        let proposed = self
            .propose_issue(daemon, space, issue, repository, options, proposer)
            .await?;
        Ok(OpenOutcome::Proposed(proposed))
    }

    /// Only unscoped callers open from a checkout, so nothing is proposed.
    async fn open_checkout_issue(
        self: &Arc<Self>,
        daemon: &dyn Daemon,
        id: &RepositoryId,
        issue: NewIssue,
        repository: Option<String>,
        account: Account,
    ) -> Result<OpenOutcome> {
        let checkout = daemon.repositories().repository(id).await?;
        let settings = daemon.settings().repository_settings(&checkout.id).await?;
        let own = self.forges.checkout_forge(&checkout).await?;
        let destination = self.issue_destination(own, repository.as_deref()).await?;
        let required = destination.required(&settings);
        let (item, warnings) = destination
            .create(&account, &checkout.path, &issue, required)
            .await?;
        Ok(OpenOutcome::opened(Opened {
            item,
            created: true,
            linked: false,
            warnings,
            blockers: Vec::new(),
        }))
    }

    async fn issue_destination(
        self: &Arc<Self>,
        own: ForgeRepo,
        named: Option<&str>,
    ) -> Result<IssueDestination> {
        let forge = forges::named(&self.forges, own.clone(), named).await?;
        let elsewhere = forge != own;
        Ok(IssueDestination { forge, elsewhere })
    }
}

struct IssueDestination {
    forge: ForgeRepo,
    elsewhere: bool,
}

impl IssueDestination {
    fn opening(&self, permissions: &Permissions) -> Result<Opening> {
        if !self.elsewhere {
            return (permissions.issue_open).opening(PermissionKey::IssueOpen, "open issues");
        }
        let other = permissions.issue_other_repositories;
        match other.value {
            OtherRepositories::Deny => bail!(
                "agents cannot open issues in {}: {}",
                self.forge.repository_url(),
                other.cited("issue_other_repositories")
            ),
            OtherRepositories::Propose => Ok(Opening::Propose),
            OtherRepositories::Gate => Ok(Opening::Gate),
            OtherRepositories::Direct => Ok(Opening::Direct),
        }
    }

    fn required<'a>(&self, settings: &'a Effective) -> &'a [String] {
        if self.elsewhere {
            &[]
        } else {
            &settings.issue.required_labels
        }
    }

    async fn create(
        &self,
        account: &Account,
        directory: &Path,
        issue: &NewIssue,
        required: &[String],
    ) -> Result<(Item, Vec<String>)> {
        let forge = &self.forge;
        conventions::require(forge, account, ItemKind::Issue, required, &issue.labels).await?;
        let Created { item, unfinished } = forge.create_issue(account, issue).await?;
        let checked = self
            .warnings(account, directory, &item, issue, required)
            .await;
        let warnings = unfinished.into_iter().chain(checked).collect();
        Ok((item, warnings))
    }

    async fn warnings(
        &self,
        account: &Account,
        worktree: &Path,
        item: &Item,
        issue: &NewIssue,
        required: &[String],
    ) -> Vec<String> {
        if self.elsewhere {
            return Vec::new();
        }
        let body = Some(issue.body.as_str());
        conventions::warnings(&self.forge, account, worktree, item, body, required).await
    }

    fn repository(&self) -> Option<String> {
        self.elsewhere.then(|| self.forge.repository_url())
    }
}
