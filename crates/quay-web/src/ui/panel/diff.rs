//! A workspace's diff: each file with its hunks and numbered lines.
use leptos::prelude::*;
use quay_core::views::panel::{DiffFile, DiffLine, DiffView, Hunk, LineKind};

pub fn diff(diff: DiffView) -> impl IntoView {
    view! {
        <p class="panel-note">{diff.summary}</p>
        {diff.files.into_iter().map(file).collect_view()}
    }
}

fn file(file: DiffFile) -> impl IntoView {
    let renamed = file
        .old_path
        .map(|old| view! { <span class="diff-old-path">{old} " → "</span> });
    view! {
        <details class="diff-file" open>
            <summary>
                <span class="diff-path">{renamed} {file.path}</span>
                <span class="diff-added">"+" {file.added}</span>
                <span class="diff-removed">"−" {file.removed}</span>
            </summary>
            {file.binary.then(|| view! { <p class="panel-note">"Binary file"</p> })}
            {file.hunks.into_iter().map(hunk).collect_view()}
        </details>
    }
}

fn hunk(hunk: Hunk) -> impl IntoView {
    view! {
        <div class="hunk">
            <p class="hunk-head">{hunk.header}</p>
            {hunk.lines.into_iter().map(line).collect_view()}
        </div>
    }
}

fn line(line: DiffLine) -> impl IntoView {
    let class = match line.kind {
        LineKind::Context => "diff-line",
        LineKind::Added => "diff-line diff-line-added",
        LineKind::Removed => "diff-line diff-line-removed",
    };
    view! {
        <div class=class>
            <span class="diff-number">{line.old}</span>
            <span class="diff-number">{line.new}</span>
            <span class="diff-text">{line.text}</span>
        </div>
    }
}
