//! Rerunning failed and cancelling running CI jobs on a PR's current head.
pub mod approval;
pub(crate) mod check_names;
pub mod checks;
pub mod run;
pub mod run_action;
pub mod run_view;
pub mod runner;
pub(crate) mod runs;
pub mod statuses;
pub mod workflow;

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use shoal_refs::CommitId;

use crate::{
    capability::CapabilityRequests,
    ci::{
        check_names::select_check,
        checks::Checks,
        run_action::{Rerun, RunActionSteps, ensure_restarted},
        run_view::RunViewSteps,
    },
    items::item::ItemRequests,
    transport::{
        account::Account,
        api::{Request, TransportRequests},
    },
};
use shoal_forge_types::{
    ForgeRepo,
    ci::{CiAction, JobState},
    items::{
        item::ItemState,
        link::{ItemKind, LinkKind},
        reference::ItemRef,
    },
    numbers::{JobId, PullNumber, RunId, RunNumber},
    raw::HttpMethod,
};

/// A check on a PR's head under the name the forge shows, and the CI job it
/// reports when Shoal can act on that job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Job {
    pub(crate) name: String,
    pub(crate) state: JobState,
    pub(crate) location: Option<Location>,
}

/// A CI job in the repository, by the IDs its forge acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Location {
    GitHub {
        run: RunId,
        job: JobId,
    },
    GitLab {
        job: JobId,
    },
    /// Forgejo links a job by its run's number in the repository and its
    /// index in the run, neither an API ID.
    Forgejo {
        run_number: RunNumber,
        job_index: usize,
    },
}

/// A request that carries out an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Operation {
    /// POST to this endpoint under the repository's.
    Post(String),
    ForgejoRun {
        run_number: RunNumber,
        action: CiAction,
    },
    RerunForgejoJob {
        run_number: RunNumber,
        job_index: usize,
    },
}

/// The repository endpoints to POST to, in order, the checks they reach,
/// and the jobs they rerun that the forge must then show restarted.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub endpoints: Vec<String>,
    pub checks: Vec<String>,
    pub restarts: Vec<Restart>,
}

/// A request under the repository's that carries out an operation, and the
/// job it reruns alone, where the forge must then show that job restarted.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Endpoint {
    pub(crate) path: String,
    pub(crate) restart: Option<Restart>,
}

impl Endpoint {
    pub(crate) fn post(path: String) -> Self {
        Self {
            path,
            restart: None,
        }
    }
}

/// A job a rerun reached, in the run numbered `run`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restart {
    pub(crate) run: RunNumber,
    pub(crate) job: Rerun,
}

/// Planning and posting actions on a PR's CI jobs.
#[shoal_forge_derive::extension(pub CiRequests, pub(crate) CiSteps)]
impl ForgeRepo {
    /// What applying `action` to the named checks on the open PR's head, or to
    /// every CI job it applies to, sends and reaches.
    pub async fn plan_ci(
        &self,
        account: &Account,
        number: PullNumber,
        action: CiAction,
        names: &[String],
    ) -> Result<Plan> {
        self.require_on_server(account, action.capability()).await?;
        let head = self.open_head(account, number).await?;
        let jobs = self.ci_jobs(account, head.as_str()).await?;
        let selected = select(&self.kind(), &jobs, action, names)?;
        let (operations, checks) = operations(&self.kind(), &jobs, &selected, action)?;
        let (mut endpoints, mut restarts) = (Vec::new(), Vec::new());
        for operation in operations {
            let endpoint = self
                .kind()
                .ci_endpoint(self, account, head.as_str(), operation)
                .await?;
            push_new(&mut endpoints, endpoint.path);
            restarts.extend(endpoint.restart);
        }
        Ok(Plan {
            endpoints,
            checks,
            restarts,
        })
    }

    /// POST to each endpoint in order, stopping at the first failure, and
    /// return how many succeeded with the outcome.
    pub async fn post_ci(&self, account: &Account, endpoints: &[String]) -> (usize, Result<()>) {
        for (sent, endpoint) in endpoints.iter().enumerate() {
            let request = Request::new(HttpMethod::Post, self.repo_endpoint(endpoint), None);
            if let Err(error) = self.send(account, &request).await {
                return (sent, Err(error));
            }
        }
        (endpoints.len(), Ok(()))
    }

