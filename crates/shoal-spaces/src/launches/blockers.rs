use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, bail};
use shoal_daemon_base::blockers::WorkerBlockers;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::Launch;
use shoal_protocol::progress::{Blocker, NamedBlocker};
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    forge::items::{
        link::{LinkKind, Selection},
        reference::{ItemInput, ItemRef},
    },
    model::Workspace,
    protocol::ItemContext,
    scope::Caller,
    starts::StartIssue,
};

pub(super) struct AgentWork<'a> {
    pub repository: Option<&'a RepositoryId>,
    issues: Vec<&'a ItemRef>,
}

impl<'a> AgentWork<'a> {
    /// On the `issue` a new space of `repository` starts on, read.
    pub fn on(repository: Option<&'a RepositoryId>, issue: Option<&'a StartIssue>) -> Self {
        Self {
            repository,
            issues: issue
                .filter(|issue| issue.assign)
                .map(|issue| &issue.url)
                .into_iter()
                .collect(),
        }
    }

    pub fn of(workspace: &'a Workspace) -> Self {
        Self {
            repository: Some(workspace.repository_id()),
            issues: workspace
                .links
                .issues
                .iter()
                .map(|issue| &issue.url)
                .collect(),
        }
    }
}

impl Spaces {
    pub(super) async fn check_named_blockers(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        repository: Option<&RepositoryId>,
        caller: &Caller,
    ) -> Result<(Vec<Blocker>, Vec<Blocker>)> {
        let given = self
            .named_blockers(daemon, repository, &launch.blockers, caller)
            .await?;
        let named = self
            .claim_left(daemon, launch, repository, given.clone())
            .await?;
        if !named.is_empty() {
            daemon
                .queue()
                .check_blockers(repository, named.clone())
                .await?;
        }
        Ok((given, named))
    }

    pub(super) async fn launch_blockers(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        work: AgentWork<'_>,
        caller: &Caller,
    ) -> Result<WorkerBlockers> {
        let (given, named) = self
            .check_named_blockers(daemon, launch, work.repository, caller)
            .await?;
        if launch.now {
            return Ok(WorkerBlockers::default());
        }
        let mut assignments = Vec::new();
        if let Some(repository) = work.repository {
            for issue in work.issues {
                let blockers = self
                    .open_blockers(daemon, repository, issue, caller)
                    .await?;
                let extra = added_blockers(&given, blockers, launch.pooled.as_ref());
                let remaining = self
                    .claim_left(daemon, launch, Some(repository), extra)
                    .await?;
                if remaining.is_empty() {
                    assignments.clear();
                    break;
                }
                assignments.push(remaining);
            }
        }
        Ok(WorkerBlockers { named, assignments })
    }

    async fn open_blockers(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
        issue: &ItemRef,
        caller: &Caller,
    ) -> Result<Vec<Blocker>> {
        let input = ItemInput::Url(issue.clone());
        let mut forge = (self.forge_blockers(daemon, repository, &input, caller)).await?;
        for listed in self.listed_blockers(issue).await {
            if !forge.contains(&listed) {
                forge.push(listed);
            }
        }
        Ok(forge)
    }

    /// The open issues and PRs the "Blocked by" section of `issue` lists,
    /// which hold its agent on any machine of the hub. A body that cannot
    /// be read leaves them out, as a forge that cannot list dependencies
    /// does.
    async fn listed_blockers(&self, issue: &ItemRef) -> Vec<Blocker> {
        match self.section_blockers(issue).await {
            Ok(items) => items.into_iter().map(Blocker::from).collect(),
            Err(error) => {
                crate::log!(
                    "the items {issue}'s Blocked by section lists do not block its agent, since its body cannot be read: {error:#}"
                );
                Vec::new()
            }
        }
    }

