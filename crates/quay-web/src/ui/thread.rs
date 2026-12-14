//! The thread view: the selected space's header, timeline, plan, requests
//! and composer.
mod composer;
mod plan;
mod requests;
mod tabs;
mod timeline;
mod work;

use leptos::prelude::*;
use quay_core::{
    Msg,
    messages::PanelTab,
    views::{
        Action, Main, Screen,
        drawer::Drawer,
        thread::{Header, StepState, ThreadView, Toolbar, UsageView},
    },
};

pub use composer::Composer;
use tabs::{Tab, TabBar, Tabs};

use super::{
    icons,
    shell::{ActionButton, NavToggle, Shell},
    sidebar::tone_class,
};

/// The thread the main view shows, if it shows one.
fn thread(screen: &Screen) -> Option<&ThreadView> {
    match &screen.main {
        Main::Thread(view) => Some(view),
        _ => None,
    }
}

/// The class that draws a step of a plan in `state`.
fn step_class(state: StepState) -> &'static str {
    match state {
        StepState::Done => "step-done",
        StepState::Current => "step-current",
        StepState::Blocked => "step-blocked",
        StepState::Pending => "step-pending",
    }
}

#[component]
pub fn Thread() -> impl IntoView {
    let tabs = Tabs::new(Shell::expect());
    provide_context(tabs);
    let session = move || tabs.shown.get() == Tab::Session;
    view! {
        <Top />
        <TabBar />
        <timeline::Timeline />
        <TerminalDrawer />
        <div class="dock">
            <div class="column">
                <Show when=session>
                    <plan::Plan />
                </Show>
                <requests::Requests />
                <Show when=session>
                    <Composer
                        composer=|screen: &Screen| thread(screen).map(|view| view.composer.clone())
                        footer=|screen: &Screen| thread(screen)?.usage.as_ref().map(usage_line)
                    />
                </Show>
            </div>
        </div>
    }
}

/// What the agent's latest response used, as the composer's foot shows it.
fn usage_line(usage: &UsageView) -> String {
    match &usage.model {
        Some(model) => format!("{model} · {} context", usage.context),
        None => format!("{} context", usage.context),
    }
}

#[component]
fn Top() -> impl IntoView {
    let shell = Shell::expect();
    let top = shell.shown(|screen| {
        thread(screen).map(|view| {
            (
                view.header.clone(),
                view.toolbar.clone(),
                view.stale.clone(),
            )
        })
    });
    view! {
        {move || {
            top.get()
                .value
                .map(|(header, toolbar, stale)| {
                    view! {
                        {self::header(header)}
                        {self::toolbar(toolbar, stale)}
                    }
                })
        }}
    }
}

fn header(header: Header) -> impl IntoView {
    let chips = [header.agent, header.mode].into_iter().flatten();
    view! {
        <header class="topbar">
            <NavToggle />
            <div class="crumbs">
                <h1 class="crumb-title" class:pending=header.renaming>{header.title}</h1>
                <span class="crumb-number">{header.number}</span>
                <span class=format!("status {}", tone_class(header.status.tone()))>
                    <span class="status-dot"></span>
                    {header.status.label()}
                </span>
                {chips.map(|chip| view! { <span class="chip">{chip}</span> }).collect_view()}
            </div>
            <div class="topbar-actions">
                {header.actions.into_iter().map(header_action).collect_view()}
            </div>
        </header>
    }
}

fn header_action(action: Action) -> impl IntoView {
    let shell = Shell::expect();
    let icon = match &action.msg {
        Msg::OpenTerminal(_) => Some(icons::terminal().into_any()),
        Msg::OpenPanel(PanelTab::Diff) => Some(icons::diff().into_any()),
        Msg::OpenPanel(PanelTab::Pr) => Some(icons::pull_request().into_any()),
        Msg::RemoveSpace(_) => Some(icons::trash().into_any()),
        _ => None,
    };
    match icon {
        Some(icon) => view! {
            <button class="icon-button" title=action.label.clone() on:click=shell.on(&action)>
                {icon}
            </button>
        }
        .into_any(),
        None => view! { <ActionButton action /> }.into_any(),
    }
}

fn toolbar(toolbar: Toolbar, stale: Option<String>) -> impl IntoView {
    let Toolbar {
        branch,
        base,
        state,
    } = toolbar;
    let shows = branch.is_some() || base.is_some() || state.is_some() || stale.is_some();
    shows.then(|| {
        view! {
            <div class="toolbar">
                {branch
                    .map(|branch| view! { <span class="chip mono">{icons::branch()} {branch}</span> })}
                {base.map(|base| view! { <span class="toolbar-note">"builds on " {base}</span> })}
                {state.map(|state| view! { <span class="chip tone-attention">{state}</span> })}
                {stale.map(|stale| view! { <span class="chip tone-danger">{stale}</span> })}
            </div>
        }
    })
}

/// The terminal drawer. The web client draws no terminal yet, as
/// docs/design/quay.md says, so it names the terminals and says so.
#[component]
fn TerminalDrawer() -> impl IntoView {
    let shell = Shell::expect();
    let drawer = shell.shown(|screen| screen.drawer.clone());
    view! { {move || drawer.get().value.map(terminal_drawer)} }
}

fn terminal_drawer(drawer: Drawer) -> impl IntoView {
    let shell = Shell::expect();
    view! {
        <section class="drawer">
            <header class="drawer-head">
                {drawer
                    .tabs
                    .into_iter()
                    .map(|tab| {
                        view! {
                            <button class="tab" class:selected=tab.active on:click=shell.on(&tab.open)>
                                {icons::terminal()}
                                {tab.title}
                            </button>
                        }
                    })
                    .collect_view()}
                <button
                    class="icon-button drawer-close"
                    title=drawer.close.label.clone()
                    on:click=shell.on(&drawer.close)
                >
                    {icons::close()}
                </button>
            </header>
            <p class="drawer-body">
                "The web client shows no terminal yet. Attach from a terminal with "
                <code>"shoal attach"</code> "."
            </p>
        </section>
    }
}

#[cfg(test)]
mod tests;
