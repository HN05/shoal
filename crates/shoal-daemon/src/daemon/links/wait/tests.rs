use crate::daemon::claims::ClaimKind;
use crate::daemon::scope::Caller;
use crate::model::Space;
use shoal_refs::BranchName;
use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

use anyhow::Result;
use serde_json::{Value, json};
use shoal_links::wait::changes::{OwnChange, queue_update};

use shoal_links::wait::delivery::next_agent_messages;

use shoal_links::wait::branch_report::{BranchReport, branch_conflicts};
use shoal_protocol::links::Updates;

use super::{
    test_support::{comment_on_watched_pr, item_url, register_watch, snapshot},
    wake::{UNWATCHED_WAKE_DELAY, WakePhase},
};
use crate::forge::updates::SnapshotState;
use crate::time::UnixTime;
use crate::{
    daemon::{
        Manager,
        links::issue::test_support::{AGENT_TOKEN, Fixture, run_agent},
        test_support::{manager, repository},
        workspace_files::Attacher,
    },
    forge::{
        items::link::{ItemKind, LinkKind, Selection},
        updates::{Update, UpdateKind},
    },
    model::Workspace,
};
use shoal_forge::updates::{Edited, Snapshot};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::assignments::Done;
use shoal_protocol::space_names::SpaceSelector;

impl Manager {
    async fn wait_prs(&self, selector: &str, seconds: Option<u64>) -> Result<Updates> {
        self.links
            .wait_items(
                self,
                &SpaceSelector::from(selector),
                &Selection {
                    kind: Some(LinkKind::Pr),
                    input: None,
                },
                None,
                seconds,
            )
            .await
    }

    async fn record_pr_activity(
        &self,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
    ) -> Result<Vec<Update>> {
        self.record_activity(
            id,
            observations,
            &Selection {
                kind: Some(LinkKind::Pr),
                input: None,
            },
        )
        .await
    }

    async fn record_activity(
        &self,
        id: &SpaceId,
        observations: Vec<(String, Snapshot)>,
        selection: &Selection,
    ) -> Result<Vec<Update>> {
        let report = BranchReport::Conflicts;
        let now = UnixTime::now();
        self.links
            .record_observed(
                self,
                id,
                observations,
                selection,
                report,
                self.links.poll_start_at(now),
            )
            .await
    }

    async fn pending_pr_activity(&self, id: &SpaceId) -> Result<Vec<Update>> {
        let id_owned = id.to_owned();
        let urls =
            self.store
                .write(move |db| {
                    Ok(shoal_links::linked::assigned_items(
                        &db.state(),
                        &id_owned,
                        Some(ItemKind::Pr),
                    )?
                    .into_iter()
                    .map(|url| url.to_string())
                    .collect::<Vec<_>>())
                })
                .await?;
        self.links.pending_activity(id, &urls).await
    }
}

static PR: LazyLock<String> = LazyLock::new(|| item_url("pulls/1"));
static WORKER_PR: LazyLock<String> = LazyLock::new(|| item_url("pulls/2"));
pub(super) static CHILD_PR: LazyLock<String> = LazyLock::new(|| item_url("pulls/3"));
pub(super) static GRANDCHILD_PR: LazyLock<String> = LazyLock::new(|| item_url("pulls/4"));
static PARENT_PR: LazyLock<String> = LazyLock::new(|| item_url("pulls/5"));
static ISSUE: LazyLock<String> = LazyLock::new(|| item_url("issues/9"));

#[tokio::test]
async fn agent_messages_end_a_watch_before_item_activity() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "messages".into(), None, None, None)
        .await
        .unwrap();
    // Waiting would fail without a linked PR; a queued message answers first.
    manager
        .coordination
        .send_space_message(
            &*manager,
            Caller::root(),
            &SpaceSelector::id(&workspace.id),
            "Rebase onto main".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    let updates = manager
        .wait_prs(workspace.id.as_str(), Some(60))
        .await
        .unwrap();
    assert!(updates.updates.is_empty() && !updates.timed_out);
    assert_eq!(updates.alerts[0].message, "Rebase onto main");
    manager
        .agents
        .mark_agent_messages_delivered(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            vec![shoal_protocol::alerts::MarkedAlert::of(&updates.alerts[0])],
        )
        .await
        .unwrap();
    assert!(
        manager
            .wait_prs(workspace.id.as_str(), Some(60))
            .await
            .is_err()
    );

    let mut queued = manager.signals.watch_messages();
    let waiting = {
        let manager = manager.clone();
        let id = workspace.id.clone();
        tokio::spawn(async move { next_agent_messages(&*manager, &id, &mut queued).await })
    };
    manager
        .coordination
        .send_space_message(
            &*manager,
            Caller::root(),
            &SpaceSelector::id(&workspace.id),
            "Stop the dev server".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    let messages = waiting.await.unwrap().unwrap();
    assert_eq!(messages[0].message, "Stop the dev server");
}

/// A snapshot in `state` whose record, as a store keeps it, is `record`.
fn stored(state: SnapshotState, record: Value) -> Snapshot {
    serde_json::from_value::<Snapshot>(record)
        .unwrap()
        .with_state(Some(state))
}

#[tokio::test]
async fn background_activity_queues_for_the_agents_hooks() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "queued".into(), None, None, None)
        .await
        .unwrap();
    register_watch(&manager, &workspace.id, PR.as_str()).await;
    let queued = manager.signals.watch_item_updates();
    manager
        .links
        .queue_background_updates(
            &*manager,
            &workspace.id,
            vec![(PR.as_str().into(), snapshot("first"))],
            manager.links.poll_start(),
        )
        .await
        .unwrap();
    assert!(queued.has_changed().unwrap());
    manager
        .coordination
        .send_space_message(
            &*manager,
            Caller::root(),
            &SpaceSelector::id(&workspace.id),
            "Rebase onto main".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    // Handing them to the agent's hook replaces the running watch.
    let watch = manager.links.waits().start(&workspace.id);
    let delivered = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    watch.superseded.notified().await;
    assert!(!watch.is_current());
    assert_eq!(delivered.updates[0].kind, UpdateKind::Comment);
    assert_eq!(delivered.alerts[0].message, "Rebase onto main");
    manager
        .agents
        .mark_agent_messages_delivered(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            vec![shoal_protocol::alerts::MarkedAlert::of(
                &delivered.alerts[0],
            )],
        )
        .await
        .unwrap();
    manager
        .links
        .acknowledge_pr_updates(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            vec![delivered.updates[0].delivery.clone()],
        )
        .await
        .unwrap();
    let after = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert!(after.updates.is_empty() && after.alerts.is_empty());
}

#[tokio::test]
async fn a_chats_hooks_receive_the_activity_on_its_items() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(
            repo.id.clone().into(),
            "planning".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    comment_on_watched_pr(&manager, &chat.id).await;
    let woken = manager
        .links
        .wait_space_updates(&*manager, &SpaceSelector::id(&chat.id))
        .await
        .unwrap();
    assert_eq!(woken.updates[0].kind, UpdateKind::Comment);
    // A watch in the chat yields to its hook's delivery, which hands over
    // the same update once acknowledged.
    let watch = manager.links.waits().start(&chat.id);
    let delivered = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&chat.id))
        .await
        .unwrap();
    watch.superseded.notified().await;
    assert!(!watch.is_current());
    assert_eq!(delivered.updates, woken.updates);
    manager
        .links
        .acknowledge_pr_updates(
            &*manager,
            &SpaceSelector::id(&chat.id),
            vec![delivered.updates[0].delivery.clone()],
        )
        .await
        .unwrap();
    assert!(
        manager
            .links
            .agent_updates(&*manager, &SpaceSelector::id(&chat.id))
            .await
            .unwrap()
            .updates
            .is_empty()
    );
}

