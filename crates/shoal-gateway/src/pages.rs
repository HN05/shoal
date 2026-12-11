//! The pages the gateway shows in a sign-in's popup or sheet.
use shoal_protocol::devices::ClientId;

/// The page that asks `account` whether `client` may act as them, whose
/// form posts the decision with `approval` to `action`.
pub(crate) fn approval(client: &ClientId, account: &str, approval: &str, action: &str) -> String {
    let shown = shown_client(client);
    let body = format!(
        r#"<h1>Allow {client} to act as you in Shoal?</h1>
<p>You are signed in as <b>{account}</b>. {client} can then do anything you can do in Shoal, until you revoke it with <code>shoal network revoke</code>.</p>
<form method="post" action="{action}">
<input type="hidden" name="approval" value="{approval}">
<button type="submit" name="decision" value="allow">Allow</button>
<button type="submit" name="decision" value="deny">Deny</button>
</form>"#,
        client = escaped(&shown),
        account = escaped(account),
        action = escaped(action),
        approval = escaped(approval),
    );
    document("Allow access to Shoal", &body)
}

/// The page that says the sign-in cannot go on, and why.
pub(crate) fn problem(message: &str) -> String {
    let body = format!(
        "<h1>The sign-in cannot go on</h1>\n<p>{}</p>",
        escaped(message)
    );
    document("Sign-in failed", &body)
}

/// A web client by its host, as a person reads it, and a native app by its
/// ID.
fn shown_client(client: &ClientId) -> String {
    match client {
        ClientId::Origin(origin) => (origin.split_once("://"))
            .map_or(origin.as_str(), |(_, host)| host)
            .to_owned(),
        ClientId::App(app) => app.clone(),
    }
}

fn document(title: &str, body: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<style>body{{font-family:system-ui,sans-serif;max-width:32rem;margin:3rem auto;padding:0 1rem;line-height:1.5}}button{{font-size:1rem;padding:.5rem 1.25rem;margin-right:.5rem}}</style>
</head><body>
{body}
</body></html>
"#
    )
}

fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests;
