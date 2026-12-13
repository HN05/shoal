//! What waits for the user in a thread: the approval requests they decide
//! and the questions they answer.
use leptos::prelude::*;
use quay_core::{
    Msg,
    views::{
        Screen,
        thread::{ApprovalCard, Offered, QuestionCard, Request},
    },
};
use shoal_protocol::item_numbers::ItemNumber;

use super::{
    tabs::{Tab, Tabs},
    thread,
};
use crate::{
    markdown,
    ui::shell::{ActionButton, Shell, fingerprint},
};

/// How a tab shows a request that waits.
#[derive(Debug, Clone)]
enum Card {
    Approval(ApprovalCard),
    /// A question in its own thread's tab, under the post that asks it.
    Question(QuestionCard),
    /// A question in the session's tab, which leads to its thread's.
    Elsewhere(QuestionCard),
}

/// The card `tab` shows for `request`: the session decides the approvals
/// and points to the questions, and a thread answers its own question.
fn card(tab: Tab, request: &Request) -> Option<Card> {
    match (tab, request) {
        (Tab::Session, Request::Approval(card)) => Some(Card::Approval(card.clone())),
        (Tab::Session, Request::Question(card)) => Some(Card::Elsewhere(card.clone())),
        (Tab::Thread(number), Request::Question(card)) if card.thread == number => {
            Some(Card::Question(card.clone()))
        }
        (Tab::Thread(_), _) => None,
    }
}

/// What tells a card from another, and from the same request once what it
/// shows changed. A question's answer stays out of it: the card must
/// outlive each key the user types into it.
fn identity(card: &Card) -> String {
    match card {
        Card::Approval(card) => fingerprint(card),
        Card::Question(card) => fingerprint(&(
            "question",
            card.thread,
            &card.sending,
            &card.notes,
            &card.offered,
        )),
        Card::Elsewhere(card) => fingerprint(&("elsewhere", card.thread, &card.title)),
    }
}

#[component]
pub fn Requests() -> impl IntoView {
    let shell = Shell::expect();
    let tabs = Tabs::expect();
    let cards = shell.shown(move |screen| {
        let tab = tabs.shown.get();
        let requests = thread(screen)
            .map(|view| view.requests.as_slice())
            .unwrap_or_default();
        (requests.iter().filter_map(|request| card(tab, request)))
            .map(|card| (identity(&card), card))
            .collect::<Vec<_>>()
    });
    view! {
        <For
            each=move || cards.get().value
            key=|(identity, _)| identity.clone()
            children=|(_, card)| match card {
                Card::Approval(card) => approval(card).into_any(),
                Card::Question(card) => question(card).into_any(),
                Card::Elsewhere(card) => elsewhere(card).into_any(),
            }
        />
        <Quiet />
    }
}

/// What a thread's tab says in place of a card while nothing waits there.
#[component]
fn Quiet() -> impl IntoView {
    let shell = Shell::expect();
    let tabs = Tabs::expect();
    let note = shell.memo(move |screen| {
        let Tab::Thread(number) = tabs.shown.get() else {
            return None;
        };
        let view = thread(screen)?;
        let listed = view.threads.iter().find(|tab| tab.thread == number)?;
        match (question_of(screen, number), listed.resolved) {
            (Some(_), _) => None,
            (None, true) => Some("This thread is resolved."),
            (None, false) => Some("This thread does not wait for you."),
        }
    });
    view! { {move || note.get().map(|note| view! { <p class="dock-note">{note}</p> })} }
}

fn elsewhere(card: QuestionCard) -> impl IntoView {
    let tabs = Tabs::expect();
    let thread = card.thread;
    view! {
        <button class="request request-link" on:click=move |_| tabs.pick(Tab::Thread(thread))>
            <span class="request-kind">"Question"</span>
            <span class="request-title">{card.title}</span>
            <span class="request-number">{card.number}</span>
        </button>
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
            {card
                .sending
                .into_iter()
                .map(|text| view! { <p class="request-sending">{text}</p> })
                .collect_view()}
            {card
                .notes
                .into_iter()
                .map(|note| view! { <p class="request-reason">{note}</p> })
                .collect_view()}
            {(!card.offered.is_empty()).then(|| picks(card.offered))}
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

fn picks(offered: Vec<Offered>) -> impl IntoView {
    let shell = Shell::expect();
    view! {
        <div class="request-picks">
            {offered
                .into_iter()
                .map(|offered| {
                    view! {
                        <button
                            class="pick"
                            class:recommended=offered.recommended
                            on:click=shell.on(&offered.pick)
                        >
                            <span class="pick-label">{offered.pick.label.clone()}</span>
                            {offered
                                .recommended
                                .then(|| view! { <span class="pick-mark">"Recommended"</span> })}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

#[cfg(test)]
mod tests;
