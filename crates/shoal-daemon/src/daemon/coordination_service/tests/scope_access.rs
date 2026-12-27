use crate::daemon::scope::Access;
use serde_json::json;
use shoal_daemon_base::callers::reach::{Need, Question, Reading};
use shoal_protocol::progress::Blocker;
use shoal_store::agent_queue::EntryState;

use crate::config::permissions::{Acting, PermissionKey, PermissionsConfig};
use crate::daemon::{
    Manager,
    approvals::{Specification, Target, Undecided},
    scope::{self, Caller},
    test_support::{chat, given_chat, manager, repository, workspace_below},
};
use crate::model::{QueueRequest, Repository, Workspace};
use crate::protocol::{AlertMethod, AlertsFor};
use crate::state::QueueKind;
use shoal_agents::queue::store::seeds;
use shoal_ids::{
    queue_entry_ids::QueueEntryId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::approvals::{Asking, OutsideReach};
use shoal_protocol::space_names::SpaceSelector;

fn caller(space: &SpaceId) -> Caller {
    Caller {
        space_id: space.clone(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    }
}

/// Queue the launch of an agent in `workspace` until the space `blocker`
/// is done.
async fn launch(manager: &Manager, workspace: &Workspace, blocker: &SpaceId) {
    let request = QueueRequest {
        blockers: vec![Blocker::Space(blocker.to_string())],
        ..crate::daemon::agent_service::tests::queue::launch_in(workspace, false)
    };
    manager.agents.queue_add(manager, request).await.unwrap();
}

/// Record the CI job `name` for the run of the spaces `for_spaces` as
/// starting, in a task space of its own, which the queue does not link
/// again through its run's forge.
async fn job(
    manager: &Manager,
    repository: &Repository,
    name: &str,
    for_spaces: &[&SpaceId],
) -> SpaceId {
    let space = (manager.spaces)
        .record_task(&repository.id, shoal_protocol::model::SpaceTask::CiJob)
        .await
        .unwrap();
    let job = json!({
        "job": { "handle": name, "id": 1, "run": 2, "name": name, "labels": ["shoal"] },
        "run": {
            "url": "https://forge.example/team/repo/actions/runs/2",
            "workflow": null,
            "commit": "abc",
            "trigger": "other",
            "reference": null,
        },
        "space_ids": for_spaces,
    });
    let entry = seeds::QueueEntry {
        repository: Some(repository.id.clone()),
        space: Some(space.id().clone()),
        name: name.to_owned(),
        job: Some(serde_json::from_value(job).unwrap()),
        ..seeds::QueueEntry::new(
            QueueEntryId::generate().as_str(),
            QueueKind::Job,
            EntryState::Starting,
        )
    };
    (manager.store)
        .write(move |db| seeds::queue_entry(db, &entry))
        .await
        .unwrap();
    let id = space.id().clone();
    // The space stays for the test, as a waiting job's does.
    std::mem::forget(space);
    id
}

async fn reached(manager: &Manager, caller: &Caller) -> Vec<String> {
    let entries = manager
        .coordination
        .reachable_queue(manager, caller)
        .await
        .unwrap();
    let mut names: Vec<String> = entries.into_iter().map(|entry| entry.name.into()).collect();
    names.sort();
    names
}

/// A scope reaches a launch through its workspace and a CI job, whose own
/// space sits below the system space, through its run's spaces. A scope whose
/// `control_any_space` is `direct`, as an `orchestrate` chat's is, reaches
/// every entry, those of top-level workspaces and default-branch jobs among
/// them.
#[tokio::test]
async fn a_scope_reaches_jobs_and_launches_through_their_spaces() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let worker = (manager.create_workspace(&repo.id, "worker".into(), None, None, None))
        .await
        .unwrap();
    let child = workspace_below(&manager, &repo, "child", &worker.id, None).await;
    let master = chat(&manager, "master", "orchestrate", None, None).await;
    let top = (manager.create_workspace(&repo.id, "top".into(), None, None, None))
        .await
        .unwrap();
    let below = workspace_below(&manager, &repo, "below", &child.id, None).await;
    launch(&manager, &top, &worker.id).await;
    launch(&manager, &below, &worker.id).await;
    let child_job = job(&manager, &repo, "ci-child", &[&child.id]).await;
    let main_job = job(&manager, &repo, "ci-main", &[]).await;
    assert_eq!(
        reached(&manager, &caller(&worker.id)).await,
        ["below", "ci-child"]
    );
    assert_eq!(
        reached(&manager, &caller(&master.id)).await,
        ["below", "ci-child", "ci-main", "top"]
    );
    // It sees the task space of the job it reaches, so its number.
    let visible = (manager.coordination)
        .visible_spaces(
            &*manager,
            &caller(&worker.id),
            Need::ReadControlled(Reading::Only),
        )
        .await
        .unwrap();
    let ids: Vec<&SpaceId> = visible.iter().map(|space| &space.id).collect();
    assert!(ids.contains(&&child_job), "{ids:?}");
    assert!(!ids.contains(&&main_job), "{ids:?}");
}

/// A scope reaches a CI job waiting in the hub's pool through the spaces
/// its run is for, as it reaches the job's entry here.
#[tokio::test]
async fn a_scope_reaches_a_pooled_job_only_through_its_runs_spaces() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let worker = (manager.create_workspace(&repo.id, "worker".into(), None, None, None))
        .await
        .unwrap();
    let child = workspace_below(&manager, &repo, "child", &worker.id, None).await;
    let other = (manager.create_workspace(&repo.id, "other".into(), None, None, None))
        .await
        .unwrap();
    let job = serde_json::from_value(json!({
        "job": { "handle": "h1", "id": 1, "run": 2, "name": "rust", "labels": ["shoal"] },
        "run": {
            "url": "https://forge.example/team/repo/actions/runs/2",
            "commit": "abc",
            "trigger": "other",
        },
        "space_ids": [&child.id],
    }))
    .unwrap();
    let reaches = |space: SpaceId| {
        let (manager, job) = (&manager, &job);
        async move {
            (manager.coordination)
                .ensure_job_reached(&**manager, &caller(&space), job)
                .await
        }
    };
    reaches(worker.id.clone()).await.unwrap();
    let refused = reaches(other.id.clone()).await.unwrap_err().to_string();
    assert!(refused.contains("outside"), "{refused}");
}

