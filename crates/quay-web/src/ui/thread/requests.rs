//! What waits for the user in a thread: the approval requests they decide
//! and the questions they answer.
use leptos::prelude::*;
use quay_core::{
    Msg,
    views::{
        Screen,
        thread::{ApprovalCard, QuestionCard, Request},
    },
};
use shoal_protocol::item_numbers::ItemNumber;

use super::thread;
use crate::{
    markdown,
    ui::shell::{ActionButton, Shell, fingerprint},
};

/// What tells a request's card from another, and from the same request
/// once what it shows changed. A question's answer stays out of it: the
/// card must outlive each key the user types into it.
fn identity(request: &Request) -> String {
    match request {
        Request::Approval(card) => fingerprint(card),
        Request::Question(card) => fingerprint(&(card.thread, &card.prompt, &card.sending)),
    }
}

#[component]
pub fn Requests() -> impl IntoView {
    let shell = Shell::expect();
    let requests = shell.shown(|screen| {
        let requests = thread(screen)
            .map(|view| view.requests.as_slice())
            .unwrap_or_default();
        requests
            .iter()
            .map(|request| (identity(request), request.clone()))
            .collect::<Vec<_>>()
    });
    view! {
        <For
            each=move || requests.get().value
            key=|(identity, _)| identity.clone()
            children=|(_, request)| match request {
                Request::Approval(card) => approval(card).into_any(),
                Request::Question(card) => question(card).into_any(),
            }
        />
    }
}

fn approval(card: ApprovalCard) -> impl IntoView {
    let state = match (card.deciding, card.running) {
        (Some(true), _) => Some("Approving"),
        (Some(false), _) => Some("Denying"),
        (None, true) => Some("Running"),
        (None, false) => None,
    };
    view! {
        <section class="request">
            <p class="request-kind">"Approval needed" <span class="request-number">{card.number}</span></p>
            <h2 class="request-title">{card.title}</h2>
            {(!card.reason.is_empty()).then(|| view! { <p class="request-reason">{card.reason}</p> })}
            {card.body.map(|body| view! { <div class="request-body md" inner_html=markdown::to_html(&body)></div> })}
            {card
                .warnings
                .into_iter()
                .map(|warning| view! { <p class="request-warning">{warning}</p> })
                .collect_view()}
            <div class="request-actions">
                {state.map(|state| view! { <span class="request-state">{state}</span> })}
                {card.actions.into_iter().map(|action| view! { <ActionButton action /> }).collect_view()}
            </div>
        </section>
    }
}

/// The question about `thread` as the screen shows it now.
fn question_of(screen: &Screen, number: ItemNumber) -> Option<&QuestionCard> {
    thread(screen)?
        .requests
        .iter()
        .find_map(|request| match request {
            Request::Question(card) if card.thread == number => Some(card),
            _ => None,
        })
}

fn question(card: QuestionCard) -> impl IntoView {
    let shell = Shell::expect();
    let number = card.thread;
    let answer = move || {
        shell.with(|screen| {
            question_of(screen, number)
                .map(|card| card.answer.clone())
                .unwrap_or_default()
        })
    };
    let answers = move || {
        shell.with(|screen| question_of(screen, number).is_some_and(|card| card.submit.is_some()))
    };
    view! {
        <section class="request">
            <p class="request-kind">"Question" <span class="request-number">{card.number}</span></p>
            <h2 class="request-title">{card.title}</h2>
            <div class="request-body md" inner_html=markdown::to_html(&card.prompt)></div>
            {card
                .sending
                .into_iter()
                .map(|text| view! { <p class="request-sending">{text}</p> })
                .collect_view()}
            <textarea
                class="request-answer"
                rows="2"
                placeholder="Answer"
                prop:value=answer
                on:input=move |event| {
                    shell.send(Msg::EditAnswer { thread: number, text: event_target_value(&event) })
                }
            ></textarea>
            <div class="request-actions">
                <button
                    class="button primary"
                    disabled=move || !answers()
                    on:click=move |_| shell.send(Msg::SubmitAnswer(number))
                >
                    "Answer"
                </button>
            </div>
        </section>
    }
}
