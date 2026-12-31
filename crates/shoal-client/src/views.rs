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
            run_view::{JobRef, RunView},
        },
        items::link::{LinkKind, Selection},
    },
    output::view::{Details, EntityView, RunRead, ShownItem, ShownRun},
};
use shoal_protocol::{
    entities::Entity,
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
) -> Result<Vec<EntityView>> {
    // Each run's URL names its repository.
    let runs_target = RepoTarget {
        repository: None,
        ..target.clone()
    };
    let viewed = items(daemon, target, selection, comments).await?;
    let runs = read_runs(daemon, &runs_target, &viewed.items).await;
    Ok(in_selection_order(viewed, runs))
}

/// The issues and PRs `selection` names in the `target` repository as the
/// forge reports them now, with their comments when `comments` is set, and
/// the CI runs it names, which [`read_run`] reads.
pub async fn items(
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
fn in_selection_order(viewed: Viewed, runs: Vec<ShownRun>) -> Vec<EntityView> {
    let (mut views, mut runs) = (viewed.views.into_iter(), runs.into_iter());
    let mut workers: HashMap<_, _> = (viewed.workers.into_iter())
        .map(|issue| (issue.url, issue.workers))
        .collect();
    let selectors: HashMap<_, _> = (viewed.selectors.into_iter())
        .map(|item| (item.url, item.selector))
        .collect();
    (viewed.items.into_iter())
        .filter_map(|item| {
            let details = match item.kind().item() {
                Some(_) => Details::Item(Box::new(ShownItem {
                    view: Box::new(views.next()?),
                    relations: item.relations,
                    workers: workers.remove(&item.url).unwrap_or_default(),
                })),
                None => Details::Run(Box::new(runs.next()?)),
            };
            let selector = selectors.get(&item.url).copied();
            let entity = Entity::Item { url: item.url };
            Some(EntityView::detailed(selector, entity, details))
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
    let run_read = crate::ci::run(target.clone(), run.clone())
        .send(daemon)
        .await?;
    let jobs = crate::ci::jobs(target.clone(), run.clone())
        .send(daemon)
        .await?;
    Ok(RunView::new(run_read, jobs))
}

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