/// A scoped stop of every space takes the spaces its scope reaches but its
/// own.
#[tokio::test]
async fn a_scope_stops_every_space_it_reaches_but_its_own() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let create = |name: &str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let worker = create("worker").await.unwrap();
    let other = create("other").await.unwrap();
    let child = workspace_below(&manager, &repo, "child", &worker.id, None).await;
    let master = chat(&manager, "master", "orchestrate", None, None).await;
    let mut spaces = Vec::new();
    for id in [&worker.id, &other.id, &child.id, &master.id] {
        spaces.push(manager.spaces.space_by_id(id).await.unwrap());
    }
    let stopped = async |caller: &Caller| {
        let below = manager
            .coordination
            .spaces_below(&*manager, caller, spaces.clone())
            .await;
        let mut names: Vec<String> = (below.unwrap().iter())
            .map(|space| space.name.to_string())
            .collect();
        names.sort();
        names
    };
    assert_eq!(stopped(&caller(&worker.id)).await, ["child"]);
    assert_eq!(
        stopped(&caller(&master.id)).await,
        ["child", "other", "worker"]
    );
}

/// A scope restarts the agent of a space below its own, and neither its own
/// nor one above it, whatever their kind.
#[tokio::test]
async fn a_scope_restarts_only_the_agents_below_its_space() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let root = (manager.create_workspace(&repo.id, "root".into(), None, None, None))
        .await
        .unwrap();
    let planning = chat(&manager, "planning", "chat", Some(&repo), Some(&root.id)).await;
    let worker = workspace_below(&manager, &repo, "worker", &planning.id, None).await;
    for (space, allowed) in [(&root.id, true), (&planning.id, false), (&worker.id, false)] {
        let token = shoal_protocol::scope_tokens::ScopeToken::from(space.as_str());
        (manager.agents.executions())
            .issue_scope(token.clone(), caller(space))
            .await;
        let mut restart = crate::protocol::AgentMethod::RestartAgent {
            space: SpaceSelector::id(&planning.id),
            agent: None,
            restart: Default::default(),
        };
        let authorized = scope::authorize(&manager, Some(&token), &mut restart).await;
        assert_eq!(authorized.is_ok(), allowed, "{space}");
    }
}

/// `--all` selects a space its caller reads where its scope also reaches
/// it, through `control_any_space`, and leaves out one it only reads.
#[tokio::test]
async fn selecting_every_reached_space_takes_a_read_space_only_where_the_scope_reaches_it() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let audit = (manager.create_workspace(&repo.id, "audit".into(), None, None, None))
        .await
        .unwrap();
    let reader = chat(&manager, "reader", "chat", Some(&repo), None).await;
    let given = control_any_space(Acting::Direct);
    let reaching = given_chat(&manager, "reaching", "chat", Some(&repo), None, given).await;
    let read = [SpaceSelector::id(&audit.id)];
    for space in [&reader.id, &reaching.id] {
        (manager.spaces.read(&*manager, space, &read))
            .await
            .unwrap();
    }
    let selected = async |space: &SpaceId| {
        let reached = (manager.spaces.reached_here(&*manager, &caller(space))).await;
        let mut names: Vec<String> = (reached.unwrap().into_iter())
            .map(|located| match located {
                shoal_protocol::model::Located::Here(space) => space.name.to_string(),
                shoal_protocol::model::Located::Elsewhere { space, .. } => {
                    space.space.name.to_string()
                }
            })
            .collect();
        names.sort();
        names
    };
    assert_eq!(selected(&reader.id).await, Vec::<String>::new());
    assert_eq!(selected(&reaching.id).await, ["audit", "reader"]);
}

/// The permissions that give `control_any_space` the value `value`.
fn control_any_space(value: Acting) -> PermissionsConfig {
    PermissionsConfig {
        control_any_space: Some(value),
        ..PermissionsConfig::default()
    }
}

/// Permissions that ask to read, and to control, any space outside the
/// subtree.
fn proposing_both() -> PermissionsConfig {
    PermissionsConfig {
        read_any_space: Some(Acting::Propose),
        ..control_any_space(Acting::Propose)
    }
}

/// A scope reaches beyond its subtree as its `control_any_space` permission
/// says, whether its chat has a repository or not.
#[tokio::test]
async fn control_any_space_decides_whether_a_scope_reaches_beyond_its_subtree() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let top = (manager.create_workspace(&repo.id, "top".into(), None, None, None))
        .await
        .unwrap();
    let lead = chat(&manager, "lead", "chat", Some(&repo), None).await;
    let child = workspace_below(&manager, &repo, "child", &lead.id, None).await;
    let given = control_any_space(Acting::Direct);
    let reaching = given_chat(&manager, "reaching", "chat", Some(&repo), None, given).await;
    let given = control_any_space(Acting::Deny);
    let master = given_chat(&manager, "master", "orchestrate", None, None, given).await;
    let reaches = async |space: &SpaceId, target: &SpaceId| {
        (manager
            .coordination
            .reaches(&*manager, &caller(space), target, Question::Control))
        .await
        .unwrap()
    };
    assert!(reaches(&lead.id, &child.id).await);
    assert!(!reaches(&lead.id, &top.id).await);
    assert!(reaches(&reaching.id, &top.id).await);
    // A chat without a repository reaches no further than its permission.
    assert!(!reaches(&master.id, &top.id).await);
}

