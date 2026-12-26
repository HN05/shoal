use crate::daemon::scope::Caller;
use crate::forge::updates::SnapshotState;
use shoal_forge::updates::{Snapshot, WatchRecord};
use shoal_forge_types::items::link::LinkKind;
use shoal_links::wait::{background::save_observation, cursor::save_cursor_record};
use shoal_protocol::model::Relation;
use shoal_protocol::progress::Blocker;
use shoal_protocol::time::UnixTime;
use shoal_selectors::Selector;
use shoal_store::test_support::seeds;
use std::collections::HashSet;

use super::*;
use crate::daemon::{Manager, approvals::Target};
use crate::{
    daemon::{
        agent_service::tests::queue::{add, create, launch_in, limit_globally, register, request},
        test_support::{global_config, manager},
    },
    model::{QueueRequest, QueuedJob},
    state::QueueState,
};
use shoal_protocol::{
    priority::Priority,
    rank::{Dependency, InheritedRank, QueueRank, SharedArea, Tier},
};
use shoal_protocol::{resources::Scope, space_names::SpaceSelector};
use shoal_schedule::snapshot::{Carries, Edge, Node};

#[tokio::test]
async fn a_launch_in_a_child_ranks_with_its_finishing_parent_ahead_of_earlier_launches() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    add(&manager, &repo, "running").await;
    let parent = create(&manager, &repo, "parent").await;
    let child = create(&manager, &repo, "child").await;
    let ids = (parent.id.clone(), child.id.clone());
    manager
        .store
        .write(move |db| {
            let (parent, child) = &ids;
            seeds::parent(db, child, parent)?;
            // A PR ready to merge makes the parent's work finishing.
            let pr = "https://forge.example/team/repo/pulls/3";
            let opened = (Relation::Opened, LinkKind::Pr, pr);
            shoal_links::records::items::record(db, parent, opened, None, UnixTime::now())?;
            save_observation(db, parent, pr, &pr_seen(SnapshotState::Open, false))
        })
        .await
        .unwrap();
    add(&manager, &repo, "earlier").await;
    manager
        .agents
        .queue_add(&*manager, launch_in(&child, false))
        .await
        .unwrap();

    let waiting: Vec<_> = (manager
        .agents
        .queue_entries(&*manager)
        .await
        .unwrap()
        .into_iter())
    .filter(|entry| entry.state == QueueState::Queued)
    .map(|entry| (entry.name.to_string(), entry.position, entry.rank))
    .collect();
    assert_eq!(
        waiting,
        [
            (
                "child".into(),
                Some(1),
                Some(QueueRank {
                    priority: Priority::NORMAL,
                    priority_from: None,
                    tier: Tier::Finishing,
                    tier_from: Some(InheritedRank {
                        from: Selector::from(parent.number).to_string(),
                        dependency: Dependency::Parent,
                    }),
                    shared_areas: Vec::new(),
                    last: None,
                })
            ),
            (
                "earlier".into(),
                Some(2),
                Some(QueueRank {
                    priority: Priority::NORMAL,
                    priority_from: None,
                    tier: Tier::New,
                    tier_from: None,
                    shared_areas: Vec::new(),
                    last: None,
                })
            ),
        ]
    );
}

