//! Where a new blocker is recorded besides Shoal: a dependency of the
//! space's assigned issue, a line of the "Blocked by" section of that
//! issue's body, or nowhere. `docs/design/progress.md` says why.
use anyhow::{Result, bail};

use crate::state::BlockerKind;
use shoal_forge_types::items::reference::{ItemInput, ItemRef};
use shoal_protocol::progress::{DependencyState, Recording, SectionState, ShoalOnly};

/// Where a new blocker of `kind`, which names `item` when it is an issue or
/// PR, is recorded, in a space whose `[issue] record_blockers` is `record`
/// and that links `assigned` as assigned, for the assigned issue `chosen`
/// names: an issue or PR as a dependency, a space or CI run, which no
/// dependency can name, in the issue's body. None for another kind.
/// Refuses a choice among several issues that is missing or names none of
/// them.
pub fn recording(
    kind: BlockerKind,
    item: Option<&ItemRef>,
    record: bool,
    assigned: &[ItemRef],
    chosen: Option<&ItemInput>,
) -> Result<Option<Recording>> {
    let dependency = match kind {
        BlockerKind::Issue | BlockerKind::Pr => true,
        BlockerKind::Space | BlockerKind::CiRun => false,
        BlockerKind::Launch | BlockerKind::Setup | BlockerKind::Placement => return Ok(None),
    };
    if !record {
        return Ok(Some(shoal_only(ShoalOnly::Setting)));
    }
    let Some(issue) = held_back(assigned, chosen)? else {
        return Ok(Some(shoal_only(ShoalOnly::Unassigned)));
    };
    if item.is_some_and(|item| item.identity() == issue.identity()) {
        return Ok(Some(shoal_only(ShoalOnly::OwnIssue)));
    }
    let issue = issue.clone();
    Ok(Some(match dependency {
        true => Recording::Dependency {
            issue,
            state: DependencyState::Writing,
        },
        false => Recording::Section {
            issue,
            state: SectionState::Listing,
        },
    }))
}

/// The assigned issue a blocker holds back: the one `chosen` names, else
/// the only one. None when the space has none.
fn held_back<'a>(
    assigned: &'a [ItemRef],
    chosen: Option<&ItemInput>,
) -> Result<Option<&'a ItemRef>> {
    Ok(Some(match (chosen, assigned) {
        (None, []) => return Ok(None),
        (None, [issue]) => issue,
        (None, _) => bail!(
            "the space has several assigned issues; --issue names the one the blocker holds \
             back: {}",
            numbers(assigned)
        ),
        (Some(chosen), _) => match assigned.iter().find(|issue| names(chosen, issue)) {
            Some(issue) => issue,
            None if assigned.is_empty() => {
                bail!("--issue {chosen}: the space has no assigned issue")
            }
            None => bail!(
                "--issue {chosen} names none of the space's assigned issues: {}",
                numbers(assigned)
            ),
        },
    }))
}

fn shoal_only(reason: ShoalOnly) -> Recording {
    Recording::ShoalOnly { reason }
}

/// Whether `input` names the assigned `issue`: by its number, or by URL.
fn names(input: &ItemInput, issue: &ItemRef) -> bool {
    match input {
        ItemInput::Number(number) => issue.number().get() == *number,
        ItemInput::Url(url) => url.url().eq_ignore_ascii_case(issue.url()),
    }
}

fn numbers(issues: &[ItemRef]) -> String {
    (issues.iter())
        .map(|issue| format!("#{}", issue.number().get()))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests;
