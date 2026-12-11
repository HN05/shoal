use std::collections::BTreeMap;

use shoal_acp::{Choice, Field, Form, Input, PermissionKind, PermissionOption};
use shoal_protocol::{
    approvals::DecisionStatus,
    threads::{Answer, NewPost, Side},
};
use tokio::sync::mpsc::UnboundedReceiver;

use super::*;
use crate::execution::acp::asks::stand_in::{Asked, Scripted, approval, post};

fn request() -> Permission {
    let option = |id: &str, kind| PermissionOption {
        id: id.into(),
        kind: Some(kind),
    };
    Permission {
        session_id: "s1".into(),
        tool_call_id: "call-1".into(),
        title: Some("Run tests".into()),
        kind: None,
        input: None,
        options: vec![
            option("once", PermissionKind::AllowOnce),
            option("no", PermissionKind::RejectOnce),
        ],
    }
}

fn asked(received: &mut UnboundedReceiver<Asked>) -> Vec<Asked> {
    std::iter::from_fn(|| received.try_recv().ok()).collect()
}

/// The answer to the permission request, which the daemon `scripted`
/// decides, with what the wrapper asked of it.
async fn decided_permission(
    scripted: Scripted,
    received: &mut UnboundedReceiver<Asked>,
) -> (PermissionAnswer, Vec<Asked>) {
    let answer = permission(Arc::new(scripted), request(), std::future::pending()).await;
    (answer, asked(received))
}