#[tokio::test]
async fn waits_come_from_blockers_threads_stacks_and_leases() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    add(&manager, &repo, "running").await;
    let base = create(&manager, &repo, "base").await;
    let stacked = create(&manager, &repo, "stacked").await;
    let asking = create(&manager, &repo, "asking").await;
    let holder = create(&manager, &repo, "holder").await;
    let issue = "https://forge.example/team/repo/issues/7";
    let ids = [&base, &stacked, &asking, &holder].map(|workspace| workspace.id.clone());
    manager
        .store
        .write(move |db| {
            let [base, stacked, asking, holder] = &ids;
            seeds::stack(db, stacked, base)?;
            seeds::parent(db, asking, stacked)?;
            let number = shoal_protocol::item_numbers::ItemNumber {
                space: 9.into(),
                item: 1,
            };
            shoal_coordination::test_support::waiting_thread(db, asking, stacked, number)?;
            shoal_links::issue::details::link(db, holder, issue);
            let lease = crate::daemon::resources::ResourceLease {
                repository: None,
                mode: crate::daemon::resources::LockMode::Write,
                id: "lease".into(),
                workspace_id: holder.clone(),
                scope: Scope::Global,
                pool: "devices".into(),
                name: "default".into(),
                resource: "devices".into(),
                reason: None,
                created_at: shoal_protocol::time::UnixTime::from_seconds(1),
                acquirer: shoal_protocol::acquirers::Acquirer::User,
            };
            let definition = shoal_leases::resources::Definition {
                capacity: 1,
                reason: None,
                resources: Default::default(),
            };
            shoal_leases::resources::record_granted(db, &lease, &definition)?;
            Ok(())
        })
        .await
        .unwrap();
    let blocked = manager
        .agents
        .queue_add(
            &*manager,
            QueueRequest {
                blockers: vec![Blocker::Issue(issue.parse().unwrap())],
                ..request(&manager, &repo, "blocked", false).await
            },
        )
        .await
        .unwrap()
        .entry
        .unwrap();
    let leases = vec![(
        Target::Resource {
            scope: Scope::Global,
            pool: "devices".into(),
        },
        base.id.clone(),
    )];
    let edges: HashSet<Edge> = manager
        .store
        .read(move |tx| edges::waits(tx, &leases))
        .await
        .unwrap()
        .into_iter()
        .collect();

    let space = |workspace: &crate::model::Workspace| Node::Space(workspace.id.clone());
    let edge = |waiting, on, dependency| Edge {
        waiting,
        on,
        dependency,
        carries: Carries::Rank,
    };
    let expected = HashSet::from([
        edge(space(&stacked), space(&base), Dependency::Stacked),
        edge(space(&stacked), space(&asking), Dependency::Parent),
        edge(space(&asking), space(&stacked), Dependency::Thread),
        edge(
            Node::Space(blocked.space_id.unwrap()),
            space(&holder),
            Dependency::Blocked,
        ),
        edge(space(&base), space(&holder), Dependency::Lease),
    ]);
    assert_eq!(edges, expected);
}

/// What a poll or a watch saw of an issue or PR labelled `labels`.
fn item_labelled(labels: &[&str]) -> Snapshot {
    let snapshot = serde_json::json!({
        "comments": {}, "checks": {}, "conflict": null, "errors": {},
        "details": {"title": "Item", "body": "", "labels": labels, "assignees": []},
    });
    serde_json::from_value(snapshot).unwrap()
}

/// Who saw an item's labels.
#[derive(Clone, Copy)]
enum Seen {
    /// The space's background poll.
    Polled,
    /// The space's watch.
    Watched,
}

/// Keep `labels` as what `seen` saw of the item at `url` for the space `id`.
fn record_labels(
    tx: &shoal_store::Write<'_>,
    seen: Seen,
    (id, url): (&SpaceId, &str),
    labels: &[&str],
) -> anyhow::Result<()> {
    match seen {
        Seen::Polled => save_observation(tx, id, url, &item_labelled(labels)),
        Seen::Watched => {
            let mut record = WatchRecord::default();
            record.snapshot = item_labelled(labels);
            save_cursor_record(tx, id, url, &record)
        }
    }
}

/// What a poll or a watch saw of a PR in `state`, in draft or out of it.
fn pr_seen(state: SnapshotState, draft: bool) -> Snapshot {
    let details = serde_json::json!({
        "title": "PR", "body": "", "labels": [], "assignees": [], "draft": draft,
    });
    let snapshot = serde_json::json!({
        "comments": {}, "checks": {}, "conflict": null, "errors": {}, "details": details,
    });
    let mut snapshot: Snapshot = serde_json::from_value(snapshot).unwrap();
    snapshot.adopt_state(Some(state));
    snapshot
}

#[test]
fn only_an_open_pr_out_of_draft_makes_a_space_finishing() {
    let ready = Some(pr_seen(SnapshotState::Open, false));
    let draft = Some(pr_seen(SnapshotState::Open, true));
    let merged = Some(pr_seen(SnapshotState::Merged, false));
    let closed = Some(pr_seen(SnapshotState::Closed, false));
    assert_eq!(
        spaces::tier(&[draft.clone(), ready], false),
        Tier::Finishing
    );
    // A PR no watch or poll has read yet may still be a draft.
    for prs in [vec![draft], vec![merged, closed], vec![None]] {
        assert_eq!(spaces::tier(&prs, true), Tier::Started, "{prs:?}");
        assert_eq!(spaces::tier(&prs, false), Tier::New, "{prs:?}");
    }
}

