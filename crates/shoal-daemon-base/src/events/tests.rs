use super::*;
use crate::forge::items::change::ItemChange;
use crate::store::Store;
use anyhow::{Context, Result};
use shoal_protocol::test_support;
use shoal_store::test_support::seeds;

/// A store in a temporary state directory.
async fn store() -> (tempfile::TempDir, Store) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.db");
    (
        temp,
        shoal_store::test_support::unsynced_store_with(path, crate::migrations::TESTED)
            .await
            .unwrap(),
    )
}

#[tokio::test]
async fn an_agent_ends_once_whether_a_stop_or_its_exit_reports_it() {
    let (_temp, store) = store().await;
    let agent = |execution: &str, exit_code| AgentEvent {
        source: None,
        name: "claude".into(),
        execution_id: Some(execution.into()),
        mode: None,
        exit_code,
        oom_kills: 0,
        cause: None,
    };
    let recorded = [
        (EventKind::AgentStarted, agent("e1", None)),
        (EventKind::AgentStopped, agent("e1", None)),
        // The wrapper of the stopped agent then ends.
        (EventKind::AgentStopped, agent("e1", None)),
        (EventKind::AgentExited, agent("e1", Some(0))),
        (EventKind::AgentStarted, agent("e1", None)),
        (EventKind::AgentExited, agent("e1", Some(3))),
        (EventKind::AgentStarted, agent("e2", None)),
    ];
    let events = store
        .write(move |db| {
            seeds::ready_workspace(db, "r", "w", "worker")?;
            for (kind, agent) in recorded {
                insert_agent(db, &SpaceId::from("w"), kind, agent)?;
            }
            Ok(())
        })
        .await;
    events.unwrap();
    let (items, _) = page(&store, None, None, 100).await.unwrap();
    let agents: Vec<_> = items
        .into_iter()
        .filter_map(|item| match item {
            EventItem::Event(event) => event.details.event.agent().map(|agent| {
                (
                    event.details.kind(),
                    agent.execution_id.clone().unwrap().to_string(),
                    agent.exit_code,
                )
            }),
            _ => None,
        })
        .collect();
    assert_eq!(
        agents,
        [
            (EventKind::AgentStarted, "e1".to_owned(), None),
            (EventKind::AgentStopped, "e1".to_owned(), None),
            (EventKind::AgentStarted, "e1".to_owned(), None),
            (EventKind::AgentExited, "e1".to_owned(), Some(3)),
            (EventKind::AgentStarted, "e2".to_owned(), None),
        ]
    );
}

#[tokio::test]
async fn each_stop_or_exit_of_an_agent_reads_back_with_its_space() {
    let (_temp, store) = store().await;
    let agent = AgentEvent {
        source: None,
        name: "claude".into(),
        execution_id: Some("e1".into()),
        mode: None,
        exit_code: None,
        oom_kills: 0,
        cause: None,
    };
    let recorded = [
        ("w", EventKind::AgentStarted),
        ("w", EventKind::AgentStopped),
        ("v", EventKind::AgentStarted),
        ("v", EventKind::AgentExited),
    ];
    let events = store
        .write(move |db| {
            seeds::ready_workspace(db, "r", "w", "worker")?;
            seeds::ready_workspace(db, "r", "v", "worker")?;
            for (space, kind) in recorded {
                insert_agent(db, &SpaceId::from(space), kind, agent.clone())?;
            }
            Ok(())
        })
        .await;
    events.unwrap();

    let ends = (store.read(|db| agent_ends(db, UnixTime::EPOCH)))
        .await
        .unwrap();

    let spaces: Vec<String> = ends
        .into_iter()
        .map(|(space, _)| space.to_string())
        .collect();
    assert_eq!(spaces, ["w", "v"]);
}

#[test]
fn link_events_include_item_kind_and_url() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    seeds::ready_workspace(db, "repo", "w", "worker")?;
    super::record_link(
        db,
        &SpaceId::from("w"),
        super::EventKind::Linked,
        crate::model::Relation::Assigned,
        crate::forge::items::link::ItemKind::Pr,
        "https://forge.example/team/repo/pulls/7",
    )?;
    let record = recorded(db, "linked")?;
    assert_eq!(record["link"]["kind"], "pr");
    assert_eq!(
        record["link"]["url"],
        "https://forge.example/team/repo/pulls/7"
    );
    Ok(())
}

