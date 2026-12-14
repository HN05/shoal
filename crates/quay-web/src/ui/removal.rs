//! The removal the user is asked to confirm, over everything else.
use leptos::{ev, prelude::*};
use quay_core::views::removal::RemovalView;

use super::shell::{ActionButton, Shell};

#[component]
pub fn Removal() -> impl IntoView {
    let shell = Shell::expect();
    let removal = shell.shown(|screen| screen.removal.clone());
    view! { {move || removal.get().value.map(|removal| view! { <Dialog removal /> })} }
}

/// The question while it shows. Escape keeps the thread from anywhere in
/// the page, since no field of the dialog holds the focus.
#[component]
fn Dialog(removal: RemovalView) -> impl IntoView {
    let shell = Shell::expect();
    let cancel = removal.cancel.msg.clone();
    let escape = window_event_listener(ev::keydown, move |event| {
        if event.key() == "Escape" && !event.is_composing() && !event.default_prevented() {
            shell.send(cancel.clone());
        }
    });
    on_cleanup(move || escape.remove());
    let checking = removal.confirm.is_none();
    let keep = shell.on(&removal.cancel);
    let label = removal.title.clone();
    let files = removal.changed_files.join("\n");
    view! {
        <div class="overlay" on:click=keep>
            <section
                class="dialog removal"
                role="alertdialog"
                aria-label=label
                on:click=|event| event.stop_propagation()
            >
                <header class="dialog-head">
                    <h2>{removal.title}</h2>
                </header>
                {checking.then(|| view! { <p class="removal-checking">"Checking what this removes…"</p> })}
                <ul class="removal-losses">
                    {removal.losses.iter().map(|loss| view! { <li>{with_code(loss)}</li> }).collect_view()}
                </ul>
                {(!files.is_empty()).then(|| view! { <pre class="removal-files">{files}</pre> })}
                <footer class="dialog-actions">
                    <ActionButton action=removal.cancel />
                    {removal.confirm.map(|confirm| view! { <ActionButton action=confirm /> })}
                </footer>
            </section>
        </div>
    }
}

/// `text` with what it puts between backticks as code.
fn with_code(text: &str) -> impl IntoView + use<> {
    (text.split('`').enumerate())
        .map(|(index, part)| match index % 2 {
            0 => part.to_owned().into_any(),
            _ => view! { <code>{part.to_owned()}</code> }.into_any(),
        })
        .collect_view()
}
