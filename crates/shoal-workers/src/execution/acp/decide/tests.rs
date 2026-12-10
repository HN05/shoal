use shoal_acp::PermissionOption;

use super::*;

#[test]
fn first_prompt_leads_with_the_instructions_the_agent_did_not_take() {
    let prompt = first_prompt("Rules", Some("Fix #12"), false);
    assert_eq!(prompt.as_deref(), Some("Rules\n\nFix #12"));
}

#[test]
fn first_prompt_leaves_out_instructions_the_agent_took() {
    let prompt = first_prompt("Rules", Some("Fix #12"), true);
    assert_eq!(prompt.as_deref(), Some("Fix #12"));
}

#[test]
fn first_prompt_of_a_chat_is_its_instructions() {
    assert_eq!(first_prompt("Rules", None, false).as_deref(), Some("Rules"));
}

#[test]
fn first_prompt_is_none_without_anything_to_say() {
    assert_eq!(first_prompt("Rules", None, true), None);
    assert_eq!(first_prompt("", Some(""), false), None);
}

#[test]
fn final_message_is_what_the_agent_said_or_none() {
    assert_eq!(final_message("Done."), Some("Done.".to_owned()));
    assert_eq!(final_message(""), None);
}

#[test]
fn the_agents_own_stop_reasons_but_refusal_end_the_turn_normally() {
    for reason in [
        StopReason::EndTurn,
        StopReason::MaxTokens,
        StopReason::MaxTurnRequests,
    ] {
        assert_eq!(ended(&Ok(reason)), Ended::Idle, "{reason:?}");
    }
    assert_eq!(ended(&Ok(StopReason::Refusal)), Ended::Refused);
}

#[test]
fn a_cancelled_turn_is_left_to_what_cancelled_it() {
    assert_eq!(ended(&Ok(StopReason::Cancelled)), Ended::Cancelled);
}

#[test]
fn an_error_answer_fails_the_turn_and_a_lost_connection_reports_nothing() {
    let error = TurnError::Agent {
        code: -32603,
        message: "quota exceeded".into(),
        data: None,
    };
    assert_eq!(
        ended(&Err(error)),
        Ended::Failed("quota exceeded (error -32603)".into())
    );
    let lost = TurnError::Disconnected("closed".into());
    assert_eq!(ended(&Err(lost)), Ended::Disconnected);
}

#[test]
fn plan_becomes_the_spaces_steps() {
    let step = |content: &str, status| PlanStep {
        content: content.into(),
        status,
    };
    let change = steps(vec![
        step("Read the issue", StepStatus::Completed),
        step("Fix it\nand test", StepStatus::InProgress),
        step("Open a PR", StepStatus::Pending),
    ]);
    let Some(ProgressChange::Steps(steps)) = change else {
        panic!("expected steps, got {change:?}");
    };
    let shown: Vec<(&str, StepState)> = (steps.iter())
        .map(|step| (step.name.as_str(), step.state))
        .collect();
    assert_eq!(
        shown,
        [
            ("Read the issue", StepState::Done),
            ("Fix it and test", StepState::Active),
            ("Open a PR", StepState::Pending)
        ]
    );
}

#[test]
fn permission_takes_the_option_that_allows_the_call_once() {
    let option = |id: &str, kind| PermissionOption {
        id: id.into(),
        kind: Some(kind),
    };
    let request = Permission {
        tool_call_id: "call-1".into(),
        title: Some("Run tests".into()),
        kind: None,
        input: None,
        options: vec![
            option("always", PermissionKind::AllowAlways),
            option("once", PermissionKind::AllowOnce),
        ],
    };
    assert_eq!(
        permission(&request),
        PermissionAnswer::Selected("once".into())
    );
}

#[test]
fn permission_without_an_allow_once_option_is_cancelled() {
    let request = Permission {
        tool_call_id: "call-1".into(),
        title: None,
        kind: None,
        input: None,
        options: vec![PermissionOption {
            id: "always".into(),
            kind: Some(PermissionKind::AllowAlways),
        }],
    };
    assert_eq!(permission(&request), PermissionAnswer::Cancelled);
}

#[test]
fn wakes_that_find_nothing_back_off_up_to_half_a_minute() {
    let delays: Vec<u64> = (0..7)
        .map(|earlier| empty_wake_delay(earlier).as_secs())
        .collect();
    assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30]);
    assert_eq!(empty_wake_delay(u32::MAX).as_secs(), 30);
}

#[test]
fn only_a_lost_connection_leaves_the_prompt_unanswered() {
    assert!(!Ended::Disconnected.answered());
    for ended in [
        Ended::Idle,
        Ended::Refused,
        Ended::Cancelled,
        Ended::Failed("overloaded".into()),
    ] {
        assert!(ended.answered(), "{ended:?}");
    }
}