#[tokio::test]
async fn a_space_finishes_while_the_pr_it_opened_is_ready_to_merge() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let workspace = create(&manager, &repo, "topic").await;
    let pr = "https://forge.example/team/repo/pulls/3";
    let tier = |polled: Option<Snapshot>, watched: Snapshot| {
        let id = workspace.id.clone();
        manager.store.write(move |tx| {
            let opened = (Relation::Opened, LinkKind::Pr, pr);
            shoal_links::records::items::record(tx, &id, opened, None, UnixTime::now())?;
            shoal_links::records::forget_activity(tx, &id, &[pr.to_owned()]);
            if let Some(polled) = polled {
                save_observation(tx, &id, pr, &polled)?;
            }
            let mut record = WatchRecord::default();
            record.snapshot = watched;
            save_cursor_record(tx, &id, pr, &record)?;
            Ok(spaces::ranked(&tx.read())?[&id].tier)
        })
    };
    let ready = || pr_seen(SnapshotState::Open, false);
    assert_eq!(tier(None, ready()).await.unwrap(), Tier::Finishing);
    let draft = pr_seen(SnapshotState::Open, true);
    assert_eq!(tier(None, draft).await.unwrap(), Tier::New);
    // The poll saw it merge while the watch's cursor still says open.
    let merged = pr_seen(SnapshotState::Merged, false);
    assert_eq!(tier(Some(merged), ready()).await.unwrap(), Tier::New);
}

#[tokio::test]
async fn a_ready_mark_gives_a_space_no_tier() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let workspace = create(&manager, &repo, "marked").await;
    let id = workspace.id.clone();
    let tier = manager.store.write(move |tx| {
        shoal_spaces::ready_marks::mark_space(tx, &id);
        Ok(spaces::ranked(&tx.read())?[&id].tier)
    });
    assert_eq!(tier.await.unwrap(), Tier::New);
}

#[tokio::test]
async fn queued_launches_rank_with_the_priority_set_on_their_spaces() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    add(&manager, &repo, "running").await;
    let prioritized = async |name, priority| {
        let workspace = create(&manager, &repo, name).await;
        let selector = SpaceSelector::id(&workspace.id);
        (manager
            .spaces
            .set_space(
                &*manager,
                Caller::root(),
                &selector,
                shoal_protocol::protocol::SpaceChange::priority(priority),
            )
            .await)
            .unwrap();
        workspace
    };
    let worker = prioritized("worker", Priority::LOW).await;
    add(&manager, &repo, "earlier").await;
    let urgent = prioritized("launch", Priority::URGENT).await;
    for workspace in [&urgent, &worker] {
        (manager
            .agents
            .queue_add(&*manager, launch_in(workspace, false))
            .await)
            .unwrap();
    }

    let waiting: Vec<_> = (manager
        .agents
        .queue_entries(&*manager)
        .await
        .unwrap()
        .into_iter())
    .filter(|entry| entry.state == QueueState::Queued)
    .map(|entry| (entry.name.to_string(), entry.rank.unwrap().priority))
    .collect();
    assert_eq!(
        waiting,
        [
            ("launch".into(), Priority::URGENT),
            ("earlier".into(), Priority::NORMAL),
            ("worker".into(), Priority::LOW),
        ]
    );
}

/// The labels config, with the machine limited to one agent.
const LABELS: &str = "[machine]\nmax_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n\
     [priority.labels]\nurgent = 75\nlater = 25\n";

/// Queue a launch in a new workspace `name` of `repo`, whose issue
/// `number` is labelled `later` and `urgent` as `seen` saw it.
async fn queue_labelled(
    manager: &Manager,
    repo: &crate::model::Repository,
    (name, number): (&str, u32),
    seen: Seen,
) -> SpaceSelector {
    let workspace = create(manager, repo, name).await;
    let id = workspace.id.clone();
    let url = format!("https://forge.example/team/{}/issues/{number}", repo.id);
    manager
        .store
        .write(move |db| {
            shoal_links::issue::details::link(db, &id, &url);
            record_labels(db, seen, (&id, &url), &["later", "urgent", "bug"])
        })
        .await
        .unwrap();
    manager
        .agents
        .queue_add(manager, launch_in(&workspace, false))
        .await
        .unwrap();
    SpaceSelector::id(&workspace.id)
}

