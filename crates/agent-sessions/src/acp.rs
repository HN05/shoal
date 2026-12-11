//! The session file `<session>.jsonl` that Shoal's execution wrapper writes
//! for an agent it serves over the Agent Client Protocol. Each line is a
//! message of the conversation by its ACP `method`: a request or
//! notification with its `params`, or the answer to a prompt with its
//! `result` or `error`.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde_json::Value;

use crate::{
    Body, EventKind, Framing, Record, TokenUsage, Tool,
    json::{Json, content, is_untold},
};

/// Updates that carry nothing the events tell, such as the agent's plan,
/// which Shoal reports as progress steps, or its context's size.
const QUIET_UPDATES: &[&str] = &[
    "available_commands_update",
    "config_option_update",
    "current_mode_update",
    "plan",
    "plan_removed",
    "plan_update",
    "session_info_update",
    "usage_update",
];

/// The format of the session file of an agent served over ACP.
#[derive(Debug, Default)]
pub struct Acp {
    /// The tool calls of each file whose end it has not read, by their ID.
    calls: HashMap<PathBuf, HashMap<String, Call>>,
    /// The session's tokens so far, as each file's last answer to a prompt
    /// told them.
    totals: HashMap<PathBuf, TokenUsage>,
}

/// What the updates of a tool call said so far. Each update holds only what
/// changed: an agent may announce a call before it knows the call's input,
/// and give its output before an update that only ends it.
#[derive(Debug, Default)]
struct Call {
    /// The name to tell it by, once it read the update that announces it.
    name: Option<String>,
    /// Whether its event was made.
    told: bool,
    /// Its latest output.
    output: Option<Output>,
}

/// A call's output: its body, and the items of its content that hold no
/// text, such as a diff.
#[derive(Debug)]
struct Output {
    body: Body,
    others: Vec<Value>,
}

impl Tool for Acp {
    fn framing(&self, file: &Path) -> Framing {
        match file
            .extension()
            .is_some_and(|extension| extension == "jsonl")
        {
            true => Framing::Lines,
            false => Framing::Ignored,
        }
    }

    fn record(&mut self, file: &Path, record: &Json) -> Record {
        let timestamp = record.string("timestamp");
        let method = record.string("method").unwrap_or_default();
        let events = match (method.as_str(), record.get("params")) {
            ("session/prompt", Some(prompt)) => Some(
                content(prompt.get("prompt").as_ref()).told(|text| EventKind::UserMessage { text }),
            ),
            ("session/prompt", None) => self.answer(file, record),
            ("session/update", Some(notification)) => {
                (notification.get("update")).and_then(|update| self.update(file, &update))
            }
            _ => None,
        };
        let events = events.unwrap_or_else(|| {
            vec![EventKind::Other {
                record: record.value(),
            }]
        });
        Record { timestamp, events }
    }

    fn reset(&mut self, file: &Path) {
        self.calls.remove(file);
        self.totals.remove(file);
    }
}

impl Acp {
    /// The events of the answer to a prompt: an error the agent answered
    /// with, or the tokens the turn used where the agent tells them.
    fn answer(&mut self, file: &Path, record: &Json) -> Option<Vec<EventKind>> {
        if let Some(error) = record.get("error") {
            let message = error.string("message").unwrap_or_default();
            let message = match error.get("code") {
                Some(code) => format!("{message} (error {})", code.raw()),
                None => message,
            };
            return Some(vec![EventKind::Error { message }]);
        }
        let result = record.get("result")?;
        let Some(usage) = result.get("usage").filter(Json::is_object) else {
            return Some(Vec::new());
        };
        let totals = session_totals(&usage);
        let turn = turn_usage(self.totals.get(file), &totals);
        self.totals.insert(file.to_owned(), totals);
        Some(vec![EventKind::Usage(turn)])
    }

    /// The events of a `session/update`, none when it does not recognise
    /// it.
    fn update(&mut self, file: &Path, update: &Json) -> Option<Vec<EventKind>> {
        let events = match update.string("sessionUpdate").unwrap_or_default().as_str() {
            "user_message_chunk" => chunk(update, |text| EventKind::UserMessage { text }),
            "agent_message_chunk" => chunk(update, |text| EventKind::AssistantText { text }),
            "agent_thought_chunk" => chunk(update, |text| EventKind::Thinking { text }),
            "tool_call" => self.tool_call(file, update, true),
            "tool_call_update" => self.tool_call(file, update, false),
            "subagent_update" => vec![EventKind::Subagent {
                id: update.string("sessionId").unwrap_or_default(),
                tool_call: None,
                name: update.string("title"),
                transcript: None,
                described: false,
            }],
            kind if QUIET_UPDATES.contains(&kind) => Vec::new(),
            _ => return None,
        };
        Some(events)
    }