#[tokio::test]
async fn a_chat_receives_the_activity_of_the_workspaces_below_it_without_an_agent() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(
            repo.id.clone().into(),
            "planning".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    let worker = manager
        .spaces
        .create_workspace_below(
            &*manager,
            repo.id.clone().into(),
            "worker".into(),
            None,
            Default::default(),
            chat.id.clone(),
        )
        .await
        .unwrap();
    super::test_support::relate_pr(&manager, &worker.id, WORKER_PR.as_str()).await;
    manager
        .links
        .queue_background_updates(
            &*manager,
            &worker.id,
            vec![(WORKER_PR.as_str().into(), snapshot("first"))],
            manager.links.poll_start(),
        )
        .await
        .unwrap();
    let delivered = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&chat.id))
        .await
        .unwrap();
    assert_eq!(delivered.updates.len(), 1);
    assert_eq!(delivered.updates[0].workspace.as_deref(), Some("worker"));
    let deliveries = vec![delivered.updates[0].delivery.clone()];
    let pending = || async {
        manager
            .links
            .pending_activity(&worker.id, std::slice::from_ref(&*WORKER_PR))
            .await
            .unwrap()
            .len()
    };
    // A newer watch in the workspace below keeps what the chat acknowledges.
    let worker_wait = manager.links.waits().start(&worker.id);
    manager
        .links
        .acknowledge_pr_updates(&*manager, &SpaceSelector::id(&chat.id), deliveries.clone())
        .await
        .unwrap();
    assert_eq!(pending().await, 1);
    drop(worker_wait);
    // And a newer wait in the chat keeps what the workspace acknowledges.
    let chat_wait = manager.links.waits().start(&chat.id);
    manager
        .links
        .acknowledge_pr_updates(
            &*manager,
            &SpaceSelector::id(&worker.id),
            deliveries.clone(),
        )
        .await
        .unwrap();
    assert_eq!(pending().await, 1);
    drop(chat_wait);
    manager
        .links
        .acknowledge_pr_updates(&*manager, &SpaceSelector::id(&chat.id), deliveries)
        .await
        .unwrap();
    assert!(
        manager
            .links
            .agent_updates(&*manager, &SpaceSelector::id(&chat.id))
            .await
            .unwrap()
            .updates
            .is_empty()
    );
}

#[tokio::test]
async fn a_chat_without_a_repository_waits_for_the_activity_below_it() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let manager = std::sync::Arc::new(manager);
    let chat =
        crate::daemon::test_support::chat(&manager, "master", "orchestrate", None, None).await;
    let below = manager
        .spaces
        .create_workspace_below(
            &**manager,
            repo.id.clone().into(),
            "below".into(),
            None,
            Default::default(),
            chat.id.clone(),
        )
        .await
        .unwrap();
    register_watch(&manager, &below.id, PR.as_str()).await;
    // Without items of its own to look up, the chat's wake hook waits for
    // what is queued for the workspace below it, which has no agent.
    let waiting = tokio::spawn({
        let (manager, chat) = (manager.clone(), chat.id.clone());
        async move {
            manager
                .links
                .wait_space_updates(&**manager, &SpaceSelector::id(&chat))
                .await
        }
    });
    manager
        .links
        .queue_background_updates(
            &**manager,
            &below.id,
            vec![(PR.as_str().into(), snapshot("first"))],
            manager.links.poll_start(),
        )
        .await
        .unwrap();
    let woken = waiting.await.unwrap().unwrap();
    assert_eq!(woken.updates[0].kind, UpdateKind::Comment);
    assert_eq!(woken.updates[0].workspace.as_deref(), Some("below"));
}

/// A chat without a repository, as `start --mode orchestrate` starts one,
/// with a workspace below it that has no agent and links `PR` and `ISSUE`.
async fn chat_above_linked_workspace(manager: &Arc<Manager>, root: &std::path::Path) -> SpaceId {
    let repo_path = repository(root, "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat =
        crate::daemon::test_support::chat(manager, "master", "orchestrate", None, None).await;
    let below = manager
        .spaces
        .create_workspace_below(
            &**manager,
            repo.id.clone().into(),
            "below".into(),
            None,
            Default::default(),
            chat.id.clone(),
        )
        .await
        .unwrap();
    register_watch(manager, &below.id, PR.as_str()).await;
    let id = below.id.clone();
    manager
        .store
        .write(move |db| {
            shoal_links::issue::details::link(db, &id, ISSUE.as_str());
            Ok(())
        })
        .await
        .unwrap();
    let observed = vec![
        (PR.as_str().into(), snapshot("on the PR")),
        (ISSUE.as_str().into(), snapshot("on the issue")),
    ];
    manager
        .links
        .queue_background_updates(&**manager, &below.id, observed, manager.links.poll_start())
        .await
        .unwrap();
    chat.id
}

#[tokio::test]
async fn a_chat_without_a_repository_watches_one_kind_below_it() {
    let (root, manager) = manager().await;
    let manager = Arc::new(manager);
    let chat = chat_above_linked_workspace(&manager, root.path()).await;
    let chat = SpaceSelector::id(&chat);
    let watch = |kind| Selection {
        kind: Some(kind),
        input: None,
    };
    let issues =
        (manager
            .links
            .wait_items(&**manager, &chat, &watch(LinkKind::Issue), None, Some(60)))
        .await
        .unwrap();
    let urls: Vec<_> = issues.updates.iter().map(|update| &update.url).collect();
    assert_eq!(urls, [ISSUE.as_str()]);
    assert_eq!(issues.updates[0].workspace.as_deref(), Some("below"));
    // Nothing below links a run, so a watch of runs would wait forever.
    let runs = manager
        .links
        .wait_items(&**manager, &chat, &watch(LinkKind::Ci), None, Some(60))
        .await;
    assert!(runs.is_err(), "{runs:?}");
}

#[tokio::test]
async fn hook_delivery_does_not_wait_for_the_pr_gate() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "gated".into(), None, None, None)
        .await
        .unwrap();
    register_watch(&manager, &workspace.id, PR.as_str()).await;
    manager
        .links
        .queue_background_updates(
            &*manager,
            &workspace.id,
            vec![(PR.as_str().into(), snapshot("first"))],
            manager.links.poll_start(),
        )
        .await
        .unwrap();
    manager
        .coordination
        .send_space_message(
            &*manager,
            Caller::root(),
            &SpaceSelector::id(&workspace.id),
            "Rebase onto main".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    let queued = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    let delivery = queued.updates[0].delivery.clone();
    // Cleanup holds the gate across forge requests and removals.
    let gate = manager.claims.space_items([&workspace.id]).await.unwrap();
    let delivered = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert!(delivered.updates.is_empty());
    assert_eq!(delivered.alerts[0].message, "Rebase onto main");
    manager
        .links
        .acknowledge_pr_updates(&*manager, &SpaceSelector::id(&workspace.id), vec![delivery])
        .await
        .unwrap();
    drop(gate);
    let after = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert!(after.updates.is_empty());
}

#[tokio::test]
async fn hook_delivery_waits_only_for_the_workspaces_it_reads() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let other = manager
        .create_workspace(&repo.id, "other".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    register_watch(&manager, &child.id, CHILD_PR.as_str()).await;
    manager
        .links
        .queue_background_updates(
            &*manager,
            &child.id,
            vec![(CHILD_PR.as_str().into(), snapshot("first"))],
            manager.links.poll_start(),
        )
        .await
        .unwrap();
    let unrelated = manager.claims.space_items([&other.id]).await.unwrap();
    let delivered = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&parent.id))
        .await
        .unwrap();
    assert_eq!(delivered.updates.len(), 1);
    assert_eq!(delivered.updates[0].workspace.as_deref(), Some("child"));
    drop(unrelated);
    // The parent's agent receives the child's updates, so delivery waits
    // for work on the child.
    let read = manager.claims.space_items([&child.id]).await.unwrap();
    let delivered = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&parent.id))
        .await
        .unwrap();
    assert!(delivered.updates.is_empty());
    drop(read);
}

