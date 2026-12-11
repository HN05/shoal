//! The composer: the field the user writes to an agent in, and the button
//! that sends it.
use leptos::prelude::*;
use quay_core::{Msg, views::Screen, views::thread};

use crate::{
    browser,
    ui::{icons, shell::Shell},
};

/// The composer `composer` reads from the screen, over the line `footer`
/// reads, such as what the agent's latest response used.
#[component]
pub fn Composer(
    composer: fn(&Screen) -> Option<thread::Composer>,
    footer: fn(&Screen) -> Option<String>,
) -> impl IntoView {
    let shell = Shell::expect();
    let read = move |part: fn(&thread::Composer) -> String| {
        shell.with(|screen| composer(screen).as_ref().map(part).unwrap_or_default())
    };
    let sends = move || shell.with(|screen| composer(screen).is_some_and(|it| it.send.is_some()));
    let on_key = move |event: web_sys::KeyboardEvent| {
        let sends_now = event.key() == "Enter"
            && !event.shift_key()
            && !event.is_composing()
            && !browser::types_on_screen();
        if sends_now {
            event.prevent_default();
            shell.send(Msg::SubmitComposer);
        }
    };
    view! {
        <div class="composer">
            <textarea
                class="composer-field"
                rows="1"
                placeholder=move || read(|it| it.placeholder.clone())
                prop:value=move || read(|it| it.text.clone())
                on:input=move |event| shell.send(Msg::EditComposer(event_target_value(&event)))
                on:keydown=on_key
            ></textarea>
            <div class="composer-foot">
                <span class="composer-note">
                    {move || {
                        let hint = read(|it| it.hint.clone().unwrap_or_default());
                        match hint.is_empty() {
                            true => shell.with(footer).unwrap_or_default(),
                            false => hint,
                        }
                    }}
                </span>
                <button
                    class="send"
                    title=move || read(|it| it.send.as_ref().map(|send| send.label.clone()).unwrap_or_default())
                    disabled=move || !sends()
                    on:click=move |_| shell.send(Msg::SubmitComposer)
                >
                    {icons::send()}
                </button>
            </div>
        </div>
    }
}
