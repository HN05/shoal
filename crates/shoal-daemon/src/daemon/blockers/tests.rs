use super::*;
use crate::state::BlockerKind;
use crate::{
    daemon::test_support::{manager, repository},
    model::Workspace,
};
use shoal_daemon_base::blockers::Lookups;
use shoal_protocol::files::Attacher;
use shoal_protocol::progress::Blocker;
use shoal_protocol::{
    assignments::Done,
    events::BlockerEvent,
    progress::{ProgressChange, RecordedBlocker},
};

const PR: &str = "https://github.com/team/app/pull/8";
const RUN: &str = "https://github.com/team/app/actions/runs/9";

async fn workspaces<const N: usize>(
    manager: &Manager,
    temp: &tempfile::TempDir,
    names: [&str; N],
) -> [Workspace; N] {
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut created = Vec::new();
    for name in names {
        let workspace = manager
            .create_workspace(&repo.id, name.into(), None, None, None)
            .await
            .unwrap();
        created.push(workspace);
    }
    created.try_into().unwrap()
}

async fn block(manager: &Manager, space: &Workspace, blocker: Blocker) {
    let change = ProgressChange::AddBlocker {
        blocker,
        step: None,
        reason: "Needs it".into(),
    };
    let selector = SpaceSelector::id(&space.id);
    manager
        .spaces
        .set_progress(manager, &selector, change)
        .await
        .unwrap();
}

async fn blockers(manager: &Manager, space: &Workspace) -> Vec<RecordedBlocker> {
    let selector = SpaceSelector::id(&space.id);
    let progress = manager.spaces.space_progress(&selector).await.unwrap();
    progress.map_or_else(Vec::new, |progress| progress.blockers)
}

#[tokio::test]
async fn removal_releases_only_completed_space_blockers() {
    let (temp, manager) = manager().await;
    let [blocked, api, docs] = workspaces(&manager, &temp, ["blocked", "api", "docs"]).await;
    block(&manager, &blocked, Blocker::Space(api.id.to_string())).await;
    block(&manager, &blocked, Blocker::Space(docs.id.to_string())).await;
    let none = Lookups::new();
    assert!(
        manager
            .spaces
            .clear_progress_blockers(&*manager, &none)
            .await
            .unwrap()
            .is_empty()
    );
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&api.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&api.id),
            crate::removal::UnsavedWork::default(),
            crate::removal::InspectionPolicy::IncludeDirectoryProcesses,
        )
        .await
        .unwrap();
    let cleared = manager
        .spaces
        .clear_progress_blockers(&*manager, &none)
        .await
        .unwrap();
    assert_eq!(cleared[0].cleared.len(), 1);
    assert_eq!(
        blockers(&manager, &blocked).await[0].target,
        docs.id.to_string()
    );
}

#[test]
fn the_cleared_message_names_what_cleared_and_what_still_blocks() {
    let blocker = |kind, target: &str| RecordedBlocker {
        kind,
        target: target.into(),
        name: target.into(),
        reason: "Needs it".into(),
        lookup_failed: None,
    };
    let cleared = Cleared {
        space: "space".into(),
        cleared: vec![BlockerEvent {
            blocker: blocker(BlockerKind::CiRun, RUN),
            step: Some("Fix".into()),
            cleared: Some("run 12 passed on main at abc".into()),
        }],
    };
    let progress = Progress {
        status: None,
        steps: Vec::new(),
        current: None,
        blockers: vec![blocker(BlockerKind::Pr, PR)],
        updated_at: crate::time::UnixTime::EPOCH,
    };
    let text = cleared_message(&cleared, Some(&progress));
    assert!(
        text.contains(&format!("CI run {RUN} (step Fix), Needs it: run 12 passed")),
        "{text}"
    );
    assert!(text.contains(&format!("Still open:\n- PR {PR}")), "{text}");
    let message = cleared_message(&cleared, None);
    assert!(!message.contains("Still open"), "{message}");
    assert!(
        cleared_alert(&cleared, None).wakes,
        "a cleared blocker wakes"
    );
    assert!(
        !blockers_alert(message).wakes,
        "a still-blocked notice waits"
    );
}

#[test]
fn an_alerted_restore_names_what_still_blocks_and_how_to_drop_it() {
    let progress = Progress {
        status: None,
        steps: Vec::new(),
        current: None,
        blockers: vec![RecordedBlocker {
            kind: BlockerKind::Pr,
            target: PR.into(),
            name: PR.into(),
            reason: "Needs it".into(),
            lookup_failed: None,
        }],
        updated_at: crate::time::UnixTime::EPOCH,
    };
    let alerted = still_blocked_message(&progress, StillBlocked::Alerted);
    assert!(
        alerted.contains(&format!("\n- PR {PR}, Needs it\n")),
        "{alerted}"
    );
    assert!(alerted.contains("--remove-blocker"), "{alerted}");
    let resumed = still_blocked_message(&progress, StillBlocked::Resumed);
    assert!(
        resumed.contains(&format!("\n- PR {PR}, Needs it")),
        "{resumed}"
    );
    assert!(!resumed.contains("alerts"), "{resumed}");
}