#[tokio::test(start_paused = true)]
async fn a_tool_call_takes_the_option_its_verdict_picks() {
    for (verdict, option) in [
        (ToolCallVerdict::Allow, "once"),
        (ToolCallVerdict::Reject, "no"),
    ] {
        let (scripted, mut received) = Scripted::new();
        let scripted = scripted.with_verdicts([verdict]);
        let (answer, asked) = decided_permission(scripted, &mut received).await;
        assert_eq!(answer, PermissionAnswer::Selected(option.into()));
        assert_eq!(asked, [Asked::ToolCall("call-1".into())]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_proposed_tool_call_waits_for_its_requests_decision() {
    let pending = approval(DecisionStatus::Pending);
    let (scripted, mut received) = Scripted::new();
    let scripted = scripted
        .with_verdicts([
            ToolCallVerdict::Pending(Box::new(pending.clone())),
            ToolCallVerdict::Allow,
        ])
        .with_approvals([pending.clone(), approval(DecisionStatus::Approved)]);
    let (answer, asked) = decided_permission(scripted, &mut received).await;
    assert_eq!(answer, PermissionAnswer::Selected("once".into()));
    let (call, read) = (
        Asked::ToolCall("call-1".into()),
        Asked::Approval(pending.number),
    );
    assert_eq!(asked, [call.clone(), read.clone(), read, call]);
}

#[tokio::test(start_paused = true)]
async fn a_denied_request_rejects_its_tool_call() {
    let pending = approval(DecisionStatus::Pending);
    let (scripted, mut received) = Scripted::new();
    let scripted = scripted
        .with_verdicts([ToolCallVerdict::Pending(Box::new(pending.clone()))])
        .with_approvals([approval(DecisionStatus::Denied)]);
    let (answer, _) = decided_permission(scripted, &mut received).await;
    assert_eq!(answer, PermissionAnswer::Selected("no".into()));
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_cancels_a_waiting_tool_call_and_withdraws_its_request() {
    let pending = approval(DecisionStatus::Pending);
    let (scripted, mut received) = Scripted::new();
    let scripted = scripted.with_verdicts([ToolCallVerdict::Pending(Box::new(pending.clone()))]);
    let interrupts = Interrupts::new();
    let answer = permission(Arc::new(scripted), request(), interrupts.next());
    let interrupt = async {
        tokio::time::sleep(Duration::from_secs(60)).await;
        interrupts.interrupt(Interrupt::Cancelled);
    };
    let (answer, ()) = tokio::join!(answer, interrupt);
    assert_eq!(answer, PermissionAnswer::Cancelled);
    let asked = asked(&mut received);
    assert_eq!(
        asked.last(),
        Some(&Asked::Withdraw(pending.number)),
        "{asked:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_while_asking_withdraws_the_request_the_daemon_then_makes() {
    let pending = approval(DecisionStatus::Pending);
    let (scripted, mut received) = Scripted::new();
    let late = ToolCallVerdict::Pending(Box::new(pending.clone()));
    let scripted = scripted.with_late_verdict(Duration::from_secs(5), late);
    let interrupts = Interrupts::new();
    let answer = permission(Arc::new(scripted), request(), interrupts.next());
    let interrupt = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        interrupts.interrupt(Interrupt::Cancelled);
    };
    let (answer, ()) = tokio::join!(answer, interrupt);
    assert_eq!(answer, PermissionAnswer::Cancelled);
    let asked = asked(&mut received);
    assert_eq!(
        asked,
        [
            Asked::ToolCall("call-1".into()),
            Asked::Withdraw(pending.number)
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_tool_call_the_daemon_refuses_is_rejected() {
    let (scripted, mut received) = Scripted::new();
    let (answer, asked) = decided_permission(scripted.with_refusal(), &mut received).await;
    assert_eq!(answer, PermissionAnswer::Selected("no".into()));
    assert_eq!(asked, [Asked::ToolCall("call-1".into())]);
}

#[tokio::test(start_paused = true)]
async fn a_request_after_the_client_ended_is_cancelled_unasked() {
    let (scripted, mut received) = Scripted::new();
    let scripted = Arc::new(scripted);
    let interrupts = Interrupts::new();
    interrupts.end();
    let answer = permission(scripted.clone(), request(), interrupts.next()).await;
    assert_eq!(answer, PermissionAnswer::Cancelled);
    let answer = elicitation(scripted, elicited(), interrupts.next()).await;
    assert_eq!(answer, ElicitationAnswer::Decline);
    assert_eq!(asked(&mut received), []);
}

fn form() -> Form {
    let input = Input::Choice {
        options: ["yes", "no"]
            .map(|value| Choice {
                value: value.into(),
                title: value.into(),
            })
            .into(),
        default: None,
    };
    let field = Field {
        key: "proceed".into(),
        title: None,
        description: None,
        required: true,
        input,
    };
    Form {
        title: None,
        description: None,
        fields: vec![field],
    }
}

fn elicited() -> Elicitation {
    Elicitation {
        message: "Proceed?".into(),
        form: Some(form()),
    }
}

/// The coordinator's post `id`, which answers the question with `action`.
fn answering(id: i64, action: &str) -> shoal_protocol::threads::Post {
    let answer = Answer {
        post: Some(1),
        action: action.into(),
        values: serde_json::Map::new(),
    };
    let text = format!("Chose {action}");
    post(
        id,
        Side::Holder,
        NewPost {
            text,
            ui: None,
            answer: Some(answer),
        },
    )
}

#[tokio::test(start_paused = true)]
async fn an_answer_in_the_question_thread_answers_the_elicitation() {
    let remark = post(
        2,
        Side::Holder,
        NewPost {
            text: "Why?".into(),
            ..NewPost::default()
        },
    );
    let (scripted, mut received) = Scripted::new();
    let scripted = scripted.with_replies([vec![remark], vec![answering(4, "1")]]);
    let answer = elicitation(Arc::new(scripted), elicited(), std::future::pending()).await;
    let proceed = BTreeMap::from([("proceed".to_owned(), shoal_acp::Value::Text("yes".into()))]);
    assert_eq!(answer, ElicitationAnswer::Accept(proceed));
    let asked = asked(&mut received);
    assert!(
        matches!(&asked[..2], [Asked::Open(name), Asked::Post(_)] if name == "Proceed?"),
        "{asked:?}"
    );
    assert_eq!(
        asked[2..],
        [
            Asked::AwaitPost(1),
            Asked::Post(Box::new(question::reminder())),
            Asked::AwaitPost(3),
            Asked::Resolve(OutcomeKind::Answered)
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_comes_before_the_reminder_answers_the_elicitation() {
    let remark = post(
        2,
        Side::Holder,
        NewPost {
            text: "Why?".into(),
            ..NewPost::default()
        },
    );
    let (scripted, mut received) = Scripted::new();
    let scripted = (scripted.with_replies([vec![remark]])).with_racing(vec![answering(3, "1")]);
    let answer = elicitation(Arc::new(scripted), elicited(), std::future::pending()).await;
    let proceed = BTreeMap::from([("proceed".to_owned(), shoal_acp::Value::Text("yes".into()))]);
    assert_eq!(answer, ElicitationAnswer::Accept(proceed));
    let asked = asked(&mut received);
    assert_eq!(
        asked.last(),
        Some(&Asked::Resolve(OutcomeKind::Answered)),
        "{asked:?}"
    );
}

#[test]
fn a_request_after_its_turn_was_cancelled_is_interrupted_at_once() {
    let interrupts = Interrupts::new();
    interrupts.begin();
    interrupts.interrupt(Interrupt::Cancelled);
    assert_eq!(interrupts.next().now_or_never(), Some(Interrupt::Cancelled));
    interrupts.interrupt(Interrupt::TurnEnded);
    assert_eq!(interrupts.next().now_or_never(), Some(Interrupt::Cancelled));
    interrupts.begin();
    assert_eq!(interrupts.next().now_or_never(), None);
}

#[test]
fn a_request_reads_the_first_interrupt_after_it_began() {
    let interrupts = Interrupts::new();
    interrupts.interrupt(Interrupt::TurnEnded);
    interrupts.begin();
    let next = interrupts.next();
    interrupts.interrupt(Interrupt::Cancelled);
    interrupts.interrupt(Interrupt::TurnEnded);
    let first = next.now_or_never();
    assert_eq!(first, Some(Interrupt::Cancelled));
}

#[tokio::test(start_paused = true)]
async fn a_question_resolved_without_an_answer_declines() {
    let (scripted, mut received) = Scripted::new();
    let scripted = scripted.with_replies([Vec::new()]);
    let answer = elicitation(Arc::new(scripted), elicited(), std::future::pending()).await;
    assert_eq!(answer, ElicitationAnswer::Decline);
    let asked = asked(&mut received);
    assert!(
        !asked.iter().any(|asked| matches!(asked, Asked::Resolve(_))),
        "{asked:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_withdraws_the_question() {
    for (interrupt, expected) in [
        (Interrupt::Cancelled, ElicitationAnswer::Cancel),
        (Interrupt::TurnEnded, ElicitationAnswer::Decline),
    ] {
        let (scripted, mut received) = Scripted::new();
        let interrupts = Interrupts::new();
        let answer = elicitation(Arc::new(scripted), elicited(), interrupts.next());
        let interrupting = async {
            tokio::time::sleep(Duration::from_secs(60)).await;
            interrupts.interrupt(interrupt);
        };
        let (answer, ()) = tokio::join!(answer, interrupting);
        assert_eq!(answer, expected);
        let asked = asked(&mut received);
        assert_eq!(
            asked.last(),
            Some(&Asked::Resolve(OutcomeKind::Withdrawn)),
            "{asked:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn an_interrupt_while_asking_withdraws_the_question_the_daemon_then_opens() {
    let (scripted, mut received) = Scripted::new();
    let scripted = scripted.with_late_question(Duration::from_secs(5));
    let interrupts = Interrupts::new();
    let answer = elicitation(Arc::new(scripted), elicited(), interrupts.next());
    let interrupting = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        interrupts.interrupt(Interrupt::Cancelled);
    };
    let (answer, ()) = tokio::join!(answer, interrupting);
    assert_eq!(answer, ElicitationAnswer::Cancel);
    let asked = asked(&mut received);
    assert_eq!(
        asked.last(),
        Some(&Asked::Resolve(OutcomeKind::Withdrawn)),
        "{asked:?}"
    );
    assert!(
        !asked
            .iter()
            .any(|asked| matches!(asked, Asked::AwaitPost(_))),
        "{asked:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_question_whose_post_fails_is_withdrawn_and_declined() {
    let (scripted, mut received) = Scripted::new();
    let scripted = scripted.with_refused_post();
    let answer = elicitation(Arc::new(scripted), elicited(), std::future::pending()).await;
    assert_eq!(answer, ElicitationAnswer::Decline);
    let asked = asked(&mut received);
    assert_eq!(
        asked.last(),
        Some(&Asked::Resolve(OutcomeKind::Withdrawn)),
        "{asked:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn an_elicitation_without_a_form_is_declined_unasked() {
    let (scripted, mut received) = Scripted::new();
    let request = Elicitation {
        message: "Open this page".into(),
        form: None,
    };
    let answer = elicitation(Arc::new(scripted), request, std::future::pending()).await;
    assert_eq!(answer, ElicitationAnswer::Decline);
    assert_eq!(asked(&mut received), []);
}
