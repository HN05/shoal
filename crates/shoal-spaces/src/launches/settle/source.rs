use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::{
    Launch,
    settling::{Dialogue, OpenChoice, PickedSource},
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
    if !(source::names_nothing(launch) && asks) {
        return settled_source(launch);
    }
    match dialogue.source {
        None => Ok(Source::Pick),
        Some(PickedSource::ExistingBranch) => Ok(Source::Branch),
        Some(PickedSource::NewBranch) => settled_source(launch),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Source {
    Settled,
    Pick,
    Branch,
}

fn settled_source(launch: &Launch) -> Result<Source> {
    source::ensure_branch_takes(launch)?;
    Ok(Source::Settled)
}

#[cfg(test)]
mod tests;