/// Under `control_any_space = "propose"`, a command asks to reach a space
/// outside its subtree. Approval grants it a scope token that reaches that
/// space, bound by ID, and no other; the next command asks again.
#[tokio::test]
async fn proposing_control_any_space_grants_a_command_reach_to_the_approved_space() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let create = |name: &str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let top = create("top").await.unwrap();
    let other = create("other").await.unwrap();
    let given = control_any_space(Acting::Propose);
    let lead = given_chat(&manager, "lead", "chat", Some(&repo), None, given).await;
    let lead = caller(&lead.id);
    let number = manager.spaces.space_by_id(&top.id).await.unwrap().number;
    let target = [(top.id.clone(), number)];
    let grant = async || {
        (manager.coordination)
            .grant_reach(&*manager, &lead, "shoal stop", &controlling(&target))
            .await
    };
    let request = undecided(grant().await);
    assert_eq!(
        request.target,
        Target::Action(PermissionKey::ControlAnySpace)
    );
    let Specification::Action(bound) = &request.specification else {
        panic!("expected an action: {:?}", request.specification);
    };
    assert_eq!(bound.space.as_ref(), Some(&top.id));
    (manager.coordination.decide_approval(
        &*manager,
        request.number,
        true,
        None,
        Default::default(),
        None,
    ))
    .await
    .unwrap();
    let token = grant()
        .await
        .unwrap()
        .expect("a scope token for the command");
    let granted = scope::caller_of(&manager, &token).await.unwrap();
    let reaches = async |id: &SpaceId| {
        (manager
            .coordination
            .reaches(&*manager, &granted, id, Question::Control))
        .await
        .unwrap()
    };
    assert!(reaches(&top.id).await);
    assert!(!reaches(&other.id).await);
    // The approval let one command through; the next asks again.
    undecided(grant().await);
}

/// A command that names several spaces outside its subtree waits for an
/// approval of each before it uses any up, so it never asks for an approved
/// one again.
#[tokio::test]
async fn a_command_reaching_several_spaces_uses_no_approval_until_all_are_approved() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let mut targets = Vec::new();
    for name in ["four", "five"] {
        let created = manager.create_workspace(&repo.id, name.into(), None, None, None);
        let id = created.await.unwrap().id;
        let number = manager.spaces.space_by_id(&id).await.unwrap().number;
        targets.push((id, number));
    }
    let given = control_any_space(Acting::Propose);
    let lead = given_chat(&manager, "lead", "chat", Some(&repo), None, given).await;
    let lead = caller(&lead.id);
    let grant = async || {
        (manager.coordination)
            .grant_reach(&*manager, &lead, "shoal stop", &controlling(&targets))
            .await
    };
    let decide = async |request: &crate::daemon::approvals::ApprovalRequest| {
        (manager.coordination.decide_approval(
            &*manager,
            request.number,
            true,
            None,
            Default::default(),
            None,
        ))
        .await
        .unwrap();
    };
    let first = undecided(grant().await);
    decide(&first).await;
    // The other still waits, and the approved one stays for the retry.
    let second = undecided(grant().await);
    assert_ne!(second.key, first.key);
    let again = undecided(grant().await);
    assert_eq!(again.key, second.key);
    decide(&second).await;
    let token = grant()
        .await
        .unwrap()
        .expect("a scope token for the command");
    let granted = scope::caller_of(&manager, &token).await.unwrap();
    for (id, _) in &targets {
        assert!(
            (manager
                .coordination
                .reaches(&*manager, &granted, id, Question::Control))
            .await
            .unwrap()
        );
    }
}

/// A command that asks to read one space and to control another waits for
/// both approvals before it uses either up, and its grant reads the one
/// and controls the other.
#[tokio::test]
async fn a_command_reading_one_space_and_controlling_another_waits_for_both() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let mut asking = Vec::new();
    for (name, question) in [("read", Question::Read), ("stopped", Question::Control)] {
        let created = manager.create_workspace(&repo.id, name.into(), None, None, None);
        let space = created.await.unwrap().id;
        let number = manager.spaces.space_by_id(&space).await.unwrap().number;
        let reached = space.into();
        asking.push((
            Asking { question, reached },
            format!("space {}", shoal_selectors::Selector::from(number)),
        ));
    }
    let given = proposing_both();
    let lead = given_chat(&manager, "lead", "chat", Some(&repo), None, given).await;
    let lead = caller(&lead.id);
    let grant = async || {
        (manager.coordination)
            .grant_reach(&*manager, &lead, "shoal start --read", &asking)
            .await
    };
    let decide = async |request: &crate::daemon::approvals::ApprovalRequest| {
        (manager.coordination.decide_approval(
            &*manager,
            request.number,
            true,
            None,
            Default::default(),
            None,
        ))
        .await
        .unwrap();
    };
    let first = undecided(grant().await);
    decide(&first).await;
    let second = undecided(grant().await);
    assert_ne!(second.target, first.target);
    decide(&second).await;
    let token = grant()
        .await
        .unwrap()
        .expect("a scope token for the command");
    let granted = scope::caller_of(&manager, &token).await.unwrap();
    let answers = async |space: &SpaceId, question| {
        (manager.coordination)
            .reaches(&*manager, &granted, space, question)
            .await
            .unwrap()
    };
    let space = |at: usize| asking[at].0.space().unwrap();
    let (read, stopped) = (space(0), space(1));
    assert!(answers(read, Question::Read).await);
    assert!(!answers(read, Question::Control).await);
    assert!(answers(stopped, Question::Control).await);
}

