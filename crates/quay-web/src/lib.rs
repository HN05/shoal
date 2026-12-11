//! Quay's web client: it lays the core's view models out with Leptos and
//! sends what the user does back as messages. `docs/design/quay.md`
//! describes Quay.
mod browser;
pub mod client;
mod markdown;
pub mod sample;
mod ui;

/// Draw the client into the page's body.
pub fn mount() {
    leptos::mount::mount_to_body(ui::App);
}
