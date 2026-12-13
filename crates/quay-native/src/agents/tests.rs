use shoal_protocol::model::{InterruptedTurns, ResumeOutcome, TurnInterruption};

use super::{interrupted, resumed};

fn turn(agent: &str, error: Option<&str>) -> TurnInterruption {
    TurnInterruption {
        agent: agent.into(),
        error: error.map(str::to_owned),
    }
}

fn refusal(turns: Vec<TurnInterruption>) -> Option<String> {
    let refused = interrupted(InterruptedTurns { turns }).err();
    refused.map(|error| error.to_string())
}

#[test]
fn an_interrupt_fails_where_no_turn_ran_or_one_goes_on() {
    assert_eq!(refusal(vec![turn("claude", None)]), None);
    let none = refusal(Vec::new()).unwrap();
    assert!(none.contains("no agent works"), "{none}");
    let going_on = refusal(vec![
        turn("claude", None),
        turn("codex", Some("takes no interrupt")),
    ]);
    assert_eq!(going_on.as_deref(), Some("codex: takes no interrupt"));
}

#[test]
fn a_resume_of_nothing_fails_with_the_daemon_s_reason() {
    let nothing = ResumeOutcome::Nothing {
        reason: "nothing to resume".to_owned(),
    };
    let refused = resumed(nothing).unwrap_err().to_string();
    assert_eq!(refused, "nothing to resume");
    let none: Vec<Vec<String>> = Vec::new();
    assert_eq!(
        resumed(ResumeOutcome::Continued { agent: None }).unwrap(),
        none
    );
    assert_eq!(resumed(ResumeOutcome::Pooled).unwrap(), none);
}

#[test]
fn a_resume_hands_on_the_commands_it_left_stopped() {
    let commands = vec![vec!["cargo".to_owned(), "test".to_owned()]];
    let queued = ResumeOutcome::Queued {
        entries: Vec::new(),
        commands: commands.clone(),
    };
    assert_eq!(resumed(queued).unwrap(), commands);
    let only_commands = ResumeOutcome::Commands {
        commands: commands.clone(),
    };
    assert_eq!(resumed(only_commands).unwrap(), commands);
}
