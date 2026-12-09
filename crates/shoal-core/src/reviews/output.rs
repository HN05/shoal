use serde_json::Value;
use shoal_protocol::reviews::FailureReason;

use super::failure::{
    SCAN_LIMIT, classify_diagnostic, classify_envelope, classify_text, tail, truthy,
};

#[derive(Debug)]
pub struct ResultFormat {
    unparsed: fn(&str) -> Option<FailureReason>,
    failed: fn(&Value) -> Option<FailureReason>,
    structured: fn(Value) -> Result<Value, FailureReason>,
    session: fn(Option<&Value>, &str) -> Option<String>,
}

/// A usage-limit reply can come back as plain text with exit status zero.
pub static CLAUDE: ResultFormat = ResultFormat {
    unparsed: classify_text,
    failed: |raw| {
        (raw.get("is_error").is_some_and(truthy)).then_some(FailureReason::ExecutionFailed)
    },
    structured: |raw| {
        let envelope = raw.as_object().ok_or(FailureReason::InvalidOutput)?;
        match envelope.get("structured_output") {
            Some(review) if !review.is_null() => Ok(review.clone()),
            _ => envelope
                .get("result")
                .and_then(Value::as_str)
                .and_then(|result| serde_json::from_str(result).ok())
                .ok_or(FailureReason::InvalidOutput),
        }
    },
    session: |raw, _| {
        let session = raw?.as_object()?.get("session_id")?.as_str()?;
        Some(session.to_owned())
    },
};

pub static PLAIN: ResultFormat = ResultFormat {
    unparsed: |_| None,
    failed: |_| None,
    structured: Ok,
    session: |_, _| None,
};

/// Codex names its session in the header it writes to standard error.
pub(crate) static CODEX: ResultFormat = ResultFormat {
    session: |_, stderr| {
        let line = stderr
            .lines()
            .find_map(|line| line.strip_prefix("session id:"))?;
        Some(line.trim().to_owned()).filter(|session| !session.is_empty())
    },
    ..PLAIN
};

pub struct Run<'a> {
    pub success: bool,
    pub result: Option<&'a [u8]>,
    pub diagnostics: [&'a [u8]; 2],
}

pub fn outcome(format: &ResultFormat, run: &Run) -> Result<(), FailureReason> {
    checked(format, run).map(drop)
}

pub fn result(format: &ResultFormat, run: &Run) -> Result<Value, FailureReason> {
    let raw = checked(format, run)?.ok_or(FailureReason::InvalidOutput)?;
    (format.structured)(raw)
}

fn checked(format: &ResultFormat, run: &Run) -> Result<Option<Value>, FailureReason> {
    let raw = run
        .result
        .and_then(|result| serde_json::from_slice::<Value>(result).ok());
    if let Some(reason) = raw.as_ref().and_then(classify_envelope) {
        return Err(reason);
    }
    if !run.success {
        let unparsed = run.result.filter(|_| raw.is_none());
        let reason = unparsed
            .into_iter()
            .chain(run.diagnostics)
            .find_map(|stream| classify_diagnostic(&tail(stream, SCAN_LIMIT)));
        return Err(reason.unwrap_or(FailureReason::ExecutionFailed));
    }
    match raw {
        Some(raw) => match (format.failed)(&raw) {
            Some(reason) => Err(reason),
            None => Ok(Some(raw)),
        },
        None => {
            let text = run.result.map(|result| tail(result, SCAN_LIMIT));
            match text.as_deref().and_then(format.unparsed) {
                Some(reason) => Err(reason),
                None => Ok(None),
            }
        }
    }
}

pub fn session(
    format: &ResultFormat,
    result: Option<&[u8]>,
    stderr_head: &[u8],
) -> Option<shoal_ids::agent_session_ids::AgentSessionId> {
    let raw = result.and_then(|result| serde_json::from_slice::<Value>(result).ok());
    let session = (format.session)(raw.as_ref(), &String::from_utf8_lossy(stderr_head))?;
    Some(session.into())
}

#[cfg(test)]
mod tests;
