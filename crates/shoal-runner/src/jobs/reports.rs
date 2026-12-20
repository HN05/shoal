use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use anyhow::{Context as _, Result};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{
    hub::{
        directory::RepositoryOrigin,
        pool::{HeardRevision, JobReport, LocalJob, ReportedJob},
    },
    model::{QueuedJob, Repository, RunnerLabels},
};

use shoal_forge::ci::runner::RunnerRequests;
use shoal_forge_types::{ForgeRepo, ci::runner::WaitingJob};

use super::lock;
use crate::{Runner, daemon::Daemon, log};

/// A poll queues its new jobs here once this passes, so a hub that stops
/// answering holds no poll up.
pub const HUB_WAIT: Duration = Duration::from_secs(3);

pub(super) struct Poll<'a> {
    pub(super) repository: &'a Repository,
    pub(super) forge: &'a ForgeRepo,
    /// The revision was heard before the poll began to read the forge's list.
    pub(super) heard: Option<HeardRevision>,
    pub(super) labels: &'a RunnerLabels,
    pub(super) listed: &'a HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reported {
    Pooled,
    /// In no hub, or one that did not answer.
    Local,
}

/// Kept so a later poll reports these jobs without reading their runs again.
#[derive(Default)]
pub struct ReportedJobs(std::sync::Mutex<HashMap<(RepositoryId, String), QueuedJob>>);

impl ReportedJobs {
    fn get(&self, repository: &RepositoryId, handle: &str) -> Option<QueuedJob> {
        let key = (repository.clone(), handle.to_owned());
        lock(&self.0).get(&key).cloned()
    }

    pub(super) fn knows(&self, repository: &RepositoryId, handle: &str) -> bool {
        self.get(repository, handle).is_some()
    }

    pub(super) fn all(&self, repository: &RepositoryId) -> Vec<QueuedJob> {
        (lock(&self.0).iter())
            .filter(|((of, _), _)| of == repository)
            .map(|(_, job)| job.clone())
            .collect()
    }

    pub(super) fn jobs(&self, repository: &RepositoryId, waiting: &[WaitingJob]) -> Vec<QueuedJob> {
        (waiting.iter())
            .filter_map(|job| self.get(repository, &job.handle))
            .collect()
    }

    fn keep(&self, repository: &RepositoryId, jobs: &[QueuedJob]) {
        let mut reported = lock(&self.0);
        for job in jobs {
            reported.insert((repository.clone(), job.job.handle.clone()), job.clone());
        }
    }

    pub(super) fn keep_listed(&self, repository: &RepositoryId, listed: &HashSet<String>) {
        lock(&self.0).retain(|(of, handle), _| of != repository || listed.contains(handle));
    }
}

impl Runner {
    /// Drops the jobs this machine queued itself that another machine claims.
    pub(super) async fn report_poll(
        &self,
        daemon: &dyn Daemon,
        poll: Poll<'_>,
        fresh: &[QueuedJob],
    ) -> Reported {
        let repository = poll.repository;
        let reported = async {
            let report = self.job_report(daemon, &poll, fresh).await?;
            let heard = poll.heard.clone();
            tokio::time::timeout(HUB_WAIT, daemon.hub().report_jobs(report, heard))
                .await
                .map_err(|_| anyhow::anyhow!("the hub did not answer within {HUB_WAIT:?}"))?
        };
        let dropped = match reported.await {
            Ok(Some(dropped)) => dropped,
            Ok(None) => return Reported::Local,
            Err(error) => {
                let name = repository.display_name();
                log!("runner: queueing the new jobs of {name} here, unpooled: {error:#}");
                return Reported::Local;
            }
        };
        self.jobs.reported.keep(&repository.id, fresh);
        for space in dropped {
            // One admission started meanwhile runs here too; the forge
            // gives the job to one runner.
            match self.drop_claimed_job(&space).await {
                Ok(true) => {}
                Ok(false) => log!(
                    "runner: the job of space {space}, which another machine claims, started here"
                ),
                Err(error) => log!(
                    "runner: could not drop the job of space {space}, which another machine claims: {error:#}"
                ),
            }
        }
        Reported::Pooled
    }