    /// The events of what `update` says of a tool call: the call, once an
    /// update brings its input or ends it, and its result once it ends.
    /// Only a call whose announcement it read is told, so a reader that
    /// starts past that update tells only the result, never the call again.
    fn tool_call(&mut self, file: &Path, update: &Json, announces: bool) -> Vec<EventKind> {
        let id = update.string("toolCallId").unwrap_or_default();
        let status = update.string("status");
        let ended = matches!(status.as_deref(), Some("completed" | "failed"));
        let input = update.get("rawInput").filter(has_input);
        let calls = self.calls.entry(file.to_owned()).or_default();
        let call = calls.entry(id.clone()).or_default();
        if announces && call.name.is_none() {
            call.name = Some(tool_name(update));
        }
        if let Some(output) = output(update) {
            call.output = Some(output);
        }
        let mut events = Vec::new();
        if let Some(name) = &call.name
            && !call.told
            && (input.is_some() || ended)
        {
            call.told = true;
            events.push(EventKind::ToolCall {
                id: id.clone(),
                name: name.clone(),
                input: input.map_or(Body::NULL, |input| Body::input(&input)),
            });
        }
        if ended && let Some(call) = calls.remove(&id) {
            events.extend(result(call.output, id, status.as_deref() == Some("failed")));
        }
        events
    }
}

/// The events of the text of a message chunk `update`, whose content is
/// one block.
fn chunk(update: &Json, event: impl FnOnce(String) -> EventKind) -> Vec<EventKind> {
    let Some(block) = update.get("content") else {
        return Vec::new();
    };
    match block.string("text") {
        Some(text) => vec![event(text)],
        None if is_untold(&block) => Vec::new(),
        None => vec![EventKind::Other {
            record: block.value(),
        }],
    }
}

/// The name a call is told by: the tool's, else the title the agent gave
/// the call, else the call's kind.
fn tool_name(call: &Json) -> String {
    ["name", "title", "kind"]
        .iter()
        .find_map(|key| call.string(key).filter(|name| !name.is_empty()))
        .unwrap_or_default()
}

/// Whether `input` holds any: an agent may announce a call with an empty
/// object before it knows the input.
fn has_input(input: &Json) -> bool {
    !input.is_null() && input.raw() != "{}"
}

/// The output `update` gives a call: the text of its content, else its raw
/// output; none when it gives neither.
fn output(update: &Json) -> Option<Output> {
    let content = (update.get("content"))
        .filter(|content| content.items().is_some_and(|items| !items.is_empty()));
    if let Some(content) = content {
        let (body, others) = Body::output_parts(Some(&content));
        return Some(Output { body, others });
    }
    let raw = update.get("rawOutput").filter(|raw| !raw.is_null())?;
    let body = Body::small_or_preview(&raw, |raw| match raw.as_string() {
        Some(text) => Value::String(text),
        None => Value::String(raw.raw().to_owned()),
    });
    Some(Output {
        body,
        others: Vec::new(),
    })
}

/// The result of call `id`, whose latest `output` it is, then each item of
/// its content that holds no text as an other event.
fn result(output: Option<Output>, id: String, is_error: bool) -> Vec<EventKind> {
    let Output { body, others } = output.unwrap_or(Output {
        body: Body::NULL,
        others: Vec::new(),
    });
    let result = EventKind::ToolResult {
        id,
        output: body,
        is_error,
    };
    let others = others.into_iter().map(|record| EventKind::Other { record });
    std::iter::once(result).chain(others).collect()
}

/// The tokens of a session so far, as an answer to a prompt tells them:
/// ACP counts every turn's.
fn session_totals(usage: &Json) -> TokenUsage {
    TokenUsage {
        response: None,
        model: None,
        service_tier: None,
        input: usage.count("inputTokens"),
        cache_read: usage.count("cachedReadTokens"),
        cache_write: usage.count("cachedWriteTokens"),
        cache_write_1h: 0,
        output: usage.count("outputTokens"),
        reasoning: usage.count("thoughtTokens"),
    }
}

/// The tokens the turn whose answer told `totals` used: what they add to
/// `earlier`, the totals the answer before told; all of them where a count
/// fell, as when the agent counts anew in a process it started again. One
/// usage stands for all the turn's model responses, which it names
/// neither.
fn turn_usage(earlier: Option<&TokenUsage>, totals: &TokenUsage) -> TokenUsage {
    let counts = |usage: &TokenUsage| {
        [
            usage.input,
            usage.cache_read,
            usage.cache_write,
            usage.output,
            usage.reasoning,
        ]
    };
    let Some(earlier) = earlier.filter(|earlier| {
        (counts(totals).iter())
            .zip(counts(earlier))
            .all(|(now, before)| *now >= before)
    }) else {
        return totals.clone();
    };
    TokenUsage {
        input: totals.input - earlier.input,
        cache_read: totals.cache_read - earlier.cache_read,
        cache_write: totals.cache_write - earlier.cache_write,
        output: totals.output - earlier.output,
        reasoning: totals.reasoning - earlier.reasoning,
        ..TokenUsage::default()
    }
}

#[cfg(test)]
mod tests;
