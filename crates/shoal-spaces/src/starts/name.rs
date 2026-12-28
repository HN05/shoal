use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_protocol::space_names::SpaceName;

use super::{Preparing, StartIssue, Worktree, home::Home};
use crate::{config::modes::ModeName, log, protocol::operations::WorkspaceStart};

impl Spaces {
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

    async fn opened_pull_title(
        &self,
        daemon: &dyn Daemon,
        home: &Home<'_>,
        preparing: &Preparing,
    ) -> Option<String> {
        let (Some(repository), Some(Worktree::Opening(opening))) =
            (&home.repository, home.worktree.opened())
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
