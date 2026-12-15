use anyhow::Result;
use serde_json::Value;

use crate::{
    capability,
    ci::checks::job_log::JobLog,
    ci::{run::NewRun, run_action::RunOperation, stopped::RetryPolicy},
    transport::{account::Account, api::Request},
};
use shoal_forge_types::{
    ForgeRepo,
    backends::ForgeKind,
    capability::{Capability, Supports},
    ci::{
        CiAction,
        run_action::Run,
        run_view::{RunFilter, RunJob},
    },
    numbers::{JobId, RunId, RunNumber, RunnerId},
};

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait JobShapes: Supports {
    fn rerun_job_endpoint(&self, job: JobId) -> Result<String>;

    fn job_run_path(&self, _id: RunId) -> Result<String> {
        Err(capability::unsupported(self, Capability::RunJobs))
    }

    fn delete_runner(&self, _repo: &ForgeRepo, _id: RunnerId) -> Result<Request> {
        Err(capability::unsupported(self, Capability::RunJobs))
    }
}

#[shoal_forge_derive::forwarded(ForgeKind, dispatch)]
pub(crate) trait Runs: JobShapes {
    fn stopped_job_retry(&self) -> RetryPolicy {
        RetryPolicy::AfterRun
    }

    fn start_run(&self, repo: &ForgeRepo, run: &NewRun) -> Result<Request>;

    fn started_run_url(&self, _repo: &ForgeRepo, _response: &Value) -> Option<String> {
        None
    }

    fn run_path(&self, number: RunNumber) -> String;

    fn run(&self, repo: &ForgeRepo, _number: RunNumber, value: &Value) -> Result<Run> {
        self.run_item(repo, value)
    }

    fn run_item(&self, repo: &ForgeRepo, value: &Value) -> Result<Run>;

    fn runs_path(&self, filter: &RunFilter) -> Result<String>;

    fn waiting_runs_path(&self, _head: &str, _page: u32) -> Option<String> {
        None
    }

    fn listed_runs<'a>(&self, value: &'a Value) -> Option<&'a [Value]> {
        value["workflow_runs"].as_array().map(Vec::as_slice)
    }

    fn run_jobs_path(&self, run: &Run, page: u32) -> Option<String>;

    fn run_jobs(&self, run: &Run, offset: usize, value: &Value) -> Result<Vec<RunJob>>;

    async fn run_job_log(
        &self,
        repo: &ForgeRepo,
        account: &Account,
        run: &Run,
        job: &RunJob,
    ) -> Result<JobLog>;

    fn run_operation(&self, run: &Run, action: CiAction, failed: bool) -> Result<RunOperation>;

    fn approve_endpoint(&self, _run: &Run) -> Result<String> {
        Err(capability::unsupported(self, Capability::ApproveRuns))
    }
}
