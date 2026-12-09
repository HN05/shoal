//! What waits for the user in a space: its approval requests the user
//! decides, and the questions its threads ask the user.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    alerts::Sender,
    approvals::{ApprovalRequest, Specification},
    item_numbers::ItemNumber,
    threads::Thread,
};

use super::super::{
    Action, Role,
    status::{asks_user, user_decides},
};
use crate::{Model, Msg, writes::ShownRequest};

#[derive(Debug, Clone)]
pub enum Request {
    Approval(ApprovalCard),
    Question(QuestionCard),
}

#[derive(Debug, Clone)]
pub struct ApprovalCard {
    /// Such as `3.2`.
    pub number: String,
    /// The name of the space that asks.
    pub space: String,
    /// What approving it does, such as `open issue "Fix the cache"`.
    pub title: String,
    /// Why the space asks.
    pub reason: String,
    /// The description of a proposed issue or PR, which approving it posts.
    pub body: Option<String>,
    /// What the proposal leaves out of the repository's conventions.
    pub warnings: Vec<String>,
    /// The decision the daemon has yet to confirm: approve or deny.
    pub deciding: Option<bool>,
    /// Whether the daemon runs what the user approved, such as a push. A
    /// failed one leaves the request pending, to approve again.
    pub running: bool,
    /// Approve and deny, while no decision is pending or running.
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone)]
pub struct QuestionCard {
    pub thread: ItemNumber,
    /// Such as `3.1`.
    pub number: String,
    pub title: String,
    /// The space's latest post.
    pub prompt: String,
    /// The answer the user is writing.
    pub answer: String,
    /// The answers the daemon has yet to confirm.
    pub sending: Vec<String>,
    /// Sends the answer; none while it is empty.
    pub submit: Option<Action>,
}

/// The requests of `space` that wait for the user, approvals first, each
/// oldest first.
pub(crate) fn requests(model: &Model, space: &SpaceId) -> Vec<Request> {
    let mut approvals: Vec<_> = (model.replica.approvals())
        .filter(|request| user_decides(request, space))
        .collect();
    approvals.sort_by_key(|request| request.created_at);
    let mut questions: Vec<_> = (model.replica.threads())
        .filter(|thread| asks_user(thread, space))
        .collect();
    questions.sort_by_key(|thread| thread.created_at);
    let approvals = approvals
        .into_iter()
        .map(|request| Request::Approval(approval(model, request)));
    let questions = questions
        .into_iter()
        .map(|thread| Request::Question(question(model, thread)));
    approvals.chain(questions).collect()
}

/// The requests the user decides whose space is gone, such as an issue
/// proposal, which outlives the space that made it; oldest first.
pub(crate) fn without_space(model: &Model) -> Vec<ApprovalCard> {
    let mut requests: Vec<_> = (model.replica.approvals())
        .filter(|request| user_decides(request, &request.space_id))
        .filter(|request| model.replica.space(&request.space_id).is_none())
        .collect();
    requests.sort_by_key(|request| request.created_at);
    requests
        .into_iter()
        .map(|request| approval(model, request))
        .collect()
}

fn approval(model: &Model, request: &ApprovalRequest) -> ApprovalCard {
    let deciding = model.writes.decision_on(request);
    let running = request.operation.is_some();
    let actions = match deciding.is_some() || running {
        true => Vec::new(),
        false => vec![
            Action::with_role(
                "Approve",
                Msg::Decide {
                    request: ShownRequest::new(request.clone()),
                    approve: true,
                },
                Role::Primary,
            ),
            Action::with_role(
                "Deny",
                Msg::Decide {
                    request: ShownRequest::new(request.clone()),
                    approve: false,
                },
                Role::Destructive,
            ),
        ],
    };
    ApprovalCard {
        number: shown_number(request.number),
        space: request.space_name().to_owned(),
        title: request.subject(),
        reason: request.reason.clone(),
        body: proposed_body(request),
        warnings: request.warnings.clone(),
        deciding,
        running,
        actions,
    }
}

/// The description a proposed issue or PR would open with.
fn proposed_body(request: &ApprovalRequest) -> Option<String> {
    let body = match &request.specification {
        Specification::Issue(issue) => &issue.issue.body,
        Specification::Pull(pull) => &pull.pull.body,
        _ => return None,
    };
    (!body.trim().is_empty()).then(|| body.clone())
}

fn question(model: &Model, thread: &Thread) -> QuestionCard {
    let prompt = (thread.posts.iter().rev())
        .find(|post| post.sender != Sender::User)
        .map(|post| post.post.text.clone())
        .unwrap_or_else(|| thread.name.clone());
    let answer = model
        .ui
        .answers
        .get(&thread.number)
        .cloned()
        .unwrap_or_default();
    let submit = (!answer.trim().is_empty())
        .then(|| Action::with_role("Answer", Msg::SubmitAnswer(thread.number), Role::Primary));
    QuestionCard {
        thread: thread.number,
        number: shown_number(thread.number),
        title: thread.name.clone(),
        prompt,
        answer,
        sending: (model.writes.answers_in(thread.number))
            .map(|(_, text)| text.to_owned())
            .collect(),
        submit,
    }
}

/// How the app shows a thread's or an approval request's number: its
/// space's number, then its own, such as `3.2`.
pub(super) fn shown_number(number: shoal_protocol::item_numbers::ItemNumber) -> String {
    format!("{}.{}", number.space.get(), number.item)
}
