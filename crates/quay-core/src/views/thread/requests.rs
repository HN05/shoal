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
    pub number: String,
    pub space: String,
    pub title: String,
    pub reason: String,
    pub body: Option<String>,
    pub warnings: Vec<String>,
    pub deciding: Option<bool>,
    pub running: bool,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone)]
pub struct QuestionCard {
    pub thread: ItemNumber,
    pub number: String,
    pub title: String,
    pub prompt: String,
    pub answer: String,
    pub sending: Vec<String>,
    pub submit: Option<Action>,
}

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

pub(super) fn shown_number(number: shoal_protocol::item_numbers::ItemNumber) -> String {
    format!("{}.{}", number.space.get(), number.item)
}
