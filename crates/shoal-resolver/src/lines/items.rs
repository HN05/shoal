use anyhow::{Result, bail};
use shoal_forge_types::ci::JobState;
use shoal_forge_types::items::item::ItemState;
use shoal_forge_types::items::link::ItemKind as ForgeKind;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::status_lines::{IssueLine, PrLine, PrState, RunLine, RunState};
use shoal_selectors::{RepositoryItem, Selector};

use super::Describing;
use crate::sets::states;

impl Describing<'_> {
    pub(super) async fn issue(&self, item: RepositoryItem, url: &ItemRef) -> Result<IssueLine> {
        let id = self.forge_of(item)?;
        let forge = self.daemon.forge();
        let read = forge
            .item(self.caller, id, ForgeKind::Issue, item.number)
            .await?;
        Ok(IssueLine {
            title: read.title,
            state: read.state,
            spaces: self.graph.owning(url).len(),
        })
    }

    pub(super) async fn pr(&self, item: RepositoryItem) -> Result<PrLine> {
        let id = self.forge_of(item)?;
        let (title, state) = self.pr_state(id, item.number).await?;
        Ok(PrLine { title, state })
    }

    /// The title and state of the PR `number` of the repository `id`.
    pub(super) async fn pr_state(
        &self,
        id: &RepositoryId,
        number: u64,
    ) -> Result<(String, PrState)> {
        let forge = self.daemon.forge();
        let (item, status) = futures_util::future::try_join(
            forge.item(self.caller, id, ForgeKind::Pr, number),
            forge.pr_status(self.caller, id, number),
        )
        .await?;
        let draft = item.pr.as_ref().is_some_and(|pr| pr.draft);
        let mut state = PrState::of(&status, draft);
        if item.state == ItemState::Open {
            match forge.pr_queue_place(id, &item).await {
                Ok(queue) => state.queue = queue,
                Err(error) => add_error(&mut state, format!("merge queue unread: {error:#}")),
            }
        }
        Ok((item.title, state))
    }

    pub(super) async fn run(&self, item: RepositoryItem) -> Result<RunLine> {
        let id = self.forge_of(item)?;
        let forge = self.daemon.forge();
        let run = forge.run(self.caller, id, item.number).await?;
        let state = states::run_state(&run);
        let failed_jobs = match state {
            RunState::Failed => (forge.run_jobs(self.caller, id, item.number).await?)
                .into_iter()
                .filter(|job| {
                    job.state == JobState::Failed
                        || job.result.is_some_and(|result| result.failed())
                })
                .map(|job| job.name)
                .collect(),
            _ => Vec::new(),
        };
        Ok(RunLine {
            workflow: run.workflow,
            state,
            failed_jobs,
        })
    }

    /// The repository whose forge this machine reads for `item`.
    fn forge_of(&self, item: RepositoryItem) -> Result<&RepositoryId> {
        let Some(number) = item.repository else {
            bail!("{} names no repository", item.number);
        };
        let repository = Selector::Repository(number);
        match self.graph.repository(number) {
            Some(registered) if registered.here => Ok(&registered.repository.id),
            Some(_) => bail!(
                "{repository} is registered on another machine, whose forge this machine does not read"
            ),
            None => bail!("{repository} is not registered"),
        }
    }
}

/// An error beside those `state` reports, so the line keeps what was read.
fn add_error(state: &mut PrState, error: String) {
    state.error = Some(match state.error.take() {
        Some(earlier) => format!("{earlier}; {error}"),
        None => error,
    });
}