/// The waiting entries' names and priorities, in queue order.
async fn waiting_priorities(manager: &Manager) -> Vec<(String, Priority)> {
    (manager
        .agents
        .queue_entries(manager)
        .await
        .unwrap()
        .into_iter())
    .filter(|entry| entry.state == QueueState::Queued)
    .map(|entry| (entry.name.to_string(), entry.rank.unwrap().priority))
    .collect()
}

#[tokio::test]
async fn a_space_without_a_priority_set_takes_the_highest_its_issues_labels_map_to() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    manager.publish_config(global_config(LABELS));
    add(&manager, &repo, "running").await;
    // Labels as the background poll read them, as a watch read them, and
    // under a priority set on the space.
    queue_labelled(&manager, &repo, ("polled", 1), Seen::Polled).await;
    queue_labelled(&manager, &repo, ("watched", 2), Seen::Watched).await;
    let set = queue_labelled(&manager, &repo, ("set", 3), Seen::Polled).await;
    manager
        .spaces
        .set_space(
            &*manager,
            Caller::root(),
            &set,
            shoal_protocol::protocol::SpaceChange::priority(Priority::LOW),
        )
        .await
        .unwrap();
    add(&manager, &repo, "unlabelled").await;

    assert_eq!(
        waiting_priorities(&manager).await,
        [
            ("polled".into(), Priority::URGENT),
            ("watched".into(), Priority::URGENT),
            ("unlabelled".into(), Priority::NORMAL),
            ("set".into(), Priority::LOW),
        ]
    );
}

#[tokio::test]
async fn a_space_with_several_issues_takes_the_highest_any_of_their_labels_maps_to() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    manager.publish_config(global_config(LABELS));
    add(&manager, &repo, "running").await;
    let workspace = create(&manager, &repo, "several").await;
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| {
            for (number, label) in [(1, "urgent"), (2, "later")] {
                let url = format!("https://forge.example/team/repo/issues/{number}");
                shoal_links::issue::details::link(db, &id, &url);
                record_labels(db, Seen::Polled, (&id, &url), &[label])?;
            }
            Ok(())
        })
        .await
        .unwrap();
    manager
        .agents
        .queue_add(&*manager, launch_in(&workspace, false))
        .await
        .unwrap();

    assert_eq!(
        waiting_priorities(&manager).await,
        [("several".into(), Priority::URGENT)]
    );
}

#[tokio::test]
async fn a_repository_with_an_invalid_priority_uses_global_labels_and_holds_up_no_other() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let broken = register(&manager, &temp, "broken").await;
    manager.publish_config(global_config(LABELS));
    add(&manager, &repo, "running").await;
    queue_labelled(&manager, &broken, ("broken", 1), Seen::Polled).await;
    queue_labelled(&manager, &repo, ("labelled", 1), Seen::Polled).await;
    std::fs::write(
        broken.path.join(".shoal.toml"),
        "[priority.labels]\nurgent = 101\n",
    )
    .unwrap();
    let settings = manager
        .repositories
        .repository_settings(&broken.id)
        .await
        .unwrap();
    assert!(
        settings
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.setting == ["priority", "labels", "urgent"]),
        "{:?}",
        settings.diagnostics
    );

    assert_eq!(
        waiting_priorities(&manager).await,
        [
            ("broken".into(), Priority::URGENT),
            ("labelled".into(), Priority::URGENT),
        ]
    );
}

#[tokio::test]
async fn a_launch_in_a_space_without_a_priority_ranks_with_the_highest_its_issues_labels_map_to() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    manager.publish_config(global_config(LABELS));
    add(&manager, &repo, "running").await;
    let labelled = async |name| {
        labelled(
            request(&manager, &repo, name, false).await,
            &["later", "urgent"],
        )
    };
    let given = labelled("given").await;
    (manager
        .spaces
        .set_space(
            &*manager,
            Caller::root(),
            &given.space,
            shoal_protocol::protocol::SpaceChange::priority(Priority::LOW),
        )
        .await)
        .unwrap();
    manager.agents.queue_add(&*manager, given).await.unwrap();
    add(&manager, &repo, "unlabelled").await;
    let labelled = labelled("labelled").await;
    manager.agents.queue_add(&*manager, labelled).await.unwrap();

    assert_eq!(
        waiting_priorities(&manager).await,
        [
            ("labelled".into(), Priority::URGENT),
            ("unlabelled".into(), Priority::NORMAL),
            ("given".into(), Priority::LOW),
        ]
    );
}

