//! Which check on a PR's head a name given on the command line selects: its
//! full name, or a short form the forge's decorations leave out.
use anyhow::{Result, bail};

use crate::ci::{checks::Checks, push_new};

/// The full name of the check among `names` that `wanted` selects: the one
/// of that exact name, else the one check `backend` gives `wanted` as a
/// short form of. A short form of several checks, or of none, is refused
/// with the names a caller can give instead.
pub(crate) fn select_check<'a>(
    backend: &impl Checks,
    names: impl IntoIterator<Item = &'a str>,
    wanted: &str,
) -> Result<&'a str> {
    let mut distinct = Vec::new();
    for name in names {
        push_new(&mut distinct, name);
    }
    if let Some(exact) = distinct.iter().find(|name| **name == wanted) {
        return Ok(exact);
    }
    let short: Vec<&str> = (distinct.iter().copied())
        .filter(|name| backend.short_check_names(name).iter().any(|s| s == wanted))
        .collect();
    match short.as_slice() {
        [one] => Ok(one),
        [] if distinct.is_empty() => {
            bail!("check {wanted} was not found on the PR's current head, which has no checks")
        }
        [] => bail!(
            "check {wanted} was not found on the PR's current head; its checks are: {}",
            distinct.join(", ")
        ),
        several => bail!(
            "check {wanted} names several checks on the PR's current head; name one of: {}",
            several.join(", ")
        ),
    }
}

#[cfg(test)]
mod tests;
