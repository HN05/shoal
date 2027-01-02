use anyhow::{Context as _, Result};

/// The task `--prompt` gives an agent.
pub(super) fn read(text: &str) -> Result<String> {
    match text {
        "-" => std::io::read_to_string(std::io::stdin().lock())
            .context("read --prompt from standard input"),
        _ => Ok(text.to_owned()),
    }
}
