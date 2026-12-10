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

fn request(options: &[(&str, PermissionKind)]) -> Permission {
    Permission {
        session_id: "s1".into(),
        tool_call_id: "call-1".into(),
        title: Some("Run tests".into()),
        kind: Some("execute".into()),
        input: Some(serde_json::json!({"command": "cargo test"})),
        options: (options.iter())
            .map(|(id, kind)| PermissionOption {
                id: (*id).into(),
                kind: Some(*kind),
            })
            .collect(),
    }
}

#[test]
fn the_tool_call_is_the_requests() {
    let call = tool_call(&request(&[]));
    assert_eq!(call.id, "call-1");
    assert_eq!(call.session, "s1");
    assert_eq!(call.title.as_deref(), Some("Run tests"));
    assert_eq!(call.kind.as_deref(), Some("execute"));
    assert_eq!(call.input.as_deref(), Some(r#"{"command":"cargo test"}"#));
}

#[test]
fn an_allowed_call_takes_the_option_that_allows_it_once() {
    let request = request(&[
        ("always", PermissionKind::AllowAlways),
        ("once", PermissionKind::AllowOnce),
        ("no", PermissionKind::RejectOnce),
    ]);
    let selected = PermissionAnswer::Selected("once".into());
    assert_eq!(permission(&request, true), selected);
}

#[test]
fn a_rejected_call_takes_the_option_that_rejects_it_once_before_always() {
    let both = request(&[
        ("never", PermissionKind::RejectAlways),
        ("no", PermissionKind::RejectOnce),
    ]);
    assert_eq!(
        permission(&both, false),
        PermissionAnswer::Selected("no".into())
    );
    let always = request(&[("never", PermissionKind::RejectAlways)]);
    let selected = PermissionAnswer::Selected("never".into());
    assert_eq!(permission(&always, false), selected);
}

#[test]
fn a_call_without_the_option_it_needs_is_cancelled() {
    let request = request(&[("always", PermissionKind::AllowAlways)]);
    assert_eq!(permission(&request, true), PermissionAnswer::Cancelled);
    assert_eq!(permission(&request, false), PermissionAnswer::Cancelled);
}

#[test]
fn a_waiting_call_follows_its_requests_status() {
    use super::super::asks::stand_in::approval;
    let asked = approval(DecisionStatus::Pending);
    let cases = [
        (DecisionStatus::Pending, Decided::Waiting),
        (DecisionStatus::Approved, Decided::Approved),
        (DecisionStatus::Denied, Decided::Refused),
        (DecisionStatus::Withdrawn, Decided::Refused),
        (DecisionStatus::Outdated, Decided::Refused),
    ];
    for (status, expected) in cases {
        assert_eq!(decided(&asked, &approval(status)), expected, "{status}");
    }
    let another = ApprovalRequest {
        key: "another".into(),
        ..asked.clone()
    };
    assert_eq!(decided(&asked, &another), Decided::Refused);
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