#[test]
fn item_activity_events_include_item_and_update_details() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    seeds::ready_workspace(db, "repo", "w", "worker")?;
    let update = crate::forge::updates::Update {
        url: "https://forge.example/team/repo/pulls/7".into(),
        kind: crate::forge::updates::UpdateKind::Comment,
        message: "read the new review".into(),
        delivery: String::new(),
        check: None,
        workspace: None,
    };
    super::record_item_activity(
        db,
        &SpaceId::from("w"),
        crate::forge::items::link::LinkKind::Pr,
        &update.url,
        &update,
    )?;
    let record = recorded(db, "item_activity")?;
    assert_eq!(record["item_activity"]["kind"], "pr");
    assert_eq!(record["item_activity"]["url"], update.url);
    assert_eq!(record["item_activity"]["update"]["kind"], "comment");
    assert_eq!(record["item_activity"]["update"]["message"], update.message);
    Ok(())
}

#[test]
fn run_link_activity_and_approval_events_read_back() -> Result<()> {
    use crate::forge::items::link::LinkKind;
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    seeds::ready_workspace(db, "repo", "w", "worker")?;
    let url = "https://forge.example/team/repo/actions/runs/2765";
    super::record_link(
        db,
        &SpaceId::from("w"),
        super::EventKind::Linked,
        crate::model::Relation::Related,
        LinkKind::Ci,
        url,
    )?;
    let update = crate::forge::updates::Update {
        url: url.into(),
        kind: crate::forge::updates::UpdateKind::CiCompleted,
        message: "Run finished".into(),
        delivery: String::new(),
        check: None,
        workspace: None,
    };
    super::record_item_activity(db, &SpaceId::from("w"), LinkKind::Ci, url, &update)?;
    super::record_item(
        db,
        &SpaceId::from("w"),
        LinkKind::Ci,
        url,
        ItemChange::Approve,
    )?;
    let events = space_events(db)?;
    let kinds = events
        .iter()
        .filter_map(|event| match &event.event {
            SpaceEvent::Linked { link } | SpaceEvent::Unlinked { link } => Some(link.kind),
            SpaceEvent::ItemChanged { item } => Some(item.kind),
            SpaceEvent::ItemActivity { item_activity } => Some(item_activity.kind),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(kinds, [LinkKind::Ci, LinkKind::Ci, LinkKind::Ci]);
    Ok(())
}

#[test]
fn chat_events_reach_the_journal_under_the_chat() -> Result<()> {
    use super::{EventDetails, EventKind};
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let checkout = std::path::Path::new("/repo");
    seeds::repository(db, &test_support::repository("repo", checkout))?;
    let mut chat = test_support::chat("c", Some("repo"), "chat", checkout);
    chat.name = "planner".into();
    seeds::chat(db, &chat)?;
    seeds::ready_mark(db, &SpaceId::from("c"))?;
    super::record_link(
        db,
        &SpaceId::from("c"),
        EventKind::Linked,
        crate::model::Relation::Assigned,
        crate::forge::items::link::LinkKind::Issue,
        "https://forge.example/team/repo/issues/1",
    )?;
    seeds::done(db, &SpaceId::from("c"))?;
    db.execute("DELETE FROM space_completion WHERE space_id='c'", [])?;
    let entries = shoal_store::test_support::journal::entries(db)?;
    let events: Vec<(&str, EventDetails)> = (entries.iter())
        .filter_map(|entry| {
            let space = entry.space.as_ref()?.as_str();
            Some((space, entry.space_event()?.clone()))
        })
        .collect();
    let kinds: Vec<_> = events.iter().map(|(_, event)| event.kind()).collect();
    assert_eq!(
        kinds,
        [
            EventKind::Created,
            EventKind::ReviewReady,
            EventKind::Linked,
            EventKind::Completed,
            EventKind::Undone
        ]
    );
    for (space, event) in &events {
        assert_eq!(*space, "c");
        assert_eq!(event.space_id.as_str(), "c");
        assert_eq!(event.worktree, None);
        assert_eq!(event.name, "planner");
    }
    for (_, event) in &events {
        let record = serde_json::to_value(event)?;
        assert_eq!(
            (record.get("path"), record.get("branch")),
            (None, None),
            "{record}"
        );
    }
    Ok(())
}

#[test]
fn each_writer_s_events_decode_and_round_trip() -> Result<()> {
    use serde_json::json;
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    seeds::ready_workspace(db, "repo", "w", "worker")?;
    let id = SpaceId::from("w");
    let url = "https://forge.example/team/repo/pulls/12";
    let blocker = serde_json::from_value(json!({
        "kind": "issue", "target": url, "name": url, "reason": "waits", "step": "Build",
    }))?;
    let absorb = serde_json::from_value(json!({
        "space": {"id": "c", "name": "child"}, "links": [url],
    }))?;
    let progress = serde_json::from_value(json!({
        "status": "Reproduced", "steps": [{"name": "Build", "done": true}],
        "current": null, "updated_at": 1,
    }))?;
    let merge = serde_json::from_value(json!({
        "pr": url, "commit": "0123456789abcdef0123456789abcdef01234567",
    }))?;
    let update = crate::forge::updates::Update {
        url: url.into(),
        kind: crate::forge::updates::UpdateKind::Comment,
        message: "A comment".into(),
        delivery: String::new(),
        check: None,
        workspace: None,
    };
    let agent = AgentEvent {
        source: None,
        name: "claude".into(),
        execution_id: Some("e".into()),
        mode: None,
        exit_code: Some(1),
        oom_kills: 2,
        cause: None,
    };
    record(
        db,
        &id,
        SpaceEvent::Retained,
        EventCause::Idle,
        Some("busy"),
    )?;
    record_link(
        db,
        &id,
        EventKind::Linked,
        crate::model::Relation::Assigned,
        crate::forge::items::link::LinkKind::Pr,
        url,
    )?;
    record_item(
        db,
        &id,
        crate::forge::items::link::LinkKind::Pr,
        url,
        ItemChange::Merge,
    )?;
    let pr = crate::forge::items::link::LinkKind::Pr;
    record_item_activity(db, &id, pr, url, &update)?;
    record_blocker(db, &id, EventKind::BlockerCleared, &blocker)?;
    record_absorb(db, &id, EventKind::AbsorbedSpace, &absorb)?;
    record_progress(db, &id, &progress)?;
    record_no_merge_runs(db, &id, &merge)?;
    insert_agent(db, &id, EventKind::AgentExited, agent)?;

    let kinds: Vec<EventKind> = (space_events(db)?.iter()).map(EventDetails::kind).collect();
    assert_eq!(
        kinds,
        [
            EventKind::Created,
            EventKind::Ready,
            EventKind::Retained,
            EventKind::Linked,
            EventKind::ItemChanged,
            EventKind::ItemActivity,
            EventKind::BlockerCleared,
            EventKind::AbsorbedSpace,
            EventKind::ProgressChanged,
            EventKind::NoMergeRuns,
            EventKind::AgentExited,
        ]
    );
    Ok(())
}

/// The record of the journal's first event of `kind`, as JSON.
fn recorded(db: &rusqlite::Connection, kind: &str) -> Result<serde_json::Value> {
    let entries = shoal_store::test_support::journal::entries(db)?;
    let entry = (entries.into_iter())
        .find(|entry| entry.kind == kind)
        .with_context(|| format!("no {kind} event"))?;
    Ok(serde_json::to_value(&entry.record)?)
}

/// Every event of a space the journal keeps, oldest first.
fn space_events(db: &rusqlite::Connection) -> Result<Vec<EventDetails>> {
    let entries = shoal_store::test_support::journal::entries(db)?;
    Ok((entries.iter())
        .filter_map(|entry| entry.space_event().cloned())
        .collect())
}
