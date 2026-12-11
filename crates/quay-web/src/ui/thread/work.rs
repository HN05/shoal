//! One item of the work log: what the agent did, with the lines the core
//! kept of it.
use leptos::prelude::*;
use quay_core::views::thread::{Detail, DetailTone, Work, WorkState};

use super::step_class;

pub fn work(work: Work) -> impl IntoView {
    let class = format!("work {}", state_class(work.state));
    let head = view! {
        <span class="work-mark"></span>
        <span class="work-verb">{work.verb}</span>
        <code class="work-subject">{work.subject}</code>
    };
    if work.details.is_empty() {
        return view! { <div class=class><div class="work-head">{head}</div></div> }.into_any();
    }
    view! {
        <details class=class open=work.state != WorkState::Done>
            <summary class="work-head">{head}</summary>
            <div class="work-details">{work.details.into_iter().map(detail).collect_view()}</div>
        </details>
    }
    .into_any()
}

fn state_class(state: WorkState) -> &'static str {
    match state {
        WorkState::Running => "work-running",
        WorkState::Done => "work-done",
        WorkState::Failed => "work-failed",
    }
}

fn detail(detail: Detail) -> impl IntoView {
    let tone = match detail.tone {
        DetailTone::Plain => "",
        DetailTone::Muted => "detail-muted",
        DetailTone::Added => "detail-added",
        DetailTone::Removed => "detail-removed",
        DetailTone::Step(state) => step_class(state),
    };
    let step = matches!(detail.tone, DetailTone::Step(_));
    view! { <div class=format!("detail {tone}") class:detail-step=step>{detail.text}</div> }
}
