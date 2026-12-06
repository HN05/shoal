//! The name of a new space: the one the start names, else its issue's
//! title, else the title of the PR a workspace opens at its head or links,
//! else its home's.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_protocol::space_names::SpaceName;

use super::{Preparing, StartIssue, Worktree, home::Home};
use crate::{config::modes::ModeName, log, protocol::operations::WorkspaceStart};

impl Spaces {
    /// `None` for a workspace named after its branch.
    pub(super) async fn start_name(
        &self,
        daemon: &dyn Daemon,
        home: &Home<'_>,
        named: Option<SpaceName>,
        issue: Option<&StartIssue>,
        preparing: &Preparing,
    ) -> Result<Option<SpaceName>> {
        if named.is_some() {
            return Ok(named);
        }
        // The name a title without a word that names gives, which says
        // what the start opens.
        let fallback = match home.opens_worktree() {
            true => "workspace",
            false => "chat",
        };
        if let Some(title) = issue.and_then(|issue| issue.title.as_ref()) {
            return Ok(Some(SpaceName::derive(title, fallback)));
        }
        if let Some(title) = self.opened_pull_title(daemon, home, preparing).await {
            return Ok(Some(SpaceName::derive(&title, fallback)));
        }
        let mode = preparing.mode().unwrap_or(ModeName::DEFAULT);
        self.home_name(daemon, home, &mode).await
    }

    /// A PR that cannot be read leaves the workspace named after its branch,
    /// and linking it reports why.
    async fn opened_pull_title(
        &self,
        daemon: &dyn Daemon,
        home: &Home<'_>,
        preparing: &Preparing,
    ) -> Option<String> {
        let (Some(repository), Some(Worktree::Opening(opening))) =
            (&home.repository, &home.worktree)
        else {
            return None;
        };
        let input = match &opening.start {
            WorkspaceStart::PullHead { url, .. } => &url.clone().into(),
            _ => preparing.pr.as_ref()?,
        };
        let read = async {
            let checkout = daemon
                .repositories()
                .repository(repository.into())
                .await?
                .path;
            daemon.items().read_pull_title(&checkout, input).await
        };
        match read.await {
            Ok(title) => Some(title),
            Err(error) => {
                log!("PR {input} not read to name its workspace: {error:#}");
                None
            }
        }
    }
}
