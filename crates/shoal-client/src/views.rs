//! What `shoal view` reads from the forge through the daemon.
use std::collections::HashMap;

use crate::forge::items::reference::ItemInput;
use anyhow::Result;
use shoal_protocol::views::Viewed;

use crate::{
    connection::{self, Daemon},
    forge::{
        ci::{
            JobState,
            checks::CheckLog,
            run_view::{JobRef, RunJob, RunView},
        },
        items::link::{LinkKind, Selection},
    },
    output::view::{RunRead, Shown, ShownItem, ShownRun},
};
use shoal_protocol::{
    model::SelectedItem,
    protocol::{CiMethod, ItemMethod, RepoTarget},
};

/// The items `selection` names in the `target` repository, each as the
/// forge reports it now, in selection order: issues and PRs with their
/// comments when `comments` is set and the logs of a PR's failed checks, and
/// runs with their jobs and failed jobs' logs.
pub async fn read(
    daemon: &impl Daemon,
    target: RepoTarget,
    selection: Selection,
    comments: bool,
) -> Result<Vec<Shown>> {
    // Each run's URL names its repository.
    let runs_target = RepoTarget {
        repository: None,
        ..target.clone()
    };
    let viewed = view_items(daemon, target, selection, comments).await?;
    let runs = read_runs(daemon, &runs_target, &viewed.items).await;
    Ok(in_selection_order(viewed, runs))
}

/// The selection and its issues' and PRs' views, reassembled from the
/// pieces of JSON the daemon sends them in.
async fn view_items(
    daemon: &impl Daemon,
    target: RepoTarget,
    selection: Selection,
    comments: bool,
) -> Result<Viewed> {
    let method = ItemMethod::ViewItems {
        target,
        selection,
        comments,
    };
    connection::joined(daemon, method, "view").await
}

/// Each selected run with its jobs and failed jobs' logs, read from
/// `target`'s context.
async fn read_runs(
    daemon: &impl Daemon,
    target: &RepoTarget,
    items: &[SelectedItem],
) -> Vec<ShownRun> {
    let mut runs = Vec::new();
    for item in items {
        if item.kind() != LinkKind::Ci {
            continue;
        }
        let run = ItemInput::Url(item.url.clone());
        let read = read_run(daemon, target, &run).await;
        let read = read
            .map(|view| RunRead::Read(Box::new(view)))
            .unwrap_or_else(|error| RunRead::Failed {
                url: item.url.to_string(),
                errors: vec![format!("{error:#}")],
            });
        runs.push(ShownRun {
            kind: LinkKind::Ci,
            relations: item.relations.clone(),
            read,
        });
    }
    runs
}

/// The issues and PRs `viewed` read, with each issue's other workers, and
/// the runs, each read in selection order, merged back into that order.
fn in_selection_order(viewed: Viewed, runs: Vec<ShownRun>) -> Vec<Shown> {
    let (mut views, mut runs) = (viewed.views.into_iter(), runs.into_iter());
    let mut workers: HashMap<_, _> = (viewed.workers.into_iter())
        .map(|issue| (issue.url, issue.workers))
        .collect();
    (viewed.items.iter())
        .filter_map(|item| match item.kind().item() {
            Some(_) => views.next().map(|view| {
                Shown::Item(ShownItem {
                    view: Box::new(view),
                    relations: item.relations.clone(),
                    workers: workers.remove(&item.url).unwrap_or_default(),
                })
            }),
            None => runs.next().map(Shown::Run),
        })
        .collect()
}

/// The run `run` names with its jobs and the log tails of its failed jobs,
/// read in the `target` repository, or the one the run's URL names.
pub async fn read_run(
    daemon: &impl Daemon,
    target: &RepoTarget,
    run: &ItemInput,
) -> Result<RunView> {
    let mut view = run_with_jobs(daemon, target, run).await?;
    read_failed_job_logs(daemon, target, run, &mut view).await;
    Ok(view)
}

/// The run with its jobs, which arrive in pages of their own.
pub async fn run_with_jobs(
    daemon: &impl Daemon,
    target: &RepoTarget,
    run: &ItemInput,
) -> Result<RunView> {
    let (target, input) = (target.clone(), run.clone());
    let run = connection::request(
        daemon,
        CiMethod::ViewCiRun {
            target: target.clone(),
            run: input.clone(),
        },
    )
    .await?;
    let jobs =
        connection::pages::<RunJob>(daemon, CiMethod::CiRunJobs { target, run: input }).await?;
    Ok(RunView::new(run, jobs))
}

/// Add the logs of the run's failed jobs, recording those it cannot read.
async fn read_failed_job_logs(
    daemon: &impl Daemon,
    target: &RepoTarget,
    run: &ItemInput,
    view: &mut RunView,
) {
    let failed = view
        .jobs
        .iter()
        .filter(|job| job.state == JobState::Failed)
        .map(|job| (job.id, job.name.clone()))
        .collect::<Vec<_>>();
    for (id, name) in failed {
        match job_log(daemon, target, run, JobRef::Id(id)).await {
            Ok(log) => view.logs.push(log.tail()),
            Err(error) => view
                .errors
                .push(format!("{name}: log unavailable: {error:#}")),
        }
    }
}

/// The whole log of the run's `job`, read in the `target` repository, or
/// the one the run's URL names.
pub async fn job_log(
    daemon: &impl Daemon,
    target: &RepoTarget,
    run: &ItemInput,
    job: JobRef,
) -> Result<CheckLog> {
    let method = CiMethod::CiRunJobLog {
        target: target.clone(),
        run: run.clone(),
        job,
    };
    connection::joined(daemon, method, "job log").await
}
