//! The plan card: the steps the agent reports, folded to its summary.
use leptos::prelude::*;
use quay_core::views::thread::{PlanCard, PlanStep, StepState};

use super::{step_class, thread};
use crate::ui::{icons, shell::Shell};

#[component]
pub fn Plan() -> impl IntoView {
    let shell = Shell::expect();
    let plan = shell.memo(|screen| thread(screen).and_then(|view| view.plan.clone()));
    view! { {move || plan.get().map(card)} }
}

fn card(plan: PlanCard) -> impl IntoView {
    let current = (plan.steps.iter())
        .find(|step| step.state == StepState::Current)
        .map(|step| step.name.clone());
    view! {
        <details class="plan">
            <summary>
                {icons::chevron()}
                <span class="plan-title">"Plan"</span>
                <span class="plan-current">{current}</span>
                <span class="plan-summary">{plan.summary}</span>
            </summary>
            <ol class="plan-steps">{plan.steps.into_iter().map(step).collect_view()}</ol>
            {plan.blockers.into_iter().map(blocker).collect_view()}
        </details>
    }
}

fn step(step: PlanStep) -> impl IntoView {
    view! {
        <li class=format!("step {}", step_class(step.state))>
            <span class="step-mark">{(step.state == StepState::Done).then(icons::check)}</span>
            <span class="step-name">{step.name}</span>
            {step.blockers.into_iter().map(blocker).collect_view()}
        </li>
    }
}

fn blocker(blocker: String) -> impl IntoView {
    view! { <p class="blocker">{icons::alert()} {blocker}</p> }
}
