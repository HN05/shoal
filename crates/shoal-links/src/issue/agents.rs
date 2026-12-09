//! The agent account among the assignees of the issues spaces link as
//! assigned. `docs/design/forge.md` says when it joins and leaves.
use anyhow::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::{
    alerts::{About, NewAlert},
    log,
};
use shoal_forge::items::assignment::AssignmentRequests;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    alerts::AlertKind,
    model::{Actor, Space},
    space_names::SpaceSelector,
};
use shoal_store::{Key, State, Write};

use super::{decide, details};
use crate::{Links, daemon::Daemon, space::LinkSpace};

shoal_store::stored_record! {
    /// An issue this Shoal put or kept the agent account on.
    pub(crate) AgentIssueKind(StoredAgentIssue) kind agent_assigned_issues {
        fn key(issue: &StoredAgentIssue) -> Key {
            Key::new(issue.url.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = AgentIssueWriter;
    samples = vec![StoredAgentIssue {
        url: "https://forge.example/team/repo/issues/12".to_owned(),
    }];
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredAgentIssue {
    url: String,
}

/// A space that links an issue as assigned, and who assigned it there.
pub struct Linker {
    pub id: SpaceId,
    pub assigner: Actor,
}

impl Links {
    /// Settle the agent account on the issues the space `id` links as
    /// assigned, as its agent starts or stops or its work is done or
    /// resumes. Each failure notifies.
    pub async fn settle_agent_assignees(&self, daemon: &dyn Daemon, id: &SpaceId) {
        let (space, warnings) = match self.settle_space_agents(daemon, id).await {
            Ok(Some(settled)) => settled,
            Ok(None) => return,
            Err(error) => {
                log!("agent assignees of {id} not settled: {error:#}");
                return;
            }
        };
        for warning in warnings {
            let about = About::space(&space.name, id);
            let alert = NewAlert::shoal(AlertKind::UnassignFailed, about, warning);
            self.notifications
                .notify(daemon.coordinators(), alert)
                .await;
        }
    }

    /// Settle the agent account on the issues the space `id` links as
    /// assigned. Returns the space with why each issue that could not be
    /// settled was not, or nothing when it links none, as a chat without a
    /// repository never does.
    pub async fn settle_space_agents(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<(LinkSpace, Vec<String>)>> {
        let issues = settled_here(&self.store.state(), id)?;
        if issues.is_empty() {
            return Ok(None);
        }
        let space = self.link_space(daemon, &SpaceSelector::id(id)).await?;
        let warnings = self.settle_issue_agents(daemon, &space, &issues).await;
        Ok(Some((space, warnings)))
    }

    /// Settle the agent account on `issues`, which the removed `space`
    /// linked as assigned. Returns why each one that could not be settled
    /// was not; a space that linked none settles nothing.
    pub async fn settle_removed_agents(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        issues: &[ItemRef],
    ) -> Result<Vec<String>> {
        if issues.is_empty() {
            return Ok(Vec::new());
        }
        let linked = self.own_link_space(daemon, space.clone()).await?;
        Ok(self.settle_issue_agents(daemon, &linked, issues).await)
    }

    /// Settle the agent account on each of `issues`, which `space` links as
    /// assigned or just dropped, where the space's `[issue] assign` assigns
    /// it. Returns why each one that could not be settled was not.
    pub async fn settle_issue_agents(
        &self,
        daemon: &dyn Daemon,
        space: &LinkSpace,
        issues: &[ItemRef],
    ) -> Vec<String> {
        match daemon.settings().acting_settings(space).await {
            Ok(settings) if !settings.issue.assign.agent() => return Vec::new(),
            Ok(_) => {}
            Err(error) => return issues.iter().map(|url| unsettled(url, &error)).collect(),
        }
        let mut warnings = Vec::new();
        for url in issues {
            if let Err(error) = self.settle_issue_agent(daemon, url).await {
                warnings.push(unsettled(url, &error));
            }
        }
        warnings
    }

    /// Settle the agent account on the issue `url`, which a space whose
    /// `[issue] assign` assigns it just linked as assigned. Returns what the
    /// caller hears: with `others`, the issue's assignees other than the
    /// agent account and the user, or why it was not settled.
    pub async fn assign_linked_agent(
        &self,
        daemon: &dyn Daemon,
        url: &ItemRef,
        others: bool,
    ) -> Vec<String> {
        let assigned = match self.settle_issue_agent(daemon, url).await {
            Ok(Some(assigned)) if others => self.besides_user(url, assigned).await,
            Ok(_) => Vec::new(),
            Err(error) => return vec![unsettled(url, &error)],
        };
        match assigned.is_empty() {
            true => Vec::new(),
            false => vec![super::assignees::also_assigned(url, &assigned)],
        }
    }

    /// The `logins` of the issue `url`'s assignees but the user's own,
    /// which a user who assigned the issue to themselves needs no word of;
    /// all of them when the forge does not say which is the user's.
    async fn besides_user(&self, url: &ItemRef, logins: Vec<String>) -> Vec<String> {
        let user = match self.forges.item_forge(url).await {
            Ok(forge) => forge.assignee_login(&self.forges.user_account()).await,
            Err(error) => Err(error),
        };
        match user {
            Ok(Some(user)) => (logins.into_iter())
                .filter(|login| !login.eq_ignore_ascii_case(&user))
                .collect(),
            _ => logins,
        }
    }

    /// Put the agent account on the issue `url` while an agent works it,
    /// and take it off once none does. Returns the issue's other assignees,
    /// unless the agent account has no login of its own there.
    async fn settle_issue_agent(
        &self,
        daemon: &dyn Daemon,
        url: &ItemRef,
    ) -> Result<Option<Vec<String>>> {
        let _claim = self.claim_assignee_change(url.url()).await?;
        match self.agent_works_issue(daemon, url).await? {
            true => self.keep_agent_on(url).await,
            false => self.take_agent_off(url).await,
        }
    }

    /// Put the agent account on the issue `url`, or keep it there, and
    /// record that this Shoal did.
    async fn keep_agent_on(&self, url: &ItemRef) -> Result<Option<Vec<String>>> {
        let forge = self.forges.item_forge(url).await?;
        let Some(assigned) = forge.assign_own(&self.forges.agent_account(), url).await? else {
            return Ok(None);
        };
        self.record_shoal_edit(url, assigned.edited).await;
        let issue = url.url().to_owned();
        (self.store)
            .write(move |tx| {
                record_agent_assigned(tx, &issue);
                Ok(())
            })
            .await?;
        Ok(Some(assigned.others))
    }

    /// Take the agent account off the issue `url` where this Shoal put or
    /// kept it there, and leave it where another Shoal acting as the same
    /// account may have, whose agent may still work the issue.
    async fn take_agent_off(&self, url: &ItemRef) -> Result<Option<Vec<String>>> {
        let forge = self.forges.item_forge(url).await?;
        let account = self.forges.agent_account();
        if !agent_assigned_here(&self.store.state(), url.url()) {
            return forge.others_assigned(&account, url).await;
        }
        let removed = forge.unassign_own(&account, url).await?;
        if let Some(removed) = &removed {
            (self.record_shoal_edit(url, removed.edited.clone())).await;
        }
        let issue = url.url().to_owned();
        (self.store)
            .write(move |tx| {
                forget_agent_assigned(tx, &issue);
                Ok(())
            })
            .await?;
        Ok(removed.map(|removed| removed.others))
    }

    /// Whether an agent works the issue `url`: that of a space linking it
    /// as assigned, or of a start that waits in this hub's pool.
    async fn agent_works_issue(&self, daemon: &dyn Daemon, url: &ItemRef) -> Result<bool> {
        for linker in linkers(&self.store.state(), url.url()) {
            if self.agent_works(daemon, &linker).await? {
                return Ok(true);
            }
        }
        self.pooled_agent_works(daemon, url).await
    }

    /// Whether the agent of `linker`'s space works the issue it links,
    /// where its `[issue] assign` assigns the agent account: while its
    /// work is not done, it has an agent or one asleep, or else an agent
    /// assigned it the issue and no agent of its own ended since.
    async fn agent_works(&self, daemon: &dyn Daemon, linker: &Linker) -> Result<bool> {
        let space = self
            .link_space(daemon, &SpaceSelector::id(&linker.id))
            .await?;
        let settings = daemon.settings().acting_settings(&space).await?;
        if !settings.issue.assign.agent() {
            return Ok(false);
        }
        let agent = daemon.agents().space_agent(&linker.id).await?;
        if agent.done {
            return Ok(false);
        }
        Ok(agent.present || linker.assigner == Actor::Agent)
    }
}

/// Why the agent account could not be settled on the issue `url`.
fn unsettled(url: &ItemRef, error: &anyhow::Error) -> String {
    format!(
        "the agent account's assignment of {url} was not settled on the forge: {error:#}; \
         shoal issue edit {url} --add-assignee or --remove-assignee settles it"
    )
}

/// The issues the space `id` links as assigned whose agent account it
/// settles here: all but those it handed to the machine it moved to.
pub fn settled_here(state: &State, id: &SpaceId) -> Result<Vec<ItemRef>> {
    Ok(decide::worked(details::of_space(state, id)?))
}

/// Record that an agent of the space `id` ended: the issues an agent assigned
/// it count as worked only while it has an agent again.
pub fn agent_ended(tx: &Write<'_>, id: &SpaceId) -> Result<()> {
    for url in decide::agents_assigned(details::of_space(&tx.state(), id)?) {
        details::amend(tx, id, url.url(), |details| {
            details.linked_by = Some(Actor::User);
        });
    }
    Ok(())
}

/// Record that this Shoal put or kept the agent account on the issue `url`.
pub fn record_agent_assigned(tx: &Write<'_>, url: &str) {
    let issue = StoredAgentIssue {
        url: url.to_owned(),
    };
    tx.put(&AgentIssueWriter::new(), issue);
}

/// Whether this Shoal put or kept the agent account on the issue `url`.
pub fn agent_assigned_here(state: &State, url: &str) -> bool {
    state.get::<AgentIssueKind>(&Key::new(url)).is_some()
}

/// Forget that this Shoal put the agent account on the issue `url`.
pub fn forget_agent_assigned(tx: &Write<'_>, url: &str) {
    tx.remove(&AgentIssueWriter::new(), &Key::new(url));
}

/// Leave the agent account on `issues`, which a space that moved to
/// another machine, or a pooled start a machine recorded, links, to that
/// machine, where nothing here settles it.
pub fn hand_over_agent(tx: &Write<'_>, issues: &[ItemRef]) {
    for url in issues {
        let state = tx.state();
        if linkers(&state, url.url()).is_empty() && !super::pooled::links_issue(&state, url.url()) {
            forget_agent_assigned(tx, url.url());
        }
    }
}

/// The spaces here that link the issue `url` as assigned.
pub fn linkers(state: &State, url: &str) -> Vec<Linker> {
    decide::linkers(details::of_issue(state, url))
}