/// The machine limited to one agent, with area labels prefixed `area/`.
const AREAS: &str = "[machine]\nmax_heavy_agents = 1\n[machine.overload.disk]\nenabled = false\n\
     [issue]\narea_prefix = 'area/'\n";

/// Assign `workspace` the issue `number` and watch its PR `number`, whose
/// labels the background poll read as `issue` and `pr`.
async fn assign_labelled(
    manager: &Manager,
    workspace: &crate::model::Workspace,
    number: u32,
    (issue, pr): (&[&str], &[&str]),
) {
    let id = workspace.id.clone();
    let issue_url = format!("https://forge.example/team/repo/issues/{number}");
    let pr_url = format!("https://forge.example/team/repo/pulls/{number}");
    let owned =
        |labels: &[&str]| -> Vec<String> { labels.iter().map(|&label| label.to_owned()).collect() };
    let records = [
        (issue_url.clone(), owned(issue)),
        (pr_url.clone(), owned(pr)),
    ];
    manager
        .store
        .write(move |db| {
            shoal_links::issue::details::link(db, &id, &issue_url);
            shoal_links::pr::record::put_json(db, &id, serde_json::json!({"urls": [pr_url]}))?;
            for (url, labels) in records {
                let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
                record_labels(db, Seen::Polled, (&id, &url), &labels)?;
            }
            Ok(())
        })
        .await
        .unwrap();
}

/// Queue a launch of a new workspace `name` whose issue has `labels`.
async fn queue_in_areas(
    manager: &Manager,
    repo: &crate::model::Repository,
    name: &str,
    labels: &[&str],
) {
    let request = labelled(request(manager, repo, name, false).await, labels);
    manager.agents.queue_add(manager, request).await.unwrap();
}

/// `request` on an issue with `labels`.
fn labelled(mut request: QueueRequest, labels: &[&str]) -> QueueRequest {
    request.start.launch.issue = Some(crate::protocol::operations::LaunchIssue {
        url: "https://forge.example/team/repo/issues/1".parse().unwrap(),
        title: "Labelled".into(),
        labels: labels.iter().map(|label| label.to_string()).collect(),
    });
    request
}

/// The waiting entries' names and shared areas, in queue order.
async fn waiting_areas(manager: &Manager) -> Vec<(String, Vec<SharedArea>)> {
    (manager
        .agents
        .queue_entries(manager)
        .await
        .unwrap()
        .into_iter())
    .filter(|entry| entry.state == QueueState::Queued)
    .map(|entry| (entry.name.to_string(), entry.rank.unwrap().shared_areas))
    .collect()
}

#[tokio::test]
async fn a_launch_shares_the_areas_of_existing_workspaces_issues_and_prs() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    manager.publish_config(global_config(AREAS));
    add(&manager, &repo, "running").await;
    let daemon = create(&manager, &repo, "daemon").await;
    assign_labelled(&manager, &daemon, 1, (&["area/daemon", "type/bug"], &[])).await;
    let cli = create(&manager, &repo, "cli").await;
    assign_labelled(&manager, &cli, 2, (&[], &["area/cli", "area/daemon"])).await;
    // A chat working on an issue occupies nothing.
    let chat = (manager.start_chat(repo.id.clone().into(), "talk".into(), "claude".into(), None))
        .await
        .unwrap();
    let chat_issue = "https://forge.example/team/repo/issues/3";
    let chat_id = chat.id.clone();
    manager
        .store
        .write(move |db| {
            shoal_links::issue::details::link(db, &chat_id, chat_issue);
            record_labels(db, Seen::Polled, (&chat_id, chat_issue), &["area/docs"])?;
            Ok(())
        })
        .await
        .unwrap();
    queue_in_areas(&manager, &repo, "both", &["area/daemon", "area/cli"]).await;
    queue_in_areas(
        &manager,
        &repo,
        "daemon-only",
        &["area/daemon", "type/feature"],
    )
    .await;
    queue_in_areas(&manager, &repo, "docs", &["area/docs"]).await;

    let holders = |area: &str, spaces: &[&crate::model::Workspace]| SharedArea {
        area: area.into(),
        spaces: spaces
            .iter()
            .map(|space| Selector::from(space.number).to_string())
            .collect(),
    };
    assert_eq!(
        waiting_areas(&manager).await,
        [
            ("docs".into(), vec![]),
            (
                "daemon-only".into(),
                vec![holders("area/daemon", &[&daemon, &cli])]
            ),
            (
                "both".into(),
                vec![
                    holders("area/cli", &[&cli]),
                    holders("area/daemon", &[&daemon, &cli]),
                ]
            ),
        ]
    );
}

