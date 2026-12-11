use super::*;
use crate::daemon::scope::Access;
use crate::daemon::{events::EventKind, test_support::manager};
use shoal_protocol::events::{AgentEvent, AgentStateEvent, EventDetails, SpaceEvent};
use shoal_protocol::model::{EventCause, RefWorktree, SpaceRef};
use shoal_protocol::state::AgentState;
use shoal_protocol::test_support;
use shoal_store::test_support::seeds;
use std::path::Path;

mod journal;

/// Record the live workspaces `plan` and `other`, and the journal of `fix`,
/// which was below `plan` until its removal: created, an agent that worked
/// and exited, then removed, recorded in `plan`'s log too.
fn journal(db: &shoal_store::Write<'_>) -> anyhow::Result<()> {
    seeds::ready_workspace(db, "repo", "plan", "plan")?;
    seeds::ready_workspace(db, "repo", "other", "other")?;
    let fix = |event| test_support::workspace_event("fix-id", "fix", Path::new("/fix"), event);
    let agent = |exit_code| {
        Box::new(AgentEvent {
            name: "claude".into(),
            execution_id: Some("e".into()),
            mode: None,
            exit_code,
            oom_kills: 0,
            source: None,
            cause: None,
        })
    };
    let working = AgentStateEvent {
        state: Some(AgentState::Working),
    };
    let plan = SpaceRef {
        id: "plan".into(),
        name: "plan".into(),
        worktree: Some(RefWorktree { branch: None }),
    };
    let removed = EventDetails {
        cause: Some(EventCause::Manual),
        ..fix(SpaceEvent::Removed { parent: Some(plan) })
    };
    let child = SpaceRef {
        id: "fix-id".into(),
        name: "fix".into(),
        worktree: Some(RefWorktree { branch: None }),
    };
    let events = [
        fix(SpaceEvent::Created {
            base_ref: None,
            base_workspace: None,
            parent: None,
        }),
        fix(SpaceEvent::AgentStarted { agent: agent(None) }),
        fix(SpaceEvent::AgentState {
            agent_state: working,
        }),
        fix(SpaceEvent::AgentExited {
            agent: agent(Some(0)),
        }),
        removed,
        test_support::workspace_event(
            "plan",
            "plan",
            Path::new("/plan"),
            SpaceEvent::ChildRemoved { child },
        ),
    ];
    for event in &events {
        seeds::space_event(db, event)?;
    }
    Ok(())
}

fn kinds(entries: &[LogEntry]) -> Vec<EventKind> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            LogEntry::Event(event) => Some(event.details.kind()),
            _ => None,
        })
        .collect()
}

fn caller(space: &str) -> Caller {
    Caller {
        space_id: space.into(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    }
}

#[tokio::test]
async fn a_removed_space_s_log_reads_by_its_id_with_the_default_filter() {
    let (_temp, manager) = manager().await;
    manager.store.write(journal).await.unwrap();
    let fix = SpaceSelector::from("fix-id");
    // A removed space's name selects nothing.
    assert!(
        (manager.space_log(&SpaceSelector::from("fix"), LogFilter::All, 50))
            .await
            .is_err()
    );
    let entries = manager
        .space_log(&fix, LogFilter::Entries, 50)
        .await
        .unwrap()
        .entries;
    assert_eq!(
        kinds(&entries),
        [
            EventKind::Created,
            EventKind::AgentStarted,
            EventKind::AgentExited,
            EventKind::Removed
        ]
    );
    let all = manager
        .space_log(&fix, LogFilter::All, 50)
        .await
        .unwrap()
        .entries;
    let found = kinds(&all);
    assert!(found.contains(&EventKind::AgentState), "{found:?}");
    let newest = manager
        .space_log(&fix, LogFilter::Entries, 2)
        .await
        .unwrap()
        .entries;
    assert_eq!(kinds(&newest), [EventKind::AgentExited, EventKind::Removed]);
    let parent = SpaceSelector::from("plan");
    let parent = manager
        .space_log(&parent, LogFilter::Entries, 50)
        .await
        .unwrap()
        .entries;
    assert_eq!(
        kinds(&parent),
        [EventKind::Created, EventKind::ChildRemoved]
    );
    assert!(
        (manager.space_log(&SpaceSelector::from("gone"), LogFilter::All, 50))
            .await
            .is_err()
    );
}

/// A scoped caller reads the logs of the spaces it reads, a removed space's
/// through the space it was below; under `read_any_space = "deny"`, only its
/// own space's and those below it.
#[tokio::test]
async fn a_scoped_caller_reads_the_logs_of_the_spaces_it_reads() {
    let (_temp, manager) = manager().await;
    manager.store.write(journal).await.unwrap();
    let given = crate::config::permissions::PermissionsConfig {
        read_any_space: Some(crate::config::permissions::Acting::Deny),
        ..Default::default()
    };
    let narrow =
        crate::daemon::test_support::given_chat(&manager, "narrow", "chat", None, None, given);
    let narrow = narrow.await.id.to_string();
    let narrowed = |caller_space: &str, space: &str| {
        let manager = manager.clone();
        let (caller, mut selector) = (caller(caller_space), Some(SpaceSelector::from(space)));
        async move {
            manager
                .narrow_to_log(&caller, &mut selector)
                .await
                .map(|()| selector)
        }
    };
    assert_eq!(
        narrowed("plan", "fix-id").await.unwrap(),
        Some(SpaceSelector::id(&SpaceId::from("fix-id")))
    );
    assert!(narrowed("plan", "plan").await.is_ok());
    assert!(narrowed("other", "fix-id").await.is_ok());
    assert!(narrowed("plan", "other").await.is_ok());
    assert!(narrowed(&narrow, &narrow).await.is_ok());
    assert!(narrowed(&narrow, "fix-id").await.is_err());
    assert!(narrowed(&narrow, "plan").await.is_err());
}

#[tokio::test]
async fn a_scoped_caller_cannot_read_shoal_s_log() {
    let (_temp, manager) = manager().await;
    let caller = Caller {
        space_id: "plan".into(),
        execution: None,
        granted: None,
        access: Access::Full,
        vouched: None,
        device: None,
    };
    assert!(manager.narrow_to_log(&caller, &mut None).await.is_err());
}