#[tokio::test]
async fn child_activity_reaches_the_parents_agent_until_the_child_has_its_own() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let grandchild = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&child.id),
            "grandchild".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let watched = [
        (&child, CHILD_PR.as_str()),
        (&grandchild, GRANDCHILD_PR.as_str()),
    ];
    for (workspace, url) in watched {
        register_watch(&manager, &workspace.id, url).await;
    }
    // The parent links no PR, but its children do.
    let prs = Selection {
        kind: Some(LinkKind::Pr),
        input: None,
    };
    // A poll records the parent's own observations without refusing the kind.
    let quiet = manager
        .links
        .poll_item_activity(&*manager, &parent.id, &prs, None)
        .await
        .unwrap();
    assert!(quiet.is_empty());
    // Queued updates end a wait at once; the timeout only guards a hang.
    let watch = |selection: Selection| {
        let manager = &manager;
        let id = parent.id.clone();
        async move {
            tokio::time::timeout(
                Duration::from_secs(60),
                manager.links.wait_items(
                    &**manager,
                    &SpaceSelector::id(&id),
                    &selection,
                    None,
                    None,
                ),
            )
            .await
            .expect("watch ended")
        }
    };
    for (workspace, url) in watched {
        manager
            .links
            .queue_background_updates(
                &*manager,
                &workspace.id,
                vec![(url.into(), snapshot("first"))],
                manager.links.poll_start(),
            )
            .await
            .unwrap();
    }
    // The child's branch reports files changed on both sides beside its PR.
    let changed = branch_conflicts(
        Ok(crate::model::ConflictCheck {
            workspace_id: child.id.clone(),
            target: "main".into(),
            target_commit: "main".into(),
            head: "head".into(),
            conflicts: false,
            files: Vec::new(),
            changed_on_both_sides: vec!["version".into()],
        }),
        BranchReport::ChangedOnBothSides,
    );
    let observation = vec![(child.branch().unwrap().to_string(), changed)];
    let now = crate::time::UnixTime::now();
    let queued = manager.links.queue_background_updates(
        &*manager,
        &child.id,
        observation,
        manager.links.poll_start_at(now),
    );
    queued.await.unwrap();
    let delivered = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&parent.id))
        .await
        .unwrap();
    let received: Vec<_> = delivered
        .updates
        .iter()
        .map(|update| (update.workspace.as_deref(), update.url.as_str()))
        .collect();
    assert_eq!(
        received,
        [
            (
                Some("child"),
                child.branch().map(BranchName::as_str).unwrap()
            ),
            (Some("child"), CHILD_PR.as_str()),
            (Some("grandchild"), GRANDCHILD_PR.as_str())
        ]
    );
    // An unfiltered watch of the parent reports them as well; one of PRs
    // leaves out the branch.
    let unfiltered = watch(Selection::default()).await.unwrap();
    assert_eq!(unfiltered.updates.len(), 3);
    let filtered = watch(prs.clone()).await.unwrap();
    assert_eq!(filtered.updates.len(), 2);

    // An agent of the child's own takes over the child's subtree.
    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&child.id),
            crate::state::AgentState::Working,
            None,
            None,
        )
        .await
        .unwrap();
    assert!(
        manager
            .links
            .agent_updates(&*manager, &SpaceSelector::id(&parent.id))
            .await
            .unwrap()
            .updates
            .is_empty()
    );
    assert!(watch(prs.clone()).await.is_err());
    let own = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&child.id))
        .await
        .unwrap();
    assert_eq!(own.updates.len(), 3);
    assert_eq!(own.updates[0].workspace, None);
    assert_eq!(own.updates[1].workspace, None);
    assert_eq!(own.updates[2].workspace.as_deref(), Some("grandchild"));
    manager
        .links
        .acknowledge_pr_updates(
            &*manager,
            &SpaceSelector::id(&child.id),
            own.updates
                .iter()
                .map(|update| update.delivery.clone())
                .collect(),
        )
        .await
        .unwrap();
    assert!(
        manager
            .links
            .agent_updates(&*manager, &SpaceSelector::id(&child.id))
            .await
            .unwrap()
            .updates
            .is_empty()
    );
    assert!(
        manager
            .links
            .agent_updates(&*manager, &SpaceSelector::id(&grandchild.id))
            .await
            .unwrap()
            .updates
            .is_empty()
    );
}

/// The alerts of `kind` queued for the agent of the space `id`.
async fn alerts_of(
    manager: &Manager,
    id: &SpaceId,
    kind: crate::daemon::alerts::AlertKind,
) -> Vec<String> {
    let unread = (manager.agents)
        .agent_messages(manager, &SpaceSelector::id(id))
        .await
        .unwrap();
    (unread.into_iter())
        .filter(|alert| alert.kind == kind)
        .map(|alert| alert.message)
        .collect()
}

#[tokio::test]
async fn a_child_agents_merged_pr_reaches_the_parents_agent_once() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    for id in [&parent.id, &child.id] {
        let working = crate::state::AgentState::Working;
        (manager.agents)
            .set_agent_state(&*manager, &SpaceSelector::id(id), working, None, None)
            .await
            .unwrap();
    }
    register_watch(&manager, &child.id, CHILD_PR.as_str()).await;
    let merged = snapshot("first").with_state(Some(SnapshotState::Merged));
    let mut pending = Vec::new();
    for read in [snapshot("first"), merged.clone(), merged] {
        let observed = vec![(CHILD_PR.as_str().into(), read)];
        let follow_ups = (manager.links)
            .record_background_activity(&*manager, &child.id, observed)
            .await
            .unwrap();
        pending.push(follow_ups);
    }
    let kind = crate::daemon::alerts::AlertKind::PrEnded;
    // The polls' commits recorded the alert before any follow-up ran, as for
    // a daemon that stops once they commit.
    let told = alerts_of(&manager, &parent.id, kind).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains(CHILD_PR.as_str()), "{}", told[0]);
    for follow_ups in pending {
        manager.links.follow_up(&*manager, follow_ups).await;
    }
    assert_eq!(alerts_of(&manager, &parent.id, kind).await.len(), 1);
    assert!(alerts_of(&manager, &child.id, kind).await.is_empty());
}

#[tokio::test]
async fn a_merged_pr_below_a_coordinator_on_another_machine_waits_in_the_outbox() {
    use shoal_hub::test_support::{held_calls, outbox_len, send_outbox};
    use shoal_protocol::hub::{
        link::Call,
        notices::{Fallback, Notice},
    };

    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let child = manager
        .create_workspace(&repo.id, "child".into(), None, None, None)
        .await
        .unwrap();
    crate::daemon::test_support::away_on_offline_machine(&manager, None).await;
    let (owned, away) = (child.id.clone(), SpaceId::from("away".to_owned()));
    let parent = away.clone();
    (manager.store)
        .write(move |tx| shoal_store::test_support::seeds::parent(tx, &owned, &parent))
        .await
        .unwrap();
    let working = crate::state::AgentState::Working;
    (manager.agents)
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&child.id),
            working,
            None,
            None,
        )
        .await
        .unwrap();
    register_watch(&manager, &child.id, CHILD_PR.as_str()).await;
    let merged = snapshot("first").with_state(Some(SnapshotState::Merged));
    for read in [snapshot("first"), merged] {
        let observed = vec![(CHILD_PR.as_str().into(), read)];
        let follow_ups = (manager.links)
            .record_background_activity(&*manager, &child.id, observed)
            .await
            .unwrap();
        // A daemon that stops once the poll commits runs none of them.
        drop(follow_ups);
    }

    assert_eq!(outbox_len(&manager.store.state()), 1);
    send_outbox(&manager.hub, &*manager).await;
    let held = held_calls(&manager.store.state());
    let [
        (
            _,
            Call::DeliverNotice {
                notice: Notice::Event { told, fallback },
                ..
            },
        ),
    ] = held.as_slice()
    else {
        panic!("{held:?}");
    };
    assert_eq!(told.above, away);
    assert!(!told.for_user);
    assert_eq!(*fallback, Fallback::Log);
}