    /// An issue is named by its URL, which a space without a `repository`
    /// takes as given. Refused when it names no item of `repository`.
    pub(crate) async fn named_blockers(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&RepositoryId>,
        named: &[String],
        caller: &Caller,
    ) -> Result<Vec<Blocker>> {
        if named.is_empty() {
            return Ok(Vec::new());
        }
        let context = match repository {
            Some(repository) => Some(self.launch_read_context(repository, caller).await?),
            None => None,
        };
        let mut blockers = Vec::new();
        for input in named {
            let named = NamedBlocker::parse(input)?;
            blockers.push(match (named.numbered(), named, &context) {
                (Some((kind, number)), _, Some(context)) => {
                    let input = ItemInput::Number(number);
                    self.selected_item(daemon, context, kind, input, caller)
                        .await?
                }
                (Some(_), _, None) => bail!(
                    "a space without a repository reads no {input}; pass --add-blocker with its URL"
                ),
                (None, NamedBlocker::Blocker(Blocker::Issue(issue)), Some(context)) => {
                    (self.selected_item(daemon, context, LinkKind::Issue, issue, caller)).await?
                }
                (None, NamedBlocker::Blocker(blocker), _) => blocker,
                (None, NamedBlocker::Resolve(_), _) => {
                    bail!("{input} names its repository; pass --add-blocker with its URL")
                }
            });
        }
        Ok(blockers)
    }

    /// `blockers`, of which the machine that claims a pooled start leaves
    /// out those its admission found cleared, such as the spaces completed
    /// while it waited in the pool.
    async fn claim_left(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        repository: Option<&RepositoryId>,
        blockers: Vec<Blocker>,
    ) -> Result<Vec<Blocker>> {
        match &launch.pooled {
            Some(pooled) if !blockers.is_empty() => {
                (daemon.queue().claimed_blockers(
                    repository,
                    (&pooled.id, pooled.edits.revision),
                    blockers,
                ))
                .await
            }
            _ => Ok(blockers),
        }
    }

    /// The blocker the `kind` item `input` names in `context`, by its URL.
    async fn selected_item(
        &self,
        daemon: &dyn Daemon,
        context: &ItemContext,
        kind: LinkKind,
        input: ItemInput,
        caller: &Caller,
    ) -> Result<Blocker> {
        let selection = Selection {
            kind: Some(kind),
            input: Some(input),
        };
        let selected = (daemon.items().select_context_items(
            &context.clone().into(),
            &selection,
            true,
            caller,
        ))
        .await?;
        let item = selected.items.into_iter().next();
        let item = anyhow::Context::with_context(item, || format!("no {} selected", kind.noun()))?;
        Ok(Blocker::from(item.url))
    }

    /// Open ones only. A forge that cannot list them, such as a repository
    /// with blocking issues turned off, leaves them out.
    async fn forge_blockers(
        &self,
        daemon: &dyn Daemon,
        repository: &RepositoryId,
        issue: &ItemInput,
        caller: &Caller,
    ) -> Result<Vec<Blocker>> {
        let context = self.launch_read_context(repository, caller).await?;
        match daemon.items().issue_blockers(&context, issue, caller).await {
            Ok(blockers) => Ok(blockers),
            Err(error) => {
                crate::log!(
                    "the issues blocking {issue} do not block its agent, since the forge cannot list them: {error:#}"
                );
                Ok(Vec::new())
            }
        }
    }

    /// In the caller's own space when that is of the repository, else in the
    /// checkout.
    pub async fn launch_read_context(
        &self,
        repository: &RepositoryId,
        caller: &Caller,
    ) -> Result<ItemContext> {
        // Another machine's space, and space 0, read through the checkout
        // here.
        let own = self.find_space(&caller.space_id).await?;
        Ok(match own.and_then(|space| space.repository_id().cloned()) {
            Some(own_repository) if own_repository == *repository => {
                ItemContext::space(SpaceSelector::id(&caller.space_id))
            }
            _ => ItemContext::Checkout(repository.clone()),
        })
    }
}

/// The blockers of `found` that the `given` ones leave out. A pooled start
/// carries those its first record found, which its claim judged with them.
fn added_blockers(
    given: &[Blocker],
    found: Vec<Blocker>,
    pooled: Option<&shoal_protocol::launches::PooledSpace>,
) -> Vec<Blocker> {
    (found.into_iter())
        .filter(|blocker| !given.contains(blocker))
        .filter(|blocker| {
            pooled.is_none_or(|space| {
                !space
                    .edits
                    .ignored_dependencies
                    .contains(&blocker.to_string())
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
