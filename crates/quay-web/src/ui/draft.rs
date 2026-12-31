//! The draft of a new thread: the task to give its agent, and what it
//! starts with.
use leptos::prelude::*;
use quay_core::{
    Msg,
    views::{
        Main, Screen,
        thread::{Chooser, DraftItem, DraftView},
    },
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
    let shows = move |part: fn(&DraftView) -> bool| {
        move || shell.with(|screen| draft(screen).is_some_and(part))
    };
    let starting = shows(|view| view.starting);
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
                <div class="draft-starts">
                    <StartsOn />
                    <Show when=shows(|view| view.takes_branch)>
                        <label class="draft-field draft-branch">
                            {icons::branch()}
                            <input
                                type="text"
                                placeholder="Branch, or empty to start without a worktree"
                                aria-label="Branch"
                                autocapitalize="off"
                                spellcheck="false"
                                disabled=starting
                                prop:value=move || read(|view| view.branch.clone())
                                on:input=move |event| {
                                    shell.send(Msg::EditBranch(event_target_value(&event)))
                                }
                            />
                        </label>
                    </Show>
                    <Choice label="Mode" chooser=|view: &DraftView| view.mode.clone() />
                    <Choice label="Agent" chooser=|view: &DraftView| view.agent.clone() />
                </div>
            </div>
        </div>
    }
}

/// The open issue or PR the thread starts on, with what takes it off the
/// draft until the thread starts.
#[component]
fn StartsOn() -> impl IntoView {
    let shell = Shell::expect();
    let item = shell.shown(|screen| draft(screen).and_then(|view| view.item.clone()));
    move || {
        let DraftItem {
            label,
            title,
            detach,
        } = item.get().value?;
        let detach = detach.map(|detach| {
            view! {
                <button
                    class="icon-button"
                    title=detach.label.clone()
                    aria-label=detach.label.clone()
                    on:click=shell.on(&detach)
                >
                    {icons::close()}
                </button>
            }
        });
        Some(view! {
            <span class="draft-field draft-item">
                <span>{label}</span>
                <span class="draft-item-title">{title}</span>
                {detach}
            </span>
        })
    }
}

/// What a draft starts with of one kind, once the daemon offers it, with
/// the others it may start with.
#[component]
fn Choice(label: &'static str, chooser: fn(&DraftView) -> Option<Chooser>) -> impl IntoView {
    let shell = Shell::expect();
    let offered = shell.shown(move |screen| draft(screen).and_then(chooser));
    move || {
        let chooser = offered.get().value?;
        let choose = {
            let options = chooser.options.clone();
            move |event: leptos::ev::Event| {
                let label = event_target_value(&event);
                if let Some(option) = options.iter().find(|option| option.label == label) {
                    shell.send(option.msg.clone());
                }
            }
        };
        let options = (chooser.options.iter())
            .map(|option| {
                let selected = option.label == chooser.chosen;
                view! { <option selected=selected>{option.label.clone()}</option> }
            })
            .collect_view();
        Some(view! {
            <label class="draft-field draft-choice">
                <span>{label}</span>
                <select aria-label=label on:change=choose>
                    {options}
                </select>
            </label>
        })
    }
}
