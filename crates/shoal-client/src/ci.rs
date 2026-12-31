use crate::forge::items::reference::ItemInput;
use std::collections::BTreeMap;

use anyhow::Result;

use crate::{
    connection::{Daemon, Prepared, PreparedPages, request},
    forge::{
        ci::{
            CiActed, CiAction,
            approval::RunsApproved,
            checks::CheckLog,
            run::StartedRun,
            run_action::{Run, RunActed},
            run_view::{RunFilter, RunJob},
        },
        items::link::Selection,
    },
};
use shoal_protocol::protocol::{ApprovedRuns, CiMethod, RepoTarget, RunsOf};

pub fn runs(target: RepoTarget, of: RunsOf, filter: RunFilter) -> PreparedPages<Run> {
    PreparedPages::new(CiMethod::ListCiRuns { target, of, filter })
}

pub fn run(target: RepoTarget, run: ItemInput) -> Prepared<Run> {
    Prepared::new(CiMethod::ViewCiRun { target, run })
}

/// The jobs of the run `run` names, in the `target` repository or the one
/// the run's URL names.
pub fn jobs(target: RepoTarget, run: ItemInput) -> PreparedPages<RunJob> {
    PreparedPages::new(CiMethod::CiRunJobs { target, run })
}

pub fn start(
    target: RepoTarget,
    workflow: Option<String>,
    branch: Option<String>,
    inputs: BTreeMap<String, String>,
) -> Prepared<StartedRun> {
    Prepared::new(CiMethod::StartCiRun {
        target,
        workflow,
        branch,
        inputs,
    })
}

pub fn act_on_run(
    target: RepoTarget,
    run: ItemInput,
    action: CiAction,
    failed: bool,
) -> Prepared<RunActed> {
    Prepared::new(CiMethod::CiRunAction {
        target,
        run,
        action,
        failed,
    })
}

pub fn act_on_checks(
    target: RepoTarget,
    item: Option<ItemInput>,
    action: CiAction,
    checks: Vec<String>,
) -> Prepared<CiActed> {
    Prepared::new(CiMethod::CiAction {
        target,
        item,
        action,
        checks,
    })
}

pub fn approve(target: RepoTarget, runs: ApprovedRuns) -> Prepared<RunsApproved> {
    Prepared::new(CiMethod::ApproveCiRuns { target, runs })
}

pub async fn check_log(
    daemon: &impl Daemon,
    target: RepoTarget,
    selection: Selection,
    check: String,
) -> Result<CheckLog> {
    let method = CiMethod::CheckLog {
        target,
        selection,
        check,
    };
    request(daemon, method).await
}
