use shoal_selectors::{Current, Kind, Position, Selector};

use crate::forge::{
    IssueInput,
    items::{
        link::LinkKind,
        reference::{ItemInput, ItemRef},
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemArg {
    Named(ItemInput),
    CurrentPr,
}

pub(in crate::cli) fn item_input(input: &str) -> Result<ItemArg, String> {
    if IssueInput::parse(input) == IssueInput::Url {
        return input
            .parse()
            .map(ItemArg::Named)
            .map_err(|error| format!("{error:#}"));
    }
    let position = Position::of(&[Kind::Issue, Kind::Pr]);
    item_selector(input, position, &[LinkKind::Issue, LinkKind::Pr])
}

pub(in crate::cli) fn issue_arg(input: &str) -> Result<ItemArg, String> {
    issue_input(input).map(ItemArg::Named)
}

pub(in crate::cli) fn issue_input(input: &str) -> Result<ItemInput, String> {
    kind_input(input, LinkKind::Issue)
}

pub(in crate::cli) fn pull_input(input: &str) -> Result<ItemArg, String> {
    if IssueInput::parse(input) == IssueInput::Url {
        return kind_input(input, LinkKind::Pr).map(ItemArg::Named);
    }
    item_selector(input, Position::of(&[Kind::Pr]), &[LinkKind::Pr])
}

fn item_selector(input: &str, position: Position, kinds: &[LinkKind]) -> Result<ItemArg, String> {
    match position.parse_current(input) {
        Some(Ok(Current::Pr)) => Ok(ItemArg::CurrentPr),
        Some(Err(error)) => Err(error.to_string()),
        _ => numbered_input(input, position, kinds).map(ItemArg::Named),
    }
}

/// A CI run argument: its selector, such as `ci2765` or `2765`, the number
/// in its web URL, or the URL.
pub(in crate::cli) fn run_input(input: &str) -> Result<ItemInput, String> {
    kind_input(input, LinkKind::Ci)
}

/// An argument that takes only `kind`'s items: their URL, or a selector of
/// the kind, where a bare number is the kind's.
fn kind_input(input: &str, kind: LinkKind) -> Result<ItemInput, String> {
    match IssueInput::parse(input) {
        IssueInput::Url => ItemRef::parse_kind(kind, input)
            .map(Into::into)
            .map_err(|error| format!("{error:#}")),
        _ => {
            let position = match kind {
                LinkKind::Issue => Position::of(&[Kind::Issue]),
                LinkKind::Pr => Position::of(&[Kind::Pr]),
                LinkKind::Ci => Position::of(&[Kind::Ci]),
            };
            numbered_input(input, position, &[kind])
        }
    }
}

/// The number of the item `input` selects at `position`, which takes
/// `kinds`, in the repository the command acts in. A selector that names
/// its repository is refused, since these arguments take only the
/// repository's own items or URLs.
fn numbered_input(
    input: &str,
    position: Position,
    kinds: &[LinkKind],
) -> Result<ItemInput, String> {
    match position
        .parse(input)
        .map_err(|refusal| refusal.to_string())?
    {
        Selector::Issue(item) | Selector::Pr(item) | Selector::Ci(item)
            if item.repository.is_none() && item.number > 0 =>
        {
            Ok(ItemInput::Number(item.number))
        }
        Selector::Issue(item) | Selector::Pr(item) | Selector::Ci(item)
            if item.repository.is_some() =>
        {
            let nouns: Vec<_> = kinds.iter().map(|kind| kind.noun()).collect();
            Err(format!(
                "`{input}` names its repository: this takes a {} of the repository the command acts in, without it, or any by its URL",
                nouns.join(" or ")
            ))
        }
        _ => Err(format!("`{input}` names no item: numbers start at 1")),
    }
}

#[cfg(test)]
mod tests;
