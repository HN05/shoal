use agent_sessions::TokenUsage;

/// What the agent's latest response used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageView {
    /// The model that made the response, as its tool names it.
    pub model: Option<String>,
    /// How many tokens the response read, which is what the agent's
    /// context holds, such as `182k`.
    pub context: String,
}

pub(crate) fn view(usage: &TokenUsage) -> UsageView {
    UsageView {
        model: usage.model.clone(),
        context: count(usage.input),
    }
}

/// `tokens` to three digits at most, such as `950`, `18k` or `1.2M`.
fn count(tokens: u64) -> String {
    match tokens {
        ..1_000 => tokens.to_string(),
        1_000..1_000_000 => format!("{}k", tokens / 1_000),
        _ => format!("{:.1}M", tokens as f64 / 1_000_000.0),
    }
}

#[cfg(test)]
mod tests;
