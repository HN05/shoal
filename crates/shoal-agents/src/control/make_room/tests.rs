use super::*;
use crate::{control::Turn, state::AgentState, time::UnixTime};

fn candidate() -> Candidate {
    Candidate {
        execution: "execution".into(),
        workspace_id: "space".into(),
        workspace: "space".into(),
        light: false,
        turn: Turn {
            state: AgentState::Idle,
            since: UnixTime::from_seconds(0),
            generation: 1,
        },
        interacted_at: None,
    }
}

fn sleeper(candidate: &Candidate, holds_slot: bool) -> Sleeper<'_> {
    Sleeper {
        candidate,
        repository: Some("repo".into()),
        holds_slot,
        priority: Priority::NORMAL,
    }
}

fn waiting(repository: Option<&str>) -> Waiting {
    Waiting {
        priority: Priority::NORMAL,
        repository: repository.map(Into::into),
    }
}

#[test]
fn an_agent_of_a_done_space_frees_no_slot() {
    let candidate = candidate();
    let (holding, done) = (sleeper(&candidate, true), sleeper(&candidate, false));
    assert!(holding.serves(&waiting(None)));
    assert!(holding.serves(&waiting(Some("repo"))));
    assert!(!holding.serves(&waiting(Some("other"))));
    assert!(!done.serves(&waiting(None)));
    let urgent = Waiting {
        priority: Priority::LOW,
        repository: None,
    };
    assert!(!holding.serves(&urgent), "a higher priority keeps it");
}

#[test]
fn a_displaced_agent_sleeps_only_while_queued_work_waits_for_memory() {
    let memory = HeldBy::Memory { needed: 2, left: 1 };
    assert!(waits_for_memory([(QueueState::Queued, Some(&memory))]));
    // The work it made room for was cancelled, or holds for another reason.
    assert!(!waits_for_memory([]));
    assert!(!waits_for_memory([(
        QueueState::Queued,
        Some(&HeldBy::Disk)
    )]));
    assert!(!waits_for_memory([(QueueState::Starting, Some(&memory))]));
}
