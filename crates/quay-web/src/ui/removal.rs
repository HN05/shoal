//! The removal the user is asked to confirm, over everything else.
use leptos::{html, prelude::*};
use quay_core::views::removal::RemovalView;

use super::shell::{ActionButton, Shell, role_class};

#[component]
pub fn Removal() -> impl IntoView {
    let shell = Shell::expect();
    let removal = shell.shown(|screen| screen.removal.clone());
    view! { {move || removal.get().value.map(|removal| view! { <Dialog removal /> })} }
}

/// The question while it shows, as a modal dialog: the browser keeps the
/// keyboard within it, starting on the button that keeps the thread, and
/// Escape keeps the thread too.
#[component]
fn Dialog(removal: RemovalView) -> impl IntoView {
    let shell = Shell::expect();
    let modal = NodeRef::<html::Dialog>::new();
    Effect::new(move |_| {
        if let Some(modal) = modal.get() {
            // A dialog the browser refuses to make modal still takes clicks.
            let _ = modal.show_modal();
        }
    });
    let keeps = removal.cancel.msg.clone();
    let escape = move |event: web_sys::Event| {
        event.prevent_default();
        shell.send(keeps.clone());
    };
    let checking = removal.confirm.is_none();
    let keep = shell.on(&removal.cancel);
    let cancel = shell.on(&removal.cancel);
    let label = removal.title.clone();
    let files = removal.changed_files.join("\n");
    view! {
        <dialog class="modal" role="alertdialog" aria-label=label node_ref=modal on:cancel=escape>
            <div class="overlay" on:click=keep>
            <section class="dialog removal" on:click=|event| event.stop_propagation()>
                <header class="dialog-head">
                    <h2>{removal.title}</h2>
                </header>
                {checking.then(|| view! { <p class="removal-checking">"Checking what this removes…"</p> })}
                <ul class="removal-losses">
                    {removal.losses.iter().map(|loss| view! { <li>{with_code(loss)}</li> }).collect_view()}
                </ul>
                {(!files.is_empty()).then(|| view! { <pre class="removal-files">{files}</pre> })}
                <footer class="dialog-actions">
                    <button class=role_class(removal.cancel.role) autofocus on:click=cancel>
                        {removal.cancel.label}
                    </button>
                    {removal.confirm.map(|confirm| view! { <ActionButton action=confirm /> })}
                </footer>
            </section>
            </div>
        </dialog>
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
