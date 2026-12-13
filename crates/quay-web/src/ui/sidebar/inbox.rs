use leptos::prelude::*;
use quay_core::views::{Action, Screen, alerts::AlertView, thread::ApprovalCard};

use crate::ui::{
    icons,
    shell::{ActionButton, Shell},
};

/// What waits for the user outside any thread: Shoal's alerts and the
/// requests whose space is gone.
#[component]
pub fn Inbox() -> impl IntoView {
    let shell = Shell::expect();
    let inbox = shell.shown(|screen: &Screen| {
        let requests = screen.requests_without_space.clone();
        (screen.alerts.clone(), screen.read_alerts.clone(), requests)
    });
    view! {
        {move || {
            let (alerts, read_all, requests) = inbox.get().value;
            (!alerts.is_empty() || !requests.is_empty())
                .then(|| {
                    view! {
                        <section class="inbox">
                            <header class="inbox-head">
                                <h2 class="inbox-title">"Needs you"</h2>
                                {read_all.map(read_all_button)}
                            </header>
                            {requests.into_iter().map(orphan_request).collect_view()}
                            {alerts.into_iter().map(alert).collect_view()}
                        </section>
                    }
                })
        }}
    }
}

fn read_all_button(action: Action) -> impl IntoView {
    let shell = Shell::expect();
    view! {
        <button class="inbox-read-all" on:click=shell.on(&action)>
            {action.label.clone()}
        </button>
    }
}

fn orphan_request(card: ApprovalCard) -> impl IntoView {
    view! {
        <div class="inbox-item">
            <p class="inbox-text">{card.title}</p>
            <p class="inbox-meta">{card.space} " · " {card.number}</p>
            <div class="inbox-actions">
                {card
                    .actions
                    .into_iter()
                    .map(|action| view! { <ActionButton action /> })
                    .collect_view()}
            </div>
        </div>
    }
}

/// An alert: its text, which opens its space where it has one to show,
/// and the button that marks it read.
fn alert(alert: AlertView) -> impl IntoView {
    let shell = Shell::expect();
    let from = [alert.space, alert.machine]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let text = match alert.open {
        Some(open) => view! {
            <button class="inbox-text inbox-open" on:click=move |_| shell.go(open.msg.clone())>
                {alert.text}
            </button>
        }
        .into_any(),
        None => view! { <p class="inbox-text">{alert.text}</p> }.into_any(),
    };
    view! {
        <div class="inbox-item inbox-alert">
            <div class="inbox-told">{text} <p class="inbox-meta">{from} " " {alert.time}</p></div>
            <button
                class="icon-button inbox-read"
                title=alert.read.label.clone()
                aria-label=alert.read.label.clone()
                on:click=shell.on(&alert.read)
            >
                {icons::check()}
            </button>
        </div>
    }
}