/// Under `control_any_space = "propose"`, a request that names a space
/// outside the subtree is refused as one the command may ask to reach,
/// naming it by ID. A lookup finds a space the caller reads, asks to reach
/// one it may only ask to control, and finds none it may neither read nor
/// ask for.
#[tokio::test]
async fn proposing_control_any_space_refuses_an_outside_space_as_one_to_reach() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let top = (manager.create_workspace(&repo.id, "top".into(), None, None, None))
        .await
        .unwrap();
    let top = manager.spaces.space_by_id(&top.id).await.unwrap();
    let given = control_any_space(Acting::Propose);
    let proposing = given_chat(&manager, "lead", "chat", Some(&repo), None, given).await;
    let unread = PermissionsConfig {
        read_any_space: Some(Acting::Deny),
        ..control_any_space(Acting::Propose)
    };
    let unread = given_chat(&manager, "unread", "chat", Some(&repo), None, unread).await;
    let denied = PermissionsConfig {
        read_any_space: Some(Acting::Deny),
        ..control_any_space(Acting::Deny)
    };
    let denied = given_chat(&manager, "solo", "chat", Some(&repo), None, denied).await;
    let executions = manager.agents.executions();
    executions
        .issue_scope("scope".into(), caller(&proposing.id))
        .await;
    let mut list = AlertMethod::ListAlerts {
        recorded_on: None,
        to: AlertsFor::Space {
            space: SpaceSelector::id(&top.id),
        },
        unread_only: true,
        limit: 50,
    };
    let refused = scope::authorize(&manager, Some(&"scope".into()), &mut list).await;
    assert_eq!(outside(refused.map(drop)), Some(vec![top.id.clone()]));
    let number = SpaceSelector::Number(top.number);
    let locate = async |space: &SpaceId| {
        (manager
            .spaces
            .locate_space(&*manager, &caller(space), &number))
        .await
        .map(drop)
    };
    locate(&proposing.id).await.unwrap();
    assert_eq!(
        outside(locate(&unread.id).await),
        Some(vec![top.id.clone()])
    );
    let missing = locate(&denied.id).await.unwrap_err();
    assert!(
        missing.downcast_ref::<OutsideReach>().is_none(),
        "{missing:#}"
    );
}

/// The space `result`'s refusal names as one to ask to reach.
fn outside(result: anyhow::Result<()>) -> Option<Vec<SpaceId>> {
    let error = result.err()?;
    let refused = error.downcast_ref::<OutsideReach>()?;
    Some(
        refused
            .asking
            .iter()
            .filter_map(|asking| asking.space().cloned())
            .collect(),
    )
}

/// A space named twice, by its number and by its ID, takes one approval,
/// which lets the command through once approved.
#[tokio::test]
async fn a_space_named_twice_takes_one_approval() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let top = (manager.create_workspace(&repo.id, "top".into(), None, None, None))
        .await
        .unwrap();
    let number = manager.spaces.space_by_id(&top.id).await.unwrap().number;
    let given = control_any_space(Acting::Propose);
    let lead = given_chat(&manager, "lead", "chat", Some(&repo), None, given).await;
    let lead = caller(&lead.id);
    let twice = [(top.id.clone(), number), (top.id.clone(), number)];
    let grant = async || {
        (manager.coordination)
            .grant_reach(&*manager, &lead, "shoal stop", &controlling(&twice))
            .await
    };
    let request = undecided(grant().await);
    (manager.coordination.decide_approval(
        &*manager,
        request.number,
        true,
        None,
        Default::default(),
        None,
    ))
    .await
    .unwrap();
    assert!(grant().await.unwrap().is_some());
}

/// A command an approval let reach space 0 reaches every space, on every
/// machine, since every space is below space 0.
#[tokio::test]
async fn a_grant_of_space_zero_reaches_every_space() {
    let (_temp, manager) = manager().await;
    let granted = Caller {
        granted: Some(shoal_protocol::approvals::Grant {
            key: None,
            control: vec![SpaceId::root()],
            read: Vec::new(),
            ..Default::default()
        }),
        ..caller(&SpaceId::from("lead".to_owned()))
    };
    let reach = (manager
        .coordination
        .reach(&*manager, &granted, Need::Control))
    .await
    .unwrap();
    assert!(reach.every_space(), "{reach:?}");
}

/// Under `control_any_space = "propose"`, a reader that changes the
/// workspace it reads is refused as one to ask to reach. It reads the
/// worktree through its own read access, so it lets a space read it
/// without asking.
#[tokio::test]
async fn a_reader_changing_the_workspace_it_reads_asks_to_reach_it() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let workspace = (manager.create_workspace(&repo.id, "audit".into(), None, None, None))
        .await
        .unwrap();
    let new = crate::daemon::chats::NewSpaceRecord {
        pooled: None,
        disposable: false,
        priority: None,
        name: "reader".into(),
        agent: "claude".into(),
        mode: "chat".into(),
        narrowing: proposing_both(),
        origin: None,
        parent: shoal_ids::space_ids::SpaceId::root(),
    };
    let within = SpaceSelector::id(&workspace.id);
    let chat = (manager.spaces.record_space_without_worktree(
        &*manager,
        Some(repo.id.clone().into()),
        new,
    ))
    .await
    .unwrap();
    (manager
        .spaces
        .read(&*manager, &chat.id, std::slice::from_ref(&within)))
    .await
    .unwrap();
    let token = manager.spaces.chat_scope(&chat.id).await.unwrap();
    let mut rename = crate::protocol::SpaceMethod::SetSpace {
        space: within,
        change: shoal_protocol::protocol::SpaceChange {
            name: Some("renamed".into()),
            add_blocker: vec!["i42".into()],
            ..Default::default()
        },
    };
    let refused = scope::authorize(&manager, Some(&token), &mut rename).await;
    assert_eq!(outside(refused.map(drop)), Some(vec![workspace.id.clone()]));
    // Its read access lets it read the worktree, and let a space read it;
    // it may end that access.
    let selector =
        || shoal_protocol::model::WorktreeSelector::Id(workspace.repository.worktree.id.clone());
    let mut granting = crate::protocol::SpaceMethod::SetWorktreeAccess {
        space: SpaceSelector::id(&chat.id),
        worktree: selector(),
        access: shoal_protocol::model::Access::Read,
        hold: None,
    };
    scope::authorize(&manager, Some(&token), &mut granting)
        .await
        .unwrap();
    let mut ending = crate::protocol::SpaceMethod::ReleaseWorktree {
        space: SpaceSelector::id(&chat.id),
        worktree: selector(),
    };
    scope::authorize(&manager, Some(&token), &mut ending)
        .await
        .unwrap();
}