    async fn job_report(
        &self,
        daemon: &dyn Daemon,
        poll: &Poll<'_>,
        fresh: &[QueuedJob],
    ) -> Result<JobReport> {
        let repository = poll.repository;
        let origin = shoal_git::origins().identity(&repository.source).await?;
        let origin = origin.context("a repository without an origin pools no jobs")?;
        let local = self.local_jobs(&repository.id).await?;
        let present = daemon.spaces().present_spaces().await?;
        let mut jobs = Vec::new();
        for handle in poll.listed {
            let here = local.get(handle);
            let job = (here.map(|(job, _)| job.clone()))
                .or_else(|| fresh.iter().find(|job| &job.job.handle == handle).cloned())
                .or_else(|| self.jobs.reported.get(&repository.id, handle));
            // A job passed over here may have nothing more here than its
            // handle, which the report lists still.
            let Some(mut job) = job else {
                continue;
            };
            self.relink_job(&present, &repository.id, &mut job).await;
            job.job.labels = labels_as_matched(poll.forge, &job.job.labels);
            jobs.push(ReportedJob {
                job,
                local: here.and_then(|(_, local)| local.clone()),
            });
        }
        let repository = RepositoryOrigin {
            origin: Some(origin),
            url: None,
            name: repository.display_name().to_owned(),
        };
        Ok(JobReport {
            repository,
            polled_after: None,
            labels: runner_labels_as_matched(poll.forge, poll.labels),
            listed: poll.listed.iter().cloned().collect(),
            jobs,
            claimed: Vec::new(),
        })
    }

    async fn local_jobs(
        &self,
        repository: &RepositoryId,
    ) -> Result<HashMap<String, (QueuedJob, Option<LocalJob>)>> {
        let state = self.store.state();
        let mut local = HashMap::new();
        let waiting = self.records.queue().waiting_job_entries(&state, repository);
        let admitted = self
            .records
            .queue()
            .admitted_job_entries(&state, repository);
        let entries = (waiting.into_iter().map(|entry| (entry, false)))
            .chain(admitted.into_iter().map(|entry| (entry, true)));
        for (entry, admitted) in entries {
            let space = entry.space.as_ref();
            let here = space.and_then(|space| local_job(&state, space, admitted));
            local.insert(entry.job.job.handle.clone(), (entry.job, here));
        }
        for claim in super::claimed::claims(&state) {
            if claim.repository_id != *repository {
                continue;
            }
            let here = local_job(&state, &claim.space_id, true);
            local.insert(claim.job.job.handle.clone(), (claim.job, here));
        }
        Ok(local)
    }
}

fn local_job(state: &shoal_store::State, space: &SpaceId, admitted: bool) -> Option<LocalJob> {
    let number = shoal_store::space_records::number_of(state, space)?;
    Some(LocalJob {
        space: space.clone(),
        number,
        admitted,
    })
}

pub(super) fn runner_labels_as_matched(forge: &ForgeRepo, labels: &RunnerLabels) -> RunnerLabels {
    RunnerLabels {
        names: labels_as_matched(forge, &labels.names),
        workspace_containers: labels.workspace_containers,
    }
}

/// Labels compare as `forge` matches them, such as GitHub's whatever their
/// case.
pub(super) fn takes_as_matched(forge: &ForgeRepo, labels: &RunnerLabels, job: &[String]) -> bool {
    runner_labels_as_matched(forge, labels).take(&labels_as_matched(forge, job))
}

/// The hub knows no forge, so it compares the labels as the forge would.
pub(super) fn labels_as_matched(forge: &ForgeRepo, labels: &[String]) -> Vec<String> {
    labels
        .iter()
        .map(|label| forge.runner_label(label))
        .collect()
}

#[cfg(test)]
mod tests;
