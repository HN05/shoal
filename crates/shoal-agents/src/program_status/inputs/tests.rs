use anyhow::Result;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::time::UnixTime;
use shoal_store::agent_queue::EntryState;

use super::*;
use crate::control::stops;
use crate::model::Protection;
use crate::queue::store::seeds::{QueueEntry, queue_entry};
use crate::stand_in::Fixture;
use crate::state::{AgentState, QueueKind, TurnFailure};
use crate::turn_retry::unretried::{self, Unretried};
use crate::turn_state::{self, store::Recorded};

#[tokio::test]
async fn the_space_follows_its_reporting_execution_until_it_disconnects() -> Result<()> {
    let fixture = Fixture::new().await;
    let space = fixture.chat("chat").await;
    let agents = &fixture.agents;
    let mut changes = watch(agents, &space, &"new".into());
    agents
        .store
        .write(|tx| {
            let turn = Recorded {
                state: AgentState::Working,
                execution: Some("chat".into()),
                since: UnixTime::EPOCH,
                prompt_cache_expires_at: None,
                interrupted: false,
                failed_wake: None,
            };
            turn_state::store::put(tx, &"chat".into(), &turn);
            Ok(())
        })
        .await?;
    assert!(changes.drain().is_some());
    assert!(turn_state::current(&agents.store.state(), &space).is_some());
    agents
        .store
        .write(|tx| crate::executions::lifecycle::mark_unknown(tx, &"chat".into()))
        .await?;
    assert!(changes.drain().is_some());
    assert!(turn_state::current(&agents.store.state(), &space).is_none());
    Ok(())
}

#[tokio::test]
async fn only_the_failed_execution_follows_its_failure_and_recovery() -> Result<()> {
    let fixture = Fixture::new().await;
    let id = fixture.chat("chat").await;
    let agents = &fixture.agents;
    let mut failed = watch(agents, &id, &"chat".into());
    let mut other = watch(agents, &id, &"other".into());
    agents
        .leave_failed_turn(
            &*fixture.daemon,
            &fixture.space(&id),
            &"chat".into(),
            &"claude".into(),
            TurnFailure::Other,
            Unretried::Unfixable,
        )
        .await?;
    assert!(failed.drain().is_some());
    agents
        .store
        .write(|tx| {
            unretried::follow_state(
                tx,
                Some(&"chat".into()),
                Some(AgentState::Working),
                AgentState::Idle,
            );
            Ok(())
        })
        .await?;
    assert!(failed.drain().is_some());
    assert_eq!(other.drain(), None);
    Ok(())
}

#[tokio::test]
async fn the_restoring_space_follows_the_stopped_execution_until_wake() -> Result<()> {
    let fixture = Fixture::new().await;
    let stopped = fixture.chat("stopped").await;
    let space = fixture.chat("restoring").await;
    let agents = &fixture.agents;
    let mut changes = watch(agents, &space, &"restoring".into());
    let mut other = watch(agents, &stopped, &"stopped".into());
    agents
        .store
        .write(|tx| {
            let restore = QueueEntry {
                space: Some("restoring".into()),
                execution: Some("stopped".into()),
                automatic: true,
                ..QueueEntry::new("restore", QueueKind::Restore, EntryState::Queued)
            };
            queue_entry(tx, &restore)
        })
        .await?;
    assert!(changes.drain().is_some());
    let stop = Protection {
        cause: EndCause::IdleSleep,
        between_turns: true,
    };
    agents
        .record_agent_stop(&"stopped".into(), &stop, None)
        .await?;
    assert!(changes.drain().is_some());
    agents
        .store
        .write(|tx| crate::queue::asleep::wake(tx, &"restoring".into()))
        .await?;
    assert!(changes.drain().is_some());
    agents
        .store
        .write(|tx| {
            stops::delete(tx, &"stopped".into());
            Ok(())
        })
        .await?;
    assert_eq!(changes.drain(), None);
    assert_eq!(other.drain(), None);
    Ok(())
}
