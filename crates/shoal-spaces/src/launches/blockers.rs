//! What holds a launch's agent: the spaces, queued agents and issues the
//! launch names, and the issues and PRs that its forge records as blocking
//! the issue the agent works on, or that issue's "Blocked by" section
//! lists. Every launch's agent, in a chat or a workspace, new or
//! existing, is held the same way.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, bail};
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

/// What a launch's agent starts on: the repository of its space, if any,
/// and the issue it works on.
#[derive(Clone, Copy)]
pub(super) struct AgentWork<'a> {
    pub repository: Option<&'a RepositoryId>,
    pub issue: Option<&'a ItemRef>,
}

impl<'a> AgentWork<'a> {
    /// On the `issue` a new space of `repository` starts on, read.
    pub fn on(repository: Option<&'a RepositoryId>, issue: Option<&'a StartIssue>) -> Self {
        Self {
            repository,
            issue: issue.map(|issue| &issue.url),
        }
    }

    /// Of the existing `workspace`'s worker, on its assigned issue.
    pub fn of(workspace: &'a Workspace) -> Self {
        Self {
            repository: Some(workspace.repository_id()),
            issue: (workspace.links.issue()).map(|issue| &issue.url),
        }
    }
}

impl Spaces {
    /// Nothing for an agent the launch starts now. Otherwise what it names,
    /// and, unless it brings a task of its own and so does not work on its
    /// issue, the open issues the forge records as blocking that issue and
    /// those its "Blocked by" section lists.
    pub(super) async fn launch_blockers(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        work: AgentWork<'_>,
        caller: &Caller,
    ) -> Result<Vec<Blocker>> {
        // What it names must exist even where it starts now.
        let given = self.named_blockers(daemon, work.repository, &launch.blockers, caller);
        let given = given.await?;
        let named = (self.waited_blockers(daemon, launch, work.repository, given.clone())).await?;
        if launch.now {
            return Ok(Vec::new());
        }
        let forge = (self.issue_blockers(daemon, launch, work, caller)).await?;
        let forge = added_blockers(&given, forge);
        let forge = (self.claim_left(daemon, launch, work.repository, forge)).await?;
        Ok([named, forge].concat())
    }

    /// Unless the launch brings a task of its own, and so does not work on
    /// its issue, the open issues the forge records as blocking that issue
    /// and those its "Blocked by" section lists.
    async fn issue_blockers(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        work: AgentWork<'_>,
        caller: &Caller,
    ) -> Result<Vec<Blocker>> {
        let on_issue = launch.task.is_empty() && launch.prompt.is_none();
        let (Some(repository), Some(issue)) = (work.repository, work.issue) else {
            return Ok(Vec::new());
        };
        if !on_issue {
            return Ok(Vec::new());
        }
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
    async fn named_blockers(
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

    /// The `named` blockers `launch` waits for, refused where they name
    /// work a launch in `repository`, or in none, could not wait for.
    async fn waited_blockers(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        repository: Option<&RepositoryId>,
        named: Vec<Blocker>,
    ) -> Result<Vec<Blocker>> {
        let named = (self.claim_left(daemon, launch, repository, named)).await?;
        if !named.is_empty() {
            (daemon.queue().check_blockers(repository, named.clone())).await?;
        }
        Ok(named)
    }

    /// `blockers`, of which the machine that claims a pooled start leaves
    /// out those its admission found cleared, such as the spaces removed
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
                (daemon
                    .queue()
                    .claimed_blockers(repository, &pooled.id, blockers))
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
fn added_blockers(given: &[Blocker], found: Vec<Blocker>) -> Vec<Blocker> {
    (found.into_iter())
        .filter(|blocker| !given.contains(blocker))
        .collect()
}

#[cfg(test)]
mod tests;
