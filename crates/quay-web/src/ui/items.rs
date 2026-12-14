//! A repository's open issues and PRs, to start work from.
use leptos::prelude::*;
use quay_core::views::{
    Main, Screen,
    items::{ItemRow, ItemsView},
};

use super::shell::{ActionButton, NavToggle, Shell};

fn items(screen: &Screen) -> Option<&ItemsView> {
    match &screen.main {
        Main::Items(view) => Some(view),
        _ => None,
    }
}

#[component]
pub fn Items() -> impl IntoView {
    let shell = Shell::expect();
    let shown = shell.shown(|screen| items(screen).cloned());
    view! { {move || shown.get().value.map(page)} }
}

fn page(view: ItemsView) -> impl IntoView {
    let notes = [view.error, view.stale].into_iter().flatten();
    view! {
        <header class="topbar">
            <NavToggle />
            <div class="crumbs">
                <h1 class="crumb-title">"Issues and PRs"</h1>
                <span class="chip">{view.repository}</span>
                <span class="crumb-number">{view.read}</span>
            </div>
            <div class="topbar-actions">
                <ActionButton action=view.new_thread />
            </div>
        </header>
        <div class="items">
            <div class="column">
                {notes.map(|note| view! { <p class="callout">{note}</p> }).collect_view()}
                {section("Pull requests", view.prs)}
                {section("Issues", view.issues)}
            </div>
        </div>
    }
}

fn section(title: &'static str, rows: Vec<ItemRow>) -> impl IntoView {
    (!rows.is_empty()).then(|| {
        view! {
            <section class="item-section">
                <h2 class="section-title">{title}</h2>
                <ul class="item-list">{rows.into_iter().map(row).collect_view()}</ul>
            </section>
        }
    })
}

fn row(row: ItemRow) -> impl IntoView {
    view! {
        <li class="item-row">
            <span class="item-number">{row.number}</span>
            <div class="item-main">
                <p class="item-title">
                    {row.title} {row.draft.then(|| view! { <span class="chip">"Draft"</span> })}
                    {row
                        .labels
                        .into_iter()
                        .map(|label| view! { <span class="chip">{label}</span> })
                        .collect_view()}
                </p>
                {row
                    .shoal
                    .into_iter()
                    .map(|note| view! { <p class="item-note">{note}</p> })
                    .collect_view()}
            </div>
            <div class="item-actions">
                {row.actions.into_iter().map(|action| view! { <ActionButton action /> }).collect_view()}
                {row.start.map(|action| view! { <ActionButton action /> })}
            </div>
        </li>
    }
}
