//! The rules of single-entity selectors, such as `s12/t3`, which Lua reads
//! without a connection. They come from `shoal-selectors`: each kind's
//! prefix and owner from its `Kind`, and the numbers each part takes from
//! what its parser accepts.
use std::fmt::Write as _;

use shoal_selectors::{Kind, Selector};

use crate::lua;

const PARSE: &str = include_str!("selectors/parse.lua");

/// What a selector of one kind may spell.
#[derive(Debug, PartialEq, Eq)]
pub struct Rule {
    pub kind: Kind,
    /// The largest number it takes.
    pub max: u64,
    /// The largest number of its owner, for a kind with an owner.
    pub owner_max: Option<u64>,
    /// Whether it may leave out its owner, which the caller's space or
    /// repository supplies, as `t3` does.
    pub relative: bool,
}

/// The largest number of a part that the parser accepts, given the text of
/// a selector whose part has the number `n`.
fn largest(text: impl Fn(u64) -> String) -> u64 {
    let wide = u64::from(u32::MAX) + 1;
    if Selector::parse(&text(wide)).is_ok() {
        u64::MAX
    } else {
        u64::from(u32::MAX)
    }
}

/// A selector of what a kind with `within` kinds belongs to.
fn within_example(kind: Kind) -> Option<String> {
    let first = kind.within().first()?;
    Some(format!("{}1", first.prefix()))
}

pub fn rules() -> Vec<Rule> {
    (Kind::ALL.into_iter())
        .map(|kind| {
            let prefix = kind.prefix();
            let item = |number: u64| match within_example(kind) {
                Some(within) => format!("{within}/{prefix}{number}"),
                None => format!("{prefix}{number}"),
            };
            let owner_max = (kind.owner())
                .map(|owner| largest(|number| format!("{}{number}/{prefix}1", owner.prefix())));
            let owned = kind.owner().is_some() || !kind.within().is_empty();
            Rule {
                kind,
                max: largest(item),
                owner_max,
                relative: owned && Selector::parse(&format!("{prefix}1")).is_ok(),
            }
        })
        .collect()
}

fn name(kind: Kind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// The Lua module of the rules and the parser that reads them.
pub fn module(rules: &[Rule]) -> String {
    let mut text = String::from(
        "-- Generated from shoal-selectors by `shoal run generate`.\n\
         ---The rules of single-entity selectors, and the parser that reads them.\n\
         local rules = {\n",
    );
    for rule in rules {
        let _ = write!(
            text,
            "    {} = {{ prefix = \"{}\", max = \"{}\"",
            name(rule.kind),
            rule.kind.prefix(),
            rule.max
        );
        if let (Some(owner), Some(max)) = (rule.kind.owner(), rule.owner_max) {
            let _ = write!(text, ", owner = \"{}\", owner_max = \"{max}\"", name(owner));
        }
        if !rule.kind.within().is_empty() {
            let within: Vec<String> = (rule.kind.within().iter())
                .map(|kind| format!("\"{}\"", name(*kind)))
                .collect();
            let _ = write!(text, ", within = {{ {} }}", within.join(", "));
        }
        if rule.relative {
            text += ", relative = true";
        }
        text += " },\n";
    }
    text += "}\n";
    text += PARSE;
    text
}

/// The selectors module's path below the Lua library's root.
pub fn path() -> String {
    format!("{}/selectors.lua", lua::DIRECTORY)
}

#[cfg(test)]
mod tests;
