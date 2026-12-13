//! What the client asks of the browser: the shell effects, the stored
//! settings and the theme.
use leptos::{
    prelude::{document, window},
    wasm_bindgen::{JsCast as _, closure::Closure},
};
use quay_core::{
    effects::ShellEffect,
    settings::{Settings, Theme},
};

const SETTINGS_KEY: &str = "quay.settings";

pub fn run(effect: ShellEffect) {
    match effect {
        ShellEffect::OpenUrl(url) => {
            // A browser that blocks the new tab leaves nothing to recover.
            let _ = window().open_with_url_and_target(&url, "_blank");
        }
        ShellEffect::SaveSettings(settings) => {
            apply_theme(settings.theme);
            save_settings(settings);
        }
        // The web client draws no terminal and keeps no replica yet, as
        // docs/design/quay.md says.
        ShellEffect::OpenTerminal(_) | ShellEffect::Store(_) => {}
    }
}

/// The settings an earlier visit stored, if any still read.
pub fn stored_settings() -> Option<Settings> {
    let stored = storage()?.get_item(SETTINGS_KEY).ok()??;
    serde_json::from_str(&stored).ok()
}

fn save_settings(settings: Settings) {
    let (Some(storage), Ok(json)) = (storage(), serde_json::to_string(&settings)) else {
        return;
    };
    // A browser that refuses storage, as a private window may, keeps the
    // settings for this visit only.
    let _ = storage.set_item(SETTINGS_KEY, &json);
}

fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok()?
}

/// Draw the page in `theme`, which the stylesheet reads from the root
/// element.
pub fn apply_theme(theme: Theme) {
    let Some(root) = document().document_element() else {
        return;
    };
    let name = match theme {
        Theme::System => "system",
        Theme::Light => "light",
        Theme::Dark => "dark",
    };
    // Setting an attribute with a valid name cannot fail.
    let _ = root.set_attribute("data-theme", name);
}

/// Whether the user types on a screen, where Enter starts a new line and
/// only the button sends.
pub fn types_on_screen() -> bool {
    matches("(pointer: coarse)")
}

/// Whether the page is as narrow as a phone's, where `style/layout.css`
/// draws the sidebar as a sheet over the thread.
pub fn is_narrow() -> bool {
    matches("(max-width: 48rem)")
}

/// Scroll what `selector` finds in `within` into view, by as little as
/// shows it.
pub fn reveal(within: &web_sys::Element, selector: &str) {
    if let Ok(Some(found)) = within.query_selector(selector) {
        let options = web_sys::ScrollIntoViewOptions::new();
        options.set_block(web_sys::ScrollLogicalPosition::Nearest);
        found.scroll_into_view_with_scroll_into_view_options(&options);
    }
}

fn matches(media: &str) -> bool {
    (window().match_media(media).ok().flatten()).is_some_and(|query| query.matches())
}

/// Run `run` each time `element` changes size, until the returned watch
/// is dropped.
pub fn on_resize(element: &web_sys::Element, run: impl Fn() + 'static) -> Option<ResizeWatch> {
    let run = Closure::<dyn Fn()>::new(run);
    let observer = web_sys::ResizeObserver::new(run.as_ref().unchecked_ref()).ok()?;
    observer.observe(element);
    Some(ResizeWatch {
        observer,
        _run: run,
    })
}

pub struct ResizeWatch {
    observer: web_sys::ResizeObserver,
    _run: Closure<dyn Fn()>,
}

impl Drop for ResizeWatch {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}
