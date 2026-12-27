use crate::follow_ups::{FollowUp, FollowUps};
use crate::progress::*;
use crate::stand_in::Fixture;
use crate::time::UnixTime;
use shoal_core::test_support::repository;
use shoal_protocol::progress::MAX_STEPS;
use shoal_protocol::progress::PlanStep;
use shoal_protocol::progress::ProgressChange;
use shoal_protocol::progress::StepState;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::test_support::step_number;
use shoal_selectors::Selector;

use crate::{
    events::{EventItem, EventKind, SpaceEvent},
    model::Workspace,
};
use shoal_ids::space_ids::SpaceId;

fn step(name: &str, state: StepState, key: Option<&str>) -> PlanStep {
    PlanStep {
        name: name.to_owned(),
        state,
        key: key.map(str::to_owned),
    }
}

fn names(plan: &Plan) -> Vec<(&str, StepState)> {
    (plan.steps.iter())
        .map(|step| (step.name.as_str(), step.state))
        .collect()
}

#[test]
fn tasks_change_by_key_and_a_known_key_starts_a_new_plan() {
    let created = |name: &str, key: &str| {
        ProgressChange::StepCreated(step(name, StepState::Pending, Some(key)))
    };
    let plan = Plan::default()
        .changed(created("Reproduce", "1"))
        .changed(created("Fix", "2"))
        .changed(created("Test", "3"))
        .changed(ProgressChange::StepChanged {
            key: "1".into(),
            name: None,
            state: Some(StepState::Done),
            removed: false,
        })
        .changed(ProgressChange::StepChanged {
            key: "2".into(),
            name: Some("Fix the timeout".into()),
            state: Some(StepState::Active),
            removed: false,
        })
        .changed(ProgressChange::StepChanged {
            key: "3".into(),
            name: None,
            state: None,
            removed: true,
        });
    assert_eq!(
        names(&plan),
        [
            ("Reproduce", StepState::Done),
            ("Fix the timeout", StepState::Active)
        ]
    );
    let unknown = ProgressChange::StepChanged {
        key: "9".into(),
        name: Some("Other".into()),
        state: None,
        removed: false,
    };
    assert_eq!(plan.clone().changed(unknown), plan);
    let restarted = plan.changed(created("Plan again", "1"));
    assert_eq!(names(&restarted), [("Plan again", StepState::Pending)]);
}

#[test]
fn a_plan_keeps_its_first_steps() {
    let steps = (0..MAX_STEPS + 5)
        .map(|at| step(&format!("Step {at}"), StepState::Pending, None))
        .collect();
    let plan = Plan::default().changed(ProgressChange::Steps(steps));
    assert_eq!(plan.steps.len(), MAX_STEPS);
    assert_eq!(
        plan.steps[MAX_STEPS - 1].name,
        format!("Step {}", MAX_STEPS - 1)
    );
    let more = ProgressChange::StepCreated(step("Extra", StepState::Pending, Some("x")));
    assert_eq!(plan.clone().changed(more), plan);
}

#[test]
fn the_current_step_is_the_active_one_else_the_first_not_done() {
    let plan = |states: &[StepState]| Plan {
        status: None,
        steps: (states.iter())
            .map(|state| step("Step", *state, None))
            .collect(),
        ignored_dependencies: Default::default(),
        issue_waits: Default::default(),
        blockers: Vec::new(),
    };
    use StepState::{Active, Done, Pending};
    let current = |states: &[StepState]| plan(states).progress(UnixTime::EPOCH).current;
    assert_eq!(current(&[Done, Pending, Active]), Some(step_number(3)));
    assert_eq!(current(&[Done, Pending, Pending]), Some(step_number(2)));
    assert_eq!(current(&[Active, Done]), Some(step_number(1)));
    assert_eq!(current(&[Done, Done]), None);
    let progress = plan(&[Done, Active, Pending]).progress(UnixTime::EPOCH);
    assert_eq!(progress.done(), 1);
}