#[tokio::test]
async fn acknowledging_child_updates_leaves_them_to_a_running_child_wait() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    for (workspace, url) in [(&parent, PARENT_PR.as_str()), (&child, CHILD_PR.as_str())] {
        register_watch(&manager, &workspace.id, url).await;
        manager
            .links
            .queue_background_updates(
                &*manager,
                &workspace.id,
                vec![(url.into(), snapshot("first"))],
                manager.links.poll_start(),
            )
            .await
            .unwrap();
    }
    let delivered = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&parent.id))
        .await
        .unwrap();
    assert_eq!(delivered.updates.len(), 2);
    let deliveries = delivered
        .updates
        .iter()
        .map(|update| update.delivery.clone())
        .collect::<Vec<_>>();
    // A newer watch in the parent receives the child's updates as well.
    let parent_wait = manager.links.waits().start(&parent.id);
    manager
        .links
        .acknowledge_pr_updates(
            &*manager,
            &SpaceSelector::id(&parent.id),
            deliveries.clone(),
        )
        .await
        .unwrap();
    assert_eq!(
        manager.pending_pr_activity(&parent.id).await.unwrap().len(),
        1
    );
    assert_eq!(
        manager.pending_pr_activity(&child.id).await.unwrap().len(),
        1
    );
    drop(parent_wait);
    // A watch in the child starts before the parent acknowledges.
    let child_wait = manager.links.waits().start(&child.id);
    manager
        .links
        .acknowledge_pr_updates(
            &*manager,
            &SpaceSelector::id(&parent.id),
            deliveries.clone(),
        )
        .await
        .unwrap();
    assert!(
        manager
            .pending_pr_activity(&parent.id)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        manager.pending_pr_activity(&child.id).await.unwrap().len(),
        1
    );
    drop(child_wait);
    // A watch in the child itself, acknowledged while a newer parent
    // watch runs, leaves the parent's watch the child's updates.
    let parent_wait = manager.links.waits().start(&parent.id);
    manager
        .links
        .acknowledge_pr_updates(&*manager, &SpaceSelector::id(&child.id), deliveries.clone())
        .await
        .unwrap();
    assert_eq!(
        manager.pending_pr_activity(&child.id).await.unwrap().len(),
        1
    );
    drop(parent_wait);
    manager
        .links
        .acknowledge_pr_updates(&*manager, &SpaceSelector::id(&parent.id), deliveries)
        .await
        .unwrap();
    assert!(
        manager
            .pending_pr_activity(&child.id)
            .await
            .unwrap()
            .is_empty()
    );
}

fn large_update(n: usize, delivery: usize) -> Update {
    Update {
        url: CHILD_PR.as_str().into(),
        kind: UpdateKind::Comment,
        message: format!("{n}{}", "x".repeat(4096)),
        delivery: delivery.to_string(),
        check: None,
        workspace: None,
    }
}

#[tokio::test]
async fn hook_responses_fit_messages_and_updates_together() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    register_watch(&manager, &child.id, CHILD_PR.as_str()).await;
    let id = child.id.clone();
    manager
        .store
        .write(move |db| {
            for n in 0..63 {
                drop(queue_update(db, &id, large_update(n, n))?);
            }
            Ok(())
        })
        .await
        .unwrap();
    // As many unread messages as a workspace holds.
    for n in 0..50 {
        manager
            .coordination
            .send_space_message(
                &*manager,
                Caller::root(),
                &SpaceSelector::id(&parent.id),
                format!("{n:02}{}", "m".repeat(498)),
                Vec::new(),
            )
            .await
            .unwrap();
    }
    let delivered = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&parent.id))
        .await
        .unwrap();
    assert_eq!(delivered.alerts.len(), 50);
    assert!(!delivered.updates.is_empty());
    let response = crate::protocol::Response::new(1, crate::protocol::Body::PrUpdates(delivered));
    assert!(serde_json::to_vec(&response).unwrap().len() < crate::protocol::MAX_FRAME);
}

#[tokio::test]
async fn a_delivery_too_large_for_one_response_arrives_in_parts() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    register_watch(&manager, &child.id, CHILD_PR.as_str()).await;
    let id = child.id.clone();
    manager
        .store
        .write(move |db| {
            for n in 0..63 {
                drop(queue_update(db, &id, large_update(n, 0))?);
            }
            Ok(())
        })
        .await
        .unwrap();
    let mut received = Vec::new();
    while received.len() < 63 {
        let delivered = manager
            .links
            .agent_updates(&*manager, &SpaceSelector::id(&parent.id))
            .await
            .unwrap();
        assert!(!delivered.updates.is_empty() && delivered.updates.len() < 63);
        assert!(serde_json::to_vec(&delivered).unwrap().len() < crate::protocol::MAX_FRAME,);
        manager
            .links
            .acknowledge_pr_updates(
                &*manager,
                &SpaceSelector::id(&parent.id),
                delivered
                    .updates
                    .iter()
                    .map(|update| update.delivery.clone())
                    .collect(),
            )
            .await
            .unwrap();
        received.extend(delivered.updates);
    }
    let order: Vec<_> = (0..63).map(|n| n.to_string()).collect();
    for (update, n) in received.iter().zip(&order) {
        assert!(update.message.starts_with(&format!("{n}x")), "{n}");
    }
    assert!(
        manager
            .pending_pr_activity(&child.id)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn deliveries_left_out_of_a_response_stay_pending_whole() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    register_watch(&manager, &child.id, CHILD_PR.as_str()).await;
    let id = child.id.clone();
    manager
        .store
        .write(move |db| {
            for n in 0..63 {
                drop(queue_update(db, &id, large_update(n, n / 3))?);
            }
            Ok(())
        })
        .await
        .unwrap();
    let first = manager
        .links
        .agent_updates(&*manager, &SpaceSelector::id(&parent.id))
        .await
        .unwrap();
    assert!(first.updates.len() < 63);
    manager
        .links
        .acknowledge_pr_updates(
            &*manager,
            &SpaceSelector::id(&parent.id),
            first
                .updates
                .iter()
                .map(|update| update.delivery.clone())
                .collect(),
        )
        .await
        .unwrap();
    let rest = manager.pending_pr_activity(&child.id).await.unwrap();
    assert_eq!(first.updates.len() + rest.len(), 63);
    assert_eq!(rest.len() % 3, 0);
    assert!(
        rest[0]
            .message
            .starts_with(&first.updates.len().to_string())
    );
}

