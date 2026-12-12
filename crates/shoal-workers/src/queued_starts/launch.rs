//! An admitted launch, run in a background place or a process of its own.
use shoal_protocol::reach::Question;
use std::process::Stdio;

use anyhow::{Context as _, Result};

use super::ran::Ran;
use crate::client::queue::{self, Hold};
use crate::{
    caller::Caller,
    client::connection::CommandPaths,
    config::Effective,
    env,
    model::QueuedStart,
    protocol::ConfigTarget,
    terminal::place_plan::PlacePlan,
    workers::{Worker, internal_command},
};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::space_names::SpaceSelector;

/// Start the place worker for the admitted launch `entry` in the space it
/// names, whatever its kind. It runs in the background where the terminal
/// that queued it would have, or in no place for an agent that runs its own
/// way. The space's settings decide, a worktree's file included. A place
/// that never runs the worker fails the launch.
pub(super) async fn start(caller: Caller<'_>, entry: &QueueEntryId) -> Result<()> {
    let paths = caller.paths;
    let queued = queue::plan(paths, entry.clone()).await?;
    let space = (queued.entry.space()).context("the queued launch names no space")?;
    let spaces = crate::client::spaces::list(paths, Question::Control).await?;
    let space = (spaces.find(&SpaceSelector::id(space)))
        .with_context(|| format!("the space {space} of the queued launch is gone"))?;
    let target = ConfigTarget::Space(SpaceSelector::id(&space.id));
    let settings = crate::settings::of(paths, target).await?;
    let mut plan = PlacePlan::new(&space.id, Some(entry));
    if runs_its_own_way(&settings, &queued.start) {
        return run_place_worker(paths, &plan).await;
    }
    let ran = Ran::create()?;
    plan.ran = Some(ran.path().to_owned());
    // Keep the entry from expiring while its place has yet to run.
    let _hold = Hold::start(paths, entry).await;
    let place = crate::places::queued::start_place(caller, &settings, &mut plan, &space).await?;
    ran.wait(&place).await
}

/// Whether the agent `start` launches runs its own way under `settings`,
/// leaving the process that launches it at once.
fn runs_its_own_way(settings: &Effective, start: &QueuedStart) -> bool {
    let integration = crate::agents::agent_integration(settings, &start.launch.agent);
    integration.launch().is_detached()
}

/// Run the place worker for `plan` in no place, as a process of this one
/// that ends once its agent runs its own way; nothing reads its output.
/// The worker frees the entry's slot itself when the launch fails, as it
/// does in a place, and says why.
async fn run_place_worker(paths: &CommandPaths, plan: &PlacePlan) -> Result<()> {
    let worker = Worker::Place {
        host: None,
        close_when_done: false,
        focused: false,
    };
    let argv = internal_command(paths, false, worker)?;
    let mut worker = tokio::process::Command::new(&argv[0]);
    env::hand_down(worker.as_std_mut());
    let status = worker
        .args(&argv[1..])
        .env(env::PLACE_PLAN, serde_json::to_string(plan)?)
        .stdin(Stdio::null())
        .status()
        .await
        .context("run the place worker")?;
    anyhow::ensure!(status.success(), "the space's start failed ({status})");
    Ok(())
}
