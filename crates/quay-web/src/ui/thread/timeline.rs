//! The timeline: what was said and what the agent did, oldest first, kept
//! at its end while the user reads there.
use leptos::{ev, html::Div, prelude::*};
use quay_core::views::{
    status::Status,
    thread::{Author, Content, EarlierSession, Said, ThreadView, TimelineItem},
};

use super::{
    tabs::{Tab, Tabs},
    thread, work,
};
use crate::{
    browser, markdown,
    ui::shell::{Shell, fingerprint},
};

/// How far from its end the user may have scrolled a timeline for it to
/// still follow what arrives.
const FOLLOWS_WITHIN_PIXELS: i32 = 120;

#[component]
pub fn Timeline() -> impl IntoView {
    let shell = Shell::expect();
    let tabs = Tabs::expect();
    let items = shell.memo(move |screen| {
        let tab = tabs.shown.get();
        let Some(view) = thread(screen) else {
            return Vec::new();
        };
        (view.timeline.iter().filter(|item| tab.shows(item)).cloned()).collect()
    });
    let shown = shell.memo(move |screen| {
        thread(screen).map(|view| (view.header.number.clone(), tabs.shown.get()))
    });
    let session = move || tabs.shown.get() == Tab::Session;
    let scroller = NodeRef::<Div>::new();
    let on_scroll = keep_at_end(scroller, items, shown);
    view! {
        <div class="timeline" class:in-thread=move || !session() node_ref=scroller on:scroll=on_scroll>
            <div class="column">
                <Show when=session>
                    <Earlier />
                </Show>
                <For
                    each=move || items.get()
                    key=fingerprint
                    children=|item| {
                        let time = item.time.clone();
                        view! { <article class="item" title=time>{content(item)}</article> }
                    }
                />
                <Show when=session>
                    <Working />
                    <SessionLost />
                    <Empty shown=items />
                </Show>
            </div>
        </div>
    }
}

/// Keeps `scroller` at its end while the user reads there: when `items`
/// change, when the scroller changes size, as it does with the window and
/// with what shows below it, and from the end again when something else is
/// `shown`. Returns what the scroller runs on a scroll.
fn keep_at_end<Shown>(
    scroller: NodeRef<Div>,
    items: Memo<Vec<TimelineItem>>,
    shown: Memo<Shown>,
) -> impl Fn(ev::Event) + 'static
where
    Shown: Clone + PartialEq + Send + Sync + 'static,
{
    let follows = StoredValue::new(true);
    let follow = move || {
        let Some(scroller) = scroller.get() else {
            return;
        };
        if follows.get_value() {
            request_animation_frame(move || scroller.set_scroll_top(scroller.scroll_height()));
        }
    };
    Effect::new(move |before: Option<Shown>| {
        items.track();
        let now = shown.get();
        if before.as_ref() != Some(&now) {
            follows.set_value(true);
        }
        follow();
        now
    });
    let watch = StoredValue::new_local(None);
    Effect::new(move |_| {
        if let Some(scroller) = scroller.get() {
            watch.set_value(browser::on_resize(&scroller, follow));
        }
    });
    move |_| {
        if let Some(scroller) = scroller.get() {
            follows.set_value(from_end(&scroller) < FOLLOWS_WITHIN_PIXELS);
        }
    }
}

/// How far `scroller` is scrolled from its end.
fn from_end(scroller: &web_sys::HtmlDivElement) -> i32 {
    scroller.scroll_height() - scroller.scroll_top() - scroller.client_height()
}

fn content(item: TimelineItem) -> AnyView {
    match item.content {
        Content::Said(said) => self::said(said).into_any(),
        Content::Prompt(text) => view! { <div class="bubble">{text}</div> }.into_any(),
        Content::Reply(text) => {
            view! { <div class="reply md" inner_html=markdown::to_html(&text)></div> }.into_any()
        }
        Content::Thinking(text) => view! {
            <details class="work thinking">
                <summary class="work-head">
                    <span class="work-mark"></span>
                    <span class="work-verb">"Thought"</span>
                </summary>
                <p>{text}</p>
            </details>
        }
        .into_any(),
        Content::Error(message) => view! { <p class="callout">{message}</p> }.into_any(),
        Content::Work(work) => work::work(work).into_any(),
    }
}

fn said(said: Said) -> impl IntoView {
    let context = said
        .context
        .map(|context| view! { <span class="said-context">{context}</span> });
    match said.author {
        Author::User => view! {
            <div class="said-user" class:pending=said.pending>
                {context}
                <div class="bubble">{said.text}</div>
            </div>
        }
        .into_any(),
        Author::Space(name) => post(name, context, &said.text).into_any(),
        Author::Shoal => post("Shoal".to_owned(), context, &said.text).into_any(),
    }
}

fn post(author: String, context: Option<impl IntoView>, text: &str) -> impl IntoView {
    view! {
        <div class="post">
            <p class="post-head"><span class="post-author">{author}</span> {context}</p>
            <div class="md" inner_html=markdown::to_html(text)></div>
        </div>
    }
}

/// What reads the page before the timeline's first item, while the
/// timeline does not hold the start of the agent's session.
#[component]
fn Earlier() -> impl IntoView {
    let shell = Shell::expect();
    let earlier = shell.shown(|screen| thread(screen).and_then(|view| view.earlier.clone()));
    let show = move |earlier: EarlierSession| {
        let label = match earlier.reading {
            true => "Reading earlier…",
            false => "Show earlier",
        };
        let read = earlier.read;
        view! {
            <div class="earlier">
                {earlier.failure.map(|failure| view! { <p class="callout">{failure}</p> })}
                <button class="button" disabled=earlier.reading on:click=move |_| shell.send(read.clone())>
                    {label}
                </button>
            </div>
        }
    };
    view! { {move || earlier.get().value.map(show)} }
}

/// The line that says the agent works, with the progress line it set.
#[component]
fn Working() -> impl IntoView {
    let shell = Shell::expect();
    let working = shell.memo(|screen| {
        let header = &thread(screen)?.header;
        (header.status == Status::Working).then(|| header.progress.clone().unwrap_or_default())
    });
    view! {
        {move || {
            working
                .get()
                .map(|progress| {
                    view! {
                        <p class="working">
                            <span class="working-label">"Working"</span>
                            <span class="working-progress">{progress}</span>
                        </p>
                    }
                })
        }}
    }
}

/// What a session with nothing in it says, in place of a blank page.
#[component]
fn Empty(shown: Memo<Vec<TimelineItem>>) -> impl IntoView {
    let shell = Shell::expect();
    let hint = shell.memo(move |screen| empty_hint(thread(screen)?, &shown.read()));
    view! { {move || hint.get().map(|hint| view! { <p class="timeline-empty">{hint}</p> })} }
}

/// A working agent's line already says what happens.
fn empty_hint(view: &ThreadView, shown: &[TimelineItem]) -> Option<&'static str> {
    let blank = shown.is_empty() && view.earlier.is_none() && view.session_lost.is_none();
    match view.header.status {
        _ if !blank => None,
        Status::Working => None,
        Status::Queued => Some("The agent starts when the agent queue reaches it."),
        _ => Some("Nothing here yet. What you and the agent write shows here."),
    }
}

#[component]
fn SessionLost() -> impl IntoView {
    let shell = Shell::expect();
    let lost = shell.memo(|screen| thread(screen).and_then(|view| view.session_lost.clone()));
    view! {
        {move || {
            lost.get()
                .map(|reason| view! { <p class="callout">"The agent's session is not showing: " {reason}</p> })
        }}
    }
}

#[cfg(test)]
mod tests;