async fn workspaces<const N: usize>(
    manager: &Fixture,
    temp: &tempfile::TempDir,
    names: [&str; N],
) -> [Workspace; N] {
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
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

async fn progress_events(manager: &Fixture) -> Vec<(SpaceId, Option<String>)> {
    (manager.space_events(None, 100).await.unwrap().into_iter())
        .filter_map(|item| match item {
            EventItem::Event(event) if event.details.kind() == EventKind::ProgressChanged => {
                let SpaceEvent::ProgressChanged { progress } = event.details.event else {
                    return None;
                };
                let status = progress.status;
                Some((event.details.space_id, status))
            }
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn changes_are_journaled_once_and_outlive_a_restart() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let [workspace] = workspaces(&manager, temp, ["progress"]).await;
    let selector = SpaceSelector::id(&workspace.id);
    let status = |text: &str| ProgressChange::Status(Some(text.to_owned()));

    assert!(
        manager
            .spaces
            .space_progress(&selector)
            .await
            .unwrap()
            .is_none()
    );
    let set = manager
        .spaces
        .set_progress(&*manager, &selector, status("Reproduced"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(set.status.as_deref(), Some("Reproduced"));
    manager
        .spaces
        .set_progress(&*manager, &selector, status("Reproduced"))
        .await
        .unwrap();
    let steps = vec![step("Reproduce", StepState::Done, None)];
    manager
        .spaces
        .set_progress(&*manager, &selector, ProgressChange::Steps(steps))
        .await
        .unwrap();
    let id = workspace.id.clone();
    let reproduced = Some("Reproduced".to_owned());
    assert_eq!(
        progress_events(&manager).await,
        [(id.clone(), reproduced.clone()), (id, reproduced)]
    );
    assert!(
        manager
            .spaces
            .set_progress(&*manager, &selector, status("two\nlines"))
            .await
            .is_err()
    );

    let reopened = manager.reopen().await;
    let loaded = reopened
        .spaces
        .workspace_by_id(&workspace.id)
        .await
        .unwrap();
    let progress = loaded.progress.unwrap();
    assert_eq!(progress.status.as_deref(), Some("Reproduced"));
    assert_eq!(
        progress.steps,
        [shoal_protocol::progress::Step {
            name: "Reproduce".into(),
            done: true,
            blockers: Vec::new(),
        }]
    );

    for change in [ProgressChange::Status(None), ProgressChange::Steps(vec![])] {
        reopened
            .spaces
            .set_progress(&*reopened, &selector, change)
            .await
            .unwrap();
    }
    assert!(
        reopened
            .spaces
            .space_progress(&selector)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_done_summary_sets_the_status_line_with_the_completion_it_records() {
    use crate::workspace_files::Attacher;
    use shoal_protocol::assignments::Done;
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let [workspace] = workspaces(&manager, temp, ["done"]).await;
    let selector = SpaceSelector::id(&workspace.id);
    let done = |status: &str| Done {
        summary: Some(status.to_owned()),
        ..Default::default()
    };
    manager
        .spaces
        .mark_space_done(&*manager, &selector, Done::default(), &Attacher::User)
        .await
        .unwrap();
    manager
        .spaces
        .mark_space_done(&*manager, &selector, done("Fix merged"), &Attacher::User)
        .await
        .unwrap();
    let status = || async {
        let progress = manager.spaces.space_progress(&selector).await.unwrap();
        progress.and_then(|progress| progress.status)
    };
    assert_eq!(status().await.as_deref(), Some("Fix merged"));
    let removed = workspace.path.join(".git");
    std::fs::remove_file(&removed).unwrap();
    let refused = manager
        .spaces
        .mark_space_done(
            &*manager,
            &selector,
            done("Something else"),
            &Attacher::User,
        )
        .await;
    assert!(refused.is_err());
    assert_eq!(status().await.as_deref(), Some("Fix merged"));
}

async fn blocker_events(manager: &Fixture) -> Vec<(EventKind, String)> {
    (manager.space_events(None, 100).await.unwrap().into_iter())
        .filter_map(|item| match item {
            EventItem::Event(event) => match &event.details.event {
                SpaceEvent::BlockerAdded { blocker }
                | SpaceEvent::BlockerRemoved { blocker }
                | SpaceEvent::BlockerCleared { blocker } => {
                    Some((event.details.kind(), blocker.blocker.cause()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn blockers_name_spaces_and_forge_items_and_are_journaled() {
    use crate::state::BlockerKind;
    use shoal_protocol::progress::Blocker;
    use shoal_protocol::progress::RecordedBlocker;
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let [blocked, api] = workspaces(&manager, temp, ["blocked", "api"]).await;
    let selector = SpaceSelector::id(&blocked.id);
    let add = |blocker: Blocker, step: Option<usize>| ProgressChange::AddBlocker {
        blocker,
        step: step.map(step_number),
        reason: "Needs it".into(),
    };
    let pr = "https://github.com/team/app/pull/8";
    let run = "https://github.com/team/app/actions/runs/9";
    for blocker in [
        Blocker::Space(api.id.to_string()),
        Blocker::Pr(pr.parse().unwrap()),
        Blocker::CiRun(run.parse().unwrap()),
    ] {
        manager
            .spaces
            .set_progress(&*manager, &selector, add(blocker, None))
            .await
            .unwrap();
    }
    let refused = [
        add(Blocker::Pr(pr.parse().unwrap()), Some(1)),
        add(Blocker::Space(blocked.id.to_string()), None),
    ];
    for change in refused {
        assert!(
            manager
                .spaces
                .set_progress(&*manager, &selector, change)
                .await
                .is_err()
        );
    }
    let progress = manager
        .spaces
        .space_progress(&selector)
        .await
        .unwrap()
        .unwrap();
    let found: Vec<_> = (progress.blockers.iter())
        .map(|blocker: &RecordedBlocker| (blocker.kind, blocker.target.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (BlockerKind::Space, api.id.as_str()),
            (BlockerKind::Pr, pr),
            (BlockerKind::CiRun, run)
        ]
    );
    assert!(progress.blocked());
    let manager = manager.reopen().await;
    let persisted = manager
        .spaces
        .space_progress(&selector)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(persisted, progress);
    let remove = ProgressChange::RemoveBlocker {
        blocker: Blocker::Space(api.id.to_string()),
        step: None,
    };
    manager
        .spaces
        .set_progress(&*manager, &selector, remove)
        .await
        .unwrap();
    assert_eq!(
        blocker_events(&manager).await,
        [
            (EventKind::BlockerAdded, "space api".into()),
            (EventKind::BlockerAdded, format!("PR {pr}")),
            (EventKind::BlockerAdded, format!("CI run {run}")),
            (EventKind::BlockerRemoved, "space api".into()),
        ]
    );
}

#[tokio::test]
async fn completion_removes_the_spaces_blockers() {
    use crate::workspace_files::Attacher;
    use shoal_protocol::assignments::Done;
    use shoal_protocol::progress::Blocker;
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let [blocked] = workspaces(&manager, temp, ["blocked"]).await;
    let selector = SpaceSelector::id(&blocked.id);
    let add = ProgressChange::AddBlocker {
        blocker: Blocker::Pr("https://github.com/team/app/pull/8".parse().unwrap()),
        step: None,
        reason: "Needs it".into(),
    };
    manager
        .spaces
        .set_progress(&*manager, &selector, add)
        .await
        .unwrap();
    manager
        .spaces
        .mark_space_done(&*manager, &selector, Done::default(), &Attacher::User)
        .await
        .unwrap();
    assert!(
        manager
            .spaces
            .space_progress(&selector)
            .await
            .unwrap()
            .is_none()
    );
    let kinds: Vec<_> = blocker_events(&manager)
        .await
        .into_iter()
        .map(|(kind, _)| kind)
        .collect();
    assert_eq!(kinds, [EventKind::BlockerAdded, EventKind::BlockerRemoved]);
}

#[tokio::test]
async fn becoming_blocked_notifies_once_until_the_space_clears() {
    use crate::notifications::AlertKind;
    use shoal_protocol::progress::Blocker;
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let [blocked] = workspaces(&manager, temp, ["blocked"]).await;
    let selector = SpaceSelector::id(&blocked.id);
    let steps = vec![
        step("Fix", StepState::Pending, None),
        step("Test", StepState::Pending, None),
    ];
    manager
        .spaces
        .set_progress(&*manager, &selector, ProgressChange::Steps(steps))
        .await
        .unwrap();
    let pr = |number: u32| {
        Blocker::Pr(
            format!("https://github.com/team/app/pull/{number}")
                .parse()
                .unwrap(),
        )
    };
    let add = |number, step: Option<usize>| ProgressChange::AddBlocker {
        blocker: pr(number),
        step: step.map(step_number),
        reason: "Needs it".into(),
    };
    let notified = || async {
        (manager
            .spaces
            .notifications
            .list(false, 20)
            .await
            .unwrap()
            .iter())
        .filter(|notification| notification.kind == AlertKind::SpaceBlocked)
        .count()
    };
    manager
        .spaces
        .set_progress(&*manager, &selector, add(1, Some(1)))
        .await
        .unwrap();
    assert_eq!(notified().await, 0);
    manager
        .spaces
        .set_progress(&*manager, &selector, add(2, Some(2)))
        .await
        .unwrap();
    assert_eq!(notified().await, 1);
    manager
        .spaces
        .set_progress(&*manager, &selector, add(3, None))
        .await
        .unwrap();
    assert_eq!(notified().await, 1);
    for (number, step) in [(1, Some(1)), (2, Some(2)), (3, None)] {
        let remove = ProgressChange::RemoveBlocker {
            blocker: pr(number),
            step: step.map(step_number),
        };
        manager
            .spaces
            .set_progress(&*manager, &selector, remove)
            .await
            .unwrap();
    }
    manager
        .spaces
        .set_progress(&*manager, &selector, add(3, None))
        .await
        .unwrap();
    assert_eq!(notified().await, 2);
}

#[tokio::test]
async fn a_handover_keeps_issue_waits_without_local_blockers() {
    use shoal_protocol::state::BlockerKind;
    let manager = Fixture::new().await;
    let [source, destination] =
        workspaces(&manager, &manager.root, ["source", "destination"]).await;
    let waits =
        progress::IssueWaits::from([("i9".into(), vec![(BlockerKind::Issue, "i7".into())])]);
    let id = source.id.clone();
    let expected = waits.clone();
    let alerting = manager.spaces.alerting(&*manager).await;
    let follow = manager
        .store
        .write(move |tx| assignments::record(tx, &alerting, &id, waits, UnixTime::EPOCH))
        .await
        .unwrap();
    manager.spaces.follow_up(&*manager, follow).await.unwrap();
    let package = carried::blocked_plan(&manager.store.state(), &source.id).unwrap();
    manager
        .spaces
        .restore_progress(&destination.id, Some(&package))
        .await
        .unwrap();
    let (plan, _) = stored(&manager.store.state(), &destination.id).unwrap();
    assert_eq!(plan.issue_waits, expected);
    assert!(plan.blockers.is_empty(), "{plan:?}");
}

#[tokio::test]
async fn a_pooled_start_keeps_dependency_exceptions_after_its_last_blocker_clears() {
    use shoal_protocol::{hub::pool::BlockerEdits, state::BlockerKind};

    let manager = Fixture::new().await;
    let [claimed] = workspaces(&manager, &manager.root, ["claimed"]).await;
    let removed = "https://forge.example/team/app/issues/4626";
    let edits = BlockerEdits {
        revision: 1,
        ignored_dependencies: [removed.to_owned()].into(),
        ..Default::default()
    };
    for _ in 0..2 {
        manager
            .spaces
            .inherit_blocker_edits(&claimed.id, edits.clone(), &[])
            .await
            .unwrap();
    }
    let manager = manager.reopen().await;
    let state = manager.store.state();
    let (plan, _) = stored(&state, &claimed.id).unwrap();
    assert_eq!(plan.ignored_dependencies, edits.ignored_dependencies);
    assert!(plan.blockers.is_empty(), "{plan:?}");
    let pr = "https://forge.example/team/app/pulls/3";
    let new = (BlockerKind::Pr, pr.to_owned());
    let targets = vec![(BlockerKind::Issue, removed.to_owned()), new.clone()];
    let polled = progress::IssueWaits::from([("i9".into(), targets)]);
    assert_eq!(
        assignments::effective(&state, &claimed.id, polled),
        progress::IssueWaits::from([("i9".into(), vec![new])])
    );
    assert_eq!(progress_events(&manager).await, [(claimed.id, None)]);
}

#[tokio::test]
async fn issue_waits_alone_count_for_triggers_and_subscriptions() {
    use shoal_protocol::state::BlockerKind;
    let manager = Fixture::new().await;
    let [blocked] = workspaces(&manager, &manager.root, ["blocked"]).await;
    let issue = "https://github.com/team/app/issues/7";
    let pr = "https://github.com/team/app/pull/8";
    let targets = vec![
        (BlockerKind::Issue, issue.into()),
        (BlockerKind::Pr, pr.into()),
    ];
    let waits = progress::IssueWaits::from([("i9".into(), targets)]);
    let id = blocked.id.clone();
    let alerting = manager.spaces.alerting(&*manager).await;
    let follow = manager
        .store
        .write(move |tx| assignments::record(tx, &alerting, &id, waits, UnixTime::EPOCH))
        .await
        .unwrap();
    manager.spaces.follow_up(&*manager, follow).await.unwrap();
    let spaces = vec![blocked.id.clone()];
    let issues = manager.spaces.blocking_issues().await.unwrap();
    let items = manager.spaces.blocking_items().await.unwrap();
    assert_eq!(issues, [(issue.parse().unwrap(), spaces.clone())].into());
    assert_eq!(
        items,
        [
            (issue.parse().unwrap(), spaces.clone()),
            (pr.parse().unwrap(), spaces)
        ]
        .into()
    );
}

#[tokio::test]
async fn blocking_items_name_the_issues_and_prs_spaces_wait_for() {
    use shoal_forge_types::items::reference::{ItemInput, ItemRef};
    use shoal_protocol::progress::Blocker;
    let manager = Fixture::new().await;
    let [blocked] = workspaces(&manager, &manager.root, ["blocked"]).await;
    let selector = SpaceSelector::id(&blocked.id);
    let issue: ItemRef = "https://github.com/team/app/issues/7".parse().unwrap();
    let pr: ItemRef = "https://github.com/team/app/pull/8".parse().unwrap();
    for blocker in [
        Blocker::Issue(ItemInput::Url(issue.clone())),
        Blocker::Pr(pr.clone()),
    ] {
        let add = ProgressChange::AddBlocker {
            blocker,
            step: None,
            reason: "Needs it".into(),
        };
        (manager.spaces.set_progress(&*manager, &selector, add))
            .await
            .unwrap();
    }

    let items = manager.spaces.blocking_items().await.unwrap();
    let issues = manager.spaces.blocking_issues().await.unwrap();

    let spaces = vec![blocked.id.clone()];
    assert_eq!(
        items,
        [(issue.clone(), spaces.clone()), (pr, spaces.clone())].into()
    );
    assert_eq!(issues, [(issue, spaces)].into());
}

async fn block(manager: &Fixture, space: &crate::model::Space, number: u32) -> FollowUps {
    let pr = format!("https://github.com/team/app/pull/{number}");
    let change = ProgressChange::AddBlocker {
        blocker: shoal_protocol::progress::Blocker::Pr(pr.parse().unwrap()),
        step: None,
        reason: "Needs it".into(),
    };
    let change = (manager.spaces.looked_up(&**manager, space, change))
        .await
        .unwrap();
    let (id, alerting) = (space.id.clone(), manager.spaces.alerting(&**manager).await);
    (manager.store)
        .write(move |tx| save(tx, &alerting, &id, change, UnixTime::EPOCH))
        .await
        .unwrap()
}

fn user_alerts(manager: &Fixture) -> Vec<(AlertKind, String)> {
    let state = manager.store.state();
    let kept = shoal_daemon_base::alerts::unread_of(&state, None);
    let resent = kept.into_iter().map(|alert| alert.resent());
    resent.map(|alert| (alert.kind, alert.message)).collect()
}

#[tokio::test]
async fn a_change_publishes_the_progress_and_becoming_blocked_tells_the_coordinator_with_it() {
    let manager = Fixture::new().await;
    let [workspace] = workspaces(&manager, &manager.root, ["blocked"]).await;
    let space = (manager.spaces.space(&SpaceSelector::id(&workspace.id)))
        .await
        .unwrap();
    let blocked = block(&manager, &space, 1).await;
    let still_blocked = block(&manager, &space, 2).await;

    let published = || FollowUps::call(FollowUp::PublishProgress(space.id.clone()));
    assert_eq!(blocked, published().then(FollowUp::UserAlertsRecorded));
    assert_eq!(still_blocked, published());
    let message = format!(
        "Space {} (blocked) is blocked by PR https://github.com/team/app/pull/1: Needs it",
        Selector::from(space.number)
    );
    assert_eq!(user_alerts(&manager), [(AlertKind::SpaceBlocked, message)]);
}

#[tokio::test]
async fn a_block_whose_write_fails_tells_nobody() {
    let manager = Fixture::new().await;
    let [workspace] = workspaces(&manager, &manager.root, ["blocked"]).await;
    let space = (manager.spaces.space(&SpaceSelector::id(&workspace.id)))
        .await
        .unwrap();
    let change = ProgressChange::AddBlocker {
        blocker: shoal_protocol::progress::Blocker::Pr(
            "https://github.com/team/app/pull/1".parse().unwrap(),
        ),
        step: None,
        reason: "Needs it".into(),
    };
    let change = (manager.spaces.looked_up(&*manager, &space, change))
        .await
        .unwrap();
    let (id, alerting) = (space.id.clone(), manager.spaces.alerting(&*manager).await);

    (manager.store)
        .write(move |tx| -> anyhow::Result<()> {
            let _rolled_back = save(tx, &alerting, &id, change, UnixTime::EPOCH)?;
            anyhow::bail!("the disk is full")
        })
        .await
        .unwrap_err();

    assert_eq!(user_alerts(&manager), []);
}

#[tokio::test]
async fn a_status_line_publishes_the_progress_only_when_it_changes() {
    let manager = Fixture::new().await;
    let [workspace] = workspaces(&manager, &manager.root, ["status"]).await;
    let id = workspace.id.clone();

    let recorded = (manager.store)
        .write(move |tx| {
            let now = UnixTime::EPOCH;
            let none = record_status(tx, &id, None, now)?;
            let changed = record_status(tx, &id, Some("Fixing"), now)?;
            let repeated = record_status(tx, &id, Some("Fixing"), now)?;
            Ok([none, changed, repeated])
        })
        .await
        .unwrap();

    let published = FollowUps::call(FollowUp::PublishProgress(workspace.id.clone()));
    let unchanged = || (false, FollowUps::default());
    assert_eq!(recorded, [unchanged(), (true, published), unchanged()]);
}

#[tokio::test]
async fn a_chats_progress_is_its_own_and_goes_with_it() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager.register_repository(checkout.to_str().unwrap().into(), None, None);
    let repo = repo.await.unwrap();
    let chat = manager.chat("planning", "chat", Some(&repo), None).await;
    let selector = SpaceSelector::id(&chat.id);
    let drafting = ProgressChange::Status(Some("Drafting".into()));
    manager
        .spaces
        .set_progress(&*manager, &selector, drafting)
        .await
        .unwrap();
    let listed = manager.spaces.chats().await.unwrap();
    let progress = listed[0].progress.as_ref().unwrap();
    assert_eq!(progress.status.as_deref(), Some("Drafting"));
    let events: Vec<_> = (manager.space_events(None, 100).await.unwrap().into_iter())
        .filter_map(|item| match item {
            EventItem::Event(event) if event.details.kind() == EventKind::ProgressChanged => {
                Some(event.details)
            }
            _ => None,
        })
        .collect();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].space_id, chat.id);
    assert_eq!(events[0].worktree, None);
    assert_eq!(events[0].repository_id.as_ref(), Some(&repo.id));

    let id = chat.id.clone();
    let removed =
        move |db: &shoal_store::Write<'_>| shoal_store::test_support::seeds::forget_space(db, &id);
    manager.store.write(removed).await.unwrap();
    assert_eq!(current(&manager.store.state(), &chat.id), None);
}
