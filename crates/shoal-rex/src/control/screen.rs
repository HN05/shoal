use serde::Deserialize;
use serde_json::{Value, json};

use super::Control;
use crate::{BlockId, BlockRef, Error, Result, SessionId};

/// The server lowers a larger `max_bytes` to this.
const PART_BYTES: usize = 983_040;

#[derive(Deserialize)]
struct Formatted {
    content: String,
    #[serde(default)]
    id: Option<u64>,
}

#[derive(Deserialize)]
struct Part {
    id: u64,
    data: String,
    eof: bool,
}

#[derive(Deserialize)]
struct Resolved {
    #[serde(default)]
    results: Option<Vec<Resolution>>,
}

#[derive(Deserialize)]
struct Resolution {
    status: String,
    #[serde(default)]
    target: Option<Target>,
}

#[derive(Deserialize)]
struct Target {
    #[serde(default)]
    session_id: Option<SessionId>,
}

impl Control {
    /// The terminal's screen and scrollback as escape sequences that draw them, with the cursor,
    /// the modes and keyboard protocols programs turned on, and the rest of the state a program's
    /// later output relies on. While the alternate screen shows, only that screen. Leaves out the
    /// palette and working directory, which would outlast the view in the terminal that shows it.
    pub async fn screen(&self, block: &BlockRef) -> Result<String> {
        let args = json!({
            "format": "vt",
            "max_bytes": PART_BYTES,
            "extra_charsets": true,
            "extra_cursor": true,
            "extra_hyperlink": true,
            "extra_keyboard": true,
            "extra_kitty_keyboard": true,
            "extra_modes": true,
            "extra_protection": true,
            "extra_scrolling_region": true,
            "extra_style": true,
            "extra_tabstops": true,
        });
        let first: Formatted = self.terminal_method(block, "format", args).await?;
        let mut content = first.content;
        let Some(mut id) = first.id else {
            return Ok(content);
        };
        loop {
            let args = json!({ "id": id, "offset": content.len(), "max_bytes": PART_BYTES });
            let part: Part = self.terminal_method(block, "blob_read", args).await?;
            if part.data.is_empty() && !part.eof {
                return Err(Error::protocol("blob_read returned no data before the end"));
            }
            id = part.id;
            content.push_str(&part.data);
            if part.eof {
                return Ok(content);
            }
        }
    }

    /// The session that holds `block` now, which changes when Rex moves its window to another
    /// session. None once the block is closed or closing.
    pub async fn session_of(&self, block: &BlockId) -> Result<Option<SessionId>> {
        let payload = json!({ "kinds": ["session"], "queries": [block] });
        let reply: super::Reply<Value> = self.call("target.resolve", payload).await?;
        resolved_session(reply.value)
    }
}

fn resolved_session(value: Value) -> Result<Option<SessionId>> {
    let resolved: Resolved = serde_json::from_value(value)
        .map_err(|error| Error::protocol(format!("invalid target.resolve result: {error}")))?;
    let result = resolved.results.unwrap_or_default().into_iter().next();
    let Some(result) = result.filter(|result| result.status == "resolved") else {
        return Ok(None);
    };
    match result.target.and_then(|target| target.session_id) {
        Some(session) => Ok(Some(session)),
        None => Err(Error::protocol("target.resolve named no session")),
    }
}

#[cfg(test)]
mod tests;
