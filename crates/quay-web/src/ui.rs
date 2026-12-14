//! The page: the core's screen laid out as T3 Code lays its own out, with
//! what only this client holds, such as whether the sidebar shows.
mod draft;
mod icons;
mod items;
mod notices;
mod palette;
mod panel;
mod removal;
mod settings;
mod shell;
mod sidebar;
mod thread;

use leptos::prelude::*;
use quay_core::views::Main;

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
    palette::bind_keys(shell);
    view! {
        <div
            class="app"
            class:nav-hidden=move || shell.nav_hidden.get()
            class:nav-sheet=move || shell.nav_sheet.get()
        >
            <sidebar::Sidebar />
            <div class="scrim" on:click=move |_| shell.nav_sheet.set(false)></div>
            <MainPane />
            <panel::Panel />
            <settings::Settings />
            <removal::Removal />
            <palette::Palette />
            <notices::Notices />
        </div>
    }
}

/// What tells the main view's subject apart from another, so a change of
/// its content redraws only what changed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Subject {
    Empty,
    Thread(String),
    Draft(String),
    Items(String),
}

fn subject(main: &Main) -> Subject {
    match main {
        Main::Empty => Subject::Empty,
        Main::Thread(view) => Subject::Thread(view.space.to_string()),
        Main::Draft(view) => Subject::Draft(view.project.clone()),
        Main::Items(view) => Subject::Items(view.repository.clone()),
    }
}

#[component]
fn MainPane() -> impl IntoView {
    let shell = Shell::expect();
    let shown = shell.memo(|screen| subject(&screen.main));
    view! {
        <main class="main">
            {move || match shown.get() {
                Subject::Empty => view! { <Empty /> }.into_any(),
                Subject::Thread(_) => view! { <thread::Thread /> }.into_any(),
                Subject::Draft(_) => view! { <draft::Draft /> }.into_any(),
                Subject::Items(_) => view! { <items::Items /> }.into_any(),
            }}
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
