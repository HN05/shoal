use leptos::prelude::*;
use quay_core::views::{Screen, alerts::AlertView, thread::ApprovalCard};

use crate::ui::shell::{ActionButton, Shell};

/// What waits for the user outside any thread: Shoal's alerts and the
/// requests whose space is gone.
#[component]
pub fn Inbox() -> impl IntoView {
    let shell = Shell::expect();
    let inbox = shell
        .shown(|screen: &Screen| (screen.alerts.clone(), screen.requests_without_space.clone()));
    view! {
        {move || {
            let (alerts, requests) = inbox.get().value;
            (!alerts.is_empty() || !requests.is_empty())
                .then(|| {
                    view! {
                        <section class="inbox">
                            <h2 class="inbox-title">"Needs you"</h2>
                            {requests.into_iter().map(orphan_request).collect_view()}
                            {alerts.into_iter().map(alert).collect_view()}
                        </section>
                    }
                })
        }}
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

fn alert(alert: AlertView) -> impl IntoView {
    let from = [alert.space, alert.machine]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    view! {
        <div class="inbox-item">
            <p class="inbox-text">{alert.text}</p>
            <p class="inbox-meta">{from} " " {alert.time}</p>
        </div>
    }
}
