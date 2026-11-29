//! Linking a new space to the issue its start names, assigned, as the
//! caller's account on the forge. A new space whose issue cannot be linked
//! is removed, since nothing ran in it yet.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::daemon::OpenIssue;
use anyhow::Result;
use shoal_protocol::{links::issue::Claim, space_names::SpaceSelector};

use super::home::Recorded;
use crate::{
    forge::items::reference::ItemRef,
    model::Space,
    protocol::operations::LaunchIssue,
    removal::{InspectionPolicy, UnsavedWork},
    {log, notifications::AlertKind, scope::Caller},
};

/// By its URL, with the title and labels it was read open with, unless a
/// launch that names the space could not read it, and whether the start
/// takes it on while other spaces work it.
pub struct StartIssue {
    pub url: ItemRef,
    pub title: Option<String>,
    pub labels: Vec<String>,
    pub claim: Claim,
}

impl From<OpenIssue> for StartIssue {
    fn from(OpenIssue { url, title, labels }: OpenIssue) -> Self {
        Self {
            url,
            title: Some(title),
            labels,
            claim: Claim::Sole,
        }
    }
}

impl From<&StartIssue> for LaunchIssue {
    /// Titled by its URL where it was not read.
    fn from(issue: &StartIssue) -> Self {
        Self {
            url: issue.url.clone(),
            title: (issue.title.clone()).unwrap_or_else(|| issue.url.to_string()),
            labels: issue.labels.clone(),
        }
    }
}

impl Spaces {
    /// Tells the starter what that warns of, and returns it. A new space
    /// whose issue cannot be assigned is removed.
    pub(super) async fn link_start_issue(
        &self,
        daemon: &dyn Daemon,
        recorded: &Recorded,
        issue: Option<StartIssue>,
        caller: Option<&Caller>,
    ) -> Result<Vec<String>> {
        let Some(StartIssue {
            url, title, claim, ..
        }) = issue
        else {
            return Ok(Vec::new());
        };
        let space = &recorded.space;
        let selector = SpaceSelector::id(&space.id);
        let assigned = daemon
            .set_issue(&selector, &url.into(), (title, claim), caller)
            .await;
        if assigned.is_err() && !recorded.reused {
            self.discard_new(daemon, space).await;
        }
        let warnings = assigned?;
        self.tell_start_warnings(daemon, space, &warnings).await;
        Ok(warnings)
    }

    /// The starter is the agent of the nearest space above with one, else
    /// the user.
    pub async fn tell_start_warnings(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        warnings: &[String],
    ) {
        if warnings.is_empty() {
            return;
        }
        let message = format!("starting {} warned: {}", space.name, warnings.join("; "));
        let kind = AlertKind::StartWarned;
        daemon
            .coordination()
            .notify_space(
                daemon.coordination_daemon(),
                &space.name,
                &space.id,
                kind,
                message,
            )
            .await;
    }

    /// Nothing ran in it yet.
    async fn discard_new(&self, daemon: &dyn Daemon, space: &Space) {
        let removal = self
            .remove_selected(
                daemon,
                &SpaceSelector::id(&space.id),
                UnsavedWork::All,
                InspectionPolicy::GitOnly,
            )
            .await;
        if let Err(error) = removal {
            log!(
                "cannot remove {} after its creation failed: {error:#}",
                space.name
            );
        }
    }
}
