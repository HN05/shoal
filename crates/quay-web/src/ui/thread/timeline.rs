//! The timeline: what was said and what the agent did, oldest first, kept
//! at its end while the user reads there.
use leptos::{html::Div, prelude::*};
use quay_core::views::{
    status::Status,
    thread::{Author, Content, Said, TimelineItem},
};

use super::{thread, work};
use crate::{
    markdown,
    ui::shell::{Shell, fingerprint},
};

/// How far from its end the user may have scrolled a timeline for it to
/// still follow what arrives.
const FOLLOWS_WITHIN_PIXELS: i32 = 120;

#[component]
pub fn Timeline() -> impl IntoView {
    let shell = Shell::expect();
    let items = shell.memo(|screen| {
        thread(screen)
            .map(|view| view.timeline.clone())
            .unwrap_or_default()
    });
    let scroller = NodeRef::<Div>::new();
    let follows = StoredValue::new(true);
    let on_scroll = move |_| {
        if let Some(scroller) = scroller.get() {
            follows.set_value(from_end(&scroller) < FOLLOWS_WITHIN_PIXELS);
        }
    };
    Effect::new(move |_| {
        items.track();
        let Some(scroller) = scroller.get() else {
            return;
        };
        if follows.get_value() {
            request_animation_frame(move || scroller.set_scroll_top(scroller.scroll_height()));
        }
    });
    view! {
        <div class="timeline" node_ref=scroller on:scroll=on_scroll>
            <div class="column">
                <For
                    each=move || items.get()
                    key=fingerprint
                    children=|item| {
                        let time = item.time.clone();
                        view! { <article class="item" title=time>{content(item)}</article> }
                    }
                />
                <Working />
                <SessionLost />
            </div>
        </div>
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
            <details class="thinking">
                <summary>"Thought"</summary>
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
