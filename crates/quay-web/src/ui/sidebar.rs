//! The sidebar: the filter, each project with its threads, and what waits
//! for the user outside any thread.
mod inbox;

use leptos::prelude::*;
use quay_core::{
    Msg,
    views::{
        sidebar::{PrBadge, PrState, Project, ThreadRow},
        status::{Status, Tone},
    },
};

use self::inbox::Inbox;
use super::{
    icons,
    shell::{NavToggle, Shell},
};

#[component]
pub fn Sidebar() -> impl IntoView {
    let shell = Shell::expect();
    let projects = shell.shown(|screen| screen.sidebar.projects.clone());
    view! {
        <aside class="sidebar">
            <header class="sidebar-top">
                <NavToggle />
                <span class="wordmark">"Quay"</span>
            </header>
            <Filter />
            <nav class="projects">
                {move || projects.get().value.into_iter().map(project).collect_view()}
            </nav>
            <Inbox />
            <footer class="sidebar-foot">
                <button
                    class="icon-button"
                    title="Settings"
                    on:click=move |_| shell.send(Msg::OpenSettings)
                >
                    {icons::settings()}
                </button>
                <button
                    class="icon-button"
                    title="Commands"
                    on:click=move |_| shell.go(Msg::OpenPalette)
                >
                    {icons::list()}
                </button>
            </footer>
        </aside>
    }
}

#[component]
fn Filter() -> impl IntoView {
    let shell = Shell::expect();
    view! {
        <label class="sidebar-search">
            {icons::search()}
            <input
                type="search"
                placeholder="Search"
                aria-label="Search threads"
                prop:value=move || shell.with(|screen| screen.sidebar.filter.clone())
                on:input=move |event| shell.send(Msg::FilterSidebar(event_target_value(&event)))
            />
        </label>
    }
}

fn project(project: Project) -> impl IntoView {
    let shell = Shell::expect();
    let Project {
        name,
        expanded,
        threads,
        toggle,
        new_thread,
        items,
        ..
    } = project;
    view! {
        <section class="project">
            <div class="project-head">
                <button class="project-toggle" class:expanded=expanded on:click=shell.on(&toggle)>
                    <span class="monogram">{monogram(&name)}</span>
                    <span class="project-name">{name}</span>
                    {icons::chevron()}
                </button>
                {items
                    .map(|action| {
                        view! {
                            <button
                                class="icon-button"
                                title=action.label
                                on:click=move |_| shell.go(action.msg.clone())
                            >
                                {icons::list()}
                            </button>
                        }
                    })}
                {new_thread
                    .map(|action| {
                        view! {
                            <button
                                class="icon-button"
                                title=action.label
                                on:click=move |_| shell.go(action.msg.clone())
                            >
                                {icons::compose()}
                            </button>
                        }
                    })}
            </div>
            {threads.into_iter().map(thread_row).collect_view()}
        </section>
    }
}

/// The two letters that stand for a project, from the words of `name`.
pub fn monogram(name: &str) -> String {
    let mut words = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty());
    let first = words.next().unwrap_or_default();
    let letters: String = match words.next() {
        Some(second) => first
            .chars()
            .take(1)
            .chain(second.chars().take(1))
            .collect(),
        None => first.chars().take(2).collect(),
    };
    letters.to_uppercase()
}

fn thread_row(row: ThreadRow) -> impl IntoView {
    let shell = Shell::expect();
    let open = row.open.as_ref().map(|action| action.msg.clone());
    let select = move |_| {
        if let Some(msg) = open.clone() {
            shell.go(msg);
        }
    };
    view! {
        <button
            class="row"
            class:selected=row.selected
            class:pending=row.pending
            style=format!("--depth: {}", row.depth)
            title=row.stale.clone()
            on:click=select
        >
            <span class="row-top">
                <span class="row-title">{row.title}</span>
                {status_mark(row.status, row.activity)}
            </span>
            <span class="row-sub">
                {row
                    .branch
                    .map(|branch| {
                        view! {
                            <span class="row-branch">{icons::branch()} <span>{branch}</span></span>
                        }
                    })}
                <span class="row-number">{row.number}</span>
                {row.pr.map(pr_badge)}
            </span>
        </button>
    }
}

/// What a row shows of its status: the label of one that tells the user
/// something, else how long ago the thread was active.
fn status_mark(status: Status, activity: String) -> impl IntoView {
    match status {
        Status::Idle | Status::Stopped => {
            view! { <span class="row-time">{activity}</span> }.into_any()
        }
        status => view! {
            <span class=format!("status {}", tone_class(status.tone()))>
                <span class="status-dot"></span>
                {status.label()}
            </span>
        }
        .into_any(),
    }
}

pub fn tone_class(tone: Tone) -> &'static str {
    match tone {
        Tone::Attention => "tone-attention",
        Tone::Active => "tone-active",
        Tone::Success => "tone-success",
        Tone::Danger => "tone-danger",
        Tone::Muted => "tone-muted",
    }
}

pub fn pr_badge(badge: PrBadge) -> impl IntoView {
    view! {
        <span class=format!("pr-badge {}", pr_class(badge.state))>
            {icons::pull_request()} {badge.text}
        </span>
    }
}

pub fn pr_class(state: PrState) -> &'static str {
    match state {
        PrState::Open => "pr-open",
        PrState::Merged => "pr-merged",
        PrState::Closed => "pr-closed",
        PrState::Unknown => "pr-unknown",
    }
}

#[cfg(test)]
mod tests;
