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

#[derive(Debug, PartialEq, Eq)]
enum Source {
    Settled,
    Pick,
    Branch,
    Name,
}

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
