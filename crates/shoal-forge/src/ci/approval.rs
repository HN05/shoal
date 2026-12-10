use anyhow::{Context, Result, ensure};
use shoal_forge_types::{
    ForgeRepo,
    capability::Capability,
    ci::{approval::WaitingRun, run_action::Run},
    items::{link::LinkKind, reference::ItemRef},
    numbers::PullNumber,
    raw::HttpMethod,
};

use crate::{
    capability::CapabilityRequests,
    ci::{CiSteps, run_action::RunActionSteps, runs::Runs},
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};

pub(crate) const RUNS_PAGE: usize = 50;

#[shoal_forge_derive::extension(pub ApprovalRequests)]
impl ForgeRepo {
    pub async fn waiting_runs(&self, account: &Account, head: &str) -> Result<Vec<WaitingRun>> {
        let mut waiting = Vec::new();
        for page in 1.. {
            let Some(path) = self.kind().waiting_runs_path(head, page) else {
                break;
            };
            let value = self
                .send(account, &Request::get(self.repo_endpoint(&path)))
                .await?;
            let runs = self
                .kind()
                .listed_runs(&value)
                .context("CI runs are not a list")?;
            for run in runs {
                let run = self.kind().run_item(self, run)?;
                if run.waiting {
                    waiting.push(WaitingRun {
                        url: ItemRef::parse_kind(LinkKind::Ci, &run.url)?,
                        workflow: run.workflow,
                    });
                }
            }
            if runs.len() < RUNS_PAGE {
                break;
            }
        }
        Ok(waiting)
    }

    pub async fn waiting_run(&self, account: &Account, run: &ItemRef) -> Result<Run> {
        self.require(Capability::ApproveRuns)?;
        let run = self.read_run(account, run).await?;
        ensure!(run.waiting, "{} does not wait for approval", run.url);
        Ok(run)
    }

    pub async fn approve_run(&self, account: &Account, run: &ItemRef) -> Result<String> {
        let run = self.waiting_run(account, run).await?;
        self.approve_waiting(account, run).await
    }

    pub async fn approve_waiting(&self, account: &Account, run: Run) -> Result<String> {
        let endpoint = self.repo_endpoint(&self.kind().approve_endpoint(&run)?);
        self.send(account, &Request::new(HttpMethod::Post, endpoint, None))
            .await?;
        Ok(run.url)
    }

    pub async fn approve_runs(
        &self,
        account: &Account,
        waiting: &[WaitingRun],
    ) -> (Vec<String>, Result<()>) {
        let mut approved = Vec::new();
        for run in waiting {
            match self.approve_run(account, &run.url).await {
                Ok(url) => approved.push(url),
                Err(error) => return (approved, Err(error)),
            }
        }
        (approved, Ok(()))
    }

    pub async fn pr_waiting_runs(
        &self,
        account: &Account,
        number: PullNumber,
    ) -> Result<Vec<WaitingRun>> {
        self.require(Capability::ApproveRuns)?;
        let head = self.open_head(account, number).await?;
        let runs = self.waiting_runs(account, head.as_str()).await?;
        ensure!(
            !runs.is_empty(),
            "no CI run on the PR's head waits for approval"
        );
        Ok(runs)
    }
}

#[cfg(test)]
mod tests;
