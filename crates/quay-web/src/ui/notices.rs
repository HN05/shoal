//! The notices: what the client tells the user apart from any thread, such
//! as why the daemon refused a write.
use leptos::prelude::*;
use quay_core::views::NoticeView;

use super::{icons, shell::Shell};

#[component]
pub fn Notices() -> impl IntoView {
    let shell = Shell::expect();
    let notices = shell.shown(|screen| screen.notices.clone());
    view! {
        <div class="notices" aria-live="polite">
            {move || notices.get().value.into_iter().map(notice).collect_view()}
        </div>
    }
}

fn notice(notice: NoticeView) -> impl IntoView {
    let shell = Shell::expect();
    view! {
        <div class="notice">
            <div class="notice-text">
                <p class="notice-title">{notice.title}</p>
                <p class="notice-detail">{notice.detail}</p>
                {notice.kept.map(|kept| view! { <pre class="notice-kept">{kept.text().to_owned()}</pre> })}
            </div>
            <button
                class="icon-button"
                title=notice.dismiss.label.clone()
                on:click=shell.on(&notice.dismiss)
            >
                {icons::close()}
            </button>
        </div>
    }
}
