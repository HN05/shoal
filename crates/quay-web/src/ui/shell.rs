//! The handle every component sends messages through and reads the screen
//! from.
use std::fmt::Debug;

use leptos::prelude::*;
use quay_core::{
    Msg,
    effects::ShellEffect,
    views::{Action, Role, Screen},
};

use super::icons;
use crate::{browser, client::Client};

#[derive(Clone, Copy)]
pub struct Shell {
    client: StoredValue<Client, LocalStorage>,
    screen: RwSignal<Screen>,
    /// Whether a wide screen hides the sidebar.
    pub nav_hidden: RwSignal<bool>,
    /// Whether a narrow screen shows the sidebar, over the thread.
    pub nav_sheet: RwSignal<bool>,
}

impl Shell {
    pub fn new(client: Client) -> Self {
        let screen = client.screen();
        Self {
            client: StoredValue::new_local(client),
            screen: RwSignal::new(screen),
            nav_hidden: RwSignal::new(false),
            nav_sheet: RwSignal::new(false),
        }
    }

    /// The shell [`super::App`] provides.
    pub fn expect() -> Self {
        expect_context()
    }

    pub fn send(self, msg: Msg) {
        self.update(|client| client.send(msg));
    }

    /// Send `msg`, which leads to another view, and take the sidebar's
    /// sheet off that view.
    pub fn go(self, msg: Msg) {
        self.send(msg);
        self.nav_sheet.set(false);
    }

    /// Go where the palette item of `action` leads.
    pub fn run_palette_item(self, action: Msg) {
        self.update(|client| client.run_palette_item(action));
        self.nav_sheet.set(false);
    }

    fn update(self, update: impl FnOnce(&mut Client) -> Vec<ShellEffect>) {
        let effects = self.client.try_update_value(update);
        if let Some(screen) = self.client.try_with_value(Client::screen) {
            self.screen.set(screen);
        }
        effects.into_iter().flatten().for_each(browser::run);
    }

    pub fn load_settings(self) {
        if let Some(settings) = browser::stored_settings() {
            browser::apply_theme(settings.theme);
            self.send(Msg::SettingsLoaded(settings));
        }
    }

    /// Read the screen as it is now, tracking its changes.
    pub fn with<T>(self, read: impl FnOnce(&Screen) -> T) -> T {
        self.screen.with(read)
    }

    /// A part of the screen that reports a change only when it differs.
    pub fn memo<T>(self, read: impl Fn(&Screen) -> T + Send + Sync + 'static) -> Memo<T>
    where
        T: PartialEq + Send + Sync + 'static,
    {
        Memo::new(move |_| self.screen.with(&read))
    }

    /// A part of the screen whose type cannot be compared, which reports a
    /// change only when what it would show differs.
    pub fn shown<T>(self, read: impl Fn(&Screen) -> T + Send + Sync + 'static) -> Memo<Shown<T>>
    where
        T: Debug + Clone + Send + Sync + 'static,
    {
        self.memo(move |screen| Shown::new(read(screen)))
    }

    /// What a click on `action`'s control does.
    pub fn on<E>(self, action: &Action) -> impl Fn(E) + 'static + use<E> {
        let msg = action.msg.clone();
        move |_| self.send(msg.clone())
    }
}

/// A value with what tells one showing of it from another.
#[derive(Debug, Clone)]
pub struct Shown<T> {
    pub value: T,
    print: String,
}

impl<T: Debug> Shown<T> {
    pub fn new(value: T) -> Self {
        Self {
            print: fingerprint(&value),
            value,
        }
    }
}

impl<T> PartialEq for Shown<T> {
    fn eq(&self, other: &Self) -> bool {
        self.print == other.print
    }
}

/// What tells one showing of `value` from another: everything it holds.
pub fn fingerprint(value: &impl Debug) -> String {
    format!("{value:?}")
}

pub fn role_class(role: Role) -> &'static str {
    match role {
        Role::Primary => "button primary",
        Role::Normal => "button",
        Role::Destructive => "button destructive",
    }
}

/// A button that does `action`, labelled with its label.
#[component]
pub fn ActionButton(action: Action) -> impl IntoView {
    let shell = Shell::expect();
    view! {
        <button class=role_class(action.role) on:click=shell.on(&action)>
            {action.label.clone()}
        </button>
    }
}

/// The button that shows or hides the sidebar.
#[component]
pub fn NavToggle() -> impl IntoView {
    let shell = Shell::expect();
    let toggle = move |_| match browser::is_narrow() {
        true => shell.nav_sheet.update(|shown| *shown = !*shown),
        false => shell.nav_hidden.update(|hidden| *hidden = !*hidden),
    };
    view! {
        <button class="icon-button nav-toggle" title="Toggle the sidebar" on:click=toggle>
            {icons::sidebar()}
        </button>
    }
}
