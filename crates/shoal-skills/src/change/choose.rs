//! Which source a change writes to, of the sources that could take it.
use anyhow::{Result, bail};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    Source(String),
    /// Several could, and none is the default: the caller names one.
    Ask(Vec<String>),
}

/// The source of `candidates` to write: the one `requested` names, else
/// the only one, else `default` where it is a candidate. `what` names the
/// candidates in a refusal, such as "sources with a skills table".
pub(crate) fn choose(
    candidates: Vec<String>,
    requested: Option<&str>,
    default: Option<&str>,
    what: &str,
) -> Result<Choice> {
    if candidates.is_empty() {
        bail!("there are no {what}");
    }
    if let Some(requested) = requested {
        if !candidates.iter().any(|candidate| candidate == requested) {
            bail!(
                "{requested} is none of the {what}: {}",
                candidates.join(", ")
            );
        }
        return Ok(Choice::Source(requested.to_owned()));
    }
    if let [only] = candidates.as_slice() {
        return Ok(Choice::Source(only.clone()));
    }
    match default.filter(|default| candidates.iter().any(|candidate| candidate == default)) {
        Some(default) => Ok(Choice::Source(default.to_owned())),
        None => Ok(Choice::Ask(candidates)),
    }
}

#[cfg(test)]
mod tests;