#[tokio::test]
async fn agent_wakes_are_due_while_an_idle_agent_has_updates() {
    let (root, manager) = manager().await;
    let manager = Arc::new(manager);
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "wake".into(), None, None, None)
        .await
        .unwrap();
    let wait = |due| {
        let manager = manager.clone();
        let id = workspace.id.clone();
        tokio::spawn(async move {
            manager
                .wait_agent_wake(&SpaceSelector::id(&id), due, None)
                .await
        })
    };
    // A hang guard only: each wait ends on the change before it.
    let finish = |task: tokio::task::JoinHandle<Result<()>>| async {
        tokio::time::timeout(Duration::from_secs(60), task)
            .await
            .expect("wait ended")
            .unwrap()
            .unwrap();
    };
    let selected = SpaceSelector::id(&workspace.id);
    let state = |state| {
        manager
            .agents
            .set_agent_state(&**manager, &selected, state, None, None)
    };
    state(crate::state::AgentState::Working).await.unwrap();
    manager
        .coordination
        .send_space_message(
            &**manager,
            Caller::root(),
            &SpaceSelector::id(&workspace.id),
            "Rebase onto main".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    let due = wait(true);
    state(crate::state::AgentState::Idle).await.unwrap();
    finish(due).await;
    let taken = wait(false);
    let messages = manager
        .agents
        .agent_messages(&**manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    manager
        .agents
        .mark_agent_messages_delivered(
            &**manager,
            &SpaceSelector::id(&workspace.id),
            vec![shoal_protocol::alerts::MarkedAlert::of(&messages[0])],
        )
        .await
        .unwrap();
    finish(taken).await;
}

#[tokio::test]
async fn a_hooked_agent_is_due_a_wake_once_no_wait_has_run_for_a_while() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "wake".into(), None, None, None)
        .await
        .unwrap();
    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            crate::state::AgentState::Idle,
            None,
            None,
        )
        .await
        .unwrap();
    let due = async || {
        manager
            .agent_wake_due(
                &Space::from(workspace.clone()),
                Some(&ExecutionId::from("e1")),
                true,
                WakePhase::Arming,
            )
            .await
            .unwrap()
    };
    // Its hook waits for the updates once its turn ends.
    assert!(!due().await);
    tokio::time::pause();
    tokio::time::advance(UNWATCHED_WAKE_DELAY).await;
    // A long turn without a delivery leaves no wait either, until its hook
    // starts.
    assert!(!due().await);
    let id = workspace.id.clone();
    let delay = UNWATCHED_WAKE_DELAY.as_secs();
    manager
        .store
        .write(move |db| {
            let by = std::time::Duration::from_secs(delay);
            shoal_agents::turn_state::store::backdate(db, &id, by);
            Ok(())
        })
        .await
        .unwrap();
    assert!(due().await);
    let running = manager.links.waits().start(&workspace.id);
    tokio::time::advance(UNWATCHED_WAKE_DELAY).await;
    assert!(!due().await);
    drop(running);
    assert!(!due().await);
    tokio::time::advance(UNWATCHED_WAKE_DELAY).await;
    assert!(due().await);
}

/// A scripted forge's issue 7, whose agent account has a token, linked to
/// its one workspace by the user.
async fn assigned_issue() -> Fixture {
    let fixture = Fixture::start(&["fix"], &[], "", AGENT_TOKEN).await;
    fixture.link(&fixture.workspaces[0]).await;
    fixture
}

/// What the watch of `fixture`'s workspace reports of its issue 7, read
/// with `assignees` by a poll that started `seconds` from now, after every
/// change so far.
async fn observe_issue(fixture: &Fixture, assignees: &[&str], seconds: u64) -> Vec<Update> {
    let url = format!("http://{}/team/repo/issues/7", fixture.server.host);
    let snapshot = stored(
        SnapshotState::Open,
        json!({"comments": {}, "checks": {}, "conflict": null, "errors": {},
            "details": {"title": "Bug", "body": "", "labels": [], "assignees": assignees}}),
    );
    let at = UnixTime::now() + Duration::from_secs(seconds);
    let id = &fixture.workspaces[0].id;
    let report = BranchReport::Conflicts;
    let start = fixture.manager.links.poll_start_at(at);
    (fixture.manager.links.record_observed(
        &*fixture.manager,
        id,
        vec![(url, snapshot)],
        &Selection::default(),
        report,
        start,
    ))
    .await
    .unwrap()
}

/// The one update of `updates`, an edit that names `login`.
fn edit_naming(updates: &[Update], login: &str) {
    let [edited] = updates else {
        panic!("{updates:?}");
    };
    assert_eq!(edited.kind, UpdateKind::Edited);
    assert!(edited.message.contains(login), "{}", edited.message);
}

#[tokio::test]
async fn the_agent_account_done_takes_off_is_the_spaces_own_change() {
    let fixture = assigned_issue().await;
    let (manager, workspace) = (&fixture.manager, &fixture.workspaces[0]);
    run_agent(manager, workspace).await;
    manager.links.settle_requested_agents(&**manager).await;
    assert!(
        observe_issue(&fixture, &["shoal-agent"], 1)
            .await
            .is_empty()
    );
    let selector = SpaceSelector::id(&workspace.id);
    (manager
        .spaces
        .mark_space_done(&**manager, &selector, Done::default(), &Attacher::User))
    .await
    .unwrap();
    manager.links.settle_requested_agents(&**manager).await;
    assert_eq!(fixture.changes().last(), Some(&json!([])));
    assert!(observe_issue(&fixture, &[], 2).await.is_empty());
    // The same change made on the forge is someone else's.
    edit_naming(
        &observe_issue(&fixture, &["shoal-agent"], 3).await,
        "shoal-agent",
    );
}

#[tokio::test]
async fn a_coordinators_own_edit_reaches_only_a_child_agent() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    register_watch(&manager, &child.id, CHILD_PR.as_str()).await;
    let based = |base: &str| -> Snapshot {
        stored(
            SnapshotState::Open,
            json!({"comments": {}, "checks": {}, "conflict": null, "errors": {},
                "details": {"title": "Fix", "body": "", "labels": [], "assignees": [],
                    "draft": false, "base": base}}),
        )
    };
    let observe = |base: &str| {
        let observation = vec![(CHILD_PR.as_str().into(), based(base))];
        // Each poll starts after the changes before it.
        let later = UnixTime::now() + Duration::from_secs(1);
        manager.links.queue_background_updates(
            &*manager,
            &child.id,
            observation,
            manager.links.poll_start_at(later),
        )
    };
    let retarget = |from: &'static str, to: &'static str| {
        let manager = &manager;
        let id = parent.id.clone();
        async move {
            let agents = shoal_links::daemon::Agents::own_agents(&**manager)
                .await
                .unwrap();
            let edited = Edited::retarget(&from.into(), &to.into());
            let links = manager.links.clone();
            manager
                .store
                .write(move |db| {
                    let change = OwnChange {
                        url: CHILD_PR.as_str(),
                        authored: Vec::new(),
                        state: None,
                        edited,
                    };
                    links.record_received_change(db, &id, change, &agents)
                })
                .await
                .unwrap();
        }
    };
    let delivered = |id: SpaceId| {
        let manager = &manager;
        async move {
            manager
                .links
                .agent_updates(&**manager, &SpaceSelector::id(&id))
                .await
                .unwrap()
                .updates
        }
    };
    observe("main").await.unwrap();
    let first = delivered(parent.id.clone()).await;
    manager
        .links
        .acknowledge_pr_updates(
            &*manager,
            &SpaceSelector::id(&parent.id),
            first.iter().map(|update| update.delivery.clone()).collect(),
        )
        .await
        .unwrap();

    // A change of the parent's keeps the child's polls out until its
    // cursors know it, whether or not the child has an agent by then.
    let child_gate_held = || async {
        let _gate = manager
            .links
            .claim_change_items(&parent.id, &[])
            .await
            .unwrap();
        (manager.claims)
            .is_claimed(ClaimKind::SpaceItems, child.id.as_str())
            .await
            .unwrap()
    };
    assert!(child_gate_held().await);
    // The parent retargets the child's PR; the child's activity reaches the
    // parent, which does not hear its own change back.
    retarget("main", "feature").await;
    observe("feature").await.unwrap();
    assert!(delivered(parent.id.clone()).await.is_empty());

    // Once the child has an agent of its own, that agent hears of it.
    manager
        .agents
        .set_agent_state(
            &*manager,
            &SpaceSelector::id(&child.id),
            crate::state::AgentState::Working,
            None,
            None,
        )
        .await
        .unwrap();
    assert!(child_gate_held().await);
    retarget("feature", "release").await;
    observe("release").await.unwrap();
    assert!(delivered(parent.id.clone()).await.is_empty());
    let own = delivered(child.id.clone()).await;
    let [edited] = own.as_slice() else {
        panic!("{own:?}");
    };
    assert_eq!(edited.kind, UpdateKind::Edited);
    assert!(edited.message.contains("release"), "{}", edited.message);
}