/// Under `read_any_space = "propose"`, a coordinator asks to read a
/// worktree no space it reads has access to, by the worktree's ID. Once a
/// space below it reads the worktree, it reads it too, and gives and ends
/// that space's access without asking.
#[tokio::test]
async fn a_coordinator_ends_a_child_s_reading_of_a_workspace_outside_its_scope() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let workspace = (manager.create_workspace(&repo.id, "audit".into(), None, None, None))
        .await
        .unwrap();
    let chat = |name: &str, parent: Option<SpaceId>| crate::daemon::chats::NewSpaceRecord {
        pooled: None,
        disposable: false,
        priority: None,
        name: name.into(),
        agent: "claude".into(),
        mode: "chat".into(),
        narrowing: proposing_both(),
        origin: None,
        parent: parent.unwrap_or_else(SpaceId::root),
    };
    let repository = || Some(repo.id.clone().into());
    let lead =
        manager
            .spaces
            .record_space_without_worktree(&*manager, repository(), chat("lead", None));
    let lead = lead.await.unwrap();
    let child = chat("child", Some(lead.id.clone()));
    let child = manager
        .spaces
        .record_space_without_worktree(&*manager, repository(), child);
    let child = child.await.unwrap();
    let read = [SpaceSelector::id(&workspace.id)];
    let token = manager.spaces.chat_scope(&lead.id).await.unwrap();
    let selector =
        || shoal_protocol::model::WorktreeSelector::Id(workspace.repository.worktree.id.clone());
    let granting = || crate::protocol::SpaceMethod::SetWorktreeAccess {
        space: SpaceSelector::id(&child.id),
        worktree: selector(),
        access: shoal_protocol::model::Access::Read,
        hold: None,
    };
    let refused = scope::authorize(&manager, Some(&token), &mut granting()).await;
    let asked = refused
        .unwrap_err()
        .downcast::<OutsideReach>()
        .unwrap()
        .asking;
    let worktree = workspace.repository.worktree.id.clone();
    assert_eq!(
        asked,
        [Asking {
            question: Question::Read,
            reached: worktree.into(),
        }]
    );
    (manager.spaces.read(&*manager, &child.id, &read))
        .await
        .unwrap();
    scope::authorize(&manager, Some(&token), &mut granting())
        .await
        .unwrap();
    let mut ending = crate::protocol::SpaceMethod::ReleaseWorktree {
        space: SpaceSelector::id(&child.id),
        worktree: selector(),
    };
    scope::authorize(&manager, Some(&token), &mut ending)
        .await
        .unwrap();
}

/// The request `result` waits for.
fn undecided<T>(result: anyhow::Result<T>) -> Box<crate::daemon::approvals::ApprovalRequest> {
    match result.map(drop).unwrap_err().downcast::<Undecided>() {
        Ok(Undecided(request)) => request,
        Err(error) => panic!("expected an approval request: {error:#}"),
    }
}

/// A start that copies one space outside the subtree into another is
/// refused naming both, so that its command asks to reach them together.
#[tokio::test]
async fn a_start_refuses_an_outside_copy_and_parent_together() {
    let (_temp, manager, outside_ids) = outside_of_proposing_lead().await;
    let mut start = crate::protocol::OperationMethod::StartChild {
        parent: SpaceSelector::id(&outside_ids[1]),
        name: None,
        copy: Some(crate::protocol::CopySource {
            workspace: SpaceSelector::id(&outside_ids[0]),
            checkpoint: None,
        }),
        base: None,
        options: Default::default(),
        issue: None,
        claim: Default::default(),
        agent: None,
        env: None,
    };
    let refused = scope::authorize(&manager, Some(&"scope".into()), &mut start).await;
    assert_eq!(outside(refused.map(drop)), Some(outside_ids));
}

/// A config change that denies `control_any_space` revokes the reach an
/// approval gave a command that still runs, and the operations it started, as
/// it revokes an approved action.
#[tokio::test]
async fn denying_control_any_space_revokes_a_granted_reach() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let top = (manager.create_workspace(&repo.id, "top".into(), None, None, None))
        .await
        .unwrap();
    // The mode proposes, since a value given to the agent outlasts any
    // config change.
    let modes = |value: &str| format!("[modes.chat.permissions]\ncontrol_any_space = '{value}'\n");
    (manager.write_local_config(&repo.id, Some(modes("propose"))))
        .await
        .unwrap();
    let lead = chat(&manager, "lead", "chat", Some(&repo), None).await;
    let lead = caller(&lead.id);
    let number = manager.spaces.space_by_id(&top.id).await.unwrap().number;
    let target = [(top.id.clone(), number)];
    let grant = async || {
        (manager.coordination)
            .grant_reach(&*manager, &lead, "shoal stop", &controlling(&target))
            .await
    };
    let request = undecided(grant().await);
    (manager.coordination.decide_approval(
        &*manager,
        request.number,
        true,
        None,
        Default::default(),
        None,
    ))
    .await
    .unwrap();
    let token = grant()
        .await
        .unwrap()
        .expect("a scope token for the command");
    // An operation the command starts keeps its grant.
    let granted = scope::caller_of(&manager, &token).await.unwrap();
    let operation = manager.operations.issue(&granted);
    let reaches = async |token| {
        let granted = scope::caller_of(&manager, token).await.unwrap();
        (manager
            .coordination
            .reaches(&*manager, &granted, &top.id, Question::Control))
        .await
        .unwrap()
    };
    assert!(reaches(&token).await && reaches(&operation).await);
    (manager.write_local_config(&repo.id, Some(modes("deny"))))
        .await
        .unwrap();
    assert!(!reaches(&token).await);
    assert!(!reaches(&operation).await);
}

