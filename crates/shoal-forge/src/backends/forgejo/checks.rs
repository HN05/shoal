use anyhow::Result;
use shoal_refs::CommitId;

use super::{Forgejo, actions};
use crate::{
    backends::github_rest,
    ci::{CiCheck, Effect, Endpoint, Job, Location, Operation, Restart, checks::Checks},
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};
use shoal_forge_types::{
    ForgeRepo,
    ci::{CiAction, checks::CheckLog, job_failure::JobEnding},
    numbers::JobId,
};

impl Checks for Forgejo {
    async fn ci_checks(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        head: &str,
    ) -> Result<Vec<CiCheck>> {
        let endpoint = repo.repo_endpoint(&format!("commits/{head}/status?limit=50"));
        github_rest::commit_statuses(&repo.send(account, &Request::get(endpoint)).await?, self)
    }

    fn locate_job(&self, repo: &ForgeRepo, target: &str) -> Option<Location> {
        let (run_number, job_index) = actions::job_location(repo, target).ok()?;
        Some(Location::Forgejo {
            run_number,
            job_index,
        })
    }

    fn check_link(&self, repo: &ForgeRepo, target: &str) -> String {
        actions::job_url(repo, target)
    }

    fn short_check_names(&self, name: &str) -> Vec<String> {
        actions::short_check_names(name)
    }

    fn ci_operation(
        &self,
        jobs: &[Job],
        selected: &[Job],
        job: &Job,
        action: CiAction,
    ) -> Result<(Operation, Vec<String>)> {
        actions::operation(jobs, selected, job, action)
    }

    /// Forgejo links a job by its run's number and its index in the run, not
    /// the API IDs its actions take.
    async fn ci_endpoint(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        head: &str,
        operation: Operation,
    ) -> Result<Endpoint> {
        match operation {
            Operation::Post(endpoint) => Ok(Endpoint::post(endpoint)),
            // The run that posted a check on the head holds it, wherever it ran, so
            // cancelling it frees the check; rerunning a run of an older commit would
            // not.
            Operation::ForgejoRun { run_number, action } => {
                let (endpoint, on_head, effect) = match action {
                    CiAction::Rerun => ("rerun", Some(head), None),
                    CiAction::Cancel => ("cancel", None, Some(Effect::Cancel(run_number))),
                };
                let run = (actions::run_id_for(repo, account, run_number, on_head).await)
                    .map_err(actions::rerun_error)?;
                Ok(Endpoint {
                    path: format!("actions/runs/{run}/{endpoint}"),
                    effect,
                })
            }
            Operation::RerunForgejoJob {
                run_number,
                job_index,
            } => {
                let job = (actions::failed_job(repo, account, head, run_number, job_index).await)
                    .map_err(actions::rerun_error)?;
                Ok(Endpoint {
                    path: format!("actions/jobs/{}/rerun", job.id),
                    effect: Some(Effect::Restart(Restart {
                        run: run_number,
                        job,
                    })),
                })
            }
        }
    }

    async fn failed_check_log(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        pull: &shoal_forge_types::items::reference::ItemRef,
        name: &str,
    ) -> Result<CheckLog> {
        actions::failed_check_log(repo, account, pull, name).await
    }

    async fn failed_commit_log(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        head: &CommitId,
        name: &str,
    ) -> Result<CheckLog> {
        actions::failed_commit_log(repo, account, head.as_str(), name).await
    }

    fn failed_step(&self, log: &str) -> Option<String> {
        actions::failed_step(log)
    }

    fn job_ending(&self, log: &str) -> Option<JobEnding> {
        Some(actions::job_ending(log))
    }

    async fn listed_failed_step(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        job: JobId,
    ) -> Option<String> {
        actions::listed_failed_step(repo, account, job).await
    }
}
