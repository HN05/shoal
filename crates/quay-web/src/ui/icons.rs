//! The client's icons, each drawn on a 24 by 24 grid in the text's colour.
use leptos::prelude::*;

fn icon(shapes: &'static str) -> impl IntoView {
    view! { <svg class="icon" viewBox="0 0 24 24" aria-hidden="true" inner_html=shapes></svg> }
}

pub fn sidebar() -> impl IntoView {
    icon(r#"<rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><path d="M9.5 4.5v15"/>"#)
}

pub fn search() -> impl IntoView {
    icon(r#"<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>"#)
}

pub fn compose() -> impl IntoView {
    icon(
        r#"<path d="M12 4.5H6.5a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2V12"/><path d="m10 14 .6-3L18.8 2.8a1.7 1.7 0 0 1 2.4 2.4L13 13.4Z"/>"#,
    )
}

pub fn list() -> impl IntoView {
    icon(
        r#"<path d="M8.5 6.5h11M8.5 12h11M8.5 17.5h11"/><path d="M4.5 6.5h.01M4.5 12h.01M4.5 17.5h.01"/>"#,
    )
}

pub fn chevron() -> impl IntoView {
    icon(r#"<path d="m9 6 6 6-6 6"/>"#)
}

pub fn send() -> impl IntoView {
    icon(r#"<path d="M12 19V5"/><path d="m6 11 6-6 6 6"/>"#)
}

pub fn terminal() -> impl IntoView {
    icon(
        r#"<rect x="3.5" y="4.5" width="17" height="15" rx="2.5"/><path d="m7.5 9.5 3 2.5-3 2.5M12.5 14.5h4"/>"#,
    )
}

pub fn diff() -> impl IntoView {
    icon(r#"<path d="M6.5 3.5h7l4 4v13h-11Z"/><path d="M12 9v5M9.5 11.5h5M9.5 17h5"/>"#)
}

pub fn pull_request() -> impl IntoView {
    icon(
        r#"<circle cx="6.5" cy="6" r="2"/><circle cx="6.5" cy="18" r="2"/><circle cx="17.5" cy="18" r="2"/><path d="M6.5 8v8M17.5 16v-6a3 3 0 0 0-3-3H12"/><path d="m14 4.5-2.5 2.5 2.5 2.5"/>"#,
    )
}

pub fn branch() -> impl IntoView {
    icon(
        r#"<circle cx="7" cy="6" r="2"/><circle cx="7" cy="18" r="2"/><circle cx="17" cy="8" r="2"/><path d="M7 8v8M17 10a5 5 0 0 1-5 5H9"/>"#,
    )
}

pub fn settings() -> impl IntoView {
    icon(
        r#"<path d="M4 7.5h9M17 7.5h3M4 16.5h3M11 16.5h9"/><circle cx="15" cy="7.5" r="2"/><circle cx="9" cy="16.5" r="2"/>"#,
    )
}

pub fn close() -> impl IntoView {
    icon(r#"<path d="m6 6 12 12M18 6 6 18"/>"#)
}

pub fn trash() -> impl IntoView {
    icon(
        r#"<path d="M4.5 7h15M9.5 7V5a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v2M6.5 7l.8 11.2a2 2 0 0 0 2 1.8h5.4a2 2 0 0 0 2-1.8L17.5 7M10 11v5M14 11v5"/>"#,
    )
}

pub fn reload() -> impl IntoView {
    icon(r#"<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3"/><path d="M19.5 4.5v4h-4"/>"#)
}

pub fn check() -> impl IntoView {
    icon(r#"<path d="m5.5 12.5 4.5 4.5 8.5-10"/>"#)
}

pub fn alert() -> impl IntoView {
    icon(r#"<path d="M12 4 3.5 19h17Z"/><path d="M12 10v4M12 16.5h.01"/>"#)
}