#[tokio::test]
async fn messages_for_the_next_turn_come_with_the_next_updates() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "quiet".into(), None, None, None)
        .await
        .unwrap();
    register_watch(&manager, &workspace.id, PR.as_str()).await;
    manager
        .agents
        .queue_agent_message(
            &*manager,
            &workspace.id,
            crate::daemon::alerts::AlertKind::Message,
            "Memory is low".into(),
        )
        .await
        .unwrap();
    assert!(
        !manager
            .updates_waiting(&SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
    );
    assert!(!manager.agent_updates_recorded(&workspace.id).await.unwrap());
    manager
        .record_pr_activity(
            &workspace.id,
            vec![(PR.as_str().into(), snapshot("review"))],
        )
        .await
        .unwrap();
    // A message that wakes the agent would end the wait on its own.
    let updates = manager
        .wait_prs(workspace.id.as_str(), Some(60))
        .await
        .unwrap();
    assert_eq!(updates.updates.len(), 1);
    assert_eq!(updates.alerts[0].message, "Memory is low");
}

#[tokio::test]
async fn messages_queued_during_a_wait_come_with_its_updates() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let parent = manager
        .create_workspace(&repo.id, "parent".into(), None, None, None)
        .await
        .unwrap();
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    register_watch(&manager, &child.id, CHILD_PR.as_str()).await;
    let prs = Selection {
        kind: Some(LinkKind::Pr),
        input: None,
    };
    manager
        .links
        .queue_background_updates(
            &*manager,
            &child.id,
            vec![(CHILD_PR.as_str().into(), snapshot("first"))],
            manager.links.poll_start(),
        )
        .await
        .unwrap();
    // Claiming the child's items stops the wait's poll, which finds the
    // child's update pending and claims the parent's items with the
    // child's, after the wait read its messages.
    let held = manager.claims.space_items([&child.id]).await.unwrap();
    let wait = tokio::spawn({
        let manager = manager.clone();
        let id = parent.id.clone();
        async move {
            manager
                .links
                .wait_items(&*manager, &SpaceSelector::id(&id), &prs, None, None)
                .await
        }
    });
    tokio::time::timeout(Duration::from_secs(60), manager.claims.refused.notified())
        .await
        .expect("the wait polls");
    manager
        .agents
        .queue_agent_message(
            &*manager,
            &parent.id,
            crate::daemon::alerts::AlertKind::Message,
            "Memory is low".into(),
        )
        .await
        .unwrap();
    drop(held);
    let updates = tokio::time::timeout(Duration::from_secs(60), wait)
        .await
        .expect("the wait ends")
        .unwrap()
        .unwrap();
    assert_eq!(updates.updates.len(), 1);
    assert_eq!(updates.alerts[0].message, "Memory is low");
}

#[tokio::test]
async fn recorded_updates_count_while_the_pr_gate_is_held() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "gated".into(), None, None, None)
        .await
        .unwrap();
    register_watch(&manager, &workspace.id, PR.as_str()).await;
    assert!(!manager.agent_updates_recorded(&workspace.id).await.unwrap());
    manager
        .record_pr_activity(
            &workspace.id,
            vec![(PR.as_str().into(), snapshot("review"))],
        )
        .await
        .unwrap();
    // Cleanup holds the gate while it decides whether updates wait.
    let _claim = manager.claims.space_items([&workspace.id]).await.unwrap();
    assert_eq!(
        manager
            .check_updates(&SpaceSelector::id(&workspace.id))
            .await
            .unwrap(),
        shoal_agents::queue::wake::UpdateCheck::ItemsClaimed
    );
    assert!(manager.agent_updates_recorded(&workspace.id).await.unwrap());
}

#[tokio::test]
async fn unfiltered_waits_without_an_assigned_pr_report_new_branch_conflicts() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "branch".into(), None, None, None)
        .await
        .unwrap();
    let all = Selection::default();

    // A linked PR's forge reports conflicts instead.
    register_watch(&manager, &workspace.id, PR.as_str()).await;
    let conflicting = branch_conflicts(
        Ok(crate::model::ConflictCheck {
            workspace_id: workspace.id.clone(),
            target: "main".into(),
            target_commit: "".into(),
            head: "".into(),
            conflicts: true,
            files: vec!["tracked".into()],
            changed_on_both_sides: Vec::new(),
        }),
        BranchReport::Conflicts,
    );
    let observation = vec![(workspace.branch().unwrap().to_string(), conflicting)];
    let recorded = manager.record_activity(&workspace.id, observation, &all);
    assert!(recorded.await.unwrap().is_empty());
    manager
        .links
        .set_pr(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            super::super::pr::Action::Clear,
        )
        .await
        .unwrap();

    let poll = || {
        manager
            .links
            .poll_item_activity(&*manager, &workspace.id, &all, None)
    };
    assert!(poll().await.unwrap().is_empty());
    for (repo, content) in [(&workspace.path, "workspace\n"), (&repo_path, "main\n")] {
        std::fs::write(repo.join("tracked"), content).unwrap();
        crate::daemon::test_support::commit(repo, "tracked");
    }
    let updates = poll().await.unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(
        Some(updates[0].url.as_str()),
        workspace.branch().map(BranchName::as_str)
    );
    assert_eq!(updates[0].kind, UpdateKind::MergeConflict);
    assert!(
        updates[0].message.ends_with(": tracked"),
        "{}",
        updates[0].message
    );
    assert_eq!(
        poll().await.unwrap(),
        updates,
        "unacknowledged updates replay"
    );
    manager
        .links
        .acknowledge_pr_updates(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            vec![updates[0].delivery.clone()],
        )
        .await
        .unwrap();
    assert!(
        poll().await.unwrap().is_empty(),
        "a persisting conflict is not new"
    );
    let issues = Selection {
        kind: Some(LinkKind::Issue),
        input: None,
    };
    let polled = manager
        .links
        .poll_item_activity(&*manager, &workspace.id, &issues, None)
        .await;
    assert!(polled.is_err());

    // A related PR leaves local branch conflicts to the watch.
    super::test_support::relate_pr(&manager, &workspace.id, PR.as_str()).await;
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| {
            shoal_links::issue::details::link(db, &id, ISSUE.as_str());
            Ok(())
        })
        .await
        .unwrap();
    assert!(poll().await.is_err());
    std::fs::write(repo_path.join("other"), "main\n").unwrap();
    crate::daemon::test_support::commit(&repo_path, "other");
    std::fs::write(workspace.path.join("other"), "workspace\n").unwrap();
    crate::daemon::test_support::commit(&workspace.path, "other");
    let previous = manager.record_activity(
        &workspace.id,
        vec![(
            workspace.branch().cloned().unwrap().into(),
            resolved_branch(&workspace.id),
        )],
        &all,
    );
    assert!(previous.await.unwrap().is_empty());
    let updates = poll().await.unwrap();
    assert_eq!(updates.len(), 1);
    let message = &updates[0].message;
    assert!(message.ends_with(": other, tracked"), "{message}");
}