/// A start in one space outside the subtree, below another, is refused
/// naming both before its `--in` workspace is confined alone, so that its
/// command asks to reach them together.
#[tokio::test]
async fn a_settled_start_refuses_its_outside_workspace_and_parent_together() {
    let (_temp, manager, outside_ids) = outside_of_proposing_lead().await;
    let launch = shoal_protocol::launches::Launch {
        in_workspace: Some(shoal_protocol::launches::SpaceChoice::Space(
            SpaceSelector::id(&outside_ids[0]),
        )),
        parent: Some(SpaceSelector::id(&outside_ids[1])),
        ..Default::default()
    };
    let mut settle = crate::protocol::LaunchMethod::Settle {
        launch: Box::new(launch),
        dialogue: Default::default(),
    };
    let refused = scope::authorize(&manager, Some(&"scope".into()), &mut settle).await;
    assert_eq!(outside(refused.map(drop)), Some(outside_ids));
}

/// The refusal of adding the files of the first of two outside spaces to
/// the second, by a lead whose permissions `given` sets.
async fn add_files_from_outside(given: PermissionsConfig) -> (Vec<SpaceId>, Option<Vec<SpaceId>>) {
    let (_temp, manager, outside) = outside_of_lead(given).await;
    let mut add = crate::protocol::FileMethod::AddFilesFrom {
        space: SpaceSelector::id(&outside[0]),
        to: SpaceSelector::id(&outside[1]),
        names: Vec::new(),
        ids: Vec::new(),
    };
    let refused = scope::authorize(&manager, Some(&"scope".into()), &mut add).await;
    (outside, outside_set(refused.map(drop)))
}

/// Adding one outside space's files to another, by a lead that proposes
/// both reading and controlling them, is refused naming both.
#[tokio::test]
async fn adding_files_refuses_an_outside_source_and_destination_together() {
    let (outside, refused) = add_files_from_outside(proposing_both()).await;
    assert_eq!(refused, Some(sorted(outside)));
}

/// A lead that reads every space reads the source of the files it adds, so
/// only the destination it does not control is refused.
#[tokio::test]
async fn adding_files_from_a_read_space_refuses_only_the_destination() {
    let (outside, refused) = add_files_from_outside(control_any_space(Acting::Propose)).await;
    assert_eq!(refused, Some(vec![outside[1].clone()]));
}

/// Absorbing one outside space into another is refused naming both.
#[tokio::test]
async fn absorbing_refuses_an_outside_space_and_target_together() {
    let (_temp, manager, outside) = outside_of_proposing_lead().await;
    let mut absorb =
        crate::protocol::RemovalMethod::AbsorbSpace(Box::new(shoal_protocol::absorb::Absorb {
            space: SpaceSelector::id(&outside[0]),
            into: Some(SpaceSelector::id(&outside[1])),
            method: None,
            message: None,
            discard_uncommitted: false,
            force: false,
        }));
    let refused = scope::authorize(&manager, Some(&"scope".into()), &mut absorb).await;
    assert_eq!(outside_set(refused.map(drop)), Some(sorted(outside)));
}

/// A merge between two worktrees outside the lead's scope asks to read the
/// source and to control the one that takes the work.
#[tokio::test]
async fn merging_worktrees_asks_to_read_the_source_and_control_the_target_together() {
    let (_temp, manager, outside) = outside_of_lead(proposing_both()).await;
    let mut worktrees = Vec::new();
    for id in &outside[..2] {
        let workspace = manager.spaces.workspace_by_id(id).await.unwrap();
        worktrees.push(workspace.repository.worktree.id.clone());
    }
    let selector = |index: usize| {
        let id: shoal_ids::worktree_ids::WorktreeId = worktrees[index].clone();
        shoal_protocol::model::WorktreeSelector::Id(id)
    };
    let mut merge = crate::protocol::MergingMethod::MergeWorktrees(Box::new(
        shoal_protocol::model::WorktreeMerge {
            worktree: selector(0),
            into: selector(1),
            method: None,
            message: None,
        },
    ));

    let refused = scope::authorize(&manager, Some(&"scope".into()), &mut merge).await;

    let asked = refused.map(drop).unwrap_err().downcast::<OutsideReach>();
    let asking = |question, index: usize| Asking {
        question,
        reached: worktrees[index].clone().into(),
    };
    assert_eq!(
        asked.unwrap().asking,
        [asking(Question::Read, 0), asking(Question::Control, 1)]
    );
}

/// A reparent of an outside space into an outside parent asks to reach
/// both at once.
#[tokio::test]
async fn reparenting_refuses_an_outside_space_and_parent_together() {
    let (_temp, manager, outside) = outside_of_proposing_lead().await;
    let mut reparent = crate::protocol::SpaceMethod::ReparentSpace {
        space: SpaceSelector::id(&outside[0]),
        parent: SpaceSelector::id(&outside[1]),
    };
    let refused = scope::authorize(&manager, Some(&"scope".into()), &mut reparent).await;
    assert_eq!(outside_set(refused.map(drop)), Some(sorted(outside)));
}

