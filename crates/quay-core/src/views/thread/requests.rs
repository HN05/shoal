use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    alerts::Sender,
    approvals::{ApprovalRequest, Specification},
    item_numbers::ItemNumber,
    threads::{Post, Thread},
};

use super::super::{
    Action, Role,
    status::{asks_user, user_decides},
};
use crate::{
    Model, Msg,
    writes::{Pick, ShownRequest},
};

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
    /// What the question's surface shows beside the picks it offers.
    pub notes: Vec<String>,
    /// What the question offers to pick, none while a pick is on its way.
    pub offered: Vec<Offered>,
    pub answer: String,
    pub sending: Vec<String>,
    pub submit: Option<Action>,
}

/// An action a question's surface offers that takes no values.
#[derive(Debug, Clone)]
pub struct Offered {
    pub recommended: bool,
    pub pick: Action,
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
    let picking = model.writes.pick_in(thread.number);
    let (notes, offered) = match (offer(thread), picking) {
        (Some(post), None) => offered(thread, post),
        _ => Default::default(),
    };
    let answers = (model.writes.answers_in(thread.number)).map(|(_, text)| text.to_owned());
    QuestionCard {
        thread: thread.number,
        number: shown_number(thread.number),
        title: thread.name.clone(),
        prompt,
        notes,
        offered,
        answer,
        sending: (picking.map(|pick| pick.label.clone()).into_iter())
            .chain(answers)
            .collect(),
        submit,
    }
}

/// The post whose surface `thread` offers the user: the latest the other
/// side posted, until the user answers it.
fn offer(thread: &Thread) -> Option<&Post> {
    let post = thread.offer_to(thread.awaits()?)?;
    let answered = (thread.posts.iter())
        .filter_map(|post| post.post.answer.as_ref())
        .any(|answer| answer.post == Some(post.id));
    (!answered).then_some(post)
}

/// What the surface of `post` shows as text without the buttons of the
/// picks it offers, and those picks: its actions that take no values.
fn offered(thread: &Thread, post: &Post) -> (Vec<String>, Vec<Offered>) {
    let Some(surface) = &post.post.ui else {
        return Default::default();
    };
    let actions: Vec<_> = (surface.actions().into_iter())
        .filter(|action| action.inputs.is_empty())
        .collect();
    let buttons: Vec<String> = (actions.iter())
        .map(|action| format!("[{}]", action.label))
        .collect();
    let notes = (surface.layout_lines().into_iter())
        .filter(|line| !buttons.iter().any(|button| line.trim() == button))
        .collect();
    let offered = (actions.into_iter())
        .map(|action| Offered {
            recommended: action.recommended,
            pick: Action::new(
                &action.label,
                Msg::Pick(Pick {
                    thread: thread.number,
                    post: post.id,
                    action: action.id,
                    label: action.label.clone(),
                }),
            ),
        })
        .collect();
    (notes, offered)
}

pub(super) fn shown_number(number: shoal_protocol::item_numbers::ItemNumber) -> String {
    format!("{}.{}", number.space.get(), number.item)
}
