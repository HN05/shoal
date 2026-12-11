//! Markdown an agent or a user wrote, as HTML that is safe to put in the
//! page: it runs no script, loads nothing and opens only web and mail links.
use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd, html::push_html};

pub fn to_html(markdown: &str) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut links = Vec::new();
    let events = Parser::new_ext(markdown, options).map(|event| match event {
        Event::Html(html) | Event::InlineHtml(html) => Event::Text(html),
        Event::Start(Tag::Link { dest_url, .. }) | Event::Start(Tag::Image { dest_url, .. }) => {
            let opens = opens(&dest_url);
            links.push(opens);
            match opens {
                true => Event::Html(anchor(&dest_url)),
                false => Event::Text(CowStr::Borrowed("")),
            }
        }
        Event::End(TagEnd::Link | TagEnd::Image) => match links.pop() {
            Some(true) => Event::Html(CowStr::Borrowed("</a>")),
            _ => Event::Text(CowStr::Borrowed("")),
        },
        event => event,
    });
    let mut html = String::new();
    push_html(&mut html, events);
    html
}

/// Whether a link to `url` opens: only an address of the web or of mail
/// does, never one that runs script, such as `javascript:`.
fn opens(url: &str) -> bool {
    let url = url.trim_start().to_ascii_lowercase();
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
}

fn anchor(url: &str) -> CowStr<'static> {
    let href = attribute_text(url);
    format!(r#"<a href="{href}" target="_blank" rel="noopener noreferrer">"#).into()
}

/// `text` as it stands inside a quoted HTML attribute.
fn attribute_text(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests;
