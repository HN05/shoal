//! The settings, over everything else.
use leptos::prelude::*;
use quay_core::views::settings::{Control, SettingRow, SettingsView};

use super::{icons, shell::Shell};

#[component]
pub fn Settings() -> impl IntoView {
    let shell = Shell::expect();
    let settings = shell.shown(|screen| screen.settings.clone());
    view! { {move || settings.get().value.map(dialog)} }
}

fn dialog(settings: SettingsView) -> impl IntoView {
    let shell = Shell::expect();
    view! {
        <div class="overlay" on:click=shell.on(&settings.close)>
            <section class="dialog" on:click=|event| event.stop_propagation()>
                <header class="dialog-head">
                    <h2>"Settings"</h2>
                    <button
                        class="icon-button"
                        title=settings.close.label.clone()
                        on:click=shell.on(&settings.close)
                    >
                        {icons::close()}
                    </button>
                </header>
                {settings.rows.into_iter().map(row).collect_view()}
            </section>
        </div>
    }
}

fn row(row: SettingRow) -> impl IntoView {
    view! {
        <div class="setting">
            <div class="setting-text">
                <p class="setting-label">{row.label}</p>
                <p class="setting-description">{row.description}</p>
            </div>
            {control(row.control)}
        </div>
    }
}

fn control(control: Control) -> AnyView {
    let shell = Shell::expect();
    match control {
        Control::Toggle { on, toggle } => view! {
            <button
                class="switch"
                class:on=on
                role="switch"
                aria-checked=on.to_string()
                title=toggle.label.clone()
                on:click=shell.on(&toggle)
            >
                <span class="switch-knob"></span>
            </button>
        }
        .into_any(),
        Control::Choice { options } => view! {
            <div class="segments">
                {options
                    .into_iter()
                    .map(|option| {
                        view! {
                            <button
                                class="segment"
                                class:selected=option.selected
                                on:click=shell.on(&option.choose)
                            >
                                {option.choose.label.clone()}
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
        }
        .into_any(),
    }
}
