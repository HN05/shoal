use super::{Continues, Leaving, Taking};
use crate::execution::recovery::{HandoffBrief, LastSession, RestartBrief};
use crate::spaces::sessions::Untold;

fn brief(told: &str, note: &str) -> HandoffBrief {
    HandoffBrief {
        told: told.into(),
        note: Some(note.into()),
    }
}

/// The agent of session `s1`, which leaves the chat mode.
fn leaving(untold: Option<Untold>) -> Leaving {
    Leaving {
        agent: "claude".into(),
        session: Some("s1".into()),
        execution: "e1".to_owned().into(),
        origin: None,
        model: Default::default(),
        untold,
        restart: None,
    }
}

fn taking(agent: &str, mode: &str, continues: Option<Continues>) -> Taking {
    Taking {
        agent: agent.into(),
        mode: mode.into(),
        model: Default::default(),
        narrowing: Default::default(),
        narrowed_from: None,
        note: Some("second note".into()),
        continues,
    }
}

fn saved(taking: Taking, untold: Option<Untold>) -> LastSession {
    let execution = "e1".to_owned().into();
    taking.saved(execution, Some(leaving(untold)), "second".into())
}

/// The chat's change to the worker mode, which its agent did not hear of.
fn changed_to_worker() -> Untold {
    Untold {
        brief: brief("first", "first note"),
        forks: true,
        mode: "worker".into(),
    }
}

#[test]
fn a_second_mode_change_tells_of_the_first_too() {
    let leaves = Some(Continues::Leaves("worker".into()));
    let last = saved(taking("claude", "plan", leaves), Some(changed_to_worker()));
    assert!(last.converted);
    assert_eq!(last.session, Some("s1".into()));
    let both = brief("first\n\nsecond", "first note\n\nsecond note");
    assert_eq!(last.handoff, Some(both));
}

#[test]
fn another_tool_takes_over_the_note_the_agent_was_not_told() {
    let last = saved(taking("codex", "worker", None), Some(changed_to_worker()));
    assert_eq!((last.converted, last.session), (false, None));
    let handed_over = brief("second", "first note\n\nsecond note");
    assert_eq!(last.handoff, Some(handed_over));
}

#[test]
fn another_profile_is_told_of_the_mode_change() {
    let resumes = Some(Continues::Resumes("s1".into()));
    let last = saved(
        taking("claude-work", "worker", resumes),
        Some(changed_to_worker()),
    );
    assert!(last.converted);
    assert_eq!(last.session, Some("s1".into()));
    assert_eq!(last.handoff, Some(brief("first", "first note")));
}

#[test]
fn a_change_repeated_after_a_crash_tells_the_agent_once() {
    let leaves = || Some(Continues::Leaves("chat".into()));
    let repeated = saved(
        taking("claude", "worker", leaves()),
        Some(changed_to_worker()),
    );
    assert_eq!(repeated.handoff, Some(brief("first", "first note")));
}

#[test]
fn an_agent_that_leaves_before_its_fresh_start_hands_on_the_prompt_alone() {
    let restart = Some(RestartBrief {
        fresh: true,
        prompt: Some("Check disk usage".into()),
    });
    let cleared = Leaving {
        session: None,
        restart: restart.clone(),
        ..leaving(None)
    };
    for continues in [None, Some(Continues::Leaves("plan".into()))] {
        let last = taking("claude", "worker", continues).saved(
            "e1".to_owned().into(),
            Some(cleared.clone()),
            "told".into(),
        );
        assert_eq!((last.session, last.converted), (None, false));
        assert_eq!(last.restart, restart);
    }
}
