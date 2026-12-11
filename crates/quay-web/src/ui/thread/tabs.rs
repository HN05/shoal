//! A space's threads as tabs beside its agent's session.
use leptos::prelude::*;
use quay_core::views::thread::{Content, ThreadTab, TimelineItem};
use shoal_protocol::item_numbers::ItemNumber;

use super::thread;
use crate::ui::shell::Shell;

/// A part of a thread view that shows on its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    /// The agent's session, with the messages to the agent.
    #[default]
    Session,
    /// One of the space's threads.
    Thread(ItemNumber),
}

impl Tab {
    /// Whether this tab shows `item`.
    pub fn shows(self, item: &TimelineItem) -> bool {
        let said_in = match &item.content {
            Content::Said(said) => said.thread,
            _ => None,
        };
        match self {
            Self::Session => said_in.is_none(),
            Self::Thread(number) => said_in == Some(number),
        }
    }
}

/// The tab a user picked, with the number of the space they picked it in.
type Picked = Option<(String, Tab)>;

/// The tab to show of the space numbered `space`, which lists `threads`:
/// the one `picked` in that space while it still lists it, else the
/// session.
fn shown(space: &str, threads: &[ThreadTab], picked: &Picked) -> Tab {
    match picked {
        Some((picked_in, Tab::Thread(number)))
            if picked_in == space && threads.iter().any(|tab| tab.thread == *number) =>
        {
            Tab::Thread(*number)
        }
        _ => Tab::Session,
    }
}

/// Which tab the thread view shows.
#[derive(Clone, Copy)]
pub struct Tabs {
    picked: RwSignal<Picked>,
    pub shown: Memo<Tab>,
}

impl Tabs {
    pub fn new(shell: Shell) -> Self {
        let picked = RwSignal::new(Picked::None);
        let shown = shell.memo(move |screen| {
            let picked = picked.get();
            thread(screen)
                .map(|view| self::shown(&view.header.number, &view.threads, &picked))
                .unwrap_or_default()
        });
        Self { picked, shown }
    }

    pub fn expect() -> Self {
        expect_context()
    }

    fn pick(self, space: String, tab: Tab) {
        self.picked.set(Some((space, tab)));
    }
}

/// The tabs of a space with threads; nothing for one whose session is all
/// there is to show.
#[component]
pub fn TabBar() -> impl IntoView {
    let shell = Shell::expect();
    let listed = shell.memo(|screen| {
        thread(screen)
            .filter(|view| !view.threads.is_empty())
            .map(|view| (view.header.number.clone(), view.threads.clone()))
    });
    view! {
        {move || {
            listed
                .get()
                .map(|(space, threads)| {
                    view! {
                        <nav class="tabs thread-tabs">
                            {tab(space.clone(), Tab::Session, "Session")}
                            {threads
                                .into_iter()
                                .map(|thread| thread_tab(space.clone(), thread))
                                .collect_view()}
                        </nav>
                    }
                })
        }}
    }
}

fn thread_tab(space: String, thread: ThreadTab) -> impl IntoView {
    let label = view! {
        {thread.waits.then(|| view! { <span class="tab-waits" title="Waits for you"></span> })}
        <span class="tab-number">{thread.number}</span>
        <span class="tab-title" class:resolved=thread.resolved>{thread.title}</span>
    };
    tab(space, Tab::Thread(thread.thread), label)
}

fn tab(space: String, tab: Tab, label: impl IntoView + 'static) -> impl IntoView {
    let tabs = Tabs::expect();
    view! {
        <button
            class="tab"
            class:selected=move || tabs.shown.get() == tab
            on:click=move |_| tabs.pick(space.clone(), tab)
        >
            {label}
        </button>
    }
}

#[cfg(test)]
mod tests;
