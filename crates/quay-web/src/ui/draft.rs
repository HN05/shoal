//! The draft of a new thread: the task to give its agent and the branch its
//! worktree starts on.
use leptos::prelude::*;
use quay_core::{
    Msg,
    views::{Main, Screen, thread::DraftView},
};

use super::{
    icons,
    shell::{NavToggle, Shell},
    thread::Composer,
};

fn draft(screen: &Screen) -> Option<&DraftView> {
    match &screen.main {
        Main::Draft(view) => Some(view),
        _ => None,
    }
}

#[component]
pub fn Draft() -> impl IntoView {
    let shell = Shell::expect();
    let read = move |part: fn(&DraftView) -> String| {
        shell.with(|screen| draft(screen).map(part).unwrap_or_default())
    };
    let starting = move || shell.with(|screen| draft(screen).is_some_and(|view| view.starting));
    view! {
        <header class="topbar">
            <NavToggle />
            <div class="crumbs">
                <h1 class="crumb-title">"New thread"</h1>
                <span class="chip">{move || read(|view| view.project.clone())}</span>
            </div>
        </header>
        <div class="draft">
            <div class="column">
                <p class="draft-title">"Start a thread in " {move || read(|view| view.project.clone())}</p>
                <Composer
                    composer=|screen: &Screen| draft(screen).map(|view| view.composer.clone())
                    footer=|_| None
                />
                <label class="draft-branch">
                    {icons::branch()}
                    <input
                        type="text"
                        placeholder="Branch, or empty for a chat"
                        aria-label="Branch"
                        autocapitalize="off"
                        spellcheck="false"
                        disabled=starting
                        prop:value=move || read(|view| view.branch.clone())
                        on:input=move |event| shell.send(Msg::EditBranch(event_target_value(&event)))
                    />
                </label>
            </div>
        </div>
    }
}
