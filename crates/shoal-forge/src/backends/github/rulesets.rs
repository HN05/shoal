use anyhow::{Context, Result};
use serde_json::Value;

use crate::transport::{
    account::Account,
    api::{Request, TransportRequests},
};
use shoal_forge_types::ForgeRepo;

#[derive(Default)]
pub(super) struct DeletionRules {
    conditions: Vec<RefNames>,
    default: String,
}

/// Patterns, or `~ALL` and `~DEFAULT_BRANCH`.
#[derive(Debug, PartialEq, Eq)]
struct RefNames {
    include: Vec<String>,
    exclude: Vec<String>,
}

impl DeletionRules {
    pub(super) async fn read(repo: &ForgeRepo, account: &Account) -> Result<Self> {
        let Some(listed) = listed_rulesets(repo, account).await? else {
            return Ok(Self::default());
        };
        let mut conditions = Vec::new();
        let active = (listed.iter())
            .filter(|ruleset| ruleset["target"] == "branch" && ruleset["enforcement"] == "active");
        for ruleset in active {
            let id = (ruleset["id"].as_u64()).context("GitHub listed a ruleset without its ID")?;
            let path = format!("rulesets/{id}?includes_parents=true");
            let detail = repo
                .send(account, &Request::get(repo.repo_endpoint(&path)))
                .await?;
            conditions.extend(deleting_ref_names(&detail));
        }
        if conditions.is_empty() {
            return Ok(Self::default());
        }
        let repository = repo.read_repository(account).await?;
        let default = repository["default_branch"].as_str().unwrap_or_default();
        Ok(Self {
            conditions,
            default: default.to_owned(),
        })
    }

    pub(super) fn protects(&self, branch: &str) -> bool {
        let reference = format!("refs/heads/{branch}");
        let named = |patterns: &[String]| {
            (patterns.iter()).any(|pattern| self.names(pattern, branch, &reference))
        };
        (self.conditions.iter())
            .any(|condition| named(&condition.include) && !named(&condition.exclude))
    }

    fn names(&self, pattern: &str, branch: &str, reference: &str) -> bool {
        match pattern {
            "~ALL" => true,
            "~DEFAULT_BRANCH" => branch == self.default,
            pattern => {
                let chars = |text: &str| text.chars().collect::<Vec<_>>();
                fnmatch(&chars(pattern), &chars(reference))
            }
        }
    }
}

const PAGE: usize = 100;

async fn listed_rulesets(repo: &ForgeRepo, account: &Account) -> Result<Option<Vec<Value>>> {
    let mut listed = Vec::new();
    for page in 1.. {
        let path = format!("rulesets?includes_parents=true&per_page={PAGE}&page={page}");
        let read = Request::get(repo.repo_endpoint(&path));
        let Ok(response) = repo.read_refusable(account, &read, &[404]).await? else {
            return Ok(None);
        };
        let rulesets = (response.as_array()).context("GitHub did not list rulesets")?;
        listed.extend(rulesets.iter().cloned());
        if rulesets.len() < PAGE {
            break;
        }
    }
    Ok(Some(listed))
}

fn deleting_ref_names(ruleset: &Value) -> Option<RefNames> {
    let rules = ruleset["rules"].as_array()?;
    if !rules.iter().any(|rule| rule["type"] == "deletion") {
        return None;
    }
    let names = &ruleset["conditions"]["ref_name"];
    let patterns = |field: &str| -> Vec<String> {
        (names[field].as_array().into_iter().flatten())
            .filter_map(|pattern| pattern.as_str().map(str::to_owned))
            .collect()
    };
    Some(RefNames {
        include: patterns("include"),
        exclude: patterns("exclude"),
    })
}

/// GitHub matches ref names with `*`, `?` and `[...]` within one path
/// component, `**` across them, and `**/` also across none.
fn fnmatch(pattern: &[char], text: &[char]) -> bool {
    match pattern {
        [] => text.is_empty(),
        ['*', '*', '/', rest @ ..] => {
            fnmatch(rest, text)
                || (0..text.len()).any(|at| text[at] == '/' && fnmatch(rest, &text[at + 1..]))
        }
        ['*', '*', rest @ ..] => (0..=text.len()).any(|at| fnmatch(rest, &text[at..])),
        ['*', rest @ ..] => {
            let run = text
                .iter()
                .take_while(|&&character| character != '/')
                .count();
            (0..=run).any(|at| fnmatch(rest, &text[at..]))
        }
        ['?', rest @ ..] => {
            text.first().is_some_and(|&character| character != '/') && fnmatch(rest, &text[1..])
        }
        ['[', class @ ..] => match (class_matches(class, text.first().copied()), text) {
            (Some((true, rest)), [_, after @ ..]) => fnmatch(rest, after),
            (Some(_), _) => false,
            // An unclosed bracket is a literal one.
            (None, _) => text.first() == Some(&'[') && fnmatch(class, &text[1..]),
        },
        [literal, rest @ ..] => text.first() == Some(literal) && fnmatch(rest, &text[1..]),
    }
}

/// `!` or `^` first negates a class, and `a-z` is a range; no class holds
/// `/`.
fn class_matches(class: &[char], character: Option<char>) -> Option<(bool, &[char])> {
    let (negated, mut at) = match class.first() {
        Some('!' | '^') => (true, 1),
        _ => (false, 0),
    };
    let mut held = false;
    let mut first = true;
    while at < class.len() {
        match &class[at..] {
            [']', ..] if !first => {
                let matches =
                    character.is_some_and(|character| character != '/' && held != negated);
                return Some((matches, &class[at + 1..]));
            }
            [low, '-', high, ..] if *high != ']' => {
                held |= character.is_some_and(|character| (*low..=*high).contains(&character));
                at += 3;
            }
            [single, ..] => {
                held |= character == Some(*single);
                at += 1;
            }
            [] => break,
        }
        first = false;
    }
    None
}

#[cfg(test)]
mod tests;