    /// Refuse when the forge shows a job of `restarts` still stopped at the
    /// attempt its rerun reached: it accepted the rerun but did not restart
    /// the job.
    pub async fn ensure_restarts(&self, account: &Account, restarts: &[Restart]) -> Result<()> {
        let mut runs = Vec::new();
        for restart in restarts {
            push_new(&mut runs, restart.run);
        }
        for number in runs {
            let url = ItemRef::numbered(self, LinkKind::Ci, number.get())?;
            let run = self.read_run(account, &url).await?;
            let jobs = self.jobs_of(account, &run).await?;
            let rerun: Vec<Rerun> = (restarts.iter())
                .filter(|restart| restart.run == number)
                .map(|restart| restart.job.clone())
                .collect();
            ensure_restarted(&rerun, &jobs)?;
        }
        Ok(())
    }

    /// Each check's latest attempt on `head`, with the job it links.
    async fn ci_jobs(&self, account: &Account, head: &str) -> Result<Vec<Job>> {
        let checks = self.kind().ci_checks(self, account, head).await?;
        Ok(checks
            .into_iter()
            .map(|(name, state, target)| Job {
                name,
                state,
                location: self.locate(&target),
            })
            .collect())
    }

    /// The CI job a check's web URL links in this repository, if any.
    fn locate(&self, target: &str) -> Option<Location> {
        self.kind().locate_job(self, target)
    }

    pub(crate) async fn open_head(
        &self,
        account: &Account,
        number: PullNumber,
    ) -> Result<CommitId> {
        let pull = self.read(account, ItemKind::Pr, number.get()).await?;
        ensure!(
            pull.item.state == ItemState::Open,
            "{} is not open",
            number.selector()
        );
        pull.head_sha.context("PR has no head commit")
    }
}

/// The jobs `action` applies to: those of the checks `names` select, as
/// `backend` matches each, at least one per name, or every CI job it
/// applies to. Other providers' checks have no job Shoal can act on.
fn select(
    backend: &impl Checks,
    jobs: &[Job],
    action: CiAction,
    names: &[String],
) -> Result<Vec<Job>> {
    let (applies, described) = action.applies_to();
    if names.is_empty() {
        let selected = jobs
            .iter()
            .filter(|job| applies(job.state) && job.location.is_some())
            .cloned()
            .collect::<Vec<_>>();
        ensure!(
            !selected.is_empty(),
            "no CI job on the PR's head is {described}"
        );
        return Ok(selected);
    }
    let mut checks = Vec::new();
    for name in names {
        let check = select_check(backend, jobs.iter().map(|job| job.name.as_str()), name)?;
        // A check named twice, or by two forms, is selected once.
        push_new(&mut checks, check);
    }
    let mut selected = Vec::new();
    for name in checks {
        let named = jobs.iter().filter(|job| job.name == name);
        let matching = named.filter(|job| applies(job.state)).collect::<Vec<_>>();
        ensure!(!matching.is_empty(), "check {name} is not {described}");
        ensure!(
            matching.iter().all(|job| job.location.is_some()),
            "check {name} does not link to a CI job in this repository"
        );
        selected.extend(matching.into_iter().cloned());
    }
    Ok(selected)
}

/// The operations that apply `action` to `selected` jobs among all of the
/// head's `jobs`, as `backend` plans each, and the checks they reach; jobs
/// that share an operation share it once.
fn operations(
    backend: &impl Checks,
    jobs: &[Job],
    selected: &[Job],
    action: CiAction,
) -> Result<(Vec<Operation>, Vec<String>)> {
    let mut operations = Vec::new();
    let mut checks = Vec::new();
    for job in selected {
        let (operation, reached) = backend.ci_operation(jobs, selected, job, action)?;
        push_new(&mut operations, operation);
        for name in reached {
            push_new(&mut checks, name);
        }
    }
    Ok((operations, checks))
}

/// Jobs of one run share its cancellation or rerun.
pub(crate) fn push_new<T: PartialEq>(items: &mut Vec<T>, item: T) {
    if !items.contains(&item) {
        items.push(item);
    }
}

/// A check's name, state and web URL.
pub(crate) type CiCheck = (String, JobState, String);

/// A check from the fields of a forge's check or status that hold its name
/// and web URL.
pub(crate) fn check(value: &Value, name: &str, state: JobState, target: &str) -> Result<CiCheck> {
    let name = value[name]
        .as_str()
        .filter(|name| !name.is_empty())
        .context("CI check has no name")?;
    let target = value[target].as_str().unwrap_or_default();
    Ok((name.into(), state, target.into()))
}

#[cfg(test)]
mod tests;