/// The chats `names` below the lead of [`outside_of_proposing_lead`], whose
/// scope reaches them.
async fn below_lead(
    manager: &std::sync::Arc<Manager>,
    names: [&str; 2],
) -> (SpaceId, [SpaceId; 2]) {
    let lead = scope::caller_of(manager, &"scope".into())
        .await
        .unwrap()
        .space_id;
    let space = manager
        .spaces
        .space(&SpaceSelector::id(&lead))
        .await
        .unwrap();
    let repository = space
        .repository_id()
        .cloned()
        .expect("the lead has a repository");
    let repo = manager.repositories.repository(&repository).await.unwrap();
    let mut below = Vec::new();
    for name in names {
        let given = control_any_space(Acting::Propose);
        let chat = given_chat(manager, name, "chat", Some(&repo), Some(&lead), given).await;
        below.push(chat.id);
    }
    (lead, <[SpaceId; 2]>::try_from(below).unwrap())
}

/// A scope moves a space below it into another space below it, naming
/// both by ID, and never moves its own space.
#[tokio::test]
async fn a_scope_reparents_the_spaces_below_it_but_never_its_own() {
    let (_temp, manager, _) = outside_of_proposing_lead().await;
    let (lead, [first, second]) = below_lead(&manager, ["first child", "second child"]).await;
    let reparent =
        |space: &SpaceId, parent: &SpaceId| crate::protocol::SpaceMethod::ReparentSpace {
            space: SpaceSelector::id(space),
            parent: SpaceSelector::id(parent),
        };
    let mut within = reparent(&first, &second);
    scope::authorize(&manager, Some(&"scope".into()), &mut within)
        .await
        .unwrap();
    let crate::protocol::SpaceMethod::ReparentSpace { space, parent } = &within else {
        unreachable!("the request stays a reparent");
    };
    assert_eq!(
        (space.given_id(), parent.given_id()),
        (Some(&first), Some(&second))
    );

    let mut own = reparent(&lead, &second);
    let refused = scope::authorize(&manager, Some(&"scope".into()), &mut own)
        .await
        .expect_err("a scope never moves its own space");
    let refusal = refused.to_string();
    assert!(refusal.contains("below their own"), "{refusal}");
}

/// Making a space top-level puts it below space 0, which a scope below it
/// asks to reach.
#[tokio::test]
async fn reparenting_to_the_top_level_asks_to_reach_space_0() {
    let (_temp, manager, _) = outside_of_proposing_lead().await;
    let (_, [child, _]) = below_lead(&manager, ["first child", "second child"]).await;
    let mut reparent = crate::protocol::SpaceMethod::ReparentSpace {
        space: SpaceSelector::id(&child),
        parent: SpaceSelector::Number(shoal_ids::space_ids::SpaceNumber::new(0)),
    };
    let refused = scope::authorize(&manager, Some(&"scope".into()), &mut reparent).await;
    assert_eq!(outside(refused.map(drop)), Some(vec![SpaceId::root()]));
}

/// Moving several outside spaces is refused naming each.
#[tokio::test]
async fn a_move_refuses_its_outside_spaces_together() {
    let (_temp, manager, outside) = outside_of_proposing_lead().await;
    let order = shoal_protocol::transfer::MoveOrder {
        spaces: outside.clone(),
        destination: shoal_protocol::transfer::MoveDestination::Held,
        recursive: false,
        keep: false,
        checkpoint: None,
        consent: None,
        check_only: true,
    };
    let lead = scope::caller_of(&manager, &"scope".into()).await.unwrap();
    let refused = manager
        .spaces
        .authorize_move(&*manager, &lead, &order)
        .await;
    assert_eq!(outside_set(refused), Some(sorted(outside)));
}

/// Two workspaces outside the subtree of a chat whose `control_any_space`
/// proposes, whose scope token is `scope`.
async fn outside_of_proposing_lead() -> (tempfile::TempDir, std::sync::Arc<Manager>, Vec<SpaceId>) {
    outside_of_lead(control_any_space(Acting::Propose)).await
}

/// Two workspaces outside the subtree of a chat whose permissions `given`
/// sets, whose scope token is `scope`.
async fn outside_of_lead(
    given: PermissionsConfig,
) -> (tempfile::TempDir, std::sync::Arc<Manager>, Vec<SpaceId>) {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let mut outside = Vec::new();
    for name in ["first", "second"] {
        let created = manager.create_workspace(&repo.id, name.into(), None, None, None);
        outside.push(created.await.unwrap().id);
    }
    let lead = given_chat(&manager, "lead", "chat", Some(&repo), None, given).await;
    (manager.agents.executions())
        .issue_scope("scope".into(), caller(&lead.id))
        .await;
    (temp, manager, outside)
}

/// The spaces `result` refuses as ones to ask to reach, sorted.
fn outside_set(result: anyhow::Result<()>) -> Option<Vec<SpaceId>> {
    outside(result).map(sorted)
}

fn sorted(mut ids: Vec<SpaceId>) -> Vec<SpaceId> {
    ids.sort();
    ids
}

/// A command asks to reach each outside space by its ID: an action of
/// `control_any_space` as a whole is refused, and a grant of that key reaches
/// nothing, so each space still asks for its own approval.
#[tokio::test]
async fn control_any_space_is_granted_by_space_never_by_key() {
    let (_temp, manager, outside) = outside_of_proposing_lead().await;
    let lead = scope::caller_of(&manager, &"scope".into()).await.unwrap();
    let whole = shoal_daemon_base::permitted_actions::Action::new(
        PermissionKey::ControlAnySpace,
        "shoal stop",
    );
    let refused = manager.coordination.grant_action(&*manager, &lead, whole);
    assert!(refused.await.is_err());
    let keyed = Caller {
        granted: Some(shoal_protocol::approvals::Grant {
            key: Some(PermissionKey::ControlAnySpace),
            control: Vec::new(),
            read: Vec::new(),
            ..Default::default()
        }),
        ..lead
    };
    let number = manager
        .spaces
        .space_by_id(&outside[0])
        .await
        .unwrap()
        .number;
    let target = controlling(&[(outside[0].clone(), number)]);
    let grant = (manager.coordination).grant_reach(&*manager, &keyed, "shoal stop", &target);
    undecided(grant.await);
}