#[tokio::test]
async fn sensitive_files_changed_on_both_sides_are_reported_beside_a_linked_pr() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    std::fs::write(
        repo_path.join(".shoal.toml"),
        "[conflicts]\nsensitive = ['version']\n",
    )
    .unwrap();
    crate::daemon::test_support::commit(&repo_path, ".shoal.toml");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut workspaces = Vec::new();
    for name in ["solo", "linked"] {
        let workspace = manager
            .create_workspace(&repo.id, name.into(), None, None, None)
            .await
            .unwrap();
        for (file, content) in [("version", "2\n"), ("tracked", "workspace\n")] {
            std::fs::write(workspace.path.join(file), content).unwrap();
        }
        let subject = format!("Work in {name}");
        crate::daemon::test_support::commit_as(&workspace.path, ".", &subject);
        workspaces.push(workspace);
    }
    for (file, content) in [("version", "2\n"), ("tracked", "main\n")] {
        std::fs::write(repo_path.join(file), content).unwrap();
    }
    crate::daemon::test_support::commit_as(&repo_path, ".", "Work on main");
    let all = Selection::default();

    let updates = manager
        .links
        .poll_item_activity(&*manager, &workspaces[0].id, &all, None)
        .await;
    let updates = updates.unwrap();
    assert_eq!(updates.len(), 1);
    let message = &updates[0].message;
    assert!(
        message.contains("tracked") && message.contains("version"),
        "{message}"
    );

    // The forge reports the PR's conflicts, so the branch reports the rest,
    // from a watch and from the background poll.
    let linked = &workspaces[1];
    register_watch(&manager, &linked.id, PR.as_str()).await;
    let space = manager
        .links
        .link_space(&*manager, &SpaceSelector::id(&linked.id))
        .await
        .unwrap();
    let polled = manager
        .links
        .poll_space_item_activity(&*manager, &space)
        .await
        .outcome;
    assert!(polled.is_err(), "the PR lookup fails");
    let queued = manager
        .links
        .queued_updates(&Space::from(linked.clone()), None)
        .await
        .unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(
        Some(queued[0].url.as_str()),
        linked.branch().map(BranchName::as_str)
    );
    assert_eq!(queued[0].kind, UpdateKind::MergeConflict);
    let message = &queued[0].message;
    assert!(
        message.contains("version") && !message.contains("tracked"),
        "{message}"
    );
    let updates = manager
        .links
        .poll_item_activity(&*manager, &linked.id, &all, None)
        .await;
    assert_eq!(updates.unwrap(), queued, "the watch reports it once");
    let recorded = manager.spaces.recorded_changed_on_both_sides(linked);
    assert_eq!(recorded.unwrap().files, ["version"]);
}

#[tokio::test]
async fn a_stalled_worktree_ends_the_background_branch_check_at_once_reporting_nothing() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "stalled".into(), None, None, None)
        .await
        .unwrap();
    register_watch(&manager, &workspace.id, PR.as_str()).await;
    tokio::time::pause();
    let stalled = manager
        .file_access
        .checked(
            &manager.notifications,
            &workspace.path,
            std::future::pending::<Result<()>>(),
        )
        .await;
    tokio::time::resume();
    assert!(stalled.is_err());

    // Even reading which files the repository lists waits for the worktree.
    let space = manager
        .links
        .link_space(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    let polled = manager
        .links
        .poll_space_item_activity(&*manager, &space)
        .await
        .outcome;
    assert!(polled.is_err(), "the PR lookup fails");
    let queued = manager
        .links
        .queued_updates(&Space::from(workspace.clone()), None)
        .await
        .unwrap();
    let branch = queued
        .iter()
        .find(|update| Some(update.url.as_str()) == workspace.branch().map(BranchName::as_str));
    assert!(branch.is_none(), "{queued:?}");
}

#[tokio::test]
async fn a_done_workspace_records_no_branch_check() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "finished".into(), None, None, None)
        .await
        .unwrap();
    manager
        .write_local_config(
            &repo.id,
            Some("[cleanup.done]\nenabled = false\n[conflicts]\nsensitive = ['version']\n".into()),
        )
        .await
        .unwrap();
    register_watch(&manager, &workspace.id, PR.as_str()).await;
    let selector = SpaceSelector::id(&workspace.id);
    // A poll in flight read the space before its completion.
    let space = manager
        .links
        .link_space(&*manager, &selector)
        .await
        .unwrap();
    manager
        .spaces
        .mark_space_done(&*manager, &selector, Done::default(), &Attacher::User)
        .await
        .unwrap();
    // A broken worktree would fail the check, waking the agent.
    std::fs::write(workspace.path.join(".git"), "not a gitdir\n").unwrap();

    let _ = manager
        .links
        .poll_space_item_activity(&*manager, &space)
        .await;
    let queued = manager
        .links
        .queued_updates(&Space::from(workspace.clone()), None)
        .await
        .unwrap();
    let branch = workspace.branch().map(BranchName::as_str);
    assert!(
        !queued
            .iter()
            .any(|update| Some(update.url.as_str()) == branch),
        "{queued:?}"
    );
}

#[tokio::test]
async fn branch_conflicts_with_a_target_that_has_heads_changes_are_not_reported() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "branch".into(), None, None, None)
        .await
        .unwrap();
    std::fs::write(workspace.path.join("tracked"), "workspace\n").unwrap();
    crate::daemon::test_support::commit(&workspace.path, "tracked");
    // The default branch takes the commit under a new SHA, then edits it.
    std::fs::write(repo_path.join("other"), "main\n").unwrap();
    crate::daemon::test_support::commit(&repo_path, "other");
    crate::daemon::test_support::git(
        &repo_path,
        &[
            "-c",
            "user.name=Shoal Test",
            "-c",
            "user.email=shoal@example.invalid",
            "cherry-pick",
            "branch",
        ],
    );
    std::fs::write(repo_path.join("tracked"), "main\n").unwrap();
    crate::daemon::test_support::commit(&repo_path, "tracked");
    assert!(
        manager
            .spaces
            .check_conflicts(&*manager, &SpaceSelector::id(&workspace.id), None)
            .await
            .unwrap()
            .conflicts
    );
    let all = Selection::default();
    assert!(
        manager
            .links
            .poll_item_activity(&*manager, &workspace.id, &all, None)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn branch_conflicts_of_work_integrated_elsewhere_are_not_reported() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "branch".into(), None, None, None)
        .await
        .unwrap();
    manager
        .write_local_config(&repo.id, Some("[cleanup.done]\nenabled = false\n".into()))
        .await
        .unwrap();
    for (repo, content) in [(&workspace.path, "workspace\n"), (&repo_path, "main\n")] {
        std::fs::write(repo.join("tracked"), content).unwrap();
        crate::daemon::test_support::commit(repo, "tracked");
    }
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done {
                integrated: true,
                ..Done::default()
            },
            &Attacher::User,
        )
        .await
        .unwrap();
    let all = Selection::default();
    let poll = || {
        manager
            .links
            .poll_item_activity(&*manager, &workspace.id, &all, None)
    };
    assert!(poll().await.unwrap().is_empty());
    // Withdrawing the completion reports the conflict again.
    manager
        .spaces
        .undo_space_done(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    let updates = poll().await.unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].kind, UpdateKind::MergeConflict);
}

fn resolved_branch(workspace_id: &SpaceId) -> Snapshot {
    branch_conflicts(
        Ok(crate::model::ConflictCheck {
            workspace_id: workspace_id.clone(),
            target: "main".into(),
            target_commit: "".into(),
            head: "".into(),
            conflicts: false,
            files: Vec::new(),
            changed_on_both_sides: Vec::new(),
        }),
        BranchReport::Conflicts,
    )
}

/// A workspace whose repository holds agent messages for a minute.
async fn settling_workspace(root: &tempfile::TempDir, manager: &Manager) -> Workspace {
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    manager
        .write_local_config(&repo.id, Some("[alerts]\nsettle_seconds = 60\n".into()))
        .await
        .unwrap();
    manager
        .create_workspace(&repo.id, "settling".into(), None, None, None)
        .await
        .unwrap()
}

