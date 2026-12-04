//! What a new workspace starts from where the launch names nothing: a new
//! branch, an existing one, an issue or a PR, which the caller picks.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::{
    Launch,
    settling::{Dialogue, OpenChoice, PickedSource, Starts},
};

use super::{Round, step::Step};
use shoal_core::launches::source;

impl Spaces {
    /// What a new workspace starts from, which the caller picks where the
    /// launch names nothing and `asks` holds.
    pub(super) async fn open_source(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        found: Option<&RepositoryId>,
        asks: bool,
        round: &Round<'_>,
    ) -> Result<Step<()>> {
        Ok(match source(launch, round.dialogue, asks)? {
            Source::Settled => Step::Settled(()),
            Source::Name => Step::Open(OpenChoice::BranchName { refused: None }),
            Source::Pick => Step::Open(OpenChoice::Source),
            Source::Branch => {
                let repository = found.context("a source is picked in a repository")?;
                let branches = self
                    .branch_options(daemon, repository, round.caller)
                    .await?;
                Step::Open(OpenChoice::Branch { options: branches })
            }
        })
    }
}

/// What a new workspace starts from where the launch names nothing: what
/// the caller picks, else a start begins as a chat and a creation is
/// refused. A creation whose caller picked a new branch asks its name.
fn source(launch: &Launch, dialogue: &Dialogue, asks: bool) -> Result<Source> {
    let creates = dialogue.starts == Starts::Workspace;
    let unnamed = match creates {
        true => source::names_no_branch(launch),
        false => source::names_nothing(launch),
    };
    if !(unnamed && asks) {
        return settled_source(launch, creates);
    }
    match (dialogue.source, creates) {
        (None, _) => Ok(Source::Pick),
        (Some(PickedSource::ExistingBranch), _) => Ok(Source::Branch),
        (Some(PickedSource::NewBranch), true) => Ok(Source::Name),
        (Some(PickedSource::NewBranch), false) => settled_source(launch, creates),
    }
}

/// What the source step leaves to the caller.
#[derive(Debug, PartialEq, Eq)]
enum Source {
    Settled,
    /// The source: a new branch, an existing one, an issue or a PR.
    Pick,
    /// The existing branch the caller picked to start on.
    Branch,
    /// The name of the new branch the caller picked.
    Name,
}

/// A start that names no branch begins as a chat, and a creation needs one.
fn settled_source(launch: &Launch, creates: bool) -> Result<Source> {
    match creates {
        true => anyhow::ensure!(
            !source::names_no_branch(launch),
            "name the workspace's branch with --branch, --issue or an issue, PR or branch link"
        ),
        false => source::ensure_branch_takes(launch)?,
    }
    Ok(Source::Settled)
}

#[cfg(test)]
mod tests;
