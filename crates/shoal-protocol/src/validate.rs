//! Shared syntax rules for user-supplied names and free-text reasons.
use anyhow::{Result, ensure};
use shoal_ids::repository_ids::RepositoryNumber;

pub const MAX_NAME_LEN: usize = 64;
pub const MAX_REASON_LEN: usize = 256;
pub const MAX_MESSAGE_LEN: usize = 512;
pub const MAX_AGENT_MESSAGE_LEN: usize = 8 * 1024;
pub const MAX_FILE_TITLE_LEN: usize = 128;

/// Portable identifier: ASCII letters, digits, `-` or `_`, starting with a
/// letter or digit. Used for repositories, simulator profiles and other
/// names configuration and commands select by; a space's name is free text.
pub fn name(kind: &str, value: &str) -> Result<()> {
    ensure!(
        !value.is_empty()
            && value.len() <= MAX_NAME_LEN
            && value.as_bytes()[0].is_ascii_alphanumeric()
            && value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
        "{kind} names must be 1–{MAX_NAME_LEN} ASCII letters, digits, hyphens or underscores, starting with a letter or digit"
    );
    Ok(())
}

/// A repository's name: a [`name`] that [`repository_name_reads_as_name`].
pub fn repository_name(value: &str) -> Result<()> {
    name("repository", value)?;
    repository_name_reads_as_name(value)
}

/// Refuse a repository's name, given or inferred from its source, that
/// would read as its number or a selector.
pub fn repository_name_reads_as_name(value: &str) -> Result<()> {
    ensure!(
        !RepositoryNumber::selects(value),
        "a repository name made only of digits would read as a repository's number"
    );
    ensure!(
        !selector_shaped(value),
        "{value} has the shape of a selector, a lowercase prefix followed by digits, so it cannot name a repository"
    );
    Ok(())
}

/// Whether `value` has the shape of a selector, such as `r12` or `pr42`:
/// lowercase letters followed by digits. A machine or repository never
/// takes such a name, so a selector never reads as a name.
pub fn selector_shaped(value: &str) -> bool {
    let digits = value.trim_start_matches(|c: char| c.is_ascii_lowercase());
    digits.len() < value.len()
        && !digits.is_empty()
        && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// Lowercase identifier used for ports and resources, which also map onto
/// environment variables and configuration keys.
pub fn lowercase_name(kind: &str, value: &str) -> Result<()> {
    ensure!(
        !value.is_empty()
            && value.len() <= MAX_NAME_LEN
            && value.as_bytes()[0].is_ascii_lowercase()
            && value
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'-'),
        "{kind} names must start with a lowercase letter and contain only lowercase letters, digits, _ or - (max {MAX_NAME_LEN})"
    );
    Ok(())
}

/// Optional single-line explanation attached to a lease or reservation.
pub fn reason(kind: &str, value: Option<&str>) -> Result<()> {
    ensure!(
        value.is_none_or(|text| !text.trim().is_empty()
            && text.len() <= MAX_REASON_LEN
            && !text.contains(['\n', '\r'])),
        "{kind} reason must be a nonempty single line (max {MAX_REASON_LEN} bytes)"
    );
    Ok(())
}

/// Single-line text an agent sends the user; control characters would corrupt
/// terminal output and its notification escape sequences.
pub fn message(value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty()
            && value.len() <= MAX_MESSAGE_LEN
            && !value.chars().any(char::is_control),
        "messages must be a nonempty single line without control characters (max {MAX_MESSAGE_LEN} bytes)"
    );
    Ok(())
}

/// Instructions for a workspace's agents, which may span lines; other control
/// characters would corrupt the terminals that print them.
pub fn agent_message(value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty()
            && value.len() <= MAX_AGENT_MESSAGE_LEN
            && !value
                .chars()
                .any(|c| c.is_control() && c != '\n' && c != '\t'),
        "agent messages must be nonempty text without control characters other than newlines and tabs (max {MAX_AGENT_MESSAGE_LEN} bytes)"
    );
    Ok(())
}

/// What an attached file is, which listings show beside its name: a single
/// line without control characters.
pub fn file_title(value: &str) -> Result<()> {
    ensure!(
        !value.trim().is_empty()
            && value.chars().count() <= MAX_FILE_TITLE_LEN
            && !value.chars().any(char::is_control),
        "file titles must be a nonempty single line without control characters (max {MAX_FILE_TITLE_LEN} characters)"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
