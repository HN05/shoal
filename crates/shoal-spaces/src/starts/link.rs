//! Linking the issue a space starts on, before its agent runs.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::daemon::OpenIssue;
use crate::follow_ups::Notice;
use anyhow::Result;
use shoal_protocol::{links::issue::Claim, space_names::SpaceSelector};

use super::home::{Home, Recorded};
use crate::{
    forge::items::reference::ItemRef,
    model::Space,
    protocol::operations::LaunchIssue,
    removal::{InspectionPolicy, UnsavedWork},
    {log, notifications::AlertKind, scope::Caller},
};
use shoal_ids::space_ids::SpaceId;

/// By its URL, with the title and labels it was read open with, unless a
/// launch that names the space could not read it, and whether the start
/// takes it on while other spaces work it.
pub struct StartIssue {
    pub url: ItemRef,
    pub title: Option<String>,
    pub labels: Vec<String>,
    pub assign: bool,
    pub claim: Claim,
}

impl From<OpenIssue> for StartIssue {
    fn from(OpenIssue { url, title, labels }: OpenIssue) -> Self {
        Self {
            url,
            title: Some(title),
            labels,
            assign: true,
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
    /// Refuses before anything is recorded where other spaces work the
    /// `issue` that a new space below `parent` takes on, unless its claim
    /// shares it. A workspace the start reopens is no new space, and the
    /// link's own check decides its claim.
    pub(super) async fn check_start_claim(
        &self,
        daemon: &dyn Daemon,
        home: &Home<'_>,
        issue: Option<&StartIssue>,
        parent: &SpaceId,
    ) -> Result<()> {
        let Some(issue) = issue.filter(|issue| issue.assign) else {
            return Ok(());
        };
        if self.reopened_space(daemon, home).await?.is_some() {
            return Ok(());
        }
        (daemon
            .links()
            .check_new_issue_claim(&issue.url, parent, issue.claim))
        .await
    }

    /// Tells the starter what that warns of, and returns it. A new space
    /// whose issue cannot be linked is removed.
    pub(super) async fn link_start_issue(
        &self,
        daemon: &dyn Daemon,
        recorded: &Recorded,
        issue: Option<StartIssue>,
        caller: &Caller,
    ) -> Result<Vec<String>> {
        let Some(StartIssue {
            url,
            title,
            claim,
            assign,
            ..
        }) = issue
        else {
            return Ok(Vec::new());
        };
        let space = &recorded.space;
        let linked = if assign {
            let selector = SpaceSelector::id(&space.id);
            daemon
                .links()
                .set_issue(&selector, &url.into(), (title, claim), caller)
                .await
        } else {
            daemon
                .links()
                .relate_subject(&space.id, url, title, claim)
                .await
                .map(|()| Vec::new())
        };
        if linked.is_err() && !recorded.reused {
            self.discard_new(daemon, space).await;
        }
        let warnings = linked?;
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
        let notice = Notice::about(&space.name, &space.id, AlertKind::StartWarned, message);
        self.notify(daemon, notice).await;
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
