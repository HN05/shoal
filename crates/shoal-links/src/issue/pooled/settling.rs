use anyhow::Result;
use shoal_core::config::Effective;
use shoal_daemon_base::{
    alerts::{About, NewAlert},
    log,
};
use shoal_forge::items::assignment::AssignmentRequests;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{alerts::AlertKind, hub::pool::CarriedLogin, space_names::SpaceName};

use super::{Left, of_issue, of_space, record_assignee, take_on, ungranted};
use crate::{Links, daemon::Daemon, issue::assignees::unassigned};

impl Links {
    /// Put the accounts `[issue] assign` names here, for its repository, on
    /// the issues the pooled start of `space`, named `name`, links, as for
    /// a space started here whose agent waits in the queue. Each failure
    /// notifies the user.
    pub async fn settle_pooled_assignees(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        name: &SpaceName,
    ) {
        let mut warnings = Vec::new();
        for issue in of_space(&self.store.state(), space) {
            let Ok(url) = issue.url.parse::<ItemRef>() else {
                continue;
            };
            let assign = match self.pooled_settings(daemon, issue.origin.as_deref()).await {
                Ok(settings) => settings.issue.assign,
                Err(error) => {
                    warnings.push(unassigned(&url, &error));
                    continue;
                }
            };
            if assign.user() {
                match self.assign_pooled_user(space, &url).await {
                    Ok(released) => warnings.extend(released),
                    Err(error) => warnings.push(unassigned(&url, &error)),
                }
            }
            if assign.agent() {
                warnings.extend(self.assign_linked_agent(daemon, &url, false).await);
            }
        }
        self.notify_pooled(space, name, warnings).await;
    }

    /// Take back what the pooled start of `space`, named `name`, which
    /// left the pool without a claim, kept on the forge: the user's logins
    /// no space here stands for, and the agent account where nothing here
    /// works the issue any longer. Each failure notifies the user.
    pub async fn release_pooled_assignees(
        &self,
        daemon: &dyn Daemon,
        space: &SpaceId,
        name: &SpaceName,
        left: Left,
    ) {
        let Left {
            dropped,
            issues,
            origin,
        } = left;
        let mut warnings = self.release_assignees(dropped).await;
        match self.pooled_settings(daemon, origin.as_deref()).await {
            Ok(settings) if !settings.issue.assign.agent() => {}
            Ok(_) => {
                for url in &issues {
                    warnings.extend(self.assign_linked_agent(daemon, url, false).await);
                }
            }
            Err(error) => warnings.extend(issues.iter().map(|url| unassigned(url, &error))),
        }
        self.notify_pooled(space, name, warnings).await;
    }

    /// Take on the user's logins `carried` that the grant of the pooled
    /// start of `space` carries, once this machine recorded the space, so
    /// its removal takes them back. Releases those the space no longer
    /// stands for.
    pub async fn take_on_pooled_assignees(
        &self,
        space: &SpaceId,
        carried: Vec<CarriedLogin>,
    ) -> Result<()> {
        let id = space.to_owned();
        let dropped = (self.store)
            .write(move |tx| Ok(take_on(tx, &id, &carried)))
            .await?;
        for warning in self.release_assignees(dropped).await {
            log!("pooled start {space}: {warning}");
        }
        Ok(())
    }

    /// Whether the agent of a start that waits in this hub's pool works
    /// the issue `url`: one whose repository's `[issue] assign` here
    /// assigns the agent account, since its agent waits in the queue.
    pub(in crate::issue) async fn pooled_agent_works(
        &self,
        daemon: &dyn Daemon,
        url: &ItemRef,
    ) -> Result<bool> {
        for issue in of_issue(&self.store.state(), url.url()) {
            let settings = self
                .pooled_settings(daemon, issue.origin.as_deref())
                .await?;
            if settings.issue.assign.agent() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Assign the issue `url`, which the pooled start of `space` links, to
    /// the user's own login while the hub has yet to grant the start, and
    /// record the login for the start and, once Shoal added it, as
    /// Shoal's. A start that left the pool meanwhile releases it again;
    /// returns why a login it released stays.
    async fn assign_pooled_user(&self, space: &SpaceId, url: &ItemRef) -> Result<Vec<String>> {
        // A grant takes the same claim, so none carries the user's logins
        // while this adds one.
        let claim = self.claim_assignee_change(url.url()).await?;
        if !ungranted(&self.store.state(), space, url.url()) {
            return Ok(Vec::new());
        }
        let forge = self.forges.item_forge(url).await?;
        let assigned = forge.assign_own(&self.forges.user_account(), url).await?;
        let Some(assignment) = assigned else {
            return Ok(Vec::new());
        };
        self.record_shoal_edit(url, assignment.edited.clone()).await;
        let (space, issue, login) = (space.clone(), url.url().to_owned(), assignment.login);
        let added = assignment.added;
        let dropped = (self.store)
            .write(move |tx| Ok(record_assignee(tx, &space, &issue, (&login, added))))
            .await?;
        let Some(dropped) = dropped else {
            return Ok(Vec::new());
        };
        claim.release().await?;
        Ok(self.release_assignees(vec![dropped]).await)
    }

    /// The settings a space started here in the repository of `origin`
    /// would have: those of the repository registered with that origin, or
    /// the global config's where none is.
    async fn pooled_settings(
        &self,
        daemon: &dyn Daemon,
        origin: Option<&str>,
    ) -> Result<Effective> {
        let repository = match origin {
            Some(origin) => registered(daemon, origin).await?,
            None => None,
        };
        match repository {
            Some(id) => daemon.settings().repository_settings(&id).await,
            None => daemon.settings().settings_in(None).await,
        }
    }

    /// Tell the user `warnings` about the pooled start of `space`, named
    /// `name`.
    async fn notify_pooled(&self, space: &SpaceId, name: &SpaceName, warnings: Vec<String>) {
        for warning in warnings {
            let about = About::space(name, space);
            let alert = NewAlert::shoal(AlertKind::UnassignFailed, about, warning);
            self.notifications.notify_user(alert).await;
        }
    }
}

/// The repository registered here whose origin is `origin`, by the key
/// machines match repositories by.
async fn registered(
    daemon: &dyn Daemon,
    origin: &str,
) -> Result<Option<shoal_ids::repository_ids::RepositoryId>> {
    for repository in daemon.repositories().repositories().await? {
        let identity = shoal_core::repository::identity(&repository.source).await?;
        if identity.as_deref() == Some(origin) {
            return Ok(Some(repository.id));
        }
    }
    Ok(None)
}
