//! The command palette, over everything else, and the keys that reach it.
use leptos::{ev, html::Input, prelude::*};
use quay_core::{
    Msg,
    views::palette::{PaletteGroup, PaletteItem},
};

use super::{icons, shell::Shell};

/// Open the palette on Ctrl+K or Cmd+K from anywhere in the page.
pub fn bind_keys(shell: Shell) {
    let handle = window_event_listener(ev::keydown, move |event| {
        let chord = (event.ctrl_key() || event.meta_key()) && event.key().eq_ignore_ascii_case("k");
        if chord {
            event.prevent_default();
            shell.send(Msg::OpenPalette);
        }
    });
    on_cleanup(move || handle.remove());
}

#[component]
pub fn Palette() -> impl IntoView {
    let shell = Shell::expect();
    let open = shell.memo(|screen| screen.palette.is_some());
    view! { {move || open.get().then(|| view! { <Open /> })} }
}

#[component]
fn Open() -> impl IntoView {
    let shell = Shell::expect();
    let groups = shell.shown(|screen| {
        screen
            .palette
            .as_ref()
            .map(|palette| palette.groups.clone())
            .unwrap_or_default()
    });
    let query = move || {
        shell.with(|screen| {
            screen
                .palette
                .as_ref()
                .map(|it| it.query.clone())
                .unwrap_or_default()
        })
    };
    let field = NodeRef::<Input>::new();
    Effect::new(move |_| {
        if let Some(field) = field.get() {
            // A field the browser refuses to focus still takes clicks.
            let _ = field.focus();
        }
    });
    let on_key = move |event: web_sys::KeyboardEvent| {
        let act: fn(Shell) = match event.key().as_str() {
            "ArrowDown" => |shell| shell.send(Msg::MovePalette(1)),
            "ArrowUp" => |shell| shell.send(Msg::MovePalette(-1)),
            "Enter" => |shell| shell.go(Msg::RunPalette),
            "Escape" => |shell| shell.send(Msg::ClosePalette),
            _ => return,
        };
        event.prevent_default();
        act(shell);
    };
    view! {
        <div class="overlay" on:click=move |_| shell.send(Msg::ClosePalette)>
            <section class="palette" on:click=|event| event.stop_propagation()>
                <label class="palette-field">
                    {icons::search()}
                    <input
                        type="text"
                        placeholder="Search commands and threads"
                        aria-label="Search commands and threads"
                        node_ref=field
                        prop:value=query
                        on:input=move |event| shell.send(Msg::FilterPalette(event_target_value(&event)))
                        on:keydown=on_key
                    />
                </label>
                <div class="palette-results">
                    {move || {
                        let groups = groups.get().value;
                        match groups.is_empty() {
                            true => view! { <p class="palette-empty">"Nothing matches"</p> }.into_any(),
                            false => groups.into_iter().map(group).collect_view().into_any(),
                        }
                    }}
                </div>
            </section>
        </div>
    }
}

fn group(group: PaletteGroup) -> impl IntoView {
    view! {
        <section class="palette-group">
            <h3 class="section-title">{group.title}</h3>
            {group.items.into_iter().map(item).collect_view()}
        </section>
    }
}

fn item(item: PaletteItem) -> impl IntoView {
    let shell = Shell::expect();
    let action = item.action.msg;
    let run = move |_| shell.run_palette_item(action.clone());
    view! {
        <button class="palette-item" class:selected=item.selected on:click=run>
            <span class="palette-item-title">{item.title}</span>
            <span class="palette-item-subtitle">{item.subtitle}</span>
        </button>
    }
}
