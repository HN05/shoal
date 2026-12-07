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
fn a_displacement_stands_on_granted_work_or_all_the_waiting_work() {
    let claimants = [QueueEntryId::from("review"), QueueEntryId::from("command")];
    let none = HashSet::new();
    assert!(claim_stands(&claimants, (&none, &|_| true)));
    // The command was cancelled: the review may fit without the agent.
    let review_lives = |id: &QueueEntryId| id.as_str() == "review";
    assert!(!claim_stands(&claimants, (&none, &review_lives)));
    // The review was granted, and never claims again.
    let granted = HashSet::from([QueueEntryId::from("review")]);
    assert!(claim_stands(&claimants, (&granted, &review_lives)));
    assert!(!claim_stands(&[], (&none, &|_| true)));
}
