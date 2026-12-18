//! The hub's packages of an intermittent machine's spaces: a space keeps
//! running while its package is written, and another machine continues it
//! from the package under its ID; the machine then retires its copy.
use super::transfer::{exporter, importer};
use crate::daemon::scope::Caller;
use crate::{
    daemon::{restore::PackageInput, test_support},
    model::Space,
    transfer::{PackageImport, PackageSource},
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::packages::Retirement;
use shoal_protocol::progress::{Blocker, PlanStep, ProgressChange, StepNumber, StepState};
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn a_handed_over_chat_keeps_its_id_and_its_space_and_step_blockers() {
    let (_source, exporting, source_repo, origin) = exporter().await;
    let (_target, importing, _) = importer(&origin).await;
    let plan = test_support::chat(&exporting, "plan", "chat", Some(&source_repo), None).await;
    let base = test_support::chat(&exporting, "base", "chat", Some(&source_repo), None).await;
    let selector = SpaceSelector::id(&plan.id);
    let step = PlanStep {
        key: Some("1".into()),
        name: "Test".into(),
        state: StepState::Active,
    };
    let add = |step| ProgressChange::AddBlocker {
        blocker: Blocker::Space(base.id.to_string()),
        step,
        reason: "Waiting for the API".into(),
    };
    for change in [
        ProgressChange::Steps(vec![step]),
        add(None),
        add(Some(StepNumber::at(0))),
    ] {
        exporting
            .spaces
            .set_progress(&*exporting, &selector, change)
            .await
            .unwrap();
    }
    let space = space(&exporting, &plan.id).await;
    let imported = hand_over(&exporting, &importing, &space).await;
    assert_eq!(imported.id, plan.id);
    let restored = imported.progress.unwrap();
    assert!(restored.blocked(), "{restored:?}");
    assert_eq!(Some(restored), space.progress);
    let rename = ProgressChange::StepChanged {
        key: "1".into(),
        name: Some("Verify".into()),
        state: None,
        removed: false,
    };
    let plan = importing
        .spaces
        .set_progress(&*importing, &selector, rename)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(plan.steps[0].name, "Verify");
    assert_eq!(plan.steps[0].blockers[0].target, base.id.as_str());
}

async fn hand_over(
    exporting: &crate::daemon::Manager,
    importing: &crate::daemon::Manager,
    space: &Space,
) -> Space {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("space.shoal");
    exporting
        .spaces
        .write_kept_package(exporting, space, file.clone())
        .await
        .unwrap();
    assert!(
        exporting
            .spaces
            .find_space(&space.id)
            .await
            .unwrap()
            .is_some()
    );
    let import = PackageImport {
        package: PackageSource::File(file.clone()),
        parent: None,
        repository: None,
        sessions: None,
        claim: crate::transfer::Claim::Plain,
    };
    let input = PackageInput::File(file);
    let imported = importing
        .spaces
        .import_package(importing, &import, input, Caller::root())
        .await
        .unwrap();
    if let Some(launch) = imported.restored.removed.launch {
        assert_eq!(launch.failed, None);
    }
    imported.restored.space
}

/// A workspace whose launch waited in the queue, imported on another
/// machine from its kept package without a resume.
struct Imported {
    _source: tempfile::TempDir,
    _target: tempfile::TempDir,
    directory: tempfile::TempDir,
    importing: std::sync::Arc<crate::daemon::Manager>,
    fix: SpaceId,
    base: SpaceId,
}

/// The prompt of the launch the queue holds back on each machine, as a
/// hand-over holds it, so neither starts the agent.
const PROMPT: &str = "Fix the login";
const DEPENDENCY: &str = "https://forge.example/team/repo/pulls/7";

async fn imported_with_launch() -> Imported {
    let (_source, exporting, repo, origin) = exporter().await;
    let (_target, importing, _) = importer(&origin).await;
    let agent = "[agents.profiles.fake]\ncommand = ['true']\n";
    test_support::configure(&exporting, agent).await;
    test_support::configure(&importing, agent).await;
    let base = test_support::chat(&exporting, "base", "chat", Some(&repo), None).await;
    hand_over(&exporting, &importing, &base).await;
    exporting.agents.suspend_queue(true).await;
    importing.agents.suspend_queue(true).await;
    let fix = exporting
        .create_workspace(repo.id.clone(), "fix".into(), None, None, None)
        .await
        .unwrap();
    let launch = crate::protocol::operations::QueuedLaunch {
        prompt: Some(PROMPT.into()),
        ..crate::protocol::operations::QueuedLaunch::new("fake".into())
    };
    let space = space(&exporting, &fix.id).await;
    let blockers = shoal_daemon_base::blockers::WorkerBlockers {
        named: vec![Blocker::Space(base.id.to_string())],
        assignments: vec![vec![Blocker::Pr(DEPENDENCY.parse().unwrap())]],
    };
    (exporting.agents)
        .queue_start_agent(&*exporting, (&space, false), launch, (None, blockers))
        .await
        .unwrap();
    hand_over(&exporting, &importing, &space).await;
    Imported {
        _source,
        _target,
        directory: tempfile::tempdir().unwrap(),
        importing,
        fix: fix.id,
        base: base.id,
    }
}

/// The prompt of the launch `record` keeps.
fn kept_prompt(record: &crate::model::RemovedSpace) -> Option<&str> {
    let kept = record.launch.as_ref()?;
    kept.start.launch.prompt.as_deref()
}

#[tokio::test]
async fn a_handover_preserves_space_and_assignment_blockers_on_resume() {
    let imported = imported_with_launch().await;
    let (importing, fix) = (&imported.importing, &imported.fix);
    let kept = importing.agents.failed_launch_of(fix).await.unwrap();
    let kept = kept.expect("the carried launch waits for its resume");
    assert_eq!(kept.agent.name(), "fake");
    // Nothing starts it before the resume of the space's agents.
    let entries = importing.agents.queue_entries(&**importing).await.unwrap();
    let waiting = (entries.iter())
        .filter(|entry| entry.space_id.as_ref() == Some(fix))
        .filter(|entry| entry.state != shoal_protocol::state::QueueState::Failed);
    assert_eq!(waiting.count(), 0, "{entries:?}");
    let queued = importing
        .agents
        .retry_failed_launch(
            &**importing,
            &kept.id,
            shoal_protocol::protocol::RetryStart::Queued,
        )
        .await
        .unwrap();
    let resumed = shoal_agents::queue::kept_launches::read(&importing.store.state(), fix)
        .unwrap()
        .unwrap();
    assert_eq!(resumed.assignment_blockers, [vec![DEPENDENCY]]);
    assert!(
        queued.blockers.iter().any(|blocker| blocker == DEPENDENCY),
        "{queued:?}"
    );
    assert!(
        queued
            .blockers
            .contains(&format!("base ({})", imported.base)),
        "{queued:?}"
    );
}

/// A move of a space whose carried launch waits for its resume carries it
/// on.
#[tokio::test]
async fn a_move_carries_a_launch_waiting_for_its_resume() {
    let imported = imported_with_launch().await;
    let file = imported.directory.path().join("moved.shoal");
    let selector = SpaceSelector::id(&imported.fix);
    let carrying = crate::transfer::Carrying::default();
    let all = crate::removal::UnsavedWork::All;
    let moving = test_support::move_to_file(&imported.importing, &selector, all, file, &carrying);
    let (moved, _) = moving.await.unwrap();
    assert_eq!(kept_prompt(&moved.manifest.space.record), Some(PROMPT));
}

/// The removal of a space whose carried launch waits for its resume keeps
/// the launch in its record, for its restore to resume.
#[tokio::test]
async fn a_removal_keeps_a_launch_waiting_for_its_resume() {
    let imported = imported_with_launch().await;
    let (importing, fix) = (&imported.importing, &imported.fix);
    let selector = SpaceSelector::id(fix);
    (importing.spaces.remove_selected(
        &**importing,
        &selector,
        crate::removal::UnsavedWork::All,
        crate::removal::InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    let removed = importing.spaces.removed_spaces().await.unwrap();
    let record = (removed.iter())
        .find(|removed| &removed.space_id == fix)
        .unwrap();
    assert_eq!(kept_prompt(record), Some(PROMPT));
}

/// A copy of a space whose launch waits leaves the launch to the original,
/// so the task starts once.
#[tokio::test]
async fn a_copy_leaves_the_waiting_launch_to_the_original() {
    let imported = imported_with_launch().await;
    let importing = &imported.importing;
    let file = imported.directory.path().join("copy.shoal");
    let selector = SpaceSelector::id(&imported.fix);
    let carrying = crate::transfer::Carrying::default();
    let copying = (importing.spaces).copy_space(&**importing, &selector, None, file, &carrying);
    let copy = copying.await.unwrap();
    assert_eq!(kept_prompt(&copy.manifest.space.record), None);
}

#[tokio::test]
async fn a_retired_chat_keeps_its_agent_s_session_in_its_removal_record() {
    let (_source, manager, repo, _) = exporter().await;
    let plan = test_support::chat(&manager, "plan", "chat", Some(&repo), None).await;
    test_support::report_session(&manager, &plan.id, "plan-session").await;
    let space = space(&manager, &plan.id).await;
    let retiring = manager.spaces.retire_space(&*manager, &space, false);
    let Retirement::Retired(retired) = retiring.await.unwrap() else {
        panic!("a move kept the chat");
    };
    let opens = retired.opens;
    assert!(manager.spaces.find_space(&plan.id).await.unwrap().is_none());
    let removed = (manager.spaces.removed_spaces().await.unwrap().into_iter())
        .find(|removed| removed.space_id == plan.id)
        .unwrap();
    assert!(!removed.saved_no_session());
    // A chat is no copy's source, so what opens its work is its session.
    assert!(opens.contains("plan-session"), "{opens}");
}

/// The space `id` here.
async fn space(manager: &crate::daemon::Manager, id: &SpaceId) -> Space {
    manager.spaces.find_space(id).await.unwrap().unwrap()
}
