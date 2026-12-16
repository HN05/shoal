use std::collections::BTreeSet;

use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    references::WrittenIn,
    space_names::SpaceSelector,
    threads::{NewPost, ThreadKind, ThreadNumber, ThreadOpening},
};
use shoal_store::watches::Changes;

use super::*;
use crate::daemon::test_support::{caller_in, manager, repository, track_agent};

/// A workspace whose agent runs, a workspace below it and one beside it,
/// with a thread the one below opened towards it.
struct Machine {
    _root: tempfile::TempDir,
    manager: std::sync::Arc<Manager>,
    parent: SpaceId,
    child: SpaceId,
    beside: SpaceId,
    thread: ThreadNumber,
    repository: RepositoryId,
}

async fn machine() -> Machine {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = (manager.repositories)
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create = async |name: &str| {
        (manager.create_workspace(&repo.id, name.into(), None, None, None))
            .await
            .unwrap()
    };
    let (parent, beside) = (create("parent").await, create("beside").await);
    let child = (manager.spaces)
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    track_agent(&manager, &parent).await;
    let thread = (manager.coordination)
        .open_thread(
            &*manager,
            &caller_in(&SpaceSelector::id(&child.id)),
            ThreadOpening::named("Which database?"),
            Some(ThreadKind::Question),
            Some(&SpaceSelector::id(&parent.id)),
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
    Machine {
        _root: root,
        manager,
        parent: parent.id,
        child: child.id,
        beside: beside.id,
        thread: ThreadNumber::Full(thread.number),
        repository: repo.id,
    }
}

async fn post(machine: &Machine, text: &str) {
    let post = NewPost {
        text: text.into(),
        ..NewPost::default()
    };
    let child = caller_in(&SpaceSelector::id(&machine.child));
    (machine.manager.coordination)
        .post_to_thread(
            &*machine.manager,
            &child,
            machine.thread,
            post,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &WrittenIn::HERE,
        )
        .await
        .unwrap();
}

fn described(facts: &[SpaceFacts]) -> Vec<String> {
    facts.iter().map(|facts| format!("{facts:?}")).collect()
}

#[tokio::test]
async fn a_space_read_alone_has_the_facts_a_read_of_every_space_gives_it() {
    let machine = machine().await;
    post(&machine, "Postgres or SQLite?").await;
    let every = machine.manager.space_facts(None).await.unwrap();
    let ids: BTreeSet<SpaceId> = every.iter().map(|facts| facts.space.id.clone()).collect();
    assert!(
        ids.contains(&machine.child) && ids.contains(&machine.beside),
        "{ids:?}"
    );
    for facts in &every {
        let alone = BTreeSet::from([facts.space.id.clone()]);
        let read = machine.manager.space_facts(Some(&alone)).await.unwrap();
        assert_eq!(described(&read), described(std::slice::from_ref(facts)));
    }
    let child = every
        .iter()
        .find(|facts| facts.space.id == machine.child)
        .unwrap();
    assert_eq!(child.threads.len(), 1, "{:?}", child.threads);
    let parent = every
        .iter()
        .find(|facts| facts.space.id == machine.parent)
        .unwrap();
    assert!(parent.own_agent && parent.agent);
}

#[tokio::test]
async fn a_post_wakes_the_summaries_of_the_thread_parties_alone() {
    let machine = machine().await;
    let mut watch = machine
        .manager
        .store
        .watch_records(machine.manager.summary_interests());
    post(&machine, "Postgres or SQLite?").await;
    let Some(Changes::Keys(keys)) = watch.drain() else {
        panic!("the post woke no summary");
    };
    let spaces: BTreeSet<&str> = keys.iter().map(|(_, key)| key.as_str()).collect();
    assert!(spaces.contains(machine.child.as_str()), "{spaces:?}");
    assert!(spaces.contains(machine.parent.as_str()), "{spaces:?}");
    assert!(!spaces.contains(machine.beside.as_str()), "{spaces:?}");
}

/// The spaces whose summaries the changes `watch` took since its last
/// drain reach.
fn woken(watch: &mut shoal_store::watches::Watch) -> BTreeSet<SpaceId> {
    match watch.drain() {
        Some(Changes::Keys(keys)) => (keys.iter())
            .map(|(_, key)| SpaceId::from(key.as_str().to_owned()))
            .collect(),
        changes => panic!("{changes:?}"),
    }
}

#[tokio::test]
async fn a_new_workspace_wakes_no_other_summary_of_its_repository() {
    let machine = machine().await;
    let mut watch = (machine.manager.store).watch_records(machine.manager.summary_interests());
    let fresh = (machine.manager)
        .create_workspace(&machine.repository, "fresh".into(), None, None, None)
        .await
        .unwrap();
    let woken = woken(&mut watch);
    assert!(woken.contains(&fresh.id), "{woken:?}");
    assert!(!woken.contains(&machine.beside), "{woken:?}");
}

#[tokio::test]
async fn a_renamed_repository_wakes_the_summaries_of_its_workspaces() {
    let machine = machine().await;
    let mut watch = (machine.manager.store).watch_records(machine.manager.summary_interests());
    (machine.manager.repositories)
        .rename(&machine.repository, "renamed".into())
        .await
        .unwrap();
    let woken = woken(&mut watch);
    for id in [&machine.parent, &machine.beside] {
        assert!(woken.contains(id), "{woken:?}");
    }
}

fn agent_of(space: &str, agent: Option<&str>, stopped: bool) -> RunningAgent {
    let protection = serde_json::json!({"cause": {"kind": "pressure", "load": "memory"}});
    serde_json::from_value(serde_json::json!({
        "execution": format!("{space}-execution"), "space_id": space, "agent": agent,
        "restorable": true, "stopped": stopped.then_some(protection),
    }))
    .unwrap()
}

#[test]
fn a_space_reports_the_agent_it_runs_unless_shoal_stopped_it_or_its_name_is_unknown() {
    let running = running_agents(vec![
        agent_of("working", Some("codex"), false),
        agent_of("protected", Some("claude"), true),
        agent_of("disconnected", None, false),
    ]);
    let codex = Agent::from("codex");
    assert_eq!(
        running,
        [(SpaceId::from("working".to_owned()), codex)].into()
    );
}