/// A scope that reaches every space by its `control_any_space` permission still
/// sees its own space first, which commands without a target act on.
#[tokio::test]
async fn a_scope_reaching_every_space_sees_its_own_first() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    for name in ["a-first", "b-second"] {
        let created = manager.create_workspace(&repo.id, name.into(), None, None, None);
        created.await.unwrap();
    }
    let given = control_any_space(Acting::Direct);
    let reaching = given_chat(&manager, "z-reaching", "chat", Some(&repo), None, given).await;
    let visible = (manager.coordination)
        .visible_spaces(
            &*manager,
            &caller(&reaching.id),
            Need::ReadControlled(Reading::Only),
        )
        .await
        .unwrap();
    assert!(visible.len() > 1);
    assert_eq!(visible[0].id, reaching.id);
}

/// A record looked up in an outside space, such as an approval request by
/// its number, is refused as one the command may ask to reach.
#[tokio::test]
async fn looking_up_an_outside_space_s_record_asks_to_reach_it() {
    let (_temp, manager, outside) = outside_of_proposing_lead().await;
    let lead = scope::caller_of(&manager, &"scope".into()).await.unwrap();
    let inspected = scope::inspect_owner(&manager, &lead, &outside[0], "approval requests");
    assert_eq!(outside_set(inspected.await), Some(vec![outside[0].clone()]));
}

/// Edits named in several outside spaces are refused naming each.
#[tokio::test]
async fn naming_outside_edits_refuses_their_spaces_together() {
    let (_temp, manager, outside) = outside_of_proposing_lead().await;
    let lead = scope::caller_of(&manager, &"scope".into()).await.unwrap();
    let mut numbers = Vec::new();
    for id in &outside {
        let number = manager.spaces.space_by_id(id).await.unwrap().number;
        numbers.push(format!("{}.1", number.get()).parse().unwrap());
    }
    let named = manager
        .coordination
        .named_edits(&*manager, &lead, None, &numbers);
    assert_eq!(outside_set(named.await.map(drop)), Some(sorted(outside)));
}

/// Each of `spaces`, with its number, as one to ask to control.
fn controlling(spaces: &[(SpaceId, SpaceNumber)]) -> Vec<(Asking, String)> {
    let asking = |(space, number): &(SpaceId, SpaceNumber)| {
        let question = Question::Control;
        (
            Asking {
                question,
                reached: space.clone().into(),
            },
            format!("space {}", shoal_selectors::Selector::from(*number)),
        )
    };
    spaces.iter().map(asking).collect()
}

/// What `space`'s caller lists of this machine's spaces, by ID, with those
/// it controls.
async fn listed_by(manager: &Manager, space: &SpaceId) -> (Vec<SpaceId>, Vec<SpaceId>) {
    let hidden = Some(shoal_protocol::model::HiddenSpaces::Left);
    let listed = (manager.spaces)
        .spaces_everywhere(manager, &caller(space), hidden, Question::Read, None)
        .await
        .unwrap();
    let ids: Vec<SpaceId> = listed.here.iter().map(|space| space.id.clone()).collect();
    let controlled = (ids.iter())
        .filter(|id| listed.controls(id))
        .cloned()
        .collect();
    (ids, controlled)
}

/// A scope lists every space it reads, its own subtree first, and marks the
/// spaces it controls; under `read_any_space = "deny"` it lists its subtree.
#[tokio::test]
async fn a_list_shows_every_space_read_and_marks_those_controlled() {
    let (temp, manager) = manager().await;
    let checkout = repository(temp.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    let top = (manager.create_workspace(&repo.id, "top".into(), None, None, None))
        .await
        .unwrap();
    let lead = chat(&manager, "lead", "chat", Some(&repo), None).await;
    let child = workspace_below(&manager, &repo, "child", &lead.id, None).await;
    let given = PermissionsConfig {
        read_any_space: Some(Acting::Deny),
        ..PermissionsConfig::default()
    };
    let narrow = given_chat(&manager, "narrow", "chat", Some(&repo), None, given).await;

    let (listed, controlled) = listed_by(&manager, &lead.id).await;
    assert_eq!(listed[..2], [lead.id.clone(), child.id.clone()]);
    assert!(listed.contains(&top.id), "{listed:?}");
    assert_eq!(controlled, [lead.id.clone(), child.id.clone()]);

    let (listed, controlled) = listed_by(&manager, &narrow.id).await;
    assert_eq!(listed, std::slice::from_ref(&narrow.id));
    assert_eq!(controlled, std::slice::from_ref(&narrow.id));
}

#[tokio::test]
async fn output_cleanup_proposes_control_only_for_named_spaces() {
    use shoal_protocol::cleanup::{Pick, Selection};
    let (_temp, manager, targets) = outside_of_proposing_lead().await;
    let authorize = async |outputs| {
        let mut method = crate::protocol::RemovalMethod::Cleanup {
            dry_run: true,
            selection: Selection {
                outputs,
                ..Default::default()
            },
        };
        scope::authorize(&manager, Some(&"scope".into()), &mut method)
            .await
            .map(drop)
    };
    authorize(Pick::All).await.unwrap();
    let named = Pick::Only(targets.iter().map(ToString::to_string).collect());
    assert_eq!(outside_set(authorize(named).await), Some(sorted(targets)));
}
