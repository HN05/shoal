//! The right panel: the selected space's diff, attached files, previews
//! and PRs.
mod diff;

use leptos::prelude::*;
use quay_core::views::panel::{self, Content, FileRow, Loadable, PrCard, PreviewRow};

use super::{
    icons,
    shell::{ActionButton, Shell},
    sidebar::pr_class,
};

#[component]
pub fn Panel() -> impl IntoView {
    let shell = Shell::expect();
    let panel = shell.shown(|screen| screen.panel.clone());
    view! { {move || panel.get().value.map(open)} }
}

fn open(panel: panel::Panel) -> impl IntoView {
    let shell = Shell::expect();
    view! {
        <aside class="panel">
            <header class="panel-head">
                <div class="tabs">
                    {panel
                        .tabs
                        .into_iter()
                        .map(|tab| {
                            view! {
                                <button class="tab" class:selected=tab.selected on:click=shell.on(&tab.open)>
                                    {tab.label}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
                {panel
                    .reload
                    .map(|reload| {
                        view! {
                            <button class="icon-button" title=reload.label.clone() on:click=shell.on(&reload)>
                                {icons::reload()}
                            </button>
                        }
                    })}
                <button
                    class="icon-button"
                    title=panel.close.label.clone()
                    on:click=shell.on(&panel.close)
                >
                    {icons::close()}
                </button>
            </header>
            <div class="panel-body">{content(panel.content)}</div>
        </aside>
    }
}

fn content(content: Content) -> AnyView {
    match content {
        Content::Diff(diff) => loaded(diff, |diff| diff::diff(diff).into_any()),
        Content::Files(files) => loaded(files, |files| {
            list(files, "No files are attached", file).into_any()
        }),
        Content::Preview(previews) => loaded(previews, |previews| {
            list(previews, "No demo is running", preview).into_any()
        }),
        Content::Pr(prs) => list(prs, "No PR is linked", pr).into_any(),
        Content::Unavailable(reason) => note(reason).into_any(),
    }
}

fn loaded<T>(loadable: Loadable<T>, show: impl FnOnce(T) -> AnyView) -> AnyView {
    match loadable {
        Loadable::Loading => note("Loading".to_owned()).into_any(),
        Loadable::Loaded(value) => show(value),
        Loadable::Failed(reason) => view! { <p class="callout">{reason}</p> }.into_any(),
    }
}

fn list<T, V: IntoView>(rows: Vec<T>, empty: &'static str, show: fn(T) -> V) -> impl IntoView {
    match rows.is_empty() {
        true => note(empty.to_owned()).into_any(),
        false => view! { <ul class="panel-list">{rows.into_iter().map(show).collect_view()}</ul> }
            .into_any(),
    }
}

fn note(text: String) -> impl IntoView {
    view! { <p class="panel-note">{text}</p> }
}

fn file(file: FileRow) -> impl IntoView {
    view! {
        <li class="panel-row">
            <p class="panel-row-title mono">{file.name}</p>
            <p class="panel-row-note">{file.title} " " {file.size} " · " {file.added}</p>
        </li>
    }
}

fn preview(preview: PreviewRow) -> impl IntoView {
    let place = [preview.url, preview.machine]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    view! {
        <li class="panel-row">
            <p class="panel-row-title">{preview.name} <span class="chip">{preview.kind}</span></p>
            <p class="panel-row-note mono">{place}</p>
            {preview.failure.map(|failure| view! { <p class="callout">{failure}</p> })}
            {preview.open.map(|action| view! { <ActionButton action /> })}
        </li>
    }
}

fn pr(pr: PrCard) -> impl IntoView {
    let checks = &pr.checks;
    let counts = [
        (checks.passed, "passed", "tone-success"),
        (checks.failed, "failed", "tone-danger"),
        (checks.pending, "pending", "tone-active"),
        (checks.other, "other", "tone-muted"),
    ];
    let counts = (counts.into_iter())
        .filter(|(count, ..)| *count > 0)
        .map(|(count, name, tone)| view! { <span class=format!("chip {tone}")>{count} " " {name}</span> })
        .collect_view();
    let notes = (pr.checks.failures.into_iter())
        .chain(pr.conflict)
        .chain(pr.errors);
    view! {
        <li class="panel-row">
            <p class="panel-row-title">
                <span class=format!("pr-badge {}", pr_class(pr.state))>
                    {icons::pull_request()} {pr.number}
                </span>
                {pr.title}
            </p>
            <p class="panel-row-note">{pr.checks.summary} " " {counts}</p>
            {notes.map(|note| view! { <p class="callout">{note}</p> }).collect_view()}
            <ActionButton action=pr.open />
        </li>
    }
}