#[tokio::test]
async fn updates_leave_settling_messages_for_a_later_delivery() {
    let (root, manager) = manager().await;
    let workspace = settling_workspace(&root, &manager).await;
    register_watch(&manager, &workspace.id, PR.as_str()).await;
    manager
        .agents
        .queue_agent_message(
            &*manager,
            &workspace.id,
            crate::daemon::alerts::AlertKind::Message,
            "Memory is low".into(),
        )
        .await
        .unwrap();
    manager
        .record_pr_activity(
            &workspace.id,
            vec![(PR.as_str().into(), snapshot("review"))],
        )
        .await
        .unwrap();
    let updates = manager
        .wait_prs(workspace.id.as_str(), Some(60))
        .await
        .unwrap();
    assert_eq!(updates.updates.len(), 1);
    assert!(updates.alerts.is_empty(), "{updates:?}");
    let unread = manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert_eq!(unread.len(), 1);
}

#[tokio::test]
async fn a_watch_times_out_while_its_messages_settle() {
    let (root, manager) = manager().await;
    let workspace = settling_workspace(&root, &manager).await;
    manager
        .coordination
        .send_space_message(
            &*manager,
            Caller::root(),
            &SpaceSelector::id(&workspace.id),
            "Request 1 approved".into(),
            Vec::new(),
        )
        .await
        .unwrap();
    let updates = manager
        .links
        .wait_items(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            &Selection::default(),
            None,
            Some(1),
        )
        .await
        .unwrap();
    assert!(
        updates.timed_out && updates.alerts.is_empty(),
        "{updates:?}"
    );
    let unread = manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert_eq!(unread.len(), 1);
}

#[tokio::test]
async fn a_held_claim_delays_a_wake_but_keeps_an_issued_one_due() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "gated".into(), None, None, None)
        .await
        .unwrap();
    register_watch(&manager, &workspace.id, PR.as_str()).await;
    manager
        .record_pr_activity(
            &workspace.id,
            vec![(PR.as_str().into(), snapshot("review"))],
        )
        .await
        .unwrap();
    let held = manager.claims.space_items([&workspace.id]).await.unwrap();
    let space = Space::from(workspace);
    assert!(
        !manager
            .wake_updates_due(&space, WakePhase::Arming)
            .await
            .unwrap()
    );
    // Cleanup taking the gate after the prompt does not make the agent
    // look finished with the updates it was prompted for.
    assert!(
        manager
            .wake_updates_due(&space, WakePhase::Prompted)
            .await
            .unwrap()
    );
    drop(held);
    assert!(
        manager
            .wake_updates_due(&space, WakePhase::Arming)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_check_for_deliverable_updates_leaves_the_dispatcher_asleep() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "checked".into(), None, None, None)
        .await
        .unwrap();
    register_watch(&manager, &workspace.id, PR.as_str()).await;
    manager
        .record_pr_activity(
            &workspace.id,
            vec![(PR.as_str().into(), snapshot("review"))],
        )
        .await
        .unwrap();
    let space = Space::from(workspace);
    // The store runs what is queued in order, so the claims recording the
    // activity released are stored once this read returns.
    manager.store.read(|_| Ok(())).await.unwrap();
    let (mut admission, mut preparations) =
        shoal_agents::queued_starts::watch_inputs(&manager.agents, &*manager);

    let due = manager.wake_updates_due(&space, WakePhase::Arming).await;

    assert!(due.unwrap(), "the recorded update is deliverable");
    // A change of its inputs would wake the dispatcher that asked, which
    // asks again.
    assert_eq!(admission.drain(), None);
    assert_eq!(preparations.drain(), None);
}

#[tokio::test]
async fn a_stopped_chat_is_polled_as_a_workspace_is() {
    let (root, manager) = manager().await;
    let repo_path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(repo_path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(
            repo.id.clone().into(),
            "asleep".into(),
            "claude".into(),
            None,
        )
        .await
        .unwrap();
    // Its agent stops, as Shoal stops one that sleeps.
    let id = chat.id.clone();
    (manager.store)
        .write(move |db| {
            shoal_store::test_support::seeds::ended_space_executions(db, &id)?;
            Ok(())
        })
        .await
        .unwrap();
    let spaces = manager.links.polled_spaces(&*manager).await.unwrap();
    assert!(spaces.iter().any(|space| space.id == chat.id));
}

#[tokio::test]
async fn manual_sleep_keeps_a_mixed_batch_across_restart_until_undo() {
    use crate::state::{AgentState, Sleep};
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.into(), "plan".into(), "claude".into(), None)
        .await
        .unwrap();
    let space = SpaceSelector::id(&chat.id);
    manager
        .agents
        .set_agent_state(&*manager, &space, AgentState::Working, None, None)
        .await
        .unwrap();
    comment_on_watched_pr(&manager, &chat.id).await;
    assert!(manager.updates_waiting(&space).await.unwrap());
    manager
        .agents
        .sleep(&*manager, &space, Some(Sleep::Manual), None)
        .await
        .unwrap();
    manager
        .coordination
        .send_space_message(&*manager, Caller::root(), &space, "Rebase".into(), vec![])
        .await
        .unwrap();
    let held = manager
        .links
        .agent_updates(&*manager, &space)
        .await
        .unwrap();
    assert!(
        held.alerts.is_empty() && held.updates.is_empty(),
        "{held:?}"
    );
    manager
        .agents
        .set_agent_state(&*manager, &space, AgentState::Idle, None, None)
        .await
        .unwrap();
    assert!(
        !manager
            .agents
            .start_woken_turn(&*manager, &space, None)
            .await
            .unwrap()
    );
    let manager = crate::daemon::test_support::overload::restart(&manager).await;
    assert!(!manager.updates_waiting(&space).await.unwrap());
    assert!(manager.agent_updates_recorded(&chat.id).await.unwrap());
    manager
        .agents
        .sleep(&*manager, &space, None, None)
        .await
        .unwrap();
    assert!(manager.updates_waiting(&space).await.unwrap());
    let batch = manager
        .links
        .wait_space_updates(&*manager, &space)
        .await
        .unwrap();
    assert_eq!(batch.alerts.len(), 1);
    assert_eq!(batch.alerts[0].message, "Rebase");
    assert_eq!(batch.updates.len(), 1);
    manager
        .agents
        .acknowledge_delivery(
            &*manager,
            &space,
            vec![batch.updates[0].delivery.clone()],
            vec![shoal_protocol::alerts::MarkedAlert::of(&batch.alerts[0])],
            &[],
        )
        .await
        .unwrap();
    manager
        .agents
        .sleep(&*manager, &space, None, None)
        .await
        .unwrap();
    assert!(!manager.updates_waiting(&space).await.unwrap());
}

#[tokio::test]
async fn undo_with_only_passive_messages_leaves_the_agent_idle() {
    let (_root, manager) = manager().await;
    let chat = crate::daemon::test_support::chat(
        &manager,
        "quiet",
        crate::config::modes::ModeName::CHAT,
        None,
        None,
    )
    .await;
    let space = SpaceSelector::id(&chat.id);
    manager
        .agents
        .sleep(&*manager, &space, Some(crate::state::Sleep::Manual), None)
        .await
        .unwrap();
    manager
        .agents
        .queue_agent_message(
            &*manager,
            &chat.id,
            crate::daemon::alerts::AlertKind::Message,
            "Memory is low".into(),
        )
        .await
        .unwrap();
    manager
        .agents
        .sleep(&*manager, &space, None, None)
        .await
        .unwrap();
    assert!(!manager.updates_waiting(&space).await.unwrap());
    let next = manager
        .links
        .agent_updates(&*manager, &space)
        .await
        .unwrap();
    assert_eq!(next.alerts[0].message, "Memory is low");
}