#[tokio::test]
async fn without_an_area_prefix_no_launch_shares_areas() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    limit_globally(&manager, 1);
    add(&manager, &repo, "running").await;
    let daemon = create(&manager, &repo, "daemon").await;
    assign_labelled(&manager, &daemon, 1, (&["area/daemon"], &[])).await;
    queue_in_areas(&manager, &repo, "shared", &["area/daemon"]).await;
    queue_in_areas(&manager, &repo, "free", &[]).await;

    assert_eq!(
        waiting_areas(&manager).await,
        [("shared".into(), vec![]), ("free".into(), vec![])]
    );
}

#[tokio::test]
async fn a_workspace_ranks_as_started_once_an_agent_started_there() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let fresh = create(&manager, &repo, "fresh").await;
    let worked = create(&manager, &repo, "worked").await;
    let agent: shoal_protocol::events::AgentEvent = serde_json::from_value(serde_json::json!({
        "name": "claude", "execution_id": null, "mode": "worker", "exit_code": null,
    }))
    .unwrap();
    let started = shoal_protocol::events::EventKind::AgentStarted;
    crate::daemon::events::record_agent(&manager.store, &worked.id, started, agent).await;

    let ids = (fresh.id.clone(), worked.id.clone());
    let (ranked, created) = manager
        .store
        .read(move |db| {
            let ranked = spaces::ranked(db)?;
            let created =
                shoal_store::space_records::of(db.state(), &ids.0).map(|space| space.created_at);
            Ok((ranked, created))
        })
        .await
        .unwrap();
    assert_eq!(ranked[&fresh.id].tier, Tier::New);
    assert_eq!(ranked[&worked.id].tier, Tier::Started);
    assert_eq!(Some(ranked[&fresh.id].created_at), created);
}

#[test]
fn a_waiting_entry_takes_the_seed_wait_of_its_revision_and_place() {
    use shoal_forge_types::{
        ci::runner::{Trigger, WaitingJob},
        numbers::{JobId, RunId},
    };
    use shoal_spaces::workspace::SeededRevision;
    let job = |labels: &[&str]| QueuedJob {
        job: WaitingJob {
            handle: "job".into(),
            id: JobId::new(1),
            run: RunId::new(2),
            name: "test".into(),
            labels: labels.iter().map(|label| (*label).to_owned()).collect(),
        },
        run: JobRun {
            url: "https://forge.example/team/repo/actions/runs/2"
                .parse()
                .unwrap(),
            workflow: None,
            commit: "abc".into(),
            trigger: Trigger::Other,
            reference: None,
            fork: false,
        },
        space_ids: Vec::new(),
        default_branch: false,
        lower_bound: None,
    };
    let none = |_: &SpaceId| -> Result<Option<SeededRevision>> { Ok(None) };
    let job_wait =
        |labels| seed_wait_of(SeedConsumer::Job(&job(labels)), |_| Vec::new(), none).unwrap();
    let wait = |consumer, preparing: &[&str], seeded: Option<SeededRevision>| {
        let preparing = |_: &SpaceId| preparing.iter().map(|&cache| cache.to_owned()).collect();
        seed_wait_of(consumer, preparing, |_| Ok(seeded.clone())).unwrap()
    };
    let space: SpaceId = "space".into();
    let launch = || SeedConsumer::Launch(&space);
    let at = |revision: Option<&str>, place| SeedWait::At(revision.map(str::to_owned), place);
    assert_eq!(job_wait(&["shoal"]), at(Some("abc"), WorkPlace::Host));
    assert_eq!(
        job_wait(&["shoal", "docker"]),
        at(Some("abc"), WorkPlace::JobContainers)
    );
    let named = Some(SeededRevision::Named("release".into()));
    assert_eq!(
        wait(launch(), &["target", "frontend"], named.clone()),
        SeedWait::Preparing(vec!["target".into(), "frontend".into()])
    );
    assert_eq!(
        wait(launch(), &[], named),
        at(Some("release"), WorkPlace::Host)
    );
    let default_branch = Some(SeededRevision::DefaultBranch);
    assert_eq!(
        wait(launch(), &[], default_branch),
        at(None, WorkPlace::Host)
    );
    assert_eq!(wait(launch(), &[], None), SeedWait::None);
}
