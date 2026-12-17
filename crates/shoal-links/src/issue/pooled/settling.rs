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

    async fn notify_pooled(&self, space: &SpaceId, name: &SpaceName, warnings: Vec<String>) {
        for warning in warnings {
            let about = About::space(name, space);
            let alert = NewAlert::shoal(AlertKind::UnassignFailed, about, warning);
            self.notifications.notify_user(alert).await;
        }
    }
}

async fn registered(
    daemon: &dyn Daemon,
    origin: &str,
) -> Result<Option<shoal_ids::repository_ids::RepositoryId>> {
    let repositories = daemon.repositories().repositories().await?;
    let repository =
        shoal_core::repository::with_origin(&repositories, origin, &shoal_git::origins()).await;
    Ok(repository.map(|repository| repository.id.clone()))
}
