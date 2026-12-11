//! The page: the core's screen laid out as T3 Code lays its own out, with
//! what only this client holds, such as whether the sidebar shows.
mod icons;
mod shell;
mod sidebar;

use leptos::prelude::*;

pub use shell::Shell;

use crate::{browser, client::Client, sample::Sample};

#[component]
pub fn App() -> impl IntoView {
    match Sample::load() {
        Ok(sample) => view! { <Page sample /> }.into_any(),
        Err(error) => view! { <p class="fatal">{error}</p> }.into_any(),
    }
}

#[component]
fn Page(sample: Sample) -> impl IntoView {
    let (client, effects) = Client::start(sample);
    let shell = Shell::new(client);
    provide_context(shell);
    effects.into_iter().for_each(browser::run);
    shell.load_settings();
    view! {
        <div
            class="app"
            class:nav-hidden=move || shell.nav_hidden.get()
            class:nav-sheet=move || shell.nav_sheet.get()
        >
            <sidebar::Sidebar />
            <div class="scrim" on:click=move |_| shell.nav_sheet.set(false)></div>
            <MainPane />
        </div>
    }
}

#[component]
fn MainPane() -> impl IntoView {
    view! {
        <main class="main">
            <Empty />
        </main>
    }
}

#[component]
fn Empty() -> impl IntoView {
    view! {
        <header class="topbar">
            <shell::NavToggle />
        </header>
        <div class="empty">
            <p class="empty-title">"No thread selected"</p>
            <p class="empty-hint">"Pick a thread in the sidebar, or start one in a project."</p>
        </div>
    }
}
